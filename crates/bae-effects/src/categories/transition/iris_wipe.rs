//! AE's Iris Wipe (`ADBE IRIS_WIPE`, Transition), measured in AE 26.2.1: a
//! polygon around Iris Center is gone. Iris Points counts its outer and inner
//! corners together, so 6, as it starts, is a triangle; without an inner radius
//! the inner ones are in the middle of its sides. Unfeathered it is the picture
//! of a mask of that shape, whether on the layer or beside it.
//!
//! Feather is not the masks': below 5.5 it is that of AE's old keys
//! ([`blur::plan_feather`]) over half of Feather and one pixel more, above three
//! boxes of 1 + 0.37 × Feather go over each other.

use std::sync::Arc;

use bae_gpu::wgpu;
use bae_model::{EffectDef, ParamKind, Value};
use bae_render::{Effect, EffectParams, EncodeContext, GpuImage, IRect, RenderError};
use glam::DVec2;

use crate::blur::{self, Edge};
use crate::catalog::DefBuilder;
use crate::common::{STORED, premultiplied};
use crate::effects::image_grid;
use crate::gpu::{self, Binding, Kernel, KernelKey, KernelSource, Resource, UniformWriter};
use crate::params::Params;
use crate::target::{EffectTarget, TargetEffect, in_texel_space};
use crate::{Builtin, rust_builtin};

const LABEL: &str = "bae.effects.iris_wipe";
const CORNERS: usize = 32;
const CORNERS_AT: usize = 80;
const UNIFORM_SIZE: usize = CORNERS_AT + 8 * CORNERS;
/// Beyond any picture, and far from the ends of an i32.
const FAR: DVec2 = DVec2::splat(1e6);
/// From this Feather on it is boxes.
const BOXES: f64 = 5.5;

pub(super) fn builtin() -> Builtin {
    let mut b = DefBuilder::new("ADBE IRIS_WIPE", "Iris Wipe", "Transition");
    let center = Some(Value::Vec2([0.5; 2]));
    b.push(1, "Iris Center", "光圈中心", ParamKind::Point, center);
    b.relative_last();
    let points = [6.0, CORNERS as f64];
    let radius = [0.0, 2000.0];
    let shown = [0.0, 640.0];
    let mut b = b
        .slider(2, "Iris Points", "点光圈", 6.0, points, points, 0, "none")
        .slider(3, "Outer Radius", "外径", 0.0, radius, shown, 1, "none")
        .checkbox(4, "Use Inner Radius", "使用内径", false)
        .slider(5, "Inner Radius", "内径", 0.0, radius, shown, 1, "none");
    let still = Some(Value::Float(0.0));
    b.push(6, "Rotation", "旋转", ParamKind::Angle, still);
    let (def, names) = b
        .slider(
            7,
            "Feather",
            "羽化",
            0.0,
            [0.0, 1000.0],
            [0.0, 100.0],
            1,
            "none",
        )
        .build();
    rust_builtin(
        (Arc::new(IrisWipe { def }), names),
        "iris-wipe",
        "光圈擦除",
        &["光圈", "iris"],
    )
}

struct IrisWipe {
    def: EffectDef,
}

/// The polygon in render pixels.
struct Iris {
    center: DVec2,
    /// From the centre, around.
    corners: Vec<DVec2>,
}

impl Iris {
    fn new(p: Params<'_>, def: &EffectDef, layer: IRect) -> Self {
        let scale = p.p.scale;
        let origin = [layer.x0, layer.y0].map(f64::from);
        let center = def
            .param(1)
            .and_then(|c| p.render_point(c, origin, layer.size().map(f64::from)))
            .unwrap_or_default();
        // As many outer corners as inner ones.
        let count = (p.f(2).clamp(6.0, CORNERS as f64) / 2.0).floor();
        let outer = p.f(3).max(0.0) * scale;
        let half = std::f64::consts::PI / count;
        let inner = if p.b(4) {
            p.f(5).max(0.0) * scale
        } else {
            outer * half.cos()
        };
        let up = p.f(6).to_radians() - std::f64::consts::FRAC_PI_2;
        let corners = (0..2 * count as u32).map(|i| {
            let radius = if i % 2 == 0 { outer } else { inner };
            radius * DVec2::from_angle(up + f64::from(i) * half)
        });
        Self {
            center: DVec2::from(center),
            corners: corners.collect(),
        }
    }

    /// The pixels it touches.
    fn bounds(&self) -> IRect {
        let first = (self.center, self.center);
        let (min, max) = self.corners.iter().fold(first, |(min, max), c| {
            let c = self.center + *c;
            (min.min(c), max.max(c))
        });
        let [min, max] = [min.floor(), max.ceil()].map(|v| v.clamp(-FAR, FAR).as_ivec2());
        IRect::new(min.x, min.y, max.x, max.y)
    }

    /// Within what distance of the centre it is all there, and how far it goes.
    fn sure(&self) -> [f64; 2] {
        let next = self.corners.iter().cycle().skip(1);
        let sides = self.corners.iter().zip(next).map(|(a, b)| {
            let side = *b - *a;
            let at = -a.dot(side) / side.length_squared().max(1e-12);
            (*a + side * at.clamp(0.0, 1.0)).length()
        });
        let far = self.corners.iter().map(|c| c.length());
        [sides.fold(f64::MAX, f64::min), far.fold(0.0, f64::max)]
    }
}

