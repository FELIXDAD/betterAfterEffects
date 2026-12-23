//! The glow BAE draws for Plugin Everything's Deep Glow 2 (`PEDG2`) where that
//! is installed: an algorithm of our own, made to look like what the plug-in
//! draws (`docs/effects/deep-glow.md` has the measurements).
//!
//! Light falls off with the square of the distance and ends at the radius: a sum
//! of Gaussians, each half as wide as the next, whose widest is 0.124 of the
//! radius. Here each one is a level of a pyramid, blurred by the same few texels
//! and laid over the coarser ones. That costs about the same for any radius.

use std::sync::Arc;

use bae_gpu::wgpu;
use bae_model::{EffectDef, Value};
use bae_render::{Effect, EffectParams, EncodeContext, GpuImage, IRect, ImageAlpha, RenderError};

use crate::gpu::{
    self, Binding, Kernel, KernelKey, KernelSource, Resource, Runtime, UniformWriter,
};
use crate::target::{EffectTarget, TargetEffect, in_texel_space};

mod weights;

const WGSL: &str = bae_gpu::wgsl!("glow.wgsl");
const UNIFORM: u32 = 592;
/// Places on each side a blur reads at most.
const TAPS: usize = 24;
/// The numbers of a picture are light to this power (AE without colour
/// management), and are laid over each other as its root.
const GAMMA: f64 = 2.4;
/// Deviation of the widest Gaussian for a radius of 1.
const WIDEST: f64 = 0.124;
/// How far the glow reaches around the layer, for a radius of 1.
const REACH: f64 = 0.543;

/// Deep Glow 2 as BAE draws it.
#[derive(Debug)]
pub struct DeepGlow {
    def: EffectDef,
}

/// The parameters of one frame.
#[derive(Clone, Debug, PartialEq)]
struct Look {
    radius: f64,
    exposure: f64,
    screen: bool,
    gamma: f64,
    source: f64,
    unmult: bool,
    /// Threshold, its softness and how much saturation counts; by luminance.
    threshold: f64,
    soft: f64,
    saturation: f64,
    luminance: bool,
    /// Across and along the angle (degrees), as parts of the width.
    aspect: [f64; 2],
    angle: f64,
    /// How far the channels are moved, and their widths.
    moved: [f64; 3],
    widths: [f64; 3],
    /// Multiply, Overlay or Soft Light (1-3; 0: none).
    tint: i64,
    colors: [[f32; 3]; 2],
    tint_strength: f64,
    tone: i64,
    tone_mix: f64,
    /// The plug-in's Draft, Low, Medium, Standard, High, Extreme and Custom (0-6).
    quality: usize,
    /// Shows what glows, without the glow.
    input_view: bool,
}

/// The parameters' disk ids.
mod id {
    pub const RADIUS: u32 = 17;
    pub const EXPOSURE: u32 = 18;
    pub const THRESHOLD: u32 = 20;
    pub const SOFT: u32 = 21;
    pub const BLEND: u32 = 24;
    pub const AUTO_GAMMA: u32 = 26;
    pub const ASPECT: u32 = 31;
    pub const ANGLED: u32 = 32;
    pub const ANGLE: u32 = 33;
    pub const MOVED: u32 = 36;
    pub const MOVED_CHANNELS: u32 = 37;
    pub const MOVED_BY: u32 = 38;
    pub const COLOR: u32 = 42;
    pub const TINT: u32 = 43;
    pub const TINT_STRENGTH: u32 = 44;
    pub const QUALITY: u32 = 48;
    pub const SOURCE_OPACITY: u32 = 54;
    pub const UNMULT: u32 = 55;
    pub const OUTER: u32 = 66;
    pub const TINT_BLEND: u32 = 67;
    pub const TONE_MIX: u32 = 82;
    pub const TONE: u32 = 93;
    pub const BY_LUMINANCE: u32 = 95;
    pub const SATURATION: u32 = 96;
    pub const WIDTHS: [u32; 3] = [97, 98, 99];
    pub const VIEW: u32 = 135;
    pub const GAMMA: u32 = 154;
    pub const WIDTHS_ON: u32 = 1036;
}

