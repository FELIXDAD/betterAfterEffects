//! The glow BAE draws for Plugin Everything's Deep Glow and Deep Glow 2 where one is
//! installed: an algorithm of our own, made to look like what version 2 draws
//! (`docs/effects/deep-glow.md` has the measurements).
//!
//! Light falls off with the square of the distance and ends at the radius: a sum
//! of Gaussians, each half as wide as the next, whose widest is 0.124 of the
//! radius. Here each one is a level of a pyramid, blurred by the same few texels
//! and laid over the coarser ones. That costs about the same for any radius.
//!
//! What the plug-in does and this does not is in [`controls`]: an effect that uses any of
//! it is the plug-in's from its first frame to its last.

use std::sync::Arc;

use bae_gpu::wgpu;
use bae_model::{EffectDef, Value};
use bae_render::effect::{DEEP_GLOW_ID, ParameterKeys};
use bae_render::{
    Effect, EffectParams, EncodeContext, GpuImage, IRect, ImageAlpha, RenderEffect, RenderError,
    Store,
};

use crate::effects::image_grid;
use crate::gpu::{
    self, Binding, Kernel, KernelKey, KernelSource, Resource, Runtime, UniformWriter,
};
use crate::target::{EffectTarget, TargetEffect, in_texel_space};

mod controls;
mod weights;

use controls::{Control, Controls};

const WGSL: bae_gpu::Wgsl = crate::wgsl!("glow.wgsl");
const UNIFORM: u32 = 592;
/// Places on each side a blur reads at most.
const TAPS: usize = 24;
/// The numbers of a picture are light to this power, unless the working space is
/// linear.
const GAMMA: f64 = 2.4;
/// How far the picture goes around the layer: this for a radius of 1, and pixels
/// more. (Without Unmult it is opaque up to there, as the plug-in's is.)
const REACH: f64 = 0.49;
const MARGIN: f64 = 53.0;

/// Deep Glow as BAE draws it: in the registry ([`DEEP_GLOW_ID`]) for no plug-in, and
/// for an installed one ([`Effect::stand_in`]) the glow with its controls.
#[derive(Debug)]
pub struct DeepGlow(Arc<Glow>);

/// The effect that draws.
#[derive(Debug)]
struct Glow {
    def: EffectDef,
    controls: Option<Controls>,
}

impl Default for DeepGlow {
    fn default() -> Self {
        Self(Arc::new(Glow {
            def: EffectDef {
                match_name: DEEP_GLOW_ID.to_owned(),
                name: "Deep Glow".to_owned(),
                category: String::new(),
                plugin: None,
                params: Vec::new(),
                thread_safe: true,
                gpu: true,
            },
            controls: None,
        }))
    }
}

impl DeepGlow {
    /// The glow for the effect `plugin` of an installed version, if it is one.
    pub fn of(plugin: &EffectDef) -> Option<Self> {
        Some(Self(Arc::new(Glow {
            controls: Some(Controls::of(plugin)?),
            ..Glow {
                def: Self::default().0.def.clone(),
                controls: None,
            }
        })))
    }
}

/// The parameters of one frame.
#[derive(Clone, Debug, PartialEq)]
struct Look {
    radius: f64,
    exposure: f64,
    screen: bool,
    /// The picture's numbers are light to this power.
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
    /// How the result is written.
    store: Store,
}

