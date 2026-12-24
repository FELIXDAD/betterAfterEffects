//! The blur engine shared by the blur, glow, shadow and feather effects.
//!
//! **Gaussian** ([`plan_gaussian`], [`encode_gaussian`]): separable, with the
//! kernel cut at 3σ like AE (taps with |x| ≤ 3σ). Small σ (< 6 render px) runs two direct passes
//! whose source lines are cached in workgroup memory. Larger σ blurs a copy
//! at 1/2ⁿ resolution and enlarges it: the cost no longer depends on the
//! radius (4K, Blurriness 100 ≈ one full-resolution read and write). The copy's
//! weights are those that make the picture's blur the kernel's: `fit`. Kernels that
//! were read off AE through an average of blocks and a bilinear enlargement keep to
//! those ([`plan_averaged`]): the level σ (3..6 texels) is reduced by the variance
//! the average ((f²−1)/12) and the enlargement (≈ f²/6) add. The level grid is
//! anchored to multiples of 2ⁿ in render pixels, so tiles rendered with different
//! ROIs agree.
//!
//! **Box** ([`plan_box`], [`encode_box`]): AE Fast Box Blur, iterated
//! horizontal/vertical box filters of width 2r+1 (fractional r weights the two
//! outer taps). Iterations of an axis share a pass as far as their reach fits
//! its lines in workgroup memory ([`BOX_REACH`]). Two or more wide boxes over
//! each other run at 1/2ⁿ resolution like a Gaussian ([`box_level`]); a wide box
//! by itself, whose result has corners, is a sliding-window pass.
//!
//! Addressing follows AE: transparent outside the input, or clamped to the
//! input rect with Repeat Edge Pixels (the output then stays inside it).

use std::sync::Arc;

use bae_gpu::wgpu;
use bae_render::{GpuImage, IRect, ImageAlpha, RenderError, Store};

use crate::drawn;
use crate::gpu::{
    self, Binding, Kernel, KernelKey, KernelSource, Resource, Runtime, UniformWriter,
};
use crate::target::EffectTarget;

mod fit;

use fit::Filter;

const SOURCE: &str = bae_gpu::wgsl!("shaders/blur.wgsl");
const PARAMS_SIZE: u32 = 96 + 27 * 16 + 48 + ARGS * 16 + 16;
/// `args` of [`Pixels`].
const ARGS: u32 = 5;
/// Direct (full-resolution) passes up to this σ, pyramid above.
pub const DIRECT_MAX_SIGMA: f64 = 6.0;
/// `conv_line` tile: outputs along the axis, 8 to an invocation.
const TILE_ALONG: u32 = 128;
/// Fast Box Blur's one iteration with Repeat Edge Pixels: more taps per side
/// run as `box_line` (running sums).
const BOX_TAPS: i32 = 24;
/// Boxes of up to this many taps per side share a pass (`box_rounds`); wider
/// ones go to a smaller level, or take a pass each (`box_line`).
const BOX_SHARED: i32 = 32;
/// A line of `box_rounds` in workgroup memory (`SPAN` in blur.wgsl), and how
/// far its iterations reach together at most: the rest of the line are outputs.
const BOX_SPAN: i32 = 512;
const BOX_REACH: i32 = 96;
/// Taps per side `conv_line` takes at most (`MAX_TAPS` in blur.wgsl).
#[cfg(test)]
const MAX_TAPS: i32 = 44;
/// Index of offset 0 in the symmetric weight table (`WPAD` in blur.wgsl).
const WPAD: usize = 52;

/// Kernel radius (taps per side) for σ, as AE: taps with |x| ≤ 3σ (AE 26
/// impulse responses end there; σ < 1/3 leaves the image unchanged).
pub fn radius(sigma: f64) -> i32 {
    if sigma <= 0.0 {
        0
    } else {
        (3.0 * sigma + 1e-9).floor() as i32
    }
}

/// The shape a `conv_line` blur samples.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Shape {
    /// exp(−x²/2σ²), taps with |x| ≤ 3σ.
    Gaussian,
    /// AE 26's Gaussian Blur: one fixed shape in units of σ ([`AE_GAUSSIAN`]),
    /// sampled at whole pixels and normalised; flatter on top than a Gaussian,
    /// with a −1 % lobe near 3.7σ. Taps to 7σ.
    AeGaussianBlur,
    /// exp(−x²/2σ²) with taps only to 2.25σ (Lumetri's HSL Secondary mask
    /// blur in AE 26.2: its blurred mask ends there).
    ShortGaussian,
    /// Boxes over each other ([`boxes`]).
    Boxes,
    /// Two boxes over each other, `sqrt(6σ² + 1)` wide each ([`plan_tent`]).
    Tent,
    /// The feather of AE's oldest effects ([`plan_feather`]).
    Bell,
    /// The softness of the CC effects ([`plan_smooth`]).
    Smooth,
}

/// σ of [`Shape::Bell`] for a reach of 1.
const BELL_SIGMA: f64 = 0.378_566;

/// [`Shape::Bell`] at a share `t` of its reach: exp(−2.4 t²), let down to 0 at
/// the end. Read off step responses of Color Key's and Iris Wipe's feathers in
/// AE 26.2.1 (0.4 of 255 at most from any, at reaches of 1.25 to 51 pixels).
fn bell(t: f64) -> f64 {
    const FALL: f64 = 2.4;
    ((-FALL * t * t).exp() - (-FALL).exp()).max(0.0)
}

/// Plans the feather of AE's oldest effects (Color Key, Luma Key, Iris Wipe):
/// every pixel closer than `reach` counts, more the closer it is. The input is
/// transparent outside.
pub(crate) fn plan_feather(input: IRect, reach: f64, output: IRect) -> Plan {
    let sigma = [BELL_SIGMA * reach; 2];
    plan_shape(Shape::Bell, input, sigma, Edge::Transparent, output)
}

/// σ of [`Shape::Smooth`] for a reach of 1: √(2/15).
const SMOOTH_SIGMA: f64 = 0.365_148_371_670_110_7;

/// Plans the blur of the CC effects: a pixel at t of `reach` counts 1 − 3t² + 2t³ (what
/// CC Image Wipe's Blur makes of a line in AE 26.2.1, from 0.3 to 30 pixels, to the last
/// digit). The edge pixels go on outside.
pub(crate) fn plan_smooth(input: IRect, reach: f64, output: IRect) -> Plan {
    let sigma = [SMOOTH_SIGMA * reach; 2];
    plan_shape(Shape::Smooth, input, sigma, Edge::Repeat, output)
}

/// Width of the boxes of [`Shape::Tent`].
fn tent_width(sigma: f64) -> f64 {
    (6.0 * sigma * sigma + 1.0).sqrt()
}

impl Shape {
    /// Taps per side. Below σ = 1/3 neither changes the image.
    pub fn radius(self, sigma: f64) -> i32 {
        match self {
            Shape::Gaussian => radius(sigma),
            Shape::AeGaussianBlur if radius(sigma) == 0 => 0,
            // The planner keeps σ below 6 per pass: within `conv_line`'s taps.
            Shape::AeGaussianBlur => (7.0 * sigma + 1e-9).floor() as i32,
            Shape::ShortGaussian if sigma <= 0.0 => 0,
            Shape::ShortGaussian => (2.25 * sigma + 1e-9).floor() as i32,
            Shape::Boxes => {
                let (passes, r) = boxes(sigma);
                passes as i32 * box_weights(r).0
            }
            Shape::Tent => tent_taps(tent_width(sigma)),
            Shape::Bell => ((sigma / BELL_SIGMA - 1e-6).ceil() as i32 - 1).max(0),
            Shape::Smooth => ((sigma / SMOOTH_SIGMA - 1e-6).ceil() as i32 - 1).max(0),
        }
    }

    /// Normalised weights for offsets 0..=r (the kernel spans -r..=r).
    pub fn weights(self, sigma: f64, r: i32) -> Vec<f32> {
        match self {
            Shape::Gaussian | Shape::ShortGaussian => gaussian_weights(sigma, r),
            Shape::AeGaussianBlur if r == 0 => vec![1.0],
            Shape::Tent => tent_weights(tent_width(sigma), r),
            Shape::Smooth => {
                let reach = sigma / SMOOTH_SIGMA;
                let at = |t: f64| 1.0 - t * t * (3.0 - 2.0 * t);
                let w: Vec<f64> = (0..=r).map(|k| at(f64::from(k) / reach)).collect();
                let sum = w[0] + 2.0 * w[1..].iter().sum::<f64>();
                w.into_iter().map(|x| (x / sum) as f32).collect()
            }
            Shape::Bell => {
                let reach = sigma / BELL_SIGMA;
                let w: Vec<f64> = (0..=r).map(|k| bell(f64::from(k) / reach)).collect();
                let sum = w[0] + 2.0 * w[1..].iter().sum::<f64>();
                w.into_iter().map(|x| (x / sum) as f32).collect()
            }
            Shape::AeGaussianBlur => {
                let w: Vec<f64> = (0..=r).map(|k| ae_gaussian(f64::from(k) / sigma)).collect();
                let sum = w[0] + 2.0 * w[1..].iter().sum::<f64>();
                w.into_iter().map(|x| (x / sum) as f32).collect()
            }
            Shape::Boxes => {
                let (passes, radius) = boxes(sigma);
                let (taps, w) = box_weights(radius);
                let mut out = w.clone();
                for pass in 1..passes as i32 {
                    let so_far = |k: i32| out.get(k.unsigned_abs() as usize).copied();
                    out = (0..=taps * (pass + 1))
                        .map(|k| {
                            let part = |i: i32| Some(w[i.unsigned_abs() as usize] * so_far(k - i)?);
                            (-taps..=taps).filter_map(part).sum()
                        })
                        .collect();
                }
                out.resize(r as usize + 1, 0.0);
                out
            }
        }
    }

    /// σ at a pyramid level of `factor` that gives σ overall.
    pub fn level_sigma(self, sigma: f64, factor: i32) -> f64 {
        level_sigma_of(self, sigma, factor)
    }

    /// Variance of the shape in units of σ².
    fn variance(self) -> f64 {
        match self {
            Shape::Gaussian | Shape::Boxes | Shape::Tent | Shape::Bell | Shape::Smooth => 1.0,
            Shape::AeGaussianBlur => AE_GAUSSIAN_VARIANCE,
            // A normal distribution cut at ±2.25σ.
            Shape::ShortGaussian => 0.8536,
        }
    }
}