impl DeepGlow {
    /// For the effect `def` describes (as the installed plug-in does).
    pub fn new(def: EffectDef) -> Self {
        Self { def }
    }

    fn look(params: &EffectParams<'_>) -> Look {
        let f = |id, default| match params.value(id) {
            Some(Value::Float(v)) => *v,
            Some(Value::Int(v)) => *v as f64,
            Some(Value::Bool(b)) => f64::from(u8::from(*b)),
            _ => default,
        };
        let part = |id, default: f64| f(id, default) / 100.0;
        let on = |id, default: bool| f(id, f64::from(u8::from(default))) != 0.0;
        let popup = |id, default: i64| f(id, default as f64).round() as i64;
        let gamma = if on(id::AUTO_GAMMA, true) {
            GAMMA
        } else {
            // (2.2 at 100 %, none at 0 %.)
            1.0 + 1.2 * part(id::GAMMA, 100.0)
        };
        let color = |id, default: [f64; 3]| {
            let [r, g, b] = match params.value(id) {
                Some(Value::Color([r, g, b, _])) => [*r, *g, *b],
                _ => default,
            };
            [r, g, b].map(|v| v.max(0.0).powf(gamma / GAMMA) as f32)
        };
        let inner = color(id::COLOR, [1.0, 0.0, 0.0]);
        let tint = popup(id::TINT, 1);
        let outer = match tint {
            4 => color(id::OUTER, [1.0, 128.0 / 255.0, 0.0]),
            _ => inner,
        };
        let moved = if on(id::MOVED, false) {
            let by = f(id::MOVED_BY, 1.0);
            match popup(id::MOVED_CHANNELS, 2) {
                1 => [-by, by, 0.0],
                3 => [0.0, -by, by],
                _ => [-by, 0.0, by],
            }
        } else {
            [0.0; 3]
        };
        let widths = if on(id::WIDTHS_ON, false) {
            let [r, g, b] = id::WIDTHS;
            [part(r, 80.0), part(g, 100.0), part(b, 120.0)]
        } else {
            [1.0; 3]
        };
        let across = f(id::ASPECT, 1.0).clamp(0.0, 2.0);
        let angled = on(id::ANGLED, false);
        Look {
            radius: f(id::RADIUS, 1000.0).clamp(0.0, 2000.0),
            exposure: f(id::EXPOSURE, 1.0).max(0.0),
            screen: popup(id::BLEND, 1) != 2,
            gamma,
            source: part(id::SOURCE_OPACITY, 100.0),
            unmult: on(id::UNMULT, true),
            threshold: part(id::THRESHOLD, 0.0),
            soft: part(id::SOFT, 0.0),
            saturation: part(id::SATURATION, 0.0),
            luminance: popup(id::BY_LUMINANCE, 1) == 2,
            aspect: [across, 2.0 - across],
            angle: if angled { f(id::ANGLE, 0.0) } else { 0.0 },
            moved,
            widths,
            tint: if tint > 2 {
                popup(id::TINT_BLEND, 1)
            } else {
                0
            },
            colors: [inner, outer],
            tint_strength: part(id::TINT_STRENGTH, 100.0),
            tone: match popup(id::TONE, 1) {
                n @ 3..=7 => n,
                _ => 0,
            },
            tone_mix: part(id::TONE_MIX, 100.0),
            quality: match popup(id::QUALITY, 3) {
                n @ 1..=6 => n as usize - 1,
                _ => 6,
            },
            input_view: popup(id::VIEW, 1) == 2,
        }
    }
}

impl Look {
    fn turned(&self) -> bool {
        self.angle % 180.0 != 0.0 && self.aspect[0] != self.aspect[1]
    }
}

/// The texels of a level that cover `r`, in texels of one finer by `by`.
fn coarser(r: IRect, by: [u32; 2]) -> IRect {
    let up = |v: i32, by: u32| (v + (1 << by) - 1) >> by;
    let [x, y] = by;
    IRect::new(r.x0 >> x, r.y0 >> y, up(r.x1, x), up(r.y1, y))
}

