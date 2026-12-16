pub(crate) mod definitions;
use crate::effects::{
    blur::BLURRINESS_TO_SIGMA, image_grid, layer_input, sampled::Shader, spatial::dispatch,
};
use crate::{Builtin, EffectTarget, TargetEffect, params::Params, rust_builtin};
use crate::{blur, common};
use bae_model::EffectDef;
use bae_render::{
    Effect, EffectParams, EncodeContext, GpuImage, IRect, RenderError, effect::LayerDependency,
};
use std::sync::Arc;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Lens,
    Bilateral,
    Smart,
    Channel,
    Radial,
    Fast,
    Vector,
    Cross,
}
struct Optics {
    mode: Mode,
    def: EffectDef,
}
macro_rules! shader {
    ($name:literal) => {
        Shader {
            label: concat!("bae.effects.optics.", $name),
            source: concat!(
                include_str!("../../../effects/sampled.wgsl"),
                include_str!(concat!($name, ".wgsl"))
            ),
        }
    };
}
mod aperture;
mod channels;

pub(crate) fn prewarm(
    rt: &crate::gpu::Runtime,
    format: bae_gpu::wgpu::TextureFormat,
) -> Result<(), RenderError> {
    for shader in [
        shader!("lens"),
        shader!("bilateral"),
        shader!("vector"),
        shader!("cross"),
    ] {
        shader.kernel(rt, format)?;
    }
    channels::prewarm(rt, format)
}

pub(crate) fn builtins() -> [Builtin; 8] {
    [
        (
            Mode::Lens,
            definitions::lens(),
            "camera-lens-blur",
            "摄像机镜头模糊",
        ),
        (
            Mode::Bilateral,
            definitions::bilateral(),
            "bilateral-blur",
            "双向模糊",
        ),
        (Mode::Smart, definitions::smart(), "smart-blur", "智能模糊"),
        (
            Mode::Channel,
            definitions::channel(),
            "channel-blur",
            "通道模糊",
        ),
        (
            Mode::Radial,
            definitions::radial(),
            "cc-radial-blur",
            "CC Radial Blur",
        ),
        (
            Mode::Fast,
            definitions::radial_fast(),
            "cc-radial-fast-blur",
            "CC Radial Fast Blur",
        ),
        (
            Mode::Vector,
            definitions::vector(),
            "cc-vector-blur",
            "CC Vector Blur",
        ),
        (
            Mode::Cross,
            definitions::cross(),
            "cc-cross-blur",
            "CC Cross Blur",
        ),
    ]
    .map(|(mode, b, id, zh)| {
        let (def, names) = b.reference_points().build();
        rust_builtin(
            (Arc::new(Optics { def, mode }), names),
            id,
            zh,
            &[id, "模糊"],
        )
    })
}
/// CC Radial Fast Blur's decay per pixel along a ray, measured in AE 26.2 at
/// a radius of 72 px (a little lower nearer the centre, higher farther out).
fn fast_decay(amount: f64) -> f64 {
    const AMOUNT: [f64; 14] = [
        0., 1., 5., 10., 20., 30., 40., 50., 60., 70., 80., 90., 95., 100.,
    ];
    const KEEP: [f64; 14] = [
        1., 0.3752, 0.2661, 0.2135, 0.1570, 0.1221, 0.0965, 0.0761, 0.0591, 0.0445, 0.0317, 0.0202,
        0.0149, 0.0098,
    ];
    let a = amount.clamp(0., 100.);
    let i = AMOUNT.iter().rposition(|&x| x <= a).unwrap().min(12);
    let t = (a - AMOUNT[i]) / (AMOUNT[i + 1] - AMOUNT[i]);
    // 1 - k interpolates geometrically between the measured amounts.
    1. - KEEP[i] * (KEEP[i + 1] / KEEP[i]).powf(t)
}