/// AE 26 Gaussian Blur's kernel at |x| = i/32 σ (i = 0..=224), relative to
/// the centre: measured in AE 26.2.1 from a 1-pixel line in a 32 bpc project,
/// amplified with Levels before reading back (Blurriness 35; it predicts the
/// kernels at Blurriness 10, 20 and 100 within 0.25 % of their peak).
const AE_GAUSSIAN: [f64; 225] = [
    1.000000, 1.009177, 1.018353, 1.027530, 1.029462, 1.029861, 1.030261, 1.026244, 1.019857,
    1.013470, 1.004815, 0.993664, 0.982513, 0.970177, 0.955096, 0.940014, 0.924590, 0.906809,
    0.889028, 0.871247, 0.852052, 0.832787, 0.813521, 0.793727, 0.773781, 0.753835, 0.733487,
    0.712874, 0.692261, 0.671863, 0.651752, 0.631641, 0.611656, 0.592041, 0.572426, 0.552850,
    0.533724, 0.514598, 0.495472, 0.477813, 0.460308, 0.442804, 0.425915, 0.409253, 0.392591,
    0.376600, 0.361146, 0.345693, 0.330693, 0.316432, 0.302170, 0.288229, 0.275519, 0.262810,
    0.250137, 0.238590, 0.227043, 0.215496, 0.204936, 0.194540, 0.184145, 0.174528, 0.165273,
    0.156019, 0.147386, 0.139355, 0.131325, 0.123576, 0.116393, 0.109210, 0.102189, 0.096031,
    0.089873, 0.083715, 0.078380, 0.073059, 0.067737, 0.062941, 0.058269, 0.053597, 0.049452,
    0.045609, 0.041766, 0.038178, 0.034888, 0.031598, 0.028465, 0.025726, 0.022986, 0.020298,
    0.018017, 0.015736, 0.013455, 0.011603, 0.009779, 0.007955, 0.006341, 0.004792, 0.003242,
    0.001961, 0.000868, -0.000225, -0.001243, -0.002154, -0.003065, -0.003910, -0.004548,
    -0.005185, -0.005816, -0.006363, -0.006909, -0.007455, -0.007839, -0.008203, -0.008567,
    -0.008801, -0.008984, -0.009166, -0.009298, -0.009389, -0.009480, -0.009538, -0.009538,
    -0.009538, -0.009538, -0.009538, -0.009538, -0.009535, -0.009353, -0.009171, -0.008989,
    -0.008884, -0.008793, -0.008702, -0.008550, -0.008368, -0.008186, -0.008004, -0.007822,
    -0.007640, -0.007458, -0.007276, -0.007094, -0.006912, -0.006730, -0.006548, -0.006366,
    -0.006184, -0.006001, -0.005819, -0.005637, -0.005455, -0.005273, -0.005091, -0.004909,
    -0.004727, -0.004545, -0.004363, -0.004181, -0.004023, -0.003932, -0.003841, -0.003741,
    -0.003559, -0.003377, -0.003195, -0.003097, -0.003005, -0.002914, -0.002823, -0.002732,
    -0.002641, -0.002498, -0.002316, -0.002134, -0.001988, -0.001897, -0.001806, -0.001715,
    -0.001624, -0.001532, -0.001441, -0.001350, -0.001259, -0.001168, -0.001157, -0.001157,
    -0.001157, -0.001093, -0.001002, -0.000911, -0.000820, -0.000729, -0.000638, -0.000578,
    -0.000578, -0.000578, -0.000562, -0.000471, -0.000380, -0.000289, -0.000289, -0.000289,
    -0.000289, -0.000289, -0.000289, -0.000289, -0.000289, -0.000289, -0.000289, -0.000246,
    -0.000155, -0.000064, 0.000000, 0.000000, 0.000000, 0.000000, 0.000000, 0.000000, 0.000000,
    0.000000, 0.000000, 0.000000, 0.000000, 0.000000,
];
const AE_GAUSSIAN_VARIANCE: f64 = 0.7711;

fn ae_gaussian(u: f64) -> f64 {
    let x = u.abs() * 32.0;
    let i = x.floor() as usize;
    if i + 1 >= AE_GAUSSIAN.len() {
        return 0.0;
    }
    let f = x - i as f64;
    AE_GAUSSIAN[i] * (1.0 - f) + AE_GAUSSIAN[i + 1] * f
}

/// Edge addressing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Edge {
    /// Transparent outside the input (output grows by the blur radius).
    Transparent,
    /// Repeat Edge Pixels: clamp to the input rect (output stays inside it).
    Repeat,
    /// Fast Box Blur's Repeat Edge Pixels: the average of the samples inside
    /// the input rect only (AE 26.2; output stays inside it). Box plans only.
    Inside,
}

/// What an effect does to every pixel around its blur: WGSL that defines
/// `first` and `last` (see blur.wgsl), run inside the plan's first and last
/// step ([`Plan::encode_between`]) instead of in passes of its own.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Pixels {
    /// Kernel cache owner.
    pub name: &'static str,
    /// Whether it has a `first` of its own.
    pub first: bool,
    /// Whether it can blur the alpha alone (`ALONE`): what `first` makes and
    /// `last` gets is that, in the red channel.
    pub alone: bool,
    pub wgsl: &'static [&'static str],
}

/// Whether [`Pixels::alone`] is used: the steps in between read and write a
/// quarter of the memory. Only on Metal, where it was timed.
fn alone(rt: &Runtime) -> bool {
    #[cfg(test)]
    if WHOLE_COLOR.with(std::cell::Cell::get) {
        return false;
    }
    rt.metal && rt.writes_r16f
}

/// An image of a number at the precision of `format`.
fn number(format: wgpu::TextureFormat) -> wgpu::TextureFormat {
    match format {
        wgpu::TextureFormat::Rgba16Float => COVERAGE,
        _ => wgpu::TextureFormat::R32Float,
    }
}

/// Which pixel of a source each of its pixels has its colour from, and what is
/// lost of its alpha on the way (spread.wgsl).
pub(crate) struct Givers {
    /// For each pixel, row by row: the giver's column << 15 | its row.
    pub buffer: wgpu::Buffer,
    /// Alpha lost for every pixel of the way.
    pub step: f32,
}

/// `source` in blur.wgsl: a texel's own colour, or its giver's.
const OWN: &str = "
fn source(q: vec2<i32>) -> vec4<f32> {
    return premultiplied(textureLoad(src, q, 0), u.source_alpha);
}
";
const GIVEN: &str = "
@group(0) @binding(4) var<storage, read> givers: array<u32>;
fn source(q: vec2<i32>) -> vec4<f32> {
    let start = u.src_rect.xy - u.src_origin;
    let p = q - start;
    let giver = givers[p.y * (u.src_rect.z - u.src_rect.x) + p.x];
    let at = vec2<i32>(i32(giver >> 15u), i32(giver & 32767u));
    let c = premultiplied(textureLoad(src, start + at, 0), u.source_alpha);
    let way = abs(at - p);
    return vec4<f32>(c.rgb, c.a - f32(way.x + way.y) * u.giver_step);
}
";

/// The effect around a step of a blur.
#[derive(Clone, Copy)]
struct Ends<'a> {
    pixels: &'a Pixels,
    /// Whether the step is the plan's first, reading the source, and its last.
    first: bool,
    last: bool,
    /// Whether a first step reads through [`Givers`].
    given: bool,
    /// Whether the blur is of the alpha alone.
    alone: bool,
}

