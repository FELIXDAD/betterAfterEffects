pub(crate) mod definitions;
use crate::effects::{blur::checked, image_grid, layer_input, sampled::Shader, spatial::dispatch};
use crate::ink::Area;
use crate::{Builtin, EffectTarget, TargetEffect, params::Params, rust_builtin};
use crate::{blur, common};
use bae_model::EffectDef;
use bae_render::{
    Effect, EffectParams, EncodeContext, GpuImage, IRect, RenderEffect, RenderError,
    effect::LayerDependency,
};
use glam::DVec2;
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
            source: const {
                &[
                    crate::wgsl!("../../../effects/sampled.wgsl"),
                    crate::wgsl!(concat!($name, ".wgsl")),
                ]
            },
        }
    };
}
mod aperture;
mod channels;
mod lens;
mod outline;
mod radial_fast;
mod vector;

pub(crate) fn prewarm(
    rt: &crate::gpu::Runtime,
    format: bae_gpu::wgpu::TextureFormat,
) -> Result<(), RenderError> {
    for shader in [
        shader!("bilateral"),
        shader!("cross"),
        shader!("cover"),
        shader!("channels"),
    ] {
        shader.kernel(rt, format)?;
    }
    lens::prewarm(rt, format)?;
    radial_fast::prewarm(rt, format)?;
    vector::prewarm(rt, format)?;
    Ok(())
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
/// CC Cross Blur blurs with AE's own blur (AE 26.2.1, asked by a plug-in of our own):
/// three boxes over each other, that reach this part of the Radius to each side.
const CROSS_BOX: f64 = 2.71;

/// How far around Channel Blur reads, in render pixels: its colours read the blurred alpha.
fn channel_reach(v: Params<'_>) -> f64 {
    let color = (1..=3).map(|i| v.f(i)).fold(0., f64::max);
    f64::from(
        [color, v.f(4)]
            .map(|r| channels::reach(r.max(0.) * v.p.scale))
            .iter()
            .sum::<i32>()
            + 4,
    )
}

/// How far its boxes reach across and down, in render pixels.
fn cross_boxes(v: Params<'_>) -> [f64; 2] {
    [1, 2].map(|id| v.f(id).max(0.) * v.p.scale / CROSS_BOX)
}

/// Where they would not reach the next pixel: how much that counts to the pixel itself,
/// at a Radius below [`CROSS_BOX`].
fn near(radius: f64) -> f64 {
    #[rustfmt::skip]
    const TENTHS: [u8; 28] = [
        1, 13, 27, 42, 57, 71, 84, 97, 108, 119, 129, 137, 145, 153,
        159, 166, 171, 176, 181, 185, 189, 193, 196, 199, 202, 205, 207, 210,
    ];
    let at = radius * 10.;
    let [low, high] = [0, 1].map(|next| f64::from(TENTHS[(at as usize + next).min(27)]));
    (low + (high - low) * at.fract()) / 255.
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
        if self.mode == Mode::Cross {
            let [x, y] = blur::box_reach(cross_boxes(v), 3);
            return f64::from(x.max(y).max(5));
        }
        (match self.mode {
            // The colours read the blurred alpha.
            Mode::Channel => return channel_reach(v),
            Mode::Vector => v.f(2).abs() + 4.,
            _ => v.f(1),
        }) * v.p.scale
    }
    /// How far around a pixel its colour comes from.
    fn margin(&self, v: Params<'_>) -> i32 {
        if self.mode == Mode::Lens {
            return lens::margin(v);
        }
        // A half-resolution neighborhood also reads the downsample and reconstruction footprints.
        let padding = if matches!(self.mode, Mode::Bilateral | Mode::Smart)
            && v.f(1) * v.p.scale >= aperture::HALF_RADIUS
        {
            6
        } else {
            2
        };
        self.radius(v).ceil() as i32 + padding
    }
    /// Whether what is beyond the edges is as they are.
    fn repeats(&self, v: Params<'_>) -> bool {
        match self.mode {
            Mode::Channel => v.b(5),
            Mode::Cross => v.b(4),
            Mode::Lens => v.b(21),
            _ => true,
        }
    }
    /// The point a radial blur goes around, or away from. `None`: the middle of its input,
    /// all of which it has to see for that.
    fn center(&self, p: &EffectParams<'_>) -> Option<[f64; 2]> {
        let point = p.point(if self.mode == Mode::Fast { 1 } else { 4 });
        let layer = image_grid::layer_rect(p);
        (point.map(|pt| pt.map(|x| x * p.scale))).or_else(|| {
            let middle = [layer.x0 + layer.x1, layer.y0 + layer.y1];
            (!p.layer_bounds.is_empty()).then(|| middle.map(|v| 0.5 * f64::from(v)))
        })
    }
}
impl Effect for Optics {
    fn def(&self) -> &EffectDef {
        &self.def
    }
    fn keeps_opaque(&self, _: &RenderEffect) -> bool {
        matches!(self.mode, Mode::Bilateral | Mode::Smart)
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
            let Some([cx, cy]) = self.center(p) else {
                return IRect::new(-1 << 26, -1 << 26, 1 << 26, 1 << 26);
            };
            let dx = (f64::from(roi.x0) - cx)
                .abs()
                .max((f64::from(roi.x1) - cx).abs());
            let dy = (f64::from(roi.y0) - cy)
                .abs()
                .max((f64::from(roi.y1) - cy).abs());
            if self.mode == Mode::Fast {
                // The recursion reads every pixel between the ROI and the centre.
                let c = IRect::new(
                    cx.floor() as i32,
                    cy.floor() as i32,
                    cx.ceil() as i32 + 1,
                    cy.ceil() as i32 + 1,
                );
                return roi.union(&c).inflate(1);
            }
            let travel = match v.popup(1) {
                ..5 => amount / 200.,
                // Half a turn at 100, to one side or centered.
                kind => {
                    let turn = amount * 0.01 * std::f64::consts::PI;
                    (if kind == 6 { 0.5 * turn } else { turn }).min(2.)
                }
            };
            return roi.inflate((dx.hypot(dy) * travel).ceil() as i32 + 1);
        }
        let v = Params::new(&self.def, p);
        if self.mode == Mode::Vector && !p.layer_bounds.is_empty() {
            // It is its own map, by default: all of the layer.
            return roi.union(&image_grid::layer_rect(p));
        }
        roi.inflate(self.margin(v))
    }
    fn ink_output(&self, p: &EffectParams<'_>, ink: IRect) -> Option<IRect> {
        let v = Params::new(&self.def, p);
        match self.mode {
            _ if self.dependency(p).is_some() => None,
            Mode::Lens | Mode::Channel if !self.repeats(v) => Some(ink.inflate(self.margin(v))),
            // Away from the centre, which it keeps in the layer, as far as there is anything.
            Mode::Fast if !p.layer_bounds.is_empty() => {
                let center = DVec2::from(self.center(p)?);
                let layer = image_grid::layer_rect(p);
                let first = DVec2::new(layer.x0.into(), layer.y0.into());
                let last = DVec2::new((layer.x1 - 1).into(), (layer.y1 - 1).into());
                let center = center.min(last).max(first);
                let rays = Area::of(ink.inflate(2)).scaled(center, [1.0, f64::from(1 << 20)]);
                Some(rays.pixels())
            }
            _ => None,
        }
    }
    fn repeats_edges(&self, instance: &bae_render::RenderEffect) -> bool {
        match self.mode {
            Mode::Channel => checked(instance, 5, true),
            Mode::Lens => checked(instance, 21, true),
            _ => false,
        }
    }
    fn ink_in_room(&self, p: &EffectParams<'_>, ink: IRect, all: IRect) -> Option<IRect> {
        let v = Params::new(&self.def, p);
        // (The lens repeats the layer's edges, whatever it gets.)
        let repeats = match self.mode {
            Mode::Lens => all == image_grid::layer_rect(p) && self.dependency(p).is_none(),
            mode => mode == Mode::Channel,
        };
        repeats.then(|| ink.inflate(self.margin(v)).intersect(&all))
    }
    fn output_bounds(&self, p: &EffectParams<'_>, input: IRect) -> IRect {
        let v = Params::new(&self.def, p);
        if !self.repeats(v) && !input.is_empty() {
            // Beyond 4σ the AE kernel is negative: nothing shows outside.
            let reach = match self.mode {
                Mode::Lens => f64::from(lens::margin(v)),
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
        if matches!(
            self.mode,
            Mode::Radial | Mode::Fast | Mode::Cross | Mode::Channel
        ) {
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
        if self.mode == Mode::Channel {
            return channels::render(target, v, input, roi);
        }
        let input = common::premultiplied(target, input)?;
        match self.mode {
            Mode::Lens => lens::render(target, v, &input, map.as_ref(), roi),
            Mode::Bilateral | Mode::Smart => aperture::render(target, v, self.mode, &input, roi),
            Mode::Vector => {
                if v.f(2) == 0. {
                    return Ok(input);
                }
                vector::render(target, v, &input, map.as_ref().unwrap_or(&input), roi)
            }
            Mode::Channel => unreachable!("drawn above"),
            Mode::Cross => {
                let repeat = v.b(4);
                let mut axes = Vec::with_capacity(2);
                for (r, axis) in cross_boxes(v).into_iter().zip([[1., 0.], [0., 1.]]) {
                    let image = if r <= 0. {
                        input.clone()
                    } else if r < 1. {
                        let sigma = (-0.5 / near(r * CROSS_BOX).ln()).sqrt() as f32;
                        let args = [axis[0], axis[1], sigma, f32::from(repeat)];
                        let step = p.step();
                        dispatch(target, "directional", &input, &input, roi, &[args], step)?
                    } else {
                        let along = axis.map(|on| f64::from(on) * r);
                        let edge = if repeat {
                            blur::Edge::Repeat
                        } else {
                            blur::Edge::Transparent
                        };
                        blur::plan_box(input.rect, along, 3, edge, roi).encode(target, &input)?
                    };
                    axes.push(image);
                }
                shader!("cross").dispatch_last(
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
                if v.f(2) <= 0. {
                    return Ok(input);
                }
                let layer = if p.layer_bounds.is_empty() {
                    input.rect
                } else {
                    image_grid::layer_rect(p)
                };
                radial_fast::render(target, v, &input, roi, layer, center)
            }
            Mode::Radial => {
                let center = p
                    .point(4)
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
                let kind = v.popup(1);
                let zoom = u32::from(kind < 5) + 1;
                dispatch(
                    target,
                    "cc_radial",
                    &input,
                    &input,
                    roi,
                    &[
                        [center[0], center[1], amount, zoom as f32],
                        [1., 0., v.f(3) as f32 * 0.01, kind as f32],
                    ],
                    p.store(),
                )
            }
        }
    }
}
