//! The blur engine shared by the blur, glow, shadow and feather effects.
//!
//! **Gaussian** ([`plan_gaussian`], [`encode_gaussian`]): separable, with the
//! kernel cut at 3σ like AE (taps with |x| ≤ 3σ). Small σ (< 6 render px) runs two direct passes
//! whose source lines are cached in workgroup memory. Larger σ blurs a
//! block-averaged copy at 1/2ⁿ resolution (σ at the level stays in 3..6
//! texels) and upsamples it bilinearly: the cost no longer depends on the
//! radius (4K, Blurriness 100 ≈ one full-resolution read and write). The level
//! σ is reduced by the variance the box downsample ((f²−1)/12) and the
//! bilinear upsample (≈ f²/6) add, so the effective kernel keeps the requested
//! σ. The level grid is anchored to multiples of 2ⁿ in render pixels, so
//! tiles rendered with different ROIs agree.
//!
//! **Box** ([`plan_box`], [`encode_box`]): AE Fast Box Blur, iterated
//! horizontal/vertical box filters of width 2r+1 (fractional r weights the two
//! outer taps), each a sliding-window pass (O(1) per pixel).
//!
//! Addressing follows AE: transparent outside the input, or clamped to the
//! input rect with Repeat Edge Pixels (the output then stays inside it).

use std::sync::Arc;

use bae_gpu::wgpu;
use bae_gpu::wgpu::util::DeviceExt as _;
use bae_render::{GpuImage, IRect, RenderError};

use crate::gpu::{
    self, Binding, Kernel, KernelKey, KernelSource, Resource, Runtime, UniformWriter,
};
use crate::target::EffectTarget;

const SOURCE: &str = include_str!("shaders/blur.wgsl");
const BATCH_SOURCE: &str = include_str!("shaders/blur_batch.wgsl");
/// blur.wgsl's parameters (read as `batch[inst]` by the batched kernels).
const UNIFORM: &str = "@group(0) @binding(0) var<uniform> u: Params;";
/// blur.wgsl's source (read as `srcs[slot]` by the batched kernels).
const SOURCE_TEXTURE: &str = "@group(0) @binding(1) var src: texture_2d<f32>;";
/// Source textures of one batched dispatch (`srcs` in blur_batch.wgsl).
const SOURCES: usize = 64;
const PARAMS_SIZE: u32 = 96 + 25 * 16;
/// Direct (full-resolution) passes up to this σ, pyramid above.
pub const DIRECT_MAX_SIGMA: f64 = 6.0;
/// `conv_line` tile: outputs along the axis × lines across it.
const TILE_ALONG: u32 = 128;
const TILE_ACROSS: u32 = 4;
/// Box blurs with more taps per side run as `box_line` (running sums).
const BOX_TAPS: i32 = 24;
/// Index of offset 0 in the symmetric weight table (`WPAD` in blur.wgsl):
/// `conv_line` takes up to 44 taps per side (`MAX_TAPS` there).
const WPAD: usize = 48;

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
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shape {
    /// exp(−x²/2σ²), taps with |x| ≤ 3σ.
    Gaussian,
    /// AE 26's Gaussian Blur: one fixed shape in units of σ ([`AE_GAUSSIAN`]),
    /// sampled at whole pixels and normalised; flatter on top than a Gaussian,
    /// with a −1 % lobe near 3.7σ. Taps to 7σ.
    AeGaussianBlur,
}

impl Shape {
    /// Taps per side. Below σ = 1/3 neither changes the image.
    pub fn radius(self, sigma: f64) -> i32 {
        match self {
            Shape::Gaussian => radius(sigma),
            Shape::AeGaussianBlur if radius(sigma) == 0 => 0,
            // The planner keeps σ below 6 per pass: within `conv_line`'s taps.
            Shape::AeGaussianBlur => (7.0 * sigma + 1e-9).floor() as i32,
        }
    }