#[cfg(test)]
thread_local! {
    /// Neither [`Plan::encode_coverage`] nor [`Pixels::alone`] on this thread.
    pub(crate) static WHOLE_COLOR: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Images of coverage alone, in the red channel ([`Plan::encode_coverage`]).
pub(crate) const COVERAGE: wgpu::TextureFormat = wgpu::TextureFormat::R16Float;

/// `Cached` in blur.wgsl: a texel of an RGBA16F image as it is there, in half
/// the memory (the tap loop is as fast as that is read); any other in full.
const HALF_CACHE: &str = "
alias Cached = vec2<u32>;
fn cached(c: vec4<f32>) -> Cached { return vec2(pack2x16float(c.xy), pack2x16float(c.zw)); }
fn uncached(c: Cached) -> vec4<f32> { return vec4(unpack2x16float(c.x), unpack2x16float(c.y)); }
const EVEN: bool = false;
fn even_bits(c: Cached) -> u32 { return 0u; }
";
const FULL_CACHE: &str = "
alias Cached = vec4<f32>;
fn cached(c: vec4<f32>) -> Cached { return c; }
fn uncached(c: Cached) -> vec4<f32> { return c; }
const EVEN: bool = false;
fn even_bits(c: Cached) -> u32 { return 0u; }
";
/// An image of a number alone.
const NUMBER_CACHE: &str = "
alias Cached = f32;
fn uncached(c: Cached) -> vec4<f32> { return vec4(c, 0.0, 0.0, 1.0); }
fn even_bits(c: Cached) -> u32 { return bitcast<u32>(c); }
";
/// What it keeps of a number: as it is, and between the rounds of boxes what an
/// RGBA16F image's `Cached` does.
const NUMBER: &str = "fn cached(c: vec4<f32>) -> Cached { return c.x; }\n";
const HALF_NUMBER: &str = "
fn cached(c: vec4<f32>) -> Cached { return unpack2x16float(pack2x16float(vec2(c.x, 0.0))).x; }
";
/// Lines across a `conv_line` tile: what fits WebGPU's 16 KiB of workgroup
/// memory.
fn lines(format: wgpu::TextureFormat, alone: bool) -> u32 {
    match format {
        _ if alone => 16,
        wgpu::TextureFormat::Rgba16Float => 8,
        _ => 4,
    }
}

/// The ends of a plain blur.
const PLAIN: &str = "
fn first(c: vec4<f32>) -> vec4<f32> { return c; }
fn last(p: vec2<i32>, c: vec4<f32>) -> vec4<f32> { return c; }
";
/// The blur's input, for `last`.
const ORIGINAL: &str = "
@group(0) @binding(3) var original: texture_2d<f32>;
fn original_at(p: vec2<i32>) -> vec4<f32> {
    if any(p < u.original_rect.xy) || any(p >= u.original_rect.zw) { return vec4<f32>(0.0); }
    return premultiplied(textureLoad(original, p - u.original_origin, 0), u.original_alpha);
}
";

/// `enlarged` in blur.wgsl: the texels from i - 1 to i + 2 at `t` past texel i, two
/// and two of them at once where the format can be filtered; and `halve` so, of an
/// image whose texels are blurred as they are.
const ENLARGED_SAMPLED: &str = "
@group(0) @binding(5) var bilinear: sampler;
fn enlarged(i: vec2<i32>, t: vec2<f32>) -> vec4<f32> {
    let x = spline(t.x, u.factor.x > 1);
    let y = spline(t.y, u.factor.y > 1);
    let size = vec2<f32>(textureDimensions(src));
    let before = vec2<f32>(i) - vec2<f32>(0.5);
    let near = (before + vec2<f32>(x.near.x, y.near.x)) / size;
    let far = (before + vec2<f32>(2.0 + x.far.x, 2.0 + y.far.x)) / size;
    let a = textureSampleLevel(src, bilinear, near, 0.0);
    let b = textureSampleLevel(src, bilinear, vec2<f32>(far.x, near.y), 0.0);
    let c = textureSampleLevel(src, bilinear, vec2<f32>(near.x, far.y), 0.0);
    let d = textureSampleLevel(src, bilinear, far, 0.0);
    return mix(mix(a, b, x.far.y), mix(c, d, x.far.y), y.far.y);
}
@compute @workgroup_size(8, 8, 1)
fn halve_filtered(@builtin(global_invocation_id) id: vec3<u32>) {
    let t = u.dst_rect.xy + vec2<i32>(id.xy);
    if (any(t >= u.dst_rect.zw)) {
        return;
    }
    let block = u.base + t * u.factor;
    let two = u.factor > vec2<i32>(1);
    // (Along an axis that is not halved it reads the block's own row alone, and the
    // first of a part of a picture is no edge: `halved` rounds in another order.)
    let around = vec2<i32>(two);
    if (any(block - around < u.src_rect.xy) || any(block + 1 + 2 * around > u.src_rect.zw)) {
        store_dst(t, halved(t));
        return;
    }
    // Between the first two texels and the last two, at 1 : 3 and 3 : 1.
    let near = vec2<f32>(block - u.src_origin) + select(vec2<f32>(0.5), vec2<f32>(0.25), two);
    let far = near + select(vec2<f32>(0.0), vec2<f32>(1.5), two);
    let size = vec2<f32>(textureDimensions(src));
    let a = textureSampleLevel(src, bilinear, near / size, 0.0);
    let b = textureSampleLevel(src, bilinear, vec2<f32>(far.x, near.y) / size, 0.0);
    let c = textureSampleLevel(src, bilinear, vec2<f32>(near.x, far.y) / size, 0.0);
    let d = textureSampleLevel(src, bilinear, far / size, 0.0);
    var all = ((a + b) + (c + d)) * 0.25;
    if (u.source_alpha == 2u) {
        all.a = 1.0;
    }
    store_dst(t, all);
}
";
const ENLARGED_LOADED: &str = "
fn four(s: Spline) -> vec4<f32> {
    return vec4<f32>(
        vec2<f32>(1.0 - s.near.x, s.near.x) * s.near.y,
        vec2<f32>(1.0 - s.far.x, s.far.x) * s.far.y,
    );
}
fn enlarged(i: vec2<i32>, t: vec2<f32>) -> vec4<f32> {
    let x = four(spline(t.x, u.factor.x > 1));
    let y = four(spline(t.y, u.factor.y > 1));
    var acc = vec4<f32>(0.0);
    for (var k = 0; k < 16; k = k + 1) {
        let w = x[k % 4] * y[k / 4];
        if (w != 0.0) {
            acc = acc + textureLoad(src, i + vec2<i32>(k % 4 - 1, k / 4 - 1), 0) * w;
        }
    }
    return acc;
}
";

fn kernel(
    rt: &Runtime,
    format: wgpu::TextureFormat,
    entry: &'static str,
    ends: Option<Ends<'_>>,
) -> Result<Arc<Kernel>, RenderError> {
    let ends = ends
        .map(|ends| Ends {
            first: ends.first && (ends.pixels.first || ends.alone),
            given: ends.first && ends.given,
            ..ends
        })
        .filter(|ends| ends.first || ends.last);
    let fmt = format_name(format)?;
    // Numbers in: from the step before, or from `first`.
    let single = matches!(format, COVERAGE | wgpu::TextureFormat::R32Float);
    let alone = single || ends.is_some_and(|ends| ends.alone);
    let key = KernelKey {
        owner: Arc::from(match ends {
            Some(ends) => ends.pixels.name,
            None => "bae.effects/blur",
        }),
        entry: Arc::from(entry),
        variant: match ends {
            Some(ends) => gpu::hash_key(&(format, ends.first, ends.last, ends.given, ends.alone)),
            None => gpu::format_key(format),
        },
    };
    let lines = lines(format, alone);
    let workgroup = match entry {
        "conv_line" => [TILE_ALONG / 8, lines, 1],
        "box_rounds" | "box_level" => [64, lines / 4, 1],
        "box_line" => [64, 1, 1],
        _ => [8, 8, 1],
    };
    rt.kernel(&key, || {
        let mut wgsl = SOURCE.replace("WORKING_FORMAT", fmt) + crate::common::STORED;
        wgsl += &format!(
            "const LINES: i32 = {lines};\nconst BOX_LINES: i32 = {};\n",
            lines / 4
        );
        let half = matches!(format, COVERAGE | wgpu::TextureFormat::Rgba16Float);
        wgsl += match (alone, half) {
            (true, _) => NUMBER_CACHE,
            (false, true) => HALF_CACHE,
            (false, false) => FULL_CACHE,
        };
        if alone {
            wgsl += match half && entry.starts_with("box_") {
                true => HALF_NUMBER,
                false => NUMBER,
            };
            let even = ends.is_some_and(|ends| ends.pixels.name == EVEN_COVERAGE.name);
            wgsl += &format!("const EVEN: bool = {even};\n");
        }
        // (What it enlarges is as precise as what it writes, or a number of that.)
        let read = match ends {
            Some(ends) if ends.alone && !single => number(format),
            _ => format,
        };
        let sampled = match entry {
            "halve_filtered" => true,
            _ => entry == "enlarge" && rt.filterable(read),
        };
        wgsl += match sampled {
            true => ENLARGED_SAMPLED,
            false => ENLARGED_LOADED,
        };
        let mut bindings = vec![
            (0, Binding::Uniform(PARAMS_SIZE)),
            (1, match sampled {
                true => Binding::FilterableTexture,
                false => Binding::Texture,
            }),
            (2, Binding::Storage(format)),
        ];
        let given = ends.is_some_and(|ends| ends.given);
        wgsl += if given { GIVEN } else { OWN };
        match ends {
            Some(Ends {
                pixels,
                first,
                last,
                alone,
                ..
            }) => {
                wgsl += &format!(
                    "const FIRST: bool = {first};\nconst LAST: bool = {last};\nconst ALONE: bool = {alone};\n"
                );
                wgsl += ORIGINAL;
                pixels.wgsl.iter().for_each(|part| wgsl += part);
                bindings.push((3, Binding::Texture));
                if given {
                    bindings.push((4, Binding::ReadBuffer));
                }
            }
            None => wgsl += PLAIN,
        }
        if sampled {
            bindings.push((5, Binding::LinearSampler));
        }
        Ok(KernelSource {
            label: "bae.effects.blur",
            wgsl,
            entry,
            bindings,
            workgroup,
        })
    })
}

/// `source_alpha` in blur.wgsl.
fn alpha_mode(alpha: ImageAlpha) -> u32 {
    match alpha {
        ImageAlpha::Premultiplied => 0,
        ImageAlpha::Straight => 1,
        ImageAlpha::Opaque => 2,
    }
}

/// WGSL storage format name of a working format.
pub(crate) fn format_name(format: wgpu::TextureFormat) -> Result<&'static str, RenderError> {
    match format {
        wgpu::TextureFormat::Rgba16Float => Ok("rgba16float"),
        wgpu::TextureFormat::Rgba32Float => Ok("rgba32float"),
        wgpu::TextureFormat::R32Float => Ok("r32float"),
        COVERAGE => Ok("r16float"),
        other => Err(RenderError::Other(format!(
            "bae-effects: unsupported working format {other:?}"
        ))),
    }
}

/// One dispatch of a blur kernel.
#[derive(Clone, Debug)]
struct Step {
    entry: &'static str,
    /// Index of the source image (0 = effect input, k = intermediate k-1).
    src: usize,
    /// Index of the destination intermediate (`None` = the output image).
    dst: Option<usize>,
    src_rect: IRect,
    dst_rect: IRect,
    base: [i32; 2],
    factor: [i32; 2],
    axis: u32,
    clamp: bool,
    /// [`Edge::Inside`] (box passes).
    inside: bool,
    radius: i32,
    /// `box_rounds`: boxes over each other.
    rounds: u32,
    /// `box_level` with Repeat Edge Pixels: where the source's first and last
    /// pixel have their centres, in texels of the level along the axis, and
    /// the round from which on those pixels' values are repeated.
    ends: [f32; 2],
    ends_from: u32,
    frac: f32,
    seg: i32,
    /// Power applied to the straight colour of what the step reads / writes
    /// (1 = none; linear-light blurs).
    load_gamma: f32,
    store_gamma: f32,
    /// `conv_line` weights by |offset|, normalised (index 0..=radius).
    weights: Vec<f32>,
}

impl Step {
    fn new(
        entry: &'static str,
        src: usize,
        dst: Option<usize>,
        src_rect: IRect,
        dst_rect: IRect,
    ) -> Self {
        Self {
            entry,
            src,
            dst,
            src_rect,
            dst_rect,
            base: [0, 0],
            factor: [1, 1],
            axis: 0,
            clamp: false,
            inside: false,
            radius: 0,
            rounds: 1,
            ends: [0.0; 2],
            ends_from: 0,
            frac: 0.0,
            seg: 1,
            load_gamma: 1.0,
            store_gamma: 1.0,
            weights: Vec::new(),
        }
    }

    /// A `conv_line` step sampling `shape` at σ.
    fn conv(
        shape: Shape,
        src: usize,
        dst: Option<usize>,
        src_rect: IRect,
        dst_rect: IRect,
        axis: u32,
        sigma: f64,
    ) -> Self {
        let weights = shape.weights(sigma, shape.radius(sigma));
        Self::weighed(&weights, src, dst, src_rect, dst_rect, axis)
    }

    /// A `conv_line` step with `weights` by |offset|.
    fn weighed(
        weights: &[f32],
        src: usize,
        dst: Option<usize>,
        src_rect: IRect,
        dst_rect: IRect,
        axis: u32,
    ) -> Self {
        let mut s = Self::new("conv_line", src, dst, src_rect, dst_rect);
        s.axis = axis;
        s.radius = weights.len() as i32 - 1;
        s.weights = weights.to_vec();
        s
    }
}

/// Normalised Gaussian weights for offsets 0..=r (the kernel spans -r..=r).
pub fn gaussian_weights(sigma: f64, r: i32) -> Vec<f32> {
    let w: Vec<f64> = (0..=r)
        .map(|k| (-f64::from(k * k) / (2.0 * sigma * sigma)).exp())
        .collect();
    let sum = w[0] + 2.0 * w[1..].iter().sum::<f64>();
    w.into_iter().map(|x| (x / sum) as f32).collect()
}

