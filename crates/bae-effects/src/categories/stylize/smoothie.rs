//! CC Mr. Smoothie: the brightness of a flow layer picks colors from between two
//! points of the layer.
use std::sync::Arc;

use bae_gpu::wgpu;
use bae_model::{EffectDef, ParamKind, Value};
use bae_render::effect::LayerDependency;
use bae_render::{Effect, EffectParams, EncodeContext, GpuImage, IRect, RenderError};

use crate::catalog::DefBuilder;
use crate::effects::{cc_map, image_grid, layer_input};
use crate::gpu::{self, Kernel, Resource, Runtime, UniformWriter};
use crate::{Builtin, EffectTarget, TargetEffect, params::Params, rust_builtin};

const BYTES: u32 = 112;
const LABEL: &str = "bae.effects.cc-mr-smoothie";
/// Colors in the table.
const ENTRIES: u32 = 257;

fn kernel(
    rt: &Runtime,
    format: wgpu::TextureFormat,
    entry: &'static str,
) -> Result<Arc<Kernel>, RenderError> {
    let source = [bae_gpu::wgsl!("smoothie.wgsl")];
    image_grid::kernel_at(rt, format, LABEL, &source, entry, BYTES, 3)
}

pub(super) fn prewarm(rt: &Runtime, format: wgpu::TextureFormat) -> Result<(), RenderError> {
    kernel(rt, format, "table")?;
    kernel(rt, format, "main")?;
    cc_map::prewarm(rt)
}

struct Smoothie(EffectDef);

impl Effect for Smoothie {
    fn def(&self) -> &EffectDef {
        &self.0
    }

    fn input_roi(&self, p: &EffectParams<'_>, roi: IRect) -> IRect {
        if roi.is_empty() {
            return roi;
        }
        roi.union(&image_grid::layer_rect(p))
    }

    fn layer_dependencies(&self, p: &EffectParams<'_>) -> Vec<LayerDependency> {
        layer_input::dependency(p, 1, true).into_iter().collect()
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

impl TargetEffect for Smoothie {
    fn encode(
        &self,
        target: &mut dyn EffectTarget,
        p: &EffectParams<'_>,
        input: &GpuImage,
        roi: IRect,
    ) -> Result<GpuImage, RenderError> {
        let flow = layer_input::dependency(p, 1, true).and_then(|dep| {
            target.effect_layer(&dep).cloned().or_else(|| {
                (p.layer_bounds.is_empty() && p.value(1).is_none()).then(|| input.clone())
            })
        });
        let Some(flow) = flow.filter(|_| !roi.is_empty()) else {
            return Ok(input.clone());
        };
        let v = Params::new(&self.0, p);
        let property = cc_map::Property {
            index: v.popup(2) as u32,
            surface: false,
            whole: false,
        };
        let flow = cc_map::cc_map(target, p, input, &flow, property, v.f(3))?;
        let grid = image_grid::grid_scale(p, input);
        let layer = cc_map::layer_rect(p, input);
        let mut u = UniformWriter::with_size(BYTES as usize);
        image_grid::image_coords(&mut u, 0, input, grid);
        image_grid::image_coords(&mut u, 32, &flow, grid);
        let texels = grid / input.pixel_scale;
        let corner = [input.rect.x0, input.rect.y0].map(|v| f64::from(v) / grid);
        let origin = [f64::from(layer.x0), f64::from(layer.y0)];
        for (id, at) in [(4, 80), (5, 88)] {
            let point = self
                .0
                .param(id)
                .and_then(|param| v.render_point(param, origin, layer.size().map(f64::from)));
            let point = point.unwrap_or_default();
            u.f32s(
                at,
                &[0, 1].map(|k| ((point[k] - corner[k]) * texels) as f32),
            );
        }
        let phase = (v.f(6) / 360. * 256.).rem_euclid(f64::from(ENTRIES));
        u.i32s(64, &image_grid::rect4(roi))
            .f32(96, phase as f32)
            .u32(100, v.popup(7) as u32)
            .u32(104, p.store() as u32);

        let colors = target.allocate(IRect::from_size(ENTRIES, 1), 1.)?;
        let out = target.allocate(image_grid::pixel_rect(roi, grid), grid)?;
        let rt = gpu::runtime(target.gpu());
        // (While the table is made, any other texture stands in for it.)
        for (entry, table, into, size) in [
            ("table", &flow, &colors, [ENTRIES, 1]),
            ("main", &colors, &out, roi.size()),
        ] {
            let kernel = kernel(&rt, target.format(), entry)?;
            let offset = gpu::push_uniform(&rt, &u);
            let group = rt.bind_group(
                &kernel,
                &[
                    Resource::Uniform,
                    Resource::View(&input.view),
                    Resource::View(&flow.view),
                    Resource::View(&table.view),
                    Resource::View(&into.view),
                ],
            );
            gpu::dispatch(target.compute_pass(), &kernel, &group, &[offset], size);
        }
        Ok(out)
    }
}

pub(super) fn cc_mr_smoothie() -> Builtin {
    let mut b = DefBuilder::new("CC Mr. Smoothie", "CC Mr. Smoothie", "Stylize");
    b = b.layer(1, "Flow Layer", "Flow Layer").layer_stage(1);
    b = b.popup(
        2,
        "Property",
        "Property",
        5,
        &[
            "Red",
            "Green",
            "Blue",
            "Alpha",
            "Luminance",
            "Lightness",
            "Hue",
            "Saturation",
        ],
    );
    b = b.slider(
        3,
        "Smoothness",
        "Smoothness",
        4.0,
        [0.0, 511.0],
        [0.0, 511.0],
        2,
        "none",
    );
    b.push(
        4,
        "Sample A",
        "Sample A",
        ParamKind::Point,
        Some(Value::Vec2([160.0, 90.0])),
    );
    b.push(
        5,
        "Sample B",
        "Sample B",
        ParamKind::Point,
        Some(Value::Vec2([480.0, 270.0])),
    );
    b.push(
        6,
        "Phase",
        "Phase",
        ParamKind::Angle,
        Some(Value::Float(0.0)),
    );
    b = b.popup(
        7,
        "Color Loop",
        "Color Loop",
        1,
        &["AB", "BA", "ABA", "BAB"],
    );
    let (def, labels) = b.reference_points().build();
    rust_builtin(
        (Arc::new(Smoothie(def)), labels),
        "cc-mr-smoothie",
        "CC Mr. Smoothie",
        &["CC Mr. Smoothie", "风格化"],
    )
}