impl Optics {
    fn dependency(&self, p: &EffectParams<'_>) -> Option<LayerDependency> {
        match self.mode {
            Mode::Lens => layer_input::dependency(p, 10, false),
            Mode::Vector => layer_input::dependency(p, 5, false),
            _ => None,
        }
    }
    fn radius(&self, v: Params<'_>) -> f64 {
        (match self.mode {
            Mode::Lens => v.f(1) * v.f(5).max(1.) + 1.,
            Mode::Cross => v.f(1).max(v.f(2)) * 3.,
            // Gaussian Blur's AE kernel reaches 7σ.
            Mode::Channel => {
                (1..=4).map(|i| v.f(i)).fold(0., f64::max) * BLURRINESS_TO_SIGMA * 7. + 4.
            }
            Mode::Vector => v.f(2).abs() + v.f(4) + v.f(7) * 2. + 2.,
            _ => v.f(1),
        }) * v.p.scale
    }
}
impl Effect for Optics {
    fn def(&self) -> &EffectDef {
        &self.def
    }
    fn layer_dependencies(&self, p: &EffectParams<'_>) -> Vec<LayerDependency> {
        self.dependency(p).into_iter().collect()
    }
    fn input_roi(&self, p: &EffectParams<'_>, roi: IRect) -> IRect {
        if roi.is_empty() {
            return roi;
        }
        if matches!(self.mode, Mode::Radial | Mode::Fast) {
            let v = Params::new(&self.def, p);
            let amount = v.f(2).abs();
            if amount == 0. {
                return roi;
            }
            let fast = self.mode == Mode::Fast;
            let center = p
                .point(if fast { 1 } else { 4 })
                .map(|pt| pt.map(|x| x * p.scale));
            let [cx, cy] = match center {
                Some(pt) => pt,
                None if !p.layer_bounds.is_empty() => {
                    let layer = image_grid::layer_rect(p);
                    [
                        0.5 * f64::from(layer.x0 + layer.x1),
                        0.5 * f64::from(layer.y0 + layer.y1),
                    ]
                }
                // The default center comes from the complete source in standalone renders.
                None => return IRect::new(-1 << 26, -1 << 26, 1 << 26, 1 << 26),
            };
            let dx = (f64::from(roi.x0) - cx)
                .abs()
                .max((f64::from(roi.x1) - cx).abs());
            let dy = (f64::from(roi.y0) - cy)
                .abs()
                .max((f64::from(roi.y1) - cy).abs());
            if fast {
                // The recursion reads every pixel between the ROI and the centre.
                let c = IRect::new(
                    cx.floor() as i32,
                    cy.floor() as i32,
                    cx.ceil() as i32 + 1,
                    cy.ceil() as i32 + 1,
                );
                return roi.union(&c).inflate(1);
            }
            let travel = if v.popup(1) < 5 {
                amount / 200.
            } else {
                (0.5 * amount.to_radians()).min(2.)
            };
            return roi.inflate((dx.hypot(dy) * travel).ceil() as i32 + 1);
        }
        let v = Params::new(&self.def, p);
        // A half-resolution neighborhood also reads the downsample and reconstruction footprints.
        let padding = if matches!(self.mode, Mode::Lens | Mode::Bilateral | Mode::Smart)
            && v.f(1) * p.scale >= aperture::HALF_RADIUS
        {
            6
        } else {
            2
        };
        roi.inflate(self.radius(v).ceil() as i32 + padding)
    }
    fn output_bounds(&self, p: &EffectParams<'_>, input: IRect) -> IRect {
        let v = Params::new(&self.def, p);
        let grow = match self.mode {
            Mode::Channel => !v.b(5),
            Mode::Cross => !v.b(4),
            Mode::Lens => !v.b(21),
            _ => false,
        };
        if grow && !input.is_empty() {
            // Beyond 4σ the AE kernel is negative: nothing shows outside.
            let reach = match self.mode {
                Mode::Channel => {
                    (1..=4).map(|i| v.f(i)).fold(0., f64::max) * BLURRINESS_TO_SIGMA * 4. * p.scale
                        + 4. * p.scale
                }
                _ => self.radius(v),
            };
            input.inflate(reach.ceil() as i32)
        } else {
            input
        }
    }
    fn render(
        &self,
        ctx: &mut EncodeContext<'_>,
        p: &EffectParams<'_>,
        input: &GpuImage,
        roi: IRect,
    ) -> Result<GpuImage, RenderError> {
        self.encode(ctx, p, input, roi)
    }
}
impl TargetEffect for Optics {
    fn encode(
        &self,
        target: &mut dyn EffectTarget,
        p: &EffectParams<'_>,
        input: &GpuImage,
        roi: IRect,
    ) -> Result<GpuImage, RenderError> {
        if matches!(self.mode, Mode::Radial | Mode::Fast | Mode::Cross) {
            return crate::target::in_texel_space(target, p, input, roi, |target, input, roi| {
                self.encode_mode(target, p, input, roi)
            });
        }
        self.encode_mode(target, p, input, roi)
    }
}