/// The deviation of the blur AE makes for a border of `pixels`: Roughen
/// Edges' Border, Block Dissolve's Feather (AE 26.2.1, from steps).
pub(crate) fn border_sigma(pixels: f64) -> f64 {
    const SMALL: [(f64, f64); 9] = [
        (0., 0.5),
        (0.5, 0.598),
        (1., 0.709),
        (1.5, 0.965),
        (2., 1.105),
        (2.5, 1.335),
        (3., 1.633),
        (4., 2.1),
        (5., 2.36),
    ];
    match SMALL.windows(2).find(|w| pixels < w[1].0) {
        Some(w) => {
            let ((a, from), (b, to)) = (w[0], w[1]);
            from + (to - from) * (pixels - a) / (b - a)
        }
        None => 0.37 * pixels + 0.5,
    }
}

/// The box blurs of [`border_sigma`]: how many over each other, and the radius
/// that gives them this deviation together. AE blurs once up to 1 pixel, twice
/// up to 2, then three times.
pub(crate) fn boxes(sigma: f64) -> (u32, f64) {
    let passes = match sigma {
        s if s <= 0.71 => 1,
        s if s <= 1.11 => 2,
        _ => 3,
    };
    let variance = sigma * sigma / f64::from(passes);
    // With n whole taps and a part f of the next a side:
    // variance = (n(n+1)(2n+1)/3 + 2f(n+1)²) / (2n+1+2f).
    let mut n = 0.0;
    loop {
        let (width, next) = (2.0 * n + 1.0, (n + 1.0) * (n + 1.0));
        let f = (variance * width - n * (n + 1.0) * width / 3.0) / (2.0 * (next - variance));
        if variance < next && f <= 1.0 {
            return (passes, n + f.max(0.0));
        }
        n += 1.0;
    }
}

/// The deviation of `passes` boxes of radius `r` over each other ([`boxes`]
/// gives them back, three from radius 1).
pub(crate) fn boxes_sigma(passes: u32, r: f64) -> f64 {
    let (n, f) = (r.floor(), r.fract());
    let width = 2.0 * n + 1.0;
    let sum = n * (n + 1.0) * width / 3.0 + 2.0 * f * (n + 1.0) * (n + 1.0);
    (f64::from(passes) * sum / (width + 2.0 * f)).sqrt()
}

/// Normalised box weights for radius `r` (fractional outer taps).
fn box_weights(r: f64) -> (i32, Vec<f32>) {
    let ri = r.floor() as i32;
    let frac = r - f64::from(ri);
    let taps = ri + i32::from(frac > 0.0);
    let norm = 1.0 / (f64::from(2 * ri + 1) + 2.0 * frac);
    let w = (0..=taps)
        .map(|k| (if k <= ri { norm } else { frac * norm }) as f32)
        .collect();
    (taps, w)
}

/// A planned blur: intermediates to allocate (rect, pixel-scale factor) and
/// the dispatches. `read` is the region of the input it reads.
#[derive(Clone, Debug)]
pub struct Plan {
    /// Intermediate rectangles in each level's texels.
    images: Vec<IRect>,
    steps: Vec<Step>,
    /// Output rect.
    pub output: IRect,
    /// Input region read (before clamping to the input rect).
    pub read: IRect,
    /// How the output is written ([`Self::stored`]).
    store: Store,
}

fn inflate_xy(r: IRect, x: i32, y: i32) -> IRect {
    IRect::new(r.x0 - x, r.y0 - y, r.x1 + x, r.y1 + y)
}

fn floor_div(a: i32, b: i32) -> i32 {
    a.div_euclid(b)
}

/// Pyramid level (power-of-two factor) for σ on one axis.
pub fn level_factor(sigma: f64) -> i32 {
    if sigma < DIRECT_MAX_SIGMA {
        1
    } else {
        // σ at the level stays in [3, 6).
        let n = (sigma / 3.0).log2().floor().max(1.0) as u32;
        1 << n.min(12)
    }
}

/// σ at the pyramid level (in level texels) that gives σ overall, for a shape
/// whose variance is `shape.variance()` σ²: the downsample and upsample add
/// their variance to the level kernel's.
fn level_sigma_of(shape: Shape, sigma: f64, factor: i32) -> f64 {
    if factor <= 1 {
        return sigma;
    }
    let f = f64::from(factor);
    let added = ((f * f - 1.0) / 12.0 + f * f / 6.0) / shape.variance();
    (sigma * sigma - added).max(0.25 * f * f).sqrt() / f
}

/// Whether the levels of `shape` are halved, weighed and enlarged as `fit` has it. The
/// other shapes were read off AE through averages, and stay closer to it with them.
fn fitted(shape: Shape) -> bool {
    use Shape::*;
    matches!(shape, AeGaussianBlur | Gaussian | Boxes)
}

/// Pyramid level (power-of-two factor) for σ on one axis of a [`fitted`] shape: the
/// blur is closer to the shape there than at the levels of [`level_factor`] with
/// averages, and moves with the picture more smoothly. Below a σ of 4 what AE's
/// Gaussian Blur has in its middle takes the image itself. From 6 on it goes to a
/// quarter: what a half of four texels a side would take longer for.
pub(crate) fn halved(shape: Shape, sigma: f64) -> i32 {
    let (from, least) = match shape {
        Shape::AeGaussianBlur if sigma < DIRECT_MAX_SIGMA => (4.0, 1.0),
        Shape::AeGaussianBlur => (DIRECT_MAX_SIGMA, 2.0),
        Shape::Boxes => (4.0, 1.0),
        _ => (DIRECT_MAX_SIGMA, 1.0),
    };
    if sigma < from {
        return 1;
    }
    1 << (sigma / 2.0).log2().floor().clamp(least, 12.0) as i32
}

/// The filter that makes the first half of an image for a blur by `shape` at levels of
/// `factor`.
fn first_half(shape: Shape, factor: [i32; 2]) -> Filter {
    let all = |of: fn(i32) -> bool| factor.iter().all(|&f| f == 1 || of(f));
    match shape {
        // One of linear light: pixels cost something to read.
        Shape::AeGaussianBlur if all(|f| f == 2) => Filter::Eight,
        Shape::AeGaussianBlur if all(|f| f >= 8) => Filter::Averages,
        _ => Filter::Four,
    }
}

/// Plans a Gaussian blur of an input covering `input` (render px) with
/// standard deviations `sigma` (render px, 0 = no blur on that axis) for the
/// output region `output`.
pub fn plan_gaussian(input: IRect, sigma: [f64; 2], edge: Edge, output: IRect) -> Plan {
    plan_shape(Shape::Gaussian, input, sigma, edge, output)
}

/// [`plan_gaussian`] with another kernel shape.
pub fn plan_shape(shape: Shape, input: IRect, sigma: [f64; 2], edge: Edge, output: IRect) -> Plan {
    if !fitted(shape) {
        return plan_averaged(shape, input, sigma, edge, output);
    }
    let mut factor = sigma.map(|sigma| halved(shape, sigma));
    if shape == Shape::AeGaussianBlur && factor[0].max(factor[1]) > 2 {
        // (A half of it along one axis alone would be of four texels.)
        factor = factor.map(|f| if f == 2 { 1 } else { f });
    }
    if factor == [1, 1] {
        return plan_direct(shape, input, sigma, edge == Edge::Repeat, output);
    }
    let reduce = Reduce::Halve(first_half(shape, factor));
    plan_levels(shape, input, sigma, factor, reduce, edge, output)
}

/// [`plan_shape`] with levels of averages, enlarged along straight lines: for blurs that
/// were read off AE through those.
pub(crate) fn plan_averaged(
    shape: Shape,
    input: IRect,
    sigma: [f64; 2],
    edge: Edge,
    output: IRect,
) -> Plan {
    let factor = sigma.map(level_factor);
    if factor == [1, 1] {
        return plan_direct(shape, input, sigma, edge == Edge::Repeat, output);
    }
    plan_levels(shape, input, sigma, factor, Reduce::Average, edge, output)
}

/// How a pyramid level is made of the image.
#[derive(Clone, Copy, PartialEq)]
enum Reduce {
    /// Averages of its blocks.
    Average,
    /// Halves of halves as `fit` has them, each of four texels a side: the filter reads
    /// those at a quarter of the cost. Not so an image that goes to linear light first:
    /// its first half is of averages of 2 x 2 texels from an eighth of the image on,
    /// which is smooth enough there and reads each once.
    Halve(Filter),
}

/// [`plan_shape`] at a pyramid level of `factor`.
fn plan_levels(
    shape: Shape,
    input: IRect,
    sigma: [f64; 2],
    factor: [i32; 2],
    reduce: Reduce,
    edge: Edge,
    output: IRect,
) -> Plan {
    let clamp = edge == Edge::Repeat;
    let fitted = reduce != Reduce::Average;
    let weights = [0, 1].map(|a| match (factor[a], reduce) {
        (f, Reduce::Halve(first)) if f > 1 => fit::weights(shape, sigma[a], f, first),
        (f, _) => {
            let sigma = level_sigma_of(shape, sigma[a], f);
            shape.weights(sigma, shape.radius(sigma)).into()
        }
    });
    let r = [0, 1].map(|a| weights[a].len() as i32 - 1);
    let [fx, fy] = factor;
    let (base, mut level_out) = level_grid(factor, output);
    // The B-spline reads a texel further each way, and a halved texel the pixels
    // around its block.
    let further = factor.map(|f| i32::from(fitted && f > 1));
    level_out = inflate_xy(level_out, further[0], further[1]);
    let [rx, ry] = r;
    let all = inflate_xy(level_out, rx, ry);
    let read = IRect::new(
        base[0] + all.x0 * fx,
        base[1] + all.y0 * fy,
        base[0] + all.x1 * fx,
        base[1] + all.y1 * fy,
    );
    let around = match reduce {
        Reduce::Halve(first) => factor.map(|f| fit::around(f, first)),
        Reduce::Average => [0, 0],
    };
    let read = inflate_xy(read, around[0], around[1]);
    // Each blur reads its source along its own axis, beyond which it goes on by
    // itself: with nothing, or with the outermost texel. The upsample does not,
    // so what is not blurred along an axis covers all it reads.
    let held = match reduce {
        Reduce::Halve(first) => held_around(input, base, factor, clamp, first),
        Reduce::Average => held_at_level(input, base, factor, clamp),
    };
    let source = |from: i32, to: i32, r: i32, held: [i32; 2]| match r {
        0 => [from, to],
        _ => shared([from - r, to + r], held),
    };
    let [x0, x1] = source(level_out.x0, level_out.x1, rx, [held.x0, held.x1]);
    let [y0, y1] = source(level_out.y0, level_out.y1, ry, [held.y0, held.y1]);
    let level_down = IRect::new(x0, y0, x1, y1);
    let level_tmp = IRect::new(level_out.x0, y0, level_out.x1, y1);
    let (mut images, mut steps) = steps_down(input, base, factor, level_down, clamp, reduce);
    let down = images.len(); // 1-based source index of the last level
    // Level blur: horizontal into tmp, vertical into the blurred level.
    let mut cur_src = down;
    let mut cur_rect = level_down;
    if r[0] > 0 {
        images.push(level_tmp);
        let dst = Some(images.len() - 1);
        let mut s = Step::weighed(&weights[0], cur_src, dst, cur_rect, level_tmp, 0);
        s.clamp = clamp;
        steps.push(s);
        cur_src = images.len();
        cur_rect = level_tmp;
    }
    if r[1] > 0 {
        images.push(level_out);
        let dst = Some(images.len() - 1);
        let mut s = Step::weighed(&weights[1], cur_src, dst, cur_rect, level_out, 1);
        s.clamp = clamp;
        steps.push(s);
        cur_src = images.len();
        cur_rect = level_out;
    }
    steps.push(step_up(base, factor, cur_src, cur_rect, output, fitted));
    Plan {
        images,
        steps,
        output,
        read,
        store: Store::All,
    }
}