impl Glow {
    /// A control the plug-in does not have is one that changes nothing.
    fn look(&self, params: &EffectParams<'_>) -> Look {
        use Control as C;
        let controls = self.controls.as_ref();
        let value = |c| controls.and_then(|all| all.value(c, |id| params.value(id)));
        let choice = |c, default| {
            let chosen = controls.and_then(|all| all.choice(c, |id| params.value(id)));
            chosen.unwrap_or(default)
        };
        let number = |c, default| match value(c) {
            Some(Value::Float(v)) => *v,
            Some(Value::Int(v)) => *v as f64,
            Some(Value::Bool(b)) => f64::from(u8::from(*b)),
            _ => default,
        };
        let part = |c, default: f64| number(c, default) / 100.0;
        let on = |c, default: bool| number(c, f64::from(u8::from(default))) != 0.0;
        let color = |c| match value(c) {
            Some(Value::Color([r, g, b, _])) => [*r, *g, *b].map(|v| v.max(0.0) as f32),
            _ => [1.0; 3],
        };
        let gamma = if on(C::AutoGamma, true) {
            if params.linear { 1.0 } else { GAMMA }
        } else {
            // (2.2 at 100 %, none at 0 %.)
            1.0 + 1.2 * part(C::Gamma, 100.0)
        };
        let tint = choice(C::Tint, 1);
        let inner = color(C::Color);
        let moved = if on(C::Moved, false) {
            let by = number(C::MovedBy, 0.0);
            match choice(C::MovedChannels, 2) {
                1 => [-by, by, 0.0],
                3 => [0.0, -by, by],
                _ => [-by, 0.0, by],
            }
        } else {
            [0.0; 3]
        };
        let widths = if on(C::Widths, false) {
            [C::WidthRed, C::WidthGreen, C::WidthBlue].map(|c| part(c, 100.0).max(0.0))
        } else {
            [1.0; 3]
        };
        let across = number(C::Aspect, 1.0).clamp(0.0, 2.0);
        Look {
            radius: number(C::Radius, 0.0).clamp(0.0, 2000.0),
            exposure: number(C::Exposure, 1.0).max(0.0),
            screen: choice(C::Blend, 1) == 1,
            gamma,
            source: part(C::SourceOpacity, 100.0),
            unmult: on(C::Unmult, true),
            threshold: part(C::Threshold, 0.0),
            soft: part(C::Soft, 0.0),
            saturation: part(C::Saturation, 0.0),
            luminance: choice(C::By, 1) == 2,
            aspect: [across, 2.0 - across],
            angle: if on(C::Angled, false) {
                number(C::Angle, 0.0)
            } else {
                0.0
            },
            moved,
            widths,
            tint: if tint > 2 { choice(C::TintBlend, 1) } else { 0 },
            colors: [inner, if tint == 4 { color(C::Outer) } else { inner }],
            tint_strength: part(C::TintStrength, 100.0),
            tone: choice(C::Tone, 0),
            tone_mix: part(C::ToneMix, 100.0),
            quality: choice(C::Quality, 2) as usize,
            input_view: choice(C::View, 1) == 2,
            store: params.store(),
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
                wgsl: [crate::common::STORED, WGSL]
                    .concat()
                    .replace("WORKING_FORMAT", format),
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
    tone: [f32; 4],
    ratio: [f32; 2],
    taps: &'a [[f32; 4]],
}

/// Compiles the passes ahead of their first use.
pub(crate) fn prewarm(rt: &Runtime, format: wgpu::TextureFormat) -> Result<(), RenderError> {
    let passes = Passes { rt, format };
    for entry in [
        "first",
        "first_moved",
        "reduce",
        "sideways",
        "join",
        "finish",
        "compose",
    ] {
        passes.kernel(entry)?;
    }
    Ok(())
}

const SCREEN: u32 = 1;
const UNMULT: u32 = 2;
const CUT: u32 = 8;
const LUMINANCE: u32 = 16;
const INPUT: u32 = 32;

impl TargetEffect for Glow {
    fn encode(
        &self,
        target: &mut dyn EffectTarget,
        params: &EffectParams<'_>,
        input: &GpuImage,
        output_roi: IRect,
    ) -> Result<GpuImage, RenderError> {
        let look = self.look(params);
        let grid = image_grid::grid_scale(params, input);
        // At a lower resolution footage still comes with all its pixels: the light of
        // small bright things is not the light of what is left of them.
        let texel = input.pixel_scale;
        let origin = [input.rect.x0, input.rect.y0].map(|v| f64::from(v) / texel);
        if texel >= 1.0
            && texel < grid
            && [texel, origin[0], origin[1]]
                .iter()
                .all(|v| v.fract() == 0.0)
        {
            let [width, height] = input.texel_size();
            let [x, y] = origin.map(|v| v as i32);
            let mut local = input.clone();
            local.rect = IRect::new(x, y, x + width as i32, y + height as i32);
            local.pixel_scale = 1.0;
            let low = |v: i32| (f64::from(v) * grid / texel).floor() as i32;
            let high = |v: i32| (f64::from(v) * grid / texel).ceil() as i32;
            let r = output_roi;
            let roi = IRect::new(low(r.x0), low(r.y0), high(r.x1), high(r.y1));
            let mut out = glow(target, &look, 1.0 / texel, &local, roi)?;
            out.rect = image_grid::pixel_rect(out.rect, texel);
            out.pixel_scale = texel;
            return Ok(out);
        }
        in_texel_space(target, params, input, output_roi, |target, input, roi| {
            glow(target, &look, params.scale, input, roi)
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
        (CUT, look.threshold > 0.0),
        (LUMINANCE, look.luminance),
        (INPUT, look.input_view),
    ] {
        flags |= if on { flag } else { 0 };
    }
    let soft = look.soft.min(look.threshold);
    let store = look.store as u32 as f32;
    let all = Step {
        flags,
        tone: [0.0, 0.0, 0.0, store],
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
    for (below, rect) in lights[1..].iter().enumerate() {
        let (entry, from) = match own.last() {
            Some(finer) => ("reduce", finer),
            None if look.moved == [0.0; 3] => ("first", input),
            None => ("first_moved", input),
        };
        let step = Step {
            values: [look.gamma as f32, 0.0, 0.0, 0.0],
            along: look.moved.map(|v| (v * scale) as f32),
            ratio: ratio(below),
            ..all
        };
        let image = passes.run(target, entry, *rect, [Some(from), None, None], &step)?;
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
        tone: [
            look.tint as f32,
            look.tone as f32,
            look.tone_mix as f32,
            store,
        ],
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

impl Effect for Glow {
    fn def(&self) -> &EffectDef {
        &self.def
    }

    /// Around a shape or text there is nothing that glows.
    fn filters_transformed_vectors(&self, _instance: &RenderEffect) -> bool {
        true
    }

    fn output_bounds(&self, params: &EffectParams<'_>, input: IRect) -> IRect {
        if input.is_empty() {
            return input;
        }
        let look = self.look(params);
        let widths = look.widths.into_iter().fold(0.0, f64::max);
        let moved = look.moved.into_iter().fold(0.0, |a: f64, b| a.max(b.abs()));
        let [x, y] = match look.turned() {
            true => [look.aspect[0].max(look.aspect[1]); 2],
            false => look.aspect,
        }
        .map(|size| {
            let reach = look.radius * REACH * size * widths + MARGIN + moved;
            (reach * params.scale).ceil() as i32
        });
        IRect::new(input.x0 - x, input.y0 - y, input.x1 + x, input.y1 + y)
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

impl Effect for DeepGlow {
    fn def(&self) -> &EffectDef {
        &self.0.def
    }

    fn stand_in(&self, plugin: &EffectDef) -> Option<Arc<dyn Effect>> {
        Some(Arc::new(Self::of(plugin)?))
    }

    fn resolve_alias_by_keys(
        &self,
        instance: &RenderEffect,
        keys: &mut dyn FnMut(&[u32]) -> Vec<ParameterKeys>,
    ) -> Option<(Arc<dyn Effect>, RenderEffect)> {
        let controls = self.0.controls.as_ref()?;
        if !controls.draws(&instance.params, &keys(&controls.deciding)) {
            return None;
        }
        // (Its frames are not the plug-in's: they are kept under its own name.)
        let ours = RenderEffect {
            effect: DEEP_GLOW_ID.to_owned(),
            ..instance.clone()
        };
        Some((self.0.clone(), ours))
    }

    fn render(
        &self,
        ctx: &mut EncodeContext<'_>,
        params: &EffectParams<'_>,
        input: &GpuImage,
        output_roi: IRect,
    ) -> Result<GpuImage, RenderError> {
        self.0.encode(ctx, params, input, output_roi)
    }
}

impl TargetEffect for DeepGlow {
    fn encode(
        &self,
        target: &mut dyn EffectTarget,
        params: &EffectParams<'_>,
        input: &GpuImage,
        output_roi: IRect,
    ) -> Result<GpuImage, RenderError> {
        self.0.encode(target, params, input, output_roi)
    }
}