impl Effect for IrisWipe {
    fn def(&self) -> &EffectDef {
        &self.def
    }

    fn render(
        &self,
        ctx: &mut EncodeContext<'_>,
        params: &EffectParams<'_>,
        input: &GpuImage,
        roi: IRect,
    ) -> Result<GpuImage, RenderError> {
        self.encode(ctx, params, input, roi)
    }
}

impl TargetEffect for IrisWipe {
    fn encode(
        &self,
        target: &mut dyn EffectTarget,
        params: &EffectParams<'_>,
        input: &GpuImage,
        roi: IRect,
    ) -> Result<GpuImage, RenderError> {
        in_texel_space(target, params, input, roi, |target, input, roi| {
            self.encode_texels(target, params, input, roi)
        })
    }
}

impl IrisWipe {
    fn encode_texels(
        &self,
        target: &mut dyn EffectTarget,
        params: &EffectParams<'_>,
        input: &GpuImage,
        roi: IRect,
    ) -> Result<GpuImage, RenderError> {
        let p = Params::new(&self.def, params);
        if roi.is_empty() || p.f(3) <= 0.0 {
            return Ok(input.clone());
        }
        let layer = if params.layer_bounds.is_empty() {
            input.rect
        } else {
            image_grid::layer_rect(params)
        };
        let iris = Iris::new(p, &self.def, layer);
        let feather = p.f(7).max(0.0) * params.scale;
        let input = premultiplied(target, input)?;
        let rt = gpu::runtime(target.gpu());
        let draw = |target: &mut dyn EffectTarget,
                    entry: &'static str,
                    mask: &GpuImage,
                    rect: IRect|
         -> Result<GpuImage, RenderError> {
            let out = target.allocate(rect, input.pixel_scale)?;
            let mut u = UniformWriter::with_size(UNIFORM_SIZE);
            u.i32s(0, &image_grid::rect4(input.rect))
                .i32s(16, &image_grid::rect4(mask.rect))
                .i32s(32, &image_grid::rect4(rect))
                .f32s(48, &iris.center.to_array().map(|v| v as f32))
                .f32s(56, &iris.sure().map(|v| v as f32))
                .u32(64, iris.corners.len() as u32)
                .u32(68, params.store() as u32);
            for (i, c) in iris.corners.iter().enumerate() {
                u.f32s(CORNERS_AT + 8 * i, &c.to_array().map(|v| v as f32));
            }
            let kernel = kernel(&rt, target.format(), entry)?;
            let offset = gpu::push_uniform(&rt, &u);
            let group = rt.bind_group(
                &kernel,
                &[
                    Resource::Uniform,
                    Resource::View(&input.view),
                    Resource::View(&mask.view),
                    Resource::View(&out.view),
                ],
            );
            let pass = target.compute_pass();
            gpu::dispatch(pass, &kernel, &group, &[offset], rect.size());
            Ok(out)
        };
        if feather == 0.0 {
            return draw(target, "hard", &input, roi);
        }
        // (Half of a box, without the pixel in its middle.)
        let boxes = [0.185 * feather; 2];
        let plan = |around: IRect, out: IRect| match feather < BOXES {
            true => blur::plan_feather(around, feather / 2.0 + 1.0, out),
            false => blur::plan_box(around, boxes, 3, Edge::Transparent, out),
        };
        // The polygon goes on beside the layer, and into its feather; nothing
        // is gone farther out.
        let bounds = iris.bounds();
        let part = plan(bounds, bounds).read.intersect(&roi);
        if part.is_empty() {
            return Ok(input);
        }
        let around = plan(part, part).read;
        let shape = draw(target, "shape", &input, around)?;
        let mask = plan(around, part).encode(target, &shape)?;
        draw(target, "wipe", &mask, roi)
    }
}

fn kernel(
    rt: &gpu::Runtime,
    format: wgpu::TextureFormat,
    entry: &'static str,
) -> Result<Arc<Kernel>, RenderError> {
    let key = KernelKey {
        owner: LABEL.into(),
        entry: entry.into(),
        variant: gpu::format_key(format),
    };
    rt.kernel(&key, || {
        Ok(KernelSource {
            label: LABEL,
            wgsl: [STORED, bae_gpu::wgsl!("iris_wipe.wgsl")]
                .concat()
                .replace("WORKING_FORMAT", blur::format_name(format)?),
            entry,
            bindings: vec![
                (0, Binding::Uniform(UNIFORM_SIZE as u32)),
                (1, Binding::Texture),
                (2, Binding::Texture),
                (3, Binding::Storage(format)),
            ],
            workgroup: [8, 8, 1],
        })
    })
}

pub(super) fn prewarm(rt: &gpu::Runtime, format: wgpu::TextureFormat) -> Result<(), RenderError> {
    for entry in ["hard", "shape", "wipe"] {
        kernel(rt, format, entry)?;
    }
    blur::prewarm(rt, format)
}