/// The steps from `input` to `level`, the texels wanted of the level of `factor`, and
/// their images.
fn steps_down(
    input: IRect,
    base: [i32; 2],
    factor: [i32; 2],
    level: IRect,
    clamp: bool,
    reduce: Reduce,
) -> (Vec<IRect>, Vec<Step>) {
    let stages = match reduce {
        Reduce::Halve(first) => halvings(factor, level, |factor| {
            held_around(input, base, factor, clamp, first)
        }),
        Reduce::Average => downsamples(factor, level),
    };
    let mut images = Vec::new();
    let mut steps = Vec::new();
    let mut src_rect = input;
    for (stage, region) in stages {
        let dst = images.len();
        let entry = match reduce {
            Reduce::Halve(Filter::Eight) => "halve_wide",
            Reduce::Halve(first) if dst > 0 || first == Filter::Four => "halve",
            _ => "downsample",
        };
        let mut s = Step::new(entry, dst, Some(dst), src_rect, region);
        if dst == 0 {
            s.base = base;
        }
        s.clamp = clamp && (dst == 0 || reduce != Reduce::Average);
        s.factor = stage;
        steps.push(s);
        images.push(region);
        src_rect = region;
    }
    (images, steps)
}

/// The step from the texels `rect` of a level, image `src`, to `output`.
fn step_up(
    base: [i32; 2],
    factor: [i32; 2],
    src: usize,
    rect: IRect,
    output: IRect,
    fitted: bool,
) -> Step {
    let entry = if fitted { "enlarge" } else { "upsample" };
    let mut s = Step::new(entry, src, None, rect, output);
    s.base = base;
    s.factor = factor;
    s
}

/// A pyramid level's grid, its texel (0, 0)'s first pixel, and the texels the
/// upsample to `output` reads. The grid is anchored to multiples of the factor,
/// whatever the output.
fn level_grid(factor: [i32; 2], output: IRect) -> ([i32; 2], IRect) {
    let [fx, fy] = factor;
    let base = [floor_div(output.x0, fx) * fx, floor_div(output.y0, fy) * fy];
    // Level texels the upsample reads (bilinear footprint of every output pixel).
    let lo =
        |o: i32, b: i32, f: i32| ((f64::from(o - b) + 0.5) / f64::from(f) - 0.5).floor() as i32;
    let read = IRect::new(
        lo(output.x0, base[0], fx),
        lo(output.y0, base[1], fy),
        lo(output.x1 - 1, base[0], fx) + 2,
        lo(output.y1 - 1, base[1], fy) + 2,
    );
    (base, read)
}

/// The texels of a level with something of `input` in them. With repeated edges
/// one more around: that has the edge pixels' values, also where a block lies
/// across the edge.
fn held_at_level(input: IRect, base: [i32; 2], factor: [i32; 2], repeat: bool) -> IRect {
    let held = IRect::new(
        floor_div(input.x0 - base[0], factor[0]),
        floor_div(input.y0 - base[1], factor[1]),
        -floor_div(base[0] - input.x1, factor[0]),
        -floor_div(base[1] - input.y1, factor[1]),
    );
    if repeat { held.inflate(1) } else { held }
}

/// [`held_at_level`] where a texel has something of the pixels around its block too:
/// of less than a block to each side, or of three pixels ([`fit::around`]).
fn held_around(
    input: IRect,
    base: [i32; 2],
    factor: [i32; 2],
    repeat: bool,
    first: Filter,
) -> IRect {
    let more = factor.map(|f| (fit::around(f, first) + f - 1) / f);
    let held = held_at_level(input, base, factor, repeat);
    inflate_xy(held, more[0], more[1])
}

/// What two spans share, or all of the first when that is nothing.
fn shared(a: [i32; 2], b: [i32; 2]) -> [i32; 2] {
    let both = [a[0].max(b[0]), a[1].min(b[1])];
    if both[0] < both[1] { both } else { a }
}

/// The stages of a downsample by `factor` to `region` of the level, at most 8×
/// per axis each (≤ 64 loads per texel): their factors and regions.
fn downsamples(factor: [i32; 2], region: IRect) -> Vec<([i32; 2], IRect)> {
    let mut stages = Vec::new();
    let mut left = factor;
    while left != [1, 1] {
        let stage = left.map(|f| f.min(8));
        stages.push((stage, region));
        left = [left[0] / stage[0], left[1] / stage[1]];
    }
    // Region of each stage's level, from the last backwards.
    for k in (0..stages.len().saturating_sub(1)).rev() {
        let ([sx, sy], n) = stages[k + 1];
        stages[k].1 = IRect::new(n.x0 * sx, n.y0 * sy, n.x1 * sx, n.y1 * sy);
    }
    stages
}

/// [`downsamples`] for `halve`, which goes down by halves and reads the
/// texels around a block too ([`fit::around`]). `held` tells which texels at a factor have
/// something of the picture: the others are left out.
fn halvings(
    factor: [i32; 2],
    region: IRect,
    held: impl Fn([i32; 2]) -> IRect,
) -> Vec<([i32; 2], IRect)> {
    let mut stages = Vec::new();
    let mut left = factor;
    while left != [1, 1] {
        let stage = left.map(|f| f.min(2));
        stages.push((stage, region));
        left = [left[0] / stage[0], left[1] / stage[1]];
    }
    let mut so_far = factor;
    for k in (0..stages.len().saturating_sub(1)).rev() {
        let ([sx, sy], n) = stages[k + 1];
        so_far = [so_far[0] / sx, so_far[1] / sy];
        let blocks = IRect::new(n.x0 * sx, n.y0 * sy, n.x1 * sx, n.y1 * sy);
        let reads = inflate_xy(
            blocks,
            fit::around(sx, Filter::Four),
            fit::around(sy, Filter::Four),
        );
        let held = held(so_far);
        let [x0, x1] = shared([reads.x0, reads.x1], [held.x0, held.x1]);
        let [y0, y1] = shared([reads.y0, reads.y1], [held.y0, held.y1]);
        stages[k].1 = IRect::new(x0, y0, x1, y1);
    }
    stages
}

/// Box-average aligned source texels into the next Gaussian pyramid level.
pub(crate) fn reduce_level(
    target: &mut dyn EffectTarget,
    input: &GpuImage,
    factor: [i32; 2],
    repeat: bool,
) -> Result<GpuImage, RenderError> {
    let r = input.rect;
    let [x, y] = factor;
    let output = IRect::new(
        r.x0.div_euclid(x),
        r.y0.div_euclid(y),
        (r.x1 + x - 1).div_euclid(x),
        (r.y1 + y - 1).div_euclid(y),
    );
    // Retain a fully extended edge texel beyond each partial box, so subsequent
    // pyramid levels and convolutions repeat the true source edge.
    let output = if repeat { output.inflate(1) } else { output };
    let mut step = Step::new("downsample", 0, None, r, output);
    step.factor = factor;
    step.clamp = repeat;
    Plan {
        images: Vec::new(),
        steps: vec![step],
        output,
        read: r,
        store: Store::All,
    }
    .encode(target, input)
}

fn plan_direct(shape: Shape, input: IRect, sigma: [f64; 2], clamp: bool, output: IRect) -> Plan {
    let r = sigma.map(|s| shape.radius(s));
    let mut images = Vec::new();
    let mut steps = Vec::new();
    let read = inflate_xy(output, r[0], r[1]);
    match (r[0] > 0, r[1] > 0) {
        (true, true) => {
            let mut tmp = inflate_xy(output, 0, r[1]);
            if clamp {
                let [y0, y1] = shared([tmp.y0, tmp.y1], [input.y0, input.y1]);
                tmp = IRect::new(tmp.x0, y0, tmp.x1, y1);
            }
            images.push(tmp);
            let mut h = Step::conv(shape, 0, Some(0), input, tmp, 0, sigma[0]);
            h.clamp = clamp;
            let mut v = Step::conv(shape, 1, None, tmp, output, 1, sigma[1]);
            v.clamp = clamp;
            steps.push(h);
            steps.push(v);
        }
        (true, false) | (false, true) => {
            let axis = u32::from(r[1] > 0);
            let mut s = Step::conv(shape, 0, None, input, output, axis, sigma[axis as usize]);
            s.clamp = clamp;
            steps.push(s);
        }
        (false, false) => {}
    }
    Plan {
        images,
        steps,
        output,
        read,
        store: Store::All,
    }
}

/// Texels per side with a weight in a tent `width` wide each way.
fn tent_taps(width: f64) -> i32 {
    ((width - 1e-9).ceil() as i32 - 1).max(0)
}

/// Texels per side [`plan_tent`] reads at most.
pub(crate) fn tent_margin(width: f64) -> i32 {
    match tent_factor(width) {
        1 => tent_taps(width),
        f => (tent_taps(width / f64::from(f)) + 3) * f,
    }
}

/// The pyramid level a tent is planned at: 12 to 24 texels wide there.
fn tent_factor(width: f64) -> i32 {
    1 << (width / 24.0).log2().ceil().clamp(0.0, 12.0) as i32
}

/// Normalised weights of a tent `width` wide each way, for offsets 0..=r.
fn tent_weights(width: f64, r: i32) -> Vec<f32> {
    let w: Vec<f64> = (0..=r).map(|k| 1.0 - f64::from(k) / width).collect();
    let sum = w[0] + 2.0 * w[1..].iter().sum::<f64>();
    w.into_iter().map(|x| (x / sum) as f32).collect()
}