/// The texels of a level finer by `by` in `r`.
fn finer(r: IRect, by: [u32; 2]) -> IRect {
    let [x, y] = by;
    IRect::new(r.x0 << x, r.y0 << y, r.x1 << x, r.y1 << y)
}

/// `r`, or a texel of its place when there is nothing of it.
fn some(r: IRect, near: IRect) -> IRect {
    if r.is_empty() {
        IRect::new(near.x0, near.y0, near.x0 + 1, near.y0 + 1)
    } else {
        r
    }
}

/// Half of a Gaussian over texels, of a deviation for each channel.
struct Taps {
    /// Weights of the middle texel; how many places on each side.
    middle: [f32; 4],
    /// The weights of a texel, or two read at once, and how far it is.
    pairs: Vec<[f32; 4]>,
    /// The farthest texel.
    reach: i32,
}

fn taps(sigma: [f64; 3]) -> Taps {
    let r = sigma.map(|s| match s < 0.05 {
        true => 0,
        false => ((s * 3.2).ceil() as i32).min(TAPS as i32),
    });
    let reach = r.into_iter().max().unwrap_or(0);
    let g = |c: usize, i: i32| match i {
        0 => 1.0,
        i if i > r[c] => 0.0,
        i => (-f64::from(i * i) / (2.0 * sigma[c] * sigma[c])).exp(),
    };
    let sum = [0, 1, 2].map(|c| 1.0 / (1.0 + 2.0 * (1..=reach).map(|i| g(c, i)).sum::<f64>()));
    // Two neighbours are read at once where each channel has the same share of both.
    let same = sigma[0] == sigma[1] && sigma[1] == sigma[2];
    let pair = |i: i32| {
        let next = |c: usize| if same { g(c, i + 1) } else { 0.0 };
        let w = [0, 1, 2].map(|c| ((g(c, i) + next(c)) * sum[c]) as f32);
        let at = f64::from(i) + next(0) / (g(0, i) + next(0)).max(1e-30);
        [w[0], w[1], w[2], at as f32]
    };
    let step = if same { 2 } else { 1 };
    let pairs: Vec<[f32; 4]> = (1..=reach).step_by(step).map(pair).collect();
    Taps {
        middle: [
            sum[0] as f32,
            sum[1] as f32,
            sum[2] as f32,
            pairs.len() as f32,
        ],
        pairs,
        reach,
    }
}

/// What reducing and enlarging adds to the variance of a level that is one texel
/// wide, less the picture's own.
const FILTERS: f64 = 0.25 + 4.0 / 9.0;
/// Most of a level's variance (pixels squared) that keeps its size when the glow is
/// made narrower or wider: nearly all of a small level's, little of a big one's.
const FIXED: f64 = 58.0;
/// The widest blur [`TAPS`] is enough for.
const WIDEST_BLUR: f64 = 7.5;

/// How the levels are blurred.
struct Blurs {
    /// How many pixels a texel of each level has each way: 2 to this (from level 0,
    /// the pixels, on). Fewer than 2 to its number the way the glow is so narrow
    /// that making the level coarser would blur it more than it should be.
    shifts: Vec<[u32; 2]>,
    /// From level 1 on, each way.
    levels: Vec<[Taps; 2]>,
}