impl Optics {
    fn encode_mode(
        &self,
        target: &mut dyn EffectTarget,
        p: &EffectParams<'_>,
        input: &GpuImage,
        roi: IRect,
    ) -> Result<GpuImage, RenderError> {
        let v = Params::new(&self.def, p);
        let map = self
            .dependency(p)
            .and_then(|d| target.effect_layer(&d))
            .cloned();
        let input = common::premultiplied(target, input)?;
        match self.mode {
            Mode::Lens | Mode::Bilateral | Mode::Smart => {
                aperture::render(target, v, self.mode, &input, map.as_ref(), roi)
            }
            Mode::Vector => {
                if v.f(2) == 0. {
                    return Ok(input);
                }
                let map = map.as_ref().unwrap_or(&input);
                let sigma = v.f(7) * p.scale * 0.4;
                let smooth =
                    blur::plan_gaussian(map.rect, [sigma; 2], blur::Edge::Repeat, map.rect)
                        .encode(target, map)?;
                shader!("vector").dispatch(
                    target,
                    v,
                    roi,
                    &input,
                    [Some(&smooth), None, None],
                    [0, 0],
                )
            }
            Mode::Channel => channels::render(target, v, &input, roi),
            Mode::Cross => {
                let mut axes = Vec::with_capacity(2);
                for (id, axis) in [(1, [1., 0.]), (2, [0., 1.])] {
                    let sigma = (v.f(id) * p.scale * BLURRINESS_TO_SIGMA) as f32;
                    let edge = f32::from(v.b(4));
                    let image = if sigma <= 0. {
                        input.clone()
                    } else {
                        dispatch(
                            target,
                            "directional",
                            &input,
                            &input,
                            roi,
                            &[[axis[0], axis[1], sigma, edge]],
                            p.float,
                        )?
                    };
                    axes.push(image);
                }
                shader!("cross").dispatch(
                    target,
                    v,
                    roi,
                    &input,
                    [Some(&axes[0]), Some(&axes[1]), None],
                    [0, 0],
                )
            }
            Mode::Fast => {
                let center = p
                    .point(1)
                    .map(|pt| pt.map(|x| x * p.scale))
                    .unwrap_or_else(|| {
                        let r = if p.layer_bounds.is_empty() {
                            input.rect
                        } else {
                            image_grid::layer_rect(p)
                        };
                        [f64::from(r.x0 + r.x1) * 0.5, f64::from(r.y0 + r.y1) * 0.5]
                    });
                let amount = v.f(2);
                if amount <= 0. {
                    return Ok(input);
                }
                let k = fast_decay(amount);
                // The farthest ROI corner from the centre bounds the steps.
                let reach = [roi.x0, roi.x1]
                    .iter()
                    .flat_map(|&x| [roi.y0, roi.y1].map(|y| (x, y)))
                    .map(|(x, y)| (f64::from(x) - center[0]).hypot(f64::from(y) - center[1]))
                    .fold(1., f64::max);
                let region = input.rect.union(&roi);
                let mut steps = vec![1.];
                while steps.last().unwrap() * 2. <= reach
                    && k.powf(steps.last().unwrap() * 2.) > 1e-5
                {
                    steps.push(steps.last().unwrap() * 2.);
                }
                let zoom = v.popup(3);
                let args = |s: f64, i: usize, role: f32| {
                    [
                        [
                            center[0] as f32,
                            center[1] as f32,
                            s as f32,
                            k.powf(s) as f32,
                        ],
                        [
                            zoom as f32,
                            f32::from(u8::from(i == 0)),
                            f32::from(u8::from(i + 1 == steps.len())),
                            k as f32,
                        ],
                        [role, 0., 0., 0.],
                    ]
                };
                // Intermediate images hold 1 - colour (Darkest) or partial
                // sums: not clamped as premultiplied colour.
                let mut sums = input.clone();
                let mut peaks = input.clone();
                for (i, &s) in steps.iter().enumerate() {
                    let last = i + 1 == steps.len() && zoom == 1;
                    let rect = if last { roi } else { region };
                    if zoom != 1 {
                        peaks = dispatch(
                            target,
                            "radial_fast",
                            &peaks,
                            &sums,
                            region,
                            &args(s, i, 1.),
                            true,
                        )?;
                    }
                    sums = dispatch(
                        target,
                        "radial_fast",
                        &sums,
                        &input,
                        rect,
                        &args(s, i, 0.),
                        p.float || !last,
                    )?;
                }
                let image = if zoom == 1 {
                    sums
                } else {
                    let i = steps.len() - 1;
                    dispatch(
                        target,
                        "radial_fast",
                        &peaks,
                        &sums,
                        roi,
                        &args(steps[i], i, 2.),
                        p.float,
                    )?
                };
                Ok(image)
            }
            Mode::Radial => {
                let fast = false;
                let center_id = if fast { 1 } else { 4 };
                let center = p
                    .point(center_id)
                    .map(|pt| pt.map(|x| (x * p.scale) as f32))
                    .unwrap_or_else(|| {
                        let r = if p.layer_bounds.is_empty() {
                            input.rect
                        } else {
                            image_grid::layer_rect(p)
                        };
                        [(r.x0 + r.x1) as f32 * 0.5, (r.y0 + r.y1) as f32 * 0.5]
                    });
                let amount = v.f(2) as f32;
                if amount == 0. {
                    return Ok(input);
                }
                let kind = if fast { 1 } else { v.popup(1) };
                let zoom = u32::from(kind < 5) + 1;
                let quality = if fast { 0.35 } else { v.f(3) as f32 * 0.01 };
                dispatch(
                    target,
                    "radial",
                    &input,
                    &input,
                    roi,
                    &[
                        [center[0], center[1], amount, zoom as f32],
                        [1., 0., quality, kind as f32],
                        [if fast { v.popup(3) as f32 } else { 1. }, 0., 0., 0.],
                    ],
                    p.float,
                )
            }
        }
    }
}