/// Plans two box filters `width` texels wide over each other on both axes: a
/// tent that wide each way (the layer styles' blur).
pub(crate) fn plan_tent(input: IRect, width: f64, edge: Edge, output: IRect) -> Plan {
    let sigma = ((width * width - 1.0).max(0.0) / 6.0).sqrt();
    let factor = tent_factor(width);
    if factor == 1 {
        return plan_direct(Shape::Tent, input, [sigma; 2], edge == Edge::Repeat, output);
    }
    let reduce = Reduce::Average;
    plan_levels(
        Shape::Tent,
        input,
        [sigma; 2],
        [factor; 2],
        reduce,
        edge,
        output,
    )
}

/// Variance of a box of radius `r` ([`box_weights`]).
fn box_variance(r: f64) -> f64 {
    let n = r.floor();
    let frac = r - n;
    let inner = n * (n + 1.0) * (2.0 * n + 1.0) / 3.0;
    (inner + 2.0 * frac * (n + 1.0) * (n + 1.0)) / (2.0 * r + 1.0)
}

/// Where `iterations` boxes of radius `r` run: the pyramid level's factor (1 =
/// the image itself) and their radius there. One box has a result with corners,
/// which the enlargement would cut. Of more, the level's boxes stay so wide that
/// the result is within 0.5 of 255 next to hard edges, and within 2.6 (0.15 on
/// average) where the edges are repeated and every line is black or white at random.
fn box_level(r: f64, iterations: u32, edge: Edge) -> (i32, f64) {
    if iterations < 2 {
        return (1, r);
    }
    let enough = |factor: i32| match (iterations, edge == Edge::Repeat) {
        (2, false) => r >= f64::from(8 * factor),
        (2, true) => r >= f64::from(12 * factor),
        (_, false) => r >= f64::from(4 * factor),
        (_, true) => {
            r >= match factor {
                2 => 10.0,
                4 => 18.0,
                _ => f64::from(10 * factor),
            }
        }
    };
    let mut factor = 1;
    while enough(2 * factor) {
        factor *= 2;
    }
    if factor == 1 {
        return (1, r);
    }
    // Halving and enlarging add to the variance: 3/4 of a pixel² for each halving, and
    // the B-spline's.
    let f = f64::from(factor);
    let added = 0.75 * (f * f - 1.0) / 3.0 + f * f / 3.0;
    let variance = (box_variance(r) - added / f64::from(iterations)) / (f * f);
    let (mut lo, mut hi) = (0.0, r);
    for _ in 0..48 {
        let mid = (lo + hi) / 2.0;
        if box_variance(mid) < variance {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    (factor, lo)
}

/// Plans `iterations` rounds of horizontal then vertical box filters of
/// radius `r` (render px; per-axis, 0 = off).
pub fn plan_box(input: IRect, r: [f64; 2], iterations: u32, edge: Edge, output: IRect) -> Plan {
    if edge == Edge::Inside || r.iter().all(|&r| box_level(r, iterations, edge).0 == 1) {
        return plan_box_passes(input, r, iterations, edge, output);
    }
    plan_box_level(input, r, iterations, edge, output)
}

/// How far around an output pixel [`plan_box`] reads.
pub(crate) fn box_reach(r: [f64; 2], iterations: u32) -> [i32; 2] {
    let n = iterations.max(1) as i32;
    r.map(|r| {
        let at_levels =
            [Edge::Transparent, Edge::Repeat].map(|edge| match box_level(r, iterations, edge) {
                (1, _) => 0,
                // The blocks of the level, and what enlarging it and making it read around.
                (factor, r) => {
                    factor * (box_weights(r).0 * n + 3) + fit::around(factor, Filter::Four)
                }
            });
        at_levels.into_iter().fold(box_weights(r).0 * n, i32::max)
    })
}

/// [`plan_box`] of wide boxes, at each axis' [`box_level`].
fn plan_box_level(input: IRect, r: [f64; 2], iterations: u32, edge: Edge, output: IRect) -> Plan {
    let clamp = edge == Edge::Repeat;
    let level = r.map(|r| box_level(r, iterations, edge));
    let factor = level.map(|(factor, _)| factor);
    let (base, mut level_out) = level_grid(factor, output);
    let mut held = held_around(input, base, factor, clamp, Filter::Four);
    // The B-spline reads a texel further each way.
    let further = factor.map(|f| i32::from(f > 1));
    level_out = inflate_xy(level_out, further[0], further[1]);
    let ends = |a: usize| {
        let (from, to) = if a == 0 {
            (input.x0, input.x1)
        } else {
            (input.y0, input.y1)
        };
        [from, to - 1].map(|p| ((f64::from(p - base[a]) + 0.5) / f64::from(factor[a]) - 0.5) as f32)
    };
    // The passes, and what holds something of the source after each.
    let mut left = level.map(|(_, r)| if r > 0.0 { iterations } else { 0 });
    let mut passes = Vec::new();
    let mut holds = vec![held];
    while left != [0, 0] {
        for (a, left) in left.iter_mut().enumerate() {
            let taps = box_weights(level[a].1).0;
            let rounds = (*left).min((BOX_REACH / taps.max(1)) as u32);
            if rounds == 0 {
                continue;
            }
            passes.push((a, taps, rounds, *left == iterations));
            *left -= rounds;
            if !clamp {
                let reach = taps * rounds as i32;
                held = inflate_xy(held, [reach, 0][a], [0, reach][a]);
            }
            holds.push(held);
        }
    }
    // Regions backwards from what `enlarge` reads (which takes what is beyond that image
    // for something of it), without what is empty anyway (unless that is all).
    let within = |region: IRect, held: &IRect| {
        let part = region.intersect(held);
        if part.is_empty() { region } else { part }
    };
    let mut regions = vec![level_out];
    for (&(a, taps, rounds, _), held) in passes.iter().zip(&holds).rev() {
        let reach = taps * rounds as i32;
        let after = regions[regions.len() - 1];
        regions.push(within(
            inflate_xy(after, [reach, 0][a], [0, reach][a]),
            held,
        ));
    }
    regions.reverse();
    let reduce = Reduce::Halve(Filter::Four);
    let (mut images, mut steps) = steps_down(input, base, factor, regions[0], clamp, reduce);
    let mut src_rect = regions[0];
    for (&(a, taps, rounds, first), &dst_rect) in passes.iter().zip(&regions[1..]) {
        images.push(dst_rect);
        let mut s = Step::new(
            "box_level",
            images.len() - 1,
            Some(images.len() - 1),
            src_rect,
            dst_rect,
        );
        s.axis = a as u32;
        s.clamp = clamp;
        s.radius = taps;
        s.rounds = rounds;
        let frac = level[a].1.fract() as f32;
        s.frac = if frac > 0.0 { frac } else { 1.0 };
        s.seg = BOX_SPAN - 2 * taps * rounds as i32;
        s.ends = ends(a);
        // The first box repeats the edges by the source's texels around it.
        s.ends_from = if first { 2 } else { 1 };
        steps.push(s);
        src_rect = dst_rect;
    }
    steps.push(step_up(base, factor, images.len(), src_rect, output, true));
    let [x, y] = box_reach(r, iterations);
    Plan {
        images,
        steps,
        output,
        read: inflate_xy(output, x, y),
        store: Store::All,
    }
}

/// [`plan_box`] at full resolution.
fn plan_box_passes(input: IRect, r: [f64; 2], iterations: u32, edge: Edge, output: IRect) -> Plan {
    let clamp = edge != Edge::Transparent;
    let taps = r.map(|ra| box_weights(ra).0);
    // The iterations of an axis that go into one step. The order of the axes
    // makes no difference.
    let mut left = r.map(|ra| if ra > 0.0 { iterations.max(1) } else { 0 });
    let mut axes = Vec::new();
    while left != [0, 0] {
        for (a, left) in left.iter_mut().enumerate() {
            let together = match edge {
                Edge::Inside => 1,
                _ if taps[a] > BOX_SHARED => 1,
                _ => (BOX_REACH / taps[a].max(1)) as u32,
            };
            let rounds = (*left).min(together);
            if rounds > 0 {
                axes.push((a, rounds));
                *left -= rounds;
            }
        }
    }
    let margin = |(a, rounds): (usize, u32)| taps[a] * rounds as i32;
    // Regions backwards from the output.
    let mut regions = vec![output; axes.len()];
    for k in (0..axes.len().saturating_sub(1)).rev() {
        let m = margin(axes[k + 1]);
        let n = regions[k + 1];
        let mut g = if axes[k + 1].0 == 0 {
            inflate_xy(n, m, 0)
        } else {
            inflate_xy(n, 0, m)
        };
        if clamp {
            g = g.intersect(&input);
        }
        regions[k] = g;
    }
    let read = match axes.first() {
        Some(&step) => {
            let m = margin(step);
            if step.0 == 0 {
                inflate_xy(regions[0], m, 0)
            } else {
                inflate_xy(regions[0], 0, m)
            }
        }
        None => output,
    };
    let mut images = Vec::new();
    let mut steps = Vec::new();
    let last = axes.len().saturating_sub(1);
    let mut src = 0;
    let mut src_rect = input;
    for (k, &(a, rounds)) in axes.iter().enumerate() {
        let ra = r[a];
        let ri = ra.floor() as i32;
        let frac = (ra - f64::from(ri)) as f32;
        let dst = if k == last {
            None
        } else {
            images.push(regions[k]);
            Some(images.len() - 1)
        };
        let step = |entry| Step::new(entry, src, dst, src_rect, regions[k]);
        let mut s = if edge != Edge::Inside && taps[a] <= BOX_SHARED {
            let mut s = step("box_rounds");
            s.radius = taps[a];
            s.rounds = rounds;
            // The weight of the outermost taps against the others'.
            s.frac = if frac > 0.0 { frac } else { 1.0 };
            s.seg = BOX_SPAN - 2 * taps[a] * rounds as i32;
            s
        } else if taps[a] <= BOX_TAPS {
            let mut s = step("conv_line");
            (s.radius, s.weights) = box_weights(ra);
            s
        } else {
            let mut s = step("box_line");
            s.radius = ri;
            s.frac = frac;
            s.seg = (2 * ri + 1).clamp(32, 512);
            s
        };
        s.axis = a as u32;
        s.clamp = edge == Edge::Repeat;
        s.inside = edge == Edge::Inside;
        steps.push(s);
        src = images.len();
        src_rect = regions[k];
    }
    Plan {
        images,
        steps,
        output,
        read,
        store: Store::All,
    }
}

impl Plan {
    /// Uses `weight(distance)` in place of the Gaussian weights on the
    /// already-planned direct passes. The Gaussian footprint must contain it.
    pub(crate) fn with_taps(mut self, weight: impl Fn(f64) -> f64) -> Self {
        for step in &mut self.steps {
            if step.entry == "conv_line" {
                let taps: Vec<f64> = (0..step.weights.len()).map(|d| weight(d as f64)).collect();
                let sum = taps[0] + 2. * taps[1..].iter().sum::<f64>();
                step.weights = taps.into_iter().map(|w| (w / sum) as f32).collect();
            }
        }
        self
    }

    /// Filters in linear light: what the plan reads from the input is raised
    /// to `gamma` (straight colour), its output to `1 / gamma`. No extra passes.
    /// The kernel's negative lobe stays below black (32 bpc, measured in AE
    /// 26.2.1), or stops there: [`Self::stored`].
    #[must_use]
    pub fn in_linear_light(mut self, gamma: f64) -> Self {
        for s in &mut self.steps {
            if s.src == 0 {
                s.load_gamma = gamma as f32;
            }
            if s.dst.is_none() {
                s.store_gamma = (1.0 / gamma) as f32;
            }
        }
        self
    }

    /// Its output is an effect's result ([`bae_render::EffectParams::store`]);
    /// otherwise it is written as it is.
    #[must_use]
    pub fn stored(mut self, how: Store) -> Self {
        self.store = how;
        self
    }

    /// Records the plan: reads `input` (whatever its alpha, where it sits in
    /// its texture), allocates the intermediates and the output (a
    /// premultiplied working image covering `self.output`).
    pub fn encode(
        &self,
        target: &mut dyn EffectTarget,
        input: &GpuImage,
    ) -> Result<GpuImage, RenderError> {
        let format = target.format();
        if self.steps.is_empty() {
            let copy = self.clone().or_copy(input);
            return copy.encode_steps(target, input, None, None, format);
        }
        self.encode_steps(target, input, None, None, format)
    }

    /// What a plan with nothing to blur (σ below a third of a texel) writes: its input.
    fn or_copy(mut self, input: &GpuImage) -> Self {
        if self.steps.is_empty() {
            let still = Step::new("still", 0, None, input.rect, self.output);
            self.steps.push(still);
        }
        self
    }

    /// [`Self::encode`] of `input`'s alpha alone: the same values, in the red
    /// channel of a [`COVERAGE`] image, a quarter of the memory each step reads
    /// and writes. `None`: not on this GPU, or not at this precision.
    pub(crate) fn encode_coverage(
        &self,
        target: &mut dyn EffectTarget,
        input: &GpuImage,
    ) -> Option<Result<GpuImage, RenderError>> {
        #[cfg(test)]
        if WHOLE_COLOR.with(std::cell::Cell::get) {
            return None;
        }
        let possible = target.format() == wgpu::TextureFormat::Rgba16Float
            && gpu::runtime(target.gpu()).writes_r16f
            && !self.steps.is_empty();
        // A large layer is all there or not there nearly everywhere.
        let [w, h] = self.output.size();
        let ends = match u64::from(w) * u64::from(h) >= 1 << 19 {
            true => &EVEN_COVERAGE,
            false => &COVERAGE_ALONE,
        };
        possible.then(|| self.encode_steps(target, input, None, Some((ends, &[])), COVERAGE))
    }

    /// [`Self::encode`] with `pixels` run on what it reads and on what it
    /// writes (also when there is nothing to blur).
    pub(crate) fn encode_between(
        self,
        target: &mut dyn EffectTarget,
        input: &GpuImage,
        pixels: &Pixels,
        args: &[[f32; 4]],
    ) -> Result<GpuImage, RenderError> {
        self.encode_given(target, input, None, pixels, args)
    }

    /// [`Self::encode_between`] of the colours `givers` gives the pixels of
    /// `input` (`last` reads their own).
    pub(crate) fn encode_given(
        self,
        target: &mut dyn EffectTarget,
        input: &GpuImage,
        givers: Option<&Givers>,
        pixels: &Pixels,
        args: &[[f32; 4]],
    ) -> Result<GpuImage, RenderError> {
        let format = target.format();
        let plan = self.or_copy(input);
        plan.encode_steps(target, input, givers, Some((pixels, args)), format)
    }

    fn encode_steps(
        &self,
        target: &mut dyn EffectTarget,
        input: &GpuImage,
        givers: Option<&Givers>,
        ends: Option<(&Pixels, &[[f32; 4]])>,
        format: wgpu::TextureFormat,
    ) -> Result<GpuImage, RenderError> {
        let rt = gpu::runtime(target.gpu());
        let scale = input.pixel_scale;
        // At half resolution an image has half as many texels as pixels: a plan over its
        // pixels reads beyond its end ([`crate::common::whole`]).
        debug_assert!(scale == 1.0, "a blur is planned in texels, not in pixels");
        let args = ends.map_or(&[][..], |(_, args)| args);
        let alone = ends.is_some_and(|(pixels, _)| pixels.alone) && alone(&rt);
        let ends = |s: &Step| {
            ends.map(|(pixels, _)| Ends {
                pixels,
                first: s.src == 0,
                last: s.dst.is_none(),
                given: givers.is_some(),
                alone,
            })
        };
        let format_of = |dst: Option<usize>| match dst {
            Some(_) if alone => number(format),
            _ => format,
        };
        // The filter mixes the texels as they are.
        let entry = |s: &Step| {
            let plain = match s.src {
                0 => {
                    let worked = ends(s).is_some_and(|e| e.pixels.first || e.pixels.alone);
                    let straight = input.alpha == ImageAlpha::Straight;
                    !worked && !straight && s.load_gamma == 1.0
                }
                _ => s.load_gamma == 1.0,
            };
            let from = match s.src {
                0 => input.texture.format(),
                n => format_of(Some(n - 1)),
            };
            match s.entry {
                "halve" if plain => halve_plain(&rt, from),
                entry => entry,
            }
        };
        let kernels: Vec<_> = (self.steps.iter())
            .map(|s| kernel(&rt, format_of(s.dst), entry(s), ends(s)))
            .collect::<Result<_, _>>()?;
        let timed = crate::profile::PROFILER.lock().is_some();
        // Each image is written by one step.
        let mut allocate = |rect: IRect, scale: f64, dst: Option<usize>| {
            let writer = (self.steps.iter().zip(&kernels)).find(|(s, _)| s.dst == dst);
            let format = format_of(dst);
            match writer {
                Some((s, k)) if s.dst_rect == rect && !timed => {
                    drawn::output_format(target, k, rect, scale, format)
                }
                _ => target.allocate_format(rect, scale, format),
            }
        };
        // Intermediate rects are already in level texels: one texel each
        // (a pixel scale of `k` would allocate 1/k of the texels and leave the
        // rest of the level unwritten).
        let mut images = Vec::with_capacity(self.images.len());
        for (i, rect) in self.images.iter().enumerate() {
            images.push(allocate(*rect, 1.0, Some(i))?);
        }
        let output = allocate(self.output, scale, None)?;
        for (s, k) in self.steps.iter().zip(&kernels) {
            let src = if s.src == 0 {
                input
            } else {
                &images[s.src - 1]
            };
            let dst = match s.dst {
                Some(d) => &images[d],
                None => &output,
            };
            let mut w = UniformWriter::with_size(PARAMS_SIZE as usize);
            w.i32s(0, &rect4(s.src_rect))
                .i32s(16, &rect4(s.dst_rect))
                .i32s(32, &texture_origin(src))
                .i32s(40, &[dst.rect.x0, dst.rect.y0])
                .i32s(48, &s.base)
                .i32s(56, &s.factor)
                .u32(64, s.axis)
                .u32(68, if s.inside { 2 } else { u32::from(s.clamp) })
                .i32(72, s.radius)
                .u32(76, s.rounds)
                .f32(80, s.frac)
                .i32(84, s.seg)
                .f32(88, s.load_gamma)
                .f32(92, s.store_gamma);
            // Symmetric, zero-padded layout (see `wsym` in blur.wgsl).
            for (d, x) in s.weights.iter().enumerate().take(WPAD + 1) {
                w.f32(96 + 4 * (WPAD + d), *x);
                w.f32(96 + 4 * (WPAD - d), *x);
            }
            w.u32(528, alpha_mode(src.alpha))
                .u32(532, alpha_mode(input.alpha))
                .i32s(536, &texture_origin(input))
                .i32s(544, &rect4(input.rect))
                .f32(560, s.ends[0])
                .f32(564, s.ends[1])
                .u32(568, s.ends_from)
                .f32(572, givers.map_or(0.0, |givers| givers.step))
                .u32(656, s.dst.map_or(self.store, |_| Store::All) as u32);
            for (i, row) in args.iter().enumerate() {
                for (j, v) in row.iter().enumerate() {
                    w.f32(576 + i * 16 + j * 4, *v);
                }
            }
            let offset = gpu::push_uniform(&rt, &w);
            let resource = |slot: u32| match slot {
                0 => Resource::Uniform,
                1 => Resource::View(&src.view),
                2 => Resource::View(&dst.view),
                3 => Resource::View(&input.view),
                4 => Resource::Buffer(&givers.expect("a step that reads givers").buffer),
                _ => Resource::LinearSampler,
            };
            let resources: Vec<_> = k.bindings.iter().map(|b| resource(b.0)).collect();
            let resources = &resources[..];
            let [w, h] = s.dst_rect.size();
            let groups = match s.entry {
                "conv_line" => {
                    let (along, across) = if s.axis == 0 { (w, h) } else { (h, w) };
                    let lines = k.workgroup[1];
                    [along.div_ceil(TILE_ALONG), across.div_ceil(lines), 1]
                }
                "box_rounds" | "box_level" => {
                    let (along, across) = if s.axis == 0 { (w, h) } else { (h, w) };
                    let lines = k.workgroup[1];
                    [along.div_ceil(s.seg as u32), across.div_ceil(lines), 1]
                }
                "box_line" => {
                    let (along, across) = if s.axis == 0 { (w, h) } else { (h, w) };
                    [across.div_ceil(64), along.div_ceil(s.seg.max(1) as u32), 1]
                }
                _ => k.groups([w, h]),
            };
            if groups.contains(&0) {
                continue;
            }
            if k.workgroup == [8, 8, 1] && !timed {
                drawn::run(target, k, resources, offset, dst, [w, h]);
                continue;
            }
            let group = rt.bind_group(k, resources);
            let encode = |pass: &mut wgpu::ComputePass<'_>| {
                pass.set_pipeline(&k.pipeline);
                pass.set_bind_group(0, &group, &[offset]);
                pass.dispatch_workgroups(groups[0], groups[1], groups[2]);
            };
            let mut profiler = timed.then(|| crate::profile::PROFILER.lock());
            let Some(timer) = profiler.as_mut().and_then(|timer| timer.as_mut()) else {
                encode(target.compute_pass());
                continue;
            };
            // Profiling: one pass per step, each with timestamps.
            let scope = timer.scope(format!("{} r{} {w}x{h}", s.entry, s.radius));
            let encoder = target.encoder();
            encode(
                &mut encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                    label: Some("bae.effects.blur"),
                    timestamp_writes: scope.map(|sc| timer.compute_pass_writes(sc)),
                }),
            );
        }
        Ok(output)
    }
}