fn blurs(sigma: f64, levels: usize, look: &Look) -> Blurs {
    let four = |n: u32| f64::from(1u32 << (2 * n));
    // What the filters down to a texel of 2^n pixels, and back, already do.
    let filters = |n: u32| FILTERS * (four(n) - 1.0);
    let sizes = look.aspect.map(|a| look.widths.map(|w| (a * w).powi(2)));
    let mut shifts = vec![[0; 2]];
    let mut blurs = Vec::with_capacity(levels);
    for l in 1..=levels as u32 {
        let whole = sigma * sigma * four(l) + filters(l);
        let fixed = whole / (1.0 + whole / FIXED);
        let variances = sizes.map(|s| s.map(|s| fixed + (whole - fixed) * s));
        let least = variances.map(|v| v.into_iter().fold(f64::MAX, f64::min));
        let most = variances.map(|v| v.into_iter().fold(0.0, f64::max));
        let below = shifts[l as usize - 1];
        let coarser = [0, 1].map(|way: usize| {
            let (least, most) = match look.turned() {
                true => (least[0].min(least[1]), most[0].max(most[1])),
                false => (least[way], most[way]),
            };
            let n = below[way] + 1;
            let fits = filters(n) <= least * (1.0 + 1e-9);
            let few = most <= (WIDEST_BLUR * f64::from(1u32 << (n - 1))).powi(2);
            l == 1 || fits || !few
        });
        let shift = [0, 1].map(|way| below[way] + u32::from(coarser[way]));
        blurs.push([0, 1].map(|way| {
            let texel = f64::from(1u32 << shift[way]);
            let of = |v: f64| (v - filters(shift[way])).max(0.0).sqrt() / texel;
            taps(variances[way].map(of))
        }));
        shifts.push(shift);
    }
    Blurs {
        shifts,
        levels: blurs,
    }
}

struct Passes<'a> {
    rt: &'a Runtime,
    format: wgpu::TextureFormat,
}

impl Passes<'_> {
    fn kernel(&self, entry: &'static str) -> Result<Arc<Kernel>, RenderError> {
        let key = KernelKey {
            owner: Arc::from("bae.effects/deep-glow"),
            entry: Arc::from(entry),
            variant: gpu::format_key(self.format),
        };
        self.rt.kernel(&key, || {
            let format = crate::blur::format_name(self.format)?;
            Ok(KernelSource {
                label: "bae.effects.deep_glow",
                wgsl: WGSL.replace("WORKING_FORMAT", format),
                entry,
                bindings: vec![
                    (0, Binding::Uniform(UNIFORM)),
                    (1, Binding::FilterableTexture),
                    (2, Binding::FilterableTexture),
                    (3, Binding::LinearSampler),
                    (4, Binding::Storage(self.format)),
                    (5, Binding::FilterableTexture),
                ],
                workgroup: [8, 8, 1],
            })
        })
    }

    fn run(
        &self,
        target: &mut dyn EffectTarget,
        entry: &'static str,
        dst: IRect,
        [a, b, c]: [Option<&GpuImage>; 3],
        with: &Step<'_>,
    ) -> Result<GpuImage, RenderError> {
        let kernel = self.kernel(entry)?;
        let out = target.allocate(dst, 1.0)?;
        let mut w = UniformWriter::with_size(UNIFORM as usize);
        let rect = |r: IRect| [r.x0, r.y0, r.width() as i32, r.height() as i32];
        let of = |i: Option<&GpuImage>| i.map_or([0; 4], |i| rect(i.rect));
        let a = a.expect("every pass reads an image");
        w.i32s(0, &rect(dst))
            .i32s(16, &rect(a.rect))
            .i32s(32, &of(b))
            .i32s(48, &of(c))
            .u32(64, a.origin[0])
            .u32(68, a.origin[1])
            .u32(
                72,
                match a.alpha {
                    ImageAlpha::Premultiplied => 0,
                    ImageAlpha::Straight => 1,
                    ImageAlpha::Opaque => 2,
                },
            )
            .u32(76, with.flags)
            .f32s(80, &with.weights)
            .f32s(96, &with.values)
            .f32s(112, &with.cut)
            .f32s(128, &with.along)
            .f32s(144, &with.tint)
            .f32s(160, &with.outer)
            .f32s(176, &with.tone)
            .f32s(192, &with.ratio);
        for (i, tap) in with.taps.iter().enumerate() {
            w.f32s(208 + 16 * i, tap);
        }
        let offset = gpu::push_uniform(self.rt, &w);
        let group = self.rt.bind_group(
            &kernel,
            &[
                Resource::Uniform,
                Resource::View(&a.view),
                Resource::View(&b.unwrap_or(a).view),
                Resource::LinearSampler,
                Resource::View(&out.view),
                Resource::View(&c.unwrap_or(a).view),
            ],
        );
        gpu::dispatch(
            target.compute_pass(),
            &kernel,
            &group,
            &[offset],
            dst.size(),
        );
        Ok(out)
    }
}