    /// Normalised weights for offsets 0..=r (the kernel spans -r..=r).
    pub fn weights(self, sigma: f64, r: i32) -> Vec<f32> {
        match self {
            Shape::Gaussian => gaussian_weights(sigma, r),
            Shape::AeGaussianBlur if r == 0 => vec![1.0],
            Shape::AeGaussianBlur => {
                let w: Vec<f64> = (0..=r).map(|k| ae_gaussian(f64::from(k) / sigma)).collect();
                let sum = w[0] + 2.0 * w[1..].iter().sum::<f64>();
                w.into_iter().map(|x| (x / sum) as f32).collect()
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
            Shape::Gaussian => 1.0,
            Shape::AeGaussianBlur => AE_GAUSSIAN_VARIANCE,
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

fn kernel(
    rt: &Runtime,
    format: wgpu::TextureFormat,
    entry: &'static str,
) -> Result<Arc<Kernel>, RenderError> {
    let fmt = format_name(format)?;
    let key = KernelKey {
        owner: Arc::from("bae.effects/blur"),
        entry: Arc::from(entry),
        variant: crate::gpu::format_key(format),
    };
    let workgroup = match entry.trim_end_matches("_batch") {
        "conv_line" => [32, TILE_ACROSS, 1],
        "box_line" => [64, 1, 1],
        _ => [8, 8, 1],
    };
    // A batched entry reads its instances' parameters from storage buffers.
    let batched = entry.ends_with("_batch");
    let bindings = if batched {
        vec![
            (1, Binding::Textures(SOURCES as u32)),
            (2, Binding::Storage(format)),
            (3, Binding::ReadBuffer),
            (4, Binding::ReadBuffer),
        ]
    } else {
        vec![
            (0, Binding::Uniform(PARAMS_SIZE)),
            (1, Binding::Texture),
            (2, Binding::Storage(format)),
        ]
    };
    rt.kernel(&key, || {
        let wgsl = if batched {
            batch_source()
        } else {
            SOURCE.replace("CACHE_END", "TA + 2 * r")
        };
        Ok(KernelSource {
            label: "bae.effects.blur",
            wgsl: wgsl.replace("WORKING_FORMAT", fmt),
            entry,
            bindings,
            workgroup,
        })
    })
}

/// blur.wgsl reading its parameters as `batch[inst]` and its source as
/// `srcs[slot]` (blur_batch.wgsl) instead of the uniform `u` and `src`, with
/// the batched entry points.
fn batch_source() -> String {
    let source = SOURCE
        .replace(UNIFORM, "")
        .replace(SOURCE_TEXTURE, "")
        .replace("textureLoad(src,", "textureLoad(srcs[slot],")
        .replace("CACHE_END", "LINE");
    let mut out = String::with_capacity(source.len() * 2 + BATCH_SOURCE.len());
    out.push_str("enable wgpu_binding_array;\n");
    let mut prev = ' ';
    let mut chars = source.chars().peekable();
    while let Some(c) = chars.next() {
        let ident = |c: char| c.is_ascii_alphanumeric() || c == '_';
        if c == 'u' && !ident(prev) && chars.peek() == Some(&'.') {
            out.push_str("batch[inst]");
        } else {
            out.push(c);
        }
        prev = c;
    }
    out.push_str(BATCH_SOURCE);
    out
}

/// WGSL storage format name of a working format.
pub(crate) fn format_name(format: wgpu::TextureFormat) -> Result<&'static str, RenderError> {
    match format {
        wgpu::TextureFormat::Rgba16Float => Ok("rgba16float"),
        wgpu::TextureFormat::Rgba32Float => Ok("rgba32float"),
        wgpu::TextureFormat::R32Float => Ok("r32float"),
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
    sigma: f32,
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
            sigma: 1.0,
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
        let r = shape.radius(sigma);
        let mut s = Self::new("conv_line", src, dst, src_rect, dst_rect);
        s.axis = axis;
        s.radius = r;
        s.sigma = sigma as f32;
        s.weights = shape.weights(sigma, r);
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

/// σ at the pyramid level (in level texels) that gives σ overall.
pub fn level_sigma(sigma: f64, factor: i32) -> f64 {
    level_sigma_of(Shape::Gaussian, sigma, factor)
}

/// [`level_sigma`] for a shape whose variance is `shape.variance()` σ²: the
/// downsample and upsample add their variance to the level kernel's.
fn level_sigma_of(shape: Shape, sigma: f64, factor: i32) -> f64 {
    if factor <= 1 {
        return sigma;
    }
    let f = f64::from(factor);
    let added = ((f * f - 1.0) / 12.0 + f * f / 6.0) / shape.variance();
    (sigma * sigma - added).max(0.25 * f * f).sqrt() / f
}

/// Plans a Gaussian blur of an input covering `input` (render px) with
/// standard deviations `sigma` (render px, 0 = no blur on that axis) for the
/// output region `output`.
pub fn plan_gaussian(input: IRect, sigma: [f64; 2], edge: Edge, output: IRect) -> Plan {
    plan_shape(Shape::Gaussian, input, sigma, edge, output)
}

/// [`plan_gaussian`] with another kernel shape.
pub fn plan_shape(shape: Shape, input: IRect, sigma: [f64; 2], edge: Edge, output: IRect) -> Plan {
    let clamp = edge == Edge::Repeat;
    let factor = sigma.map(level_factor);
    if factor == [1, 1] {
        return plan_direct(shape, input, sigma, clamp, output);
    }
    let lsigma = [
        level_sigma_of(shape, sigma[0], factor[0]),
        level_sigma_of(shape, sigma[1], factor[1]),
    ];
    let r = lsigma.map(|s| shape.radius(s));
    let [fx, fy] = factor;
    // Grid anchored to multiples of the factor (ROI-independent results).
    let base = [floor_div(output.x0, fx) * fx, floor_div(output.y0, fy) * fy];
    // Level texels the upsample reads (bilinear footprint of every output pixel).
    let lo =
        |o: i32, b: i32, f: i32| ((f64::from(o - b) + 0.5) / f64::from(f) - 0.5).floor() as i32;
    let level_out = IRect::new(
        lo(output.x0, base[0], fx),
        lo(output.y0, base[1], fy),
        lo(output.x1 - 1, base[0], fx) + 2,
        lo(output.y1 - 1, base[1], fy) + 2,
    );
    let level_tmp = inflate_xy(level_out, 0, r[1]);
    let level_down = inflate_xy(level_out, r[0], r[1]);
    let read = IRect::new(
        base[0] + level_down.x0 * fx,
        base[1] + level_down.y0 * fy,
        base[0] + level_down.x1 * fx,
        base[1] + level_down.y1 * fy,
    );
    let mut images = Vec::new();
    let mut steps = Vec::new();

    // Downsample in stages of at most 8× per axis (≤ 64 loads per texel).
    let mut stages = Vec::new();
    let (mut ax, mut ay) = (fx, fy);
    while ax > 1 || ay > 1 {
        let sx = ax.min(8);
        let sy = ay.min(8);
        stages.push([sx, sy]);
        ax /= sx;
        ay /= sy;
    }
    // Region of each stage's level, from the last (= level_down) backwards.
    let mut regions = vec![level_down; stages.len()];
    for k in (0..stages.len().saturating_sub(1)).rev() {
        let [sx, sy] = stages[k + 1];
        let n = regions[k + 1];
        regions[k] = IRect::new(n.x0 * sx, n.y0 * sy, n.x1 * sx, n.y1 * sy);
    }
    for (k, &[sx, sy]) in stages.iter().enumerate() {
        images.push(regions[k]);
        let dst = images.len() - 1;
        let mut s = if k == 0 {
            let mut s = Step::new("downsample", 0, Some(dst), input, regions[0]);
            s.base = base;
            s.clamp = clamp;
            s
        } else {
            Step::new("downsample", dst, Some(dst), regions[k - 1], regions[k])
        };
        s.factor = [sx, sy];
        steps.push(s);
    }
    let down = images.len(); // 1-based source index of the last level
    // Level blur: horizontal into tmp, vertical into the blurred level.
    let mut cur_src = down;
    let mut cur_rect = level_down;
    if r[0] > 0 {
        images.push(level_tmp);
        let dst = Some(images.len() - 1);
        steps.push(Step::conv(
            shape, cur_src, dst, cur_rect, level_tmp, 0, lsigma[0],
        ));
        cur_src = images.len();
        cur_rect = level_tmp;
    }
    if r[1] > 0 {
        images.push(level_out);
        let dst = Some(images.len() - 1);
        steps.push(Step::conv(
            shape, cur_src, dst, cur_rect, level_out, 1, lsigma[1],
        ));
        cur_src = images.len();
        cur_rect = level_out;
    }
    let mut s = Step::new("upsample", cur_src, None, cur_rect, output);
    s.base = base;
    s.factor = factor;
    steps.push(s);
    Plan {
        images,
        steps,
        output,
        read,
    }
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
    }
    .encode_steps(target, input)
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
                tmp = IRect::new(tmp.x0, tmp.y0.max(input.y0), tmp.x1, tmp.y1.min(input.y1));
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
    }
}

/// Plans `iterations` rounds of horizontal then vertical box filters of
/// radius `r` (render px; per-axis, 0 = off).
pub fn plan_box(input: IRect, r: [f64; 2], iterations: u32, edge: Edge, output: IRect) -> Plan {
    let clamp = edge != Edge::Transparent;
    let mut axes = Vec::new();
    for _ in 0..iterations.max(1) {
        for (a, &ra) in r.iter().enumerate() {
            if ra > 0.0 {
                axes.push(a as u32);
            }
        }
    }
    let margin = |ra: f64| {
        let ri = ra.floor();
        (ri as i32) + i32::from(ra > ri)
    };
    // Regions backwards from the output.
    let mut regions = vec![output; axes.len()];
    for k in (0..axes.len().saturating_sub(1)).rev() {
        let a = axes[k + 1] as usize;
        let m = margin(r[a]);
        let n = regions[k + 1];
        let mut g = if a == 0 {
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
        Some(&a) => {
            let m = margin(r[a as usize]);
            if a == 0 {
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
    for (k, &a) in axes.iter().enumerate() {
        let ra = r[a as usize];
        let ri = ra.floor() as i32;
        let dst = if k == last {
            None
        } else {
            images.push(regions[k]);
            Some(images.len() - 1)
        };
        let (taps, weights) = box_weights(ra);
        let mut s = if taps <= BOX_TAPS {
            let mut s = Step::new("conv_line", src, dst, src_rect, regions[k]);
            s.radius = taps;
            s.weights = weights;
            s
        } else {
            let mut s = Step::new("box_line", src, dst, src_rect, regions[k]);
            s.radius = ri;
            s.frac = (ra - f64::from(ri)) as f32;
            s.seg = (2 * ri + 1).clamp(32, 512);
            s
        };
        s.axis = a;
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
    }
}

impl Plan {
    /// Uses a tent in place of the Gaussian weights on the already-planned
    /// direct passes. The Gaussian footprint must contain the tent.
    pub(crate) fn with_tent(mut self, half_width: f64) -> Self {
        for step in &mut self.steps {
            if step.entry == "conv_line" {
                for (offset, weight) in step.weights.iter_mut().enumerate() {
                    *weight = (1. - offset as f64 / half_width).max(0.) as f32;
                }
                let sum = step.weights[0] + 2. * step.weights[1..].iter().sum::<f32>();
                for weight in &mut step.weights {
                    *weight /= sum;
                }
            }
        }
        self
    }

    /// Filters in linear light: what the plan reads from the input is raised
    /// to `gamma` (straight colour), its output to `1 / gamma`. No extra passes.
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

    /// Records the plan: reads `input`, allocates the intermediates and the
    /// output (a working image covering `self.output`).
    pub fn encode(
        &self,
        target: &mut dyn EffectTarget,
        input: &GpuImage,
    ) -> Result<GpuImage, RenderError> {
        self.encode_steps(target, input)
    }

    /// Encodes in the input texel grid and leaves the final bilinear upsample
    /// to the caller. The returned rect and pixel scale describe that level in
    /// the input grid, so a following pass can sample it directly.
    pub(crate) fn encode_level(
        mut self,
        target: &mut dyn EffectTarget,
        input: &GpuImage,
    ) -> Result<GpuImage, RenderError> {
        let last = self.steps.last().unwrap();
        if last.entry != "upsample" || last.factor[0] != last.factor[1] {
            return self.encode_steps(target, input);
        }
        let step = self.steps.pop().unwrap();
        self.images.pop();
        self.output = step.src_rect;
        self.steps.last_mut().unwrap().dst = None;
        let mut image = self.encode_steps(target, input)?;
        let [x, y] = step.base;
        let factor = step.factor[0];
        image.rect = IRect::new(
            x + image.rect.x0 * factor,
            y + image.rect.y0 * factor,
            x + image.rect.x1 * factor,
            y + image.rect.y1 * factor,
        );
        image.pixel_scale *= f64::from(factor);
        Ok(image)
    }

    fn encode_steps(
        &self,
        target: &mut dyn EffectTarget,
        input: &GpuImage,
    ) -> Result<GpuImage, RenderError> {
        let rt = gpu::runtime(target.gpu());
        let format = target.format();
        let scale = input.pixel_scale;
        // Intermediate rects are already in level texels: one texel each
        // (a pixel scale of `k` would allocate 1/k of the texels and leave the
        // rest of the level unwritten).
        let mut images = Vec::with_capacity(self.images.len());
        for rect in &self.images {
            images.push(target.allocate(*rect, 1.0)?);
        }
        let output = target.allocate(self.output, scale)?;
        let mut prepared = Vec::with_capacity(self.steps.len());
        for s in &self.steps {
            let k = kernel(&rt, format, s.entry)?;
            let src = if s.src == 0 {
                input
            } else {
                &images[s.src - 1]
            };
            let dst = match s.dst {
                Some(d) => &images[d],
                None => &output,
            };
            let offset = gpu::push_uniform(&rt, &s.params(src, dst));
            let group = rt.bind_group(
                &k,
                &[
                    Resource::Uniform,
                    Resource::View(&src.view),
                    Resource::View(&dst.view),
                ],
            );
            prepared.push((k, group, offset, s.groups()));
        }
        let encoder = target.encoder();
        let mut profiler = crate::profile::PROFILER.lock();
        if let Some(timer) = profiler.as_mut() {
            // Profiling: one pass per step, each with timestamps.
            for ((k, group, offset, groups), s) in prepared.iter().zip(&self.steps) {
                let [w, h] = s.dst_rect.size();
                let label = format!("{} r{} {}x{}", s.entry, s.radius, w, h);
                let scope = timer.scope(label);
                let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                    label: Some("bae.effects.blur"),
                    timestamp_writes: scope.map(|sc| timer.compute_pass_writes(sc)),
                });
                pass.set_pipeline(&k.pipeline);
                pass.set_bind_group(0, group, &[*offset]);
                pass.dispatch_workgroups(groups[0], groups[1], groups[2]);
            }
            return Ok(output);
        }
        drop(profiler);
        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("bae.effects.blur"),
            timestamp_writes: None,
        });
        for (k, group, offset, groups) in &prepared {
            if groups.contains(&0) {
                continue;
            }
            pass.set_pipeline(&k.pipeline);
            pass.set_bind_group(0, group, &[*offset]);
            pass.dispatch_workgroups(groups[0], groups[1], groups[2]);
        }
        drop(pass);
        Ok(output)
    }
}

impl Step {
    /// This step's `Params` (blur.wgsl) reading `src` into `dst` (images that
    /// may be parts of shared textures: their texel `(0, 0)` at `origin`).
    fn params(&self, src: &GpuImage, dst: &GpuImage) -> UniformWriter {
        let texel0 = |i: &GpuImage| {
            [
                i.rect.x0 - i.origin[0] as i32,
                i.rect.y0 - i.origin[1] as i32,
            ]
        };
        let mut w = UniformWriter::with_size(PARAMS_SIZE as usize);
        w.i32s(0, &rect4(self.src_rect))
            .i32s(16, &rect4(self.dst_rect))
            .i32s(32, &texel0(src))
            .i32s(40, &texel0(dst))
            .i32s(48, &self.base)
            .i32s(56, &self.factor)
            .u32(64, self.axis)
            .u32(
                68,
                if self.inside {
                    2
                } else {
                    u32::from(self.clamp)
                },
            )
            .i32(72, self.radius)
            .f32(76, self.sigma.max(1e-6))
            .f32(80, self.frac)
            .i32(84, self.seg)
            .f32(88, self.load_gamma)
            .f32(92, self.store_gamma);
        // Symmetric, zero-padded layout (see `wsym` in blur.wgsl).
        for (d, x) in self.weights.iter().enumerate().take(WPAD + 1) {
            w.f32(96 + 4 * (WPAD + d), *x);
            w.f32(96 + 4 * (WPAD - d), *x);
        }
        w
    }

    /// The workgroups covering this step's destination.
    fn groups(&self) -> [u32; 3] {
        let [w, h] = self.dst_rect.size();
        let (along, across) = if self.axis == 0 { (w, h) } else { (h, w) };
        match self.entry {
            "conv_line" => [along.div_ceil(TILE_ALONG), across.div_ceil(TILE_ACROSS), 1],
            "box_line" => [
                across.div_ceil(64),
                along.div_ceil(self.seg.max(1) as u32),
                1,
            ],
            _ => [w.div_ceil(8), h.div_ceil(8), 1],
        }
    }
}

/// Records several plans of one frame together (Gaussian Blur instances the
/// executor batches). Every plan is a chain, a step reading the step before's
/// image, so the `r`-th steps of all plans write their images side by side in
/// one texture, and the plans running the same kernel share one dispatch:
/// their parameters in a storage buffer, their sources in a texture binding
/// array, each workgroup finding its instance. Without binding arrays on the
/// device every plan is recorded alone.
pub fn encode_batch(
    target: &mut dyn EffectTarget,
    jobs: &[(&Plan, &GpuImage)],
) -> Result<Vec<GpuImage>, RenderError> {
    if !target.gpu().device().features().contains(gpu::BINDING_ARRAYS) {
        return jobs
            .iter()
            .map(|(plan, input)| plan.encode(target, input))
            .collect();
    }
    let rt = gpu::runtime(target.gpu());
    let format = target.format();
    let mut current: Vec<GpuImage> = jobs.iter().map(|(_, input)| (*input).clone()).collect();
    let rounds = jobs
        .iter()
        .map(|(plan, _)| plan.steps.len())
        .max()
        .unwrap_or(0);
    for r in 0..rounds {
        let active: Vec<usize> = (0..jobs.len())
            .filter(|&j| r < jobs[j].0.steps.len())
            .collect();
        let regions: Vec<(IRect, f64)> = active
            .iter()
            .map(|&j| {
                let (plan, input) = jobs[j];
                match plan.steps[r].dst {
                    Some(d) => (plan.images[d], 1.0),
                    None => (plan.output, input.pixel_scale),
                }
            })
            .collect();
        let outputs = target.allocate_many(&regions)?;
        let step = |n: usize| &jobs[active[n]].0.steps[r];
        // Instances running one kernel into one texture, at most SOURCES
        // source textures each.
        let mut sets: Vec<(Vec<usize>, Vec<&wgpu::Texture>)> = Vec::new();
        for n in 0..active.len() {
            let source = &current[active[n]].texture;
            let fits = |(members, sources): &(Vec<usize>, Vec<&wgpu::Texture>)| {
                step(members[0]).entry == step(n).entry
                    && outputs[members[0]].texture == outputs[n].texture
                    && (sources.len() < SOURCES || sources.contains(&source))
            };
            match sets.iter_mut().find(|set| fits(set)) {
                Some((members, sources)) => {
                    members.push(n);
                    if !sources.contains(&source) {
                        sources.push(source);
                    }
                }
                None => sets.push((vec![n], vec![source])),
            }
        }
        let mut dispatches = Vec::with_capacity(sets.len());
        for (members, sources) in &sets {
            let entry = match step(members[0]).entry {
                "conv_line" => "conv_line_batch",
                "downsample" => "downsample_batch",
                "upsample" => "upsample_batch",
                _ => "box_line_batch",
            };
            let k = kernel(&rt, format, entry)?;
            let mut views: Vec<&wgpu::TextureView> = Vec::with_capacity(SOURCES);
            let mut params = Vec::new();
            let mut table = Vec::new();
            let mut first = 0u32;
            for &n in members {
                let src = &current[active[n]];
                let slot = sources.iter().position(|t| *t == &src.texture).unwrap();
                if slot == views.len() {
                    views.push(&src.view);
                }
                params.extend(step(n).params(src, &outputs[n]).bytes);
                let [x, y, _] = step(n).groups();
                table.extend(
                    [first, x, y, slot as u32]
                        .iter()
                        .flat_map(|v| v.to_le_bytes()),
                );
                first += x * y;
            }
            // Unused slots repeat the first source.
            views.resize(SOURCES, views[0]);
            let buffer = |contents: &[u8]| {
                target
                    .gpu()
                    .device()
                    .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                        label: Some("bae.effects.blur batch"),
                        contents,
                        usage: wgpu::BufferUsages::STORAGE,
                    })
            };
            let (params, table) = (buffer(&params), buffer(&table));
            let group = rt.bind_group(
                &k,
                &[
                    Resource::Views(&views),
                    Resource::View(&outputs[members[0]].view),
                    Resource::Buffer(&params),
                    Resource::Buffer(&table),
                ],
            );
            // Workgroups in rows of at most 65535.
            dispatches.push((k, group, [first.min(65535), first.div_ceil(65535), 1]));
        }
        let encoder = target.encoder();
        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("bae.effects.blur batch"),
            timestamp_writes: None,
        });
        for (k, group, groups) in &dispatches {
            if groups.contains(&0) {
                continue;
            }
            pass.set_pipeline(&k.pipeline);
            pass.set_bind_group(0, group, &[]);
            pass.dispatch_workgroups(groups[0], groups[1], groups[2]);
        }
        drop(pass);
        for (n, &j) in active.iter().enumerate() {
            current[j] = outputs[n].clone();
        }
    }
    Ok(current)
}

fn rect4(r: IRect) -> [i32; 4] {
    [r.x0, r.y0, r.x1, r.y1]
}

/// Prewarms the blur kernels for `format`.
pub(crate) fn prewarm(rt: &Runtime, format: wgpu::TextureFormat) -> Result<(), RenderError> {
    for entry in ["conv_line", "downsample", "upsample", "box_line"] {
        kernel(rt, format, entry)?;
    }
    if rt.device.features().contains(gpu::BINDING_ARRAYS) {
        for entry in [
            "conv_line_batch",
            "downsample_batch",
            "upsample_batch",
            "box_line_batch",
        ] {
            kernel(rt, format, entry)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn levels() {
        assert_eq!(level_factor(5.9), 1);
        assert_eq!(level_factor(6.0), 2);
        assert_eq!(level_factor(11.9), 2);
        assert_eq!(level_factor(12.0), 4);
        assert_eq!(level_factor(30.0), 8);
        for s in [6.0, 8.0, 12.0, 30.0, 100.0, 900.0] {
            let f = level_factor(s);
            let ls = level_sigma(s, f);
            assert!((2.5..6.5).contains(&ls), "sigma {s}: level sigma {ls}");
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