/// The image pixel at texel (0, 0) of `image`'s texture.
fn texture_origin(image: &GpuImage) -> [i32; 2] {
    let [x, y] = image.origin.map(|v| v as i32);
    [image.rect.x0 - x, image.rect.y0 - y]
}

fn rect4(r: IRect) -> [i32; 4] {
    [r.x0, r.y0, r.x1, r.y1]
}

/// The kernel that halves an image of `format` whose texels are blurred as they are.
fn halve_plain(rt: &Runtime, format: wgpu::TextureFormat) -> &'static str {
    match rt.filterable(format) {
        true => "halve_filtered",
        false => "halve",
    }
}

/// Prewarms the blur kernels for `format`.
pub(crate) fn prewarm(rt: &Runtime, format: wgpu::TextureFormat) -> Result<(), RenderError> {
    for entry in [
        "conv_line",
        "downsample",
        "upsample",
        "halve",
        "halve_wide",
        halve_plain(rt, format),
        "enlarge",
        "box_rounds",
        "box_level",
        "box_line",
    ] {
        kernel(rt, format, entry, None)?;
    }
    Ok(())
}

/// Prewarms the kernels of [`plan_smooth`].
pub(crate) fn prewarm_smooth(rt: &Runtime, format: wgpu::TextureFormat) -> Result<(), RenderError> {
    for entry in ["conv_line", "downsample", "upsample"] {
        kernel(rt, format, entry, None)?;
    }
    Ok(())
}