/// The numbers of one pass (`Glow` in the shader).
#[derive(Clone, Copy, Default)]
struct Step<'a> {
    flags: u32,
    weights: [f32; 2],
    values: [f32; 4],
    cut: [f32; 4],
    along: [f32; 3],
    tint: [f32; 4],
    outer: [f32; 3],
    tone: [f32; 3],
    ratio: [f32; 2],
    taps: &'a [[f32; 4]],
}

const SCREEN: u32 = 1;
const UNMULT: u32 = 2;
const CURVED: u32 = 4;
const CUT: u32 = 8;
const LUMINANCE: u32 = 16;
const MOVED: u32 = 32;
const INPUT: u32 = 64;

impl TargetEffect for DeepGlow {
    fn encode(
        &self,
        target: &mut dyn EffectTarget,
        params: &EffectParams<'_>,
        input: &GpuImage,
        output_roi: IRect,
    ) -> Result<GpuImage, RenderError> {
        in_texel_space(target, params, input, output_roi, |target, input, roi| {
            glow(target, &Self::look(params), params.scale, input, roi)
        })
    }
}

fn glow(
    target: &mut dyn EffectTarget,
    look: &Look,
    scale: f64,
    input: &GpuImage,
    roi: IRect,
) -> Result<GpuImage, RenderError> {
    let rt = gpu::runtime(target.gpu());
    let passes = Passes {
        rt: &rt,
        format: target.format(),
    };
    let mut flags = 0;
    for (flag, on) in [
        (SCREEN, look.screen),
        (UNMULT, look.unmult),
        (CURVED, (look.gamma - GAMMA).abs() > 1e-9),
        (CUT, look.threshold > 0.0),
        (LUMINANCE, look.luminance),
        (MOVED, look.moved != [0.0; 3]),
        (INPUT, look.input_view),
    ] {
        flags |= if on { flag } else { 0 };
    }
    let soft = look.soft.min(look.threshold);
    let all = Step {
        flags,
        cut: [
            look.threshold - soft,
            look.threshold + soft,
            look.saturation.max(0.0),
            (-look.saturation).max(0.0),
        ]
        .map(|v| v as f32),
        ..Step::default()
    };
    if look.input_view {
        return passes.run(target, "compose", roi, [Some(input), None, None], &all);
    }
    let plan = weights::plan(look.radius * scale, look.quality);
    let n = plan.own.len();
    let Blurs { shifts, levels } = blurs(plan.sigma, n, look);
    let turned = look.turned();
    let (sin, cos) = look.angle.to_radians().sin_cos();
    let r = |l: usize| levels[l - 1][0].reach.max(levels[l - 1][1].reach);
    // From a level to the next coarser one.
    let step = |l: usize| {
        let (a, b) = (shifts[l], shifts[l + 1]);
        [b[0] - a[0], b[1] - a[1]]
    };
    let ratio = |l: usize| step(l).map(|s| (1u32 << s) as f32);

    // Where there is light on each level (0: pixels), with two texels of nothing
    // around it, and how far it reaches once blurred.
    let light: Vec<IRect> = (0..=n)
        .map(|l| coarser(input.rect, shifts[l]).inflate(if l == 0 { 0 } else { 2 }))
        .collect();
    let mut reach = vec![light[n].inflate(r(n) + 1); n + 1];
    for l in (1..n).rev() {
        let coarse = finer(reach[l + 1], step(l)).inflate(3);
        reach[l] = coarse.union(&light[l].inflate(r(l) + 1));
    }
    // What the output needs of each level: of the glow, and of its own light.
    let mut glows = vec![roi; n + 1];
    for l in 1..=n {
        let wanted = coarser(glows[l - 1], step(l - 1)).inflate(2);
        glows[l] = some(wanted.intersect(&reach[l]), wanted);
    }
    let mut lights = vec![input.rect; n + 1];
    for l in (1..=n).rev() {
        let mut wanted = glows[l].inflate(r(l));
        if l < n {
            wanted = wanted.union(&finer(lights[l + 1], step(l)).inflate(2));
        }
        lights[l] = some(wanted.intersect(&light[l]), glows[l]);
    }

    let mut own: Vec<GpuImage> = Vec::with_capacity(n);
    for l in 1..=n {
        let (entry, from) = own
            .last()
            .map_or(("first", input), |below| ("reduce", below));
        let step = Step {
            values: [look.gamma as f32, 0.0, 0.0, 0.0],
            along: look.moved.map(|v| (v * scale) as f32),
            ratio: ratio(l - 1),
            ..all
        };
        let image = passes.run(target, entry, lights[l], [Some(from), None, None], &step)?;
        own.push(image);
    }
    let mut glow: Option<GpuImage> = None;
    for l in (1..=n).rev() {
        let light = &own[l - 1];
        let blur = &levels[l - 1];
        let along = |way: usize, along: [f64; 2]| Step {
            weights: [plan.own[l - 1] as f32, plan.sharp as f32],
            values: blur[way].middle,
            along: [along[0] as f32, along[1] as f32, 0.0],
            ratio: if l < n { ratio(l) } else { [2.0; 2] },
            taps: &blur[way].pairs,
            ..all
        };
        // (Turned, the first blur already spreads light every way.)
        let around = glows[l].inflate(r(l));
        let rows = match turned {
            true => around.intersect(&light.rect.inflate(r(l) + 1)),
            false => {
                let y = around.intersect(&light.rect);
                IRect::new(glows[l].x0, y.y0, glows[l].x1, y.y1)
            }
        };
        let rows = some(rows, light.rect);
        let step = along(0, [cos, sin]);
        let side = passes.run(target, "sideways", rows, [Some(light), None, None], &step)?;
        let (entry, sharp) = if l == 1 {
            ("finish", Some(light))
        } else {
            ("join", None)
        };
        let from = [Some(&side), glow.as_ref(), sharp];
        let step = along(1, [-sin, cos]);
        glow = Some(passes.run(target, entry, glows[l], from, &step)?);
    }
    let [inner, outer] = look.colors;
    let step = Step {
        values: [
            0.0,
            look.exposure as f32,
            (1.0 / look.gamma) as f32,
            look.source as f32,
        ],
        tint: [inner[0], inner[1], inner[2], look.tint_strength as f32],
        outer,
        tone: [look.tint as f32, look.tone as f32, look.tone_mix as f32],
        ratio: ratio(0),
        ..all
    };
    passes.run(
        target,
        "compose",
        roi,
        [Some(input), glow.as_ref(), None],
        &step,
    )
}

impl Effect for DeepGlow {
    fn def(&self) -> &EffectDef {
        &self.def
    }

    fn output_bounds(&self, params: &EffectParams<'_>, input: IRect) -> IRect {
        if input.is_empty() {
            return input;
        }
        let look = Self::look(params);
        let widest = |v: &[f64]| v.iter().fold(1.0, |a: f64, b| a.max(*b));
        let wide = widest(&look.aspect) * widest(&look.widths);
        let moved = widest(&look.moved.map(f64::abs));
        let reach = (look.radius * REACH * wide + moved) * params.scale;
        input.inflate(reach.ceil() as i32)
    }

    fn input_roi(&self, params: &EffectParams<'_>, output_roi: IRect) -> IRect {
        self.output_bounds(params, output_roi)
    }

    fn render(
        &self,
        ctx: &mut EncodeContext<'_>,
        params: &EffectParams<'_>,
        input: &GpuImage,
        output_roi: IRect,
    ) -> Result<GpuImage, RenderError> {
        self.encode(ctx, params, input, output_roi)
    }
}