/// The ends of [`Plan::encode_coverage`]: it reads the alpha, and stores a
/// single number.
const COVERAGE_ALONE: Pixels = Pixels {
    name: "bae.effects/blur-coverage",
    first: true,
    alone: false,
    wgsl: &["
fn first(c: vec4<f32>) -> vec4<f32> {
    if FIRST { return vec4<f32>(c.a, 0.0, 0.0, 1.0); }
    return c;
}
fn last(p: vec2<i32>, c: vec4<f32>) -> vec4<f32> { return c; }
"],
};

/// [`COVERAGE_ALONE`] that skips tiles of the convolution whose texels are all
/// alike: to find those out costs more than it saves on a small image.
const EVEN_COVERAGE: Pixels = Pixels {
    name: "bae.effects/blur-coverage-even",
    ..COVERAGE_ALONE
};

/// Prewarms the kernels of [`Plan::encode_coverage`].
pub(crate) fn prewarm_coverage(rt: &Runtime) -> Result<(), RenderError> {
    let halve = halve_plain(rt, COVERAGE);
    for entry in ["conv_line", "downsample", "upsample", halve, "enlarge"] {
        kernel(rt, COVERAGE, entry, None)?;
    }
    for (entry, first, last) in [
        ("conv_line", true, false),
        ("conv_line", false, true),
        ("conv_line", true, true),
        ("downsample", true, false),
        ("upsample", false, true),
        ("halve", true, false),
        ("enlarge", false, true),
    ] {
        for pixels in [&COVERAGE_ALONE, &EVEN_COVERAGE] {
            let ends = Ends {
                pixels,
                first,
                last,
                given: false,
                alone: false,
            };
            kernel(rt, COVERAGE, entry, Some(ends))?;
        }
    }
    Ok(())
}

/// Prewarms the kernels with `pixels` around the blur: each step that is its
/// first, its last or both, and whether that first reads through [`Givers`].
/// Where those between them hold the alpha alone, all of their kernels too.
pub(crate) fn prewarm_between(
    rt: &Runtime,
    format: wgpu::TextureFormat,
    pixels: &Pixels,
    steps: &[(&'static str, (bool, bool), bool)],
) -> Result<(), RenderError> {
    let alone = pixels.alone && alone(rt);
    for &(entry, (first, last), given) in steps {
        let ends = Ends {
            pixels,
            first,
            last,
            given,
            alone,
        };
        let format = if alone && !last {
            number(format)
        } else {
            format
        };
        kernel(rt, format, entry, Some(ends))?;
    }
    if alone {
        let format = number(format);
        for entry in [halve_plain(rt, format), "box_level"] {
            kernel(rt, format, entry, None)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn convolutions_fit_their_cache() {
        let input = IRect::new(0, 0, 400, 300);
        for i in 1..400 {
            let w = f64::from(i) * 0.25;
            for plan in [
                plan_tent(input, w, Edge::Transparent, input),
                plan_box(input, [w; 2], 3, Edge::Transparent, input),
                plan_gaussian(input, [w; 2], Edge::Transparent, input),
            ] {
                for s in &plan.steps {
                    let reach = s.radius * s.rounds as i32;
                    match s.entry {
                        "conv_line" => assert!(reach <= MAX_TAPS, "width {w}: {reach} taps"),
                        "box_rounds" | "box_level" => {
                            assert!(reach <= BOX_REACH, "width {w}: {reach} taps")
                        }
                        _ => {}
                    }
                }
            }
        }
    }

    /// The bits effect `name` makes of a picture with soft edges (an effect
    /// before it blurred it) in and around it.
    fn made(
        gpu: &Arc<bae_gpu::GpuContext>,
        format: wgpu::TextureFormat,
        name: &str,
        params: &[(u32, bae_model::Value)],
    ) -> Vec<[u32; 4]> {
        let rect = IRect::new(-9, 4, 151, 104);
        let mut seed = 7u32;
        let mut random = || {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (seed >> 16) as f32 / 65536.0
        };
        let pixels: Vec<[f32; 4]> = (0..160 * 100)
            .map(|i| match (i % 160 / 40 + i / 160 / 30) % 3 {
                0 => [0.0; 4],
                1 => [random(), random(), random(), 1.0],
                _ => [random(); 4],
            })
            .collect();
        let input = bae_render::testing::upload(gpu, rect, 1.0, &pixels).unwrap();
        let effect = bae_render::RenderEffect {
            path: bae_model::PrimPath::new("/comps/main/layers/a/effects/fx").unwrap(),
            effect: name.into(),
            enabled: true,
            params: params.to_vec(),
        };
        let params = bae_render::EffectParams {
            float: format == wgpu::TextureFormat::Rgba32Float,
            ..bae_render::EffectParams::new(&effect)
        };
        let mut target = crate::Standalone::new(gpu.clone(), format);
        let soft = crate::common::blurred(&mut target, &input, 3.0).unwrap();
        let effect = crate::get(name).unwrap();
        let out = (effect.render(&mut target, &params, &soft, rect.inflate(50))).unwrap();
        target.finish().unwrap();
        let pixels = bae_render::testing::read_pixels(gpu, &out).unwrap();
        pixels.iter().map(|p| p.map(f32::to_bits)).collect()
    }

    const FORMATS: [wgpu::TextureFormat; 2] = [
        wgpu::TextureFormat::Rgba16Float,
        wgpu::TextureFormat::Rgba32Float,
    ];

    /// Drop Shadow blurs its alpha alone ([`Pixels::alone`]): the same bits as
    /// with the colour along, with each kind of plan.
    #[test]
    fn a_shadow_of_the_alpha_alone_is_the_same() {
        use bae_model::Value;
        let Some(gpu) = bae_gpu::testing::shared_context() else {
            return;
        };
        if !alone(&gpu::runtime(&gpu)) {
            return;
        }
        for format in FORMATS {
            for softness in [0.0, 3.0, 20.0, 60.0, 129.0, 135.0, 2200.0] {
                for only in [false, true] {
                    let shadow = |whole: bool| {
                        WHOLE_COLOR.set(whole);
                        let params = [
                            (4, Value::Float(12.0)),
                            (5, Value::Float(softness)),
                            (6, Value::Bool(only)),
                        ];
                        let bits = made(&gpu, format, "ADBE Drop Shadow", &params);
                        WHOLE_COLOR.set(false);
                        bits
                    };
                    assert!(
                        shadow(false) == shadow(true),
                        "{format:?}, softness {softness}, only {only}"
                    );
                }
            }
        }
    }

    #[test]
    fn levels() {
        assert_eq!(level_factor(5.9), 1);
        assert_eq!(level_factor(6.0), 2);
        assert_eq!(level_factor(11.9), 2);
        assert_eq!(level_factor(12.0), 4);
        assert_eq!(level_factor(30.0), 8);
        for s in [6.0, 8.0, 12.0, 30.0, 100.0, 900.0] {
            let f = level_factor(s);
            let ls = Shape::Gaussian.level_sigma(s, f);
            assert!((2.5..6.5).contains(&ls), "sigma {s}: level sigma {ls}");
        }
    }

    #[test]
    fn levels_hold_no_more_than_the_picture() {
        let input = IRect::new(-7, 5, 1913, 1085);
        let shapes = [Shape::AeGaussianBlur, Shape::Gaussian];
        for (shape, sigma) in shapes.into_iter().flat_map(|s| [(s, 40.0), (s, 8640.0)]) {
            for (edge, fitted) in [Edge::Repeat, Edge::Transparent]
                .into_iter()
                .flat_map(|e| [(e, false), (e, true)])
            {
                let plan = match fitted {
                    true => plan_shape(shape, input, [sigma; 2], edge, input),
                    false => plan_averaged(shape, input, [sigma; 2], edge, input),
                };
                let [w, h] = plan.images[0].size().map(|n| n as i32);
                // Blocks: what the picture lies across, and one around, or two (of the
                // first halving).
                let most = |n: i32| match fitted {
                    true => n / 2 + 8,
                    false => (n / level_factor(sigma) + 4) * level_factor(sigma) / 8,
                };
                assert!(
                    w <= most(1920) && h <= most(1080),
                    "{shape:?} {sigma}: {w} x {h}"
                );
            }
        }
    }

    #[test]
    fn plan_regions_cover_reads() {
        let input = IRect::new(0, 0, 400, 300);
        let out = IRect::new(-90, -90, 490, 390);
        let p = plan_gaussian(input, [30.0, 30.0], Edge::Transparent, out);
        assert!(p.read.contains(&IRect::new(-180, -180, 580, 480)));
        // Every step's destination lies inside its image.
        for s in &p.steps {
            let rect = match s.dst {
                Some(d) => p.images[d],
                None => p.output,
            };
            assert!(rect.contains(&s.dst_rect), "{s:?}");
        }
    }
}
