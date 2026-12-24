//! PS Arbitrary Map: every level of a channel becomes another by a table of 256, as
//! Photoshop's map files (`.amp`) have them, turned by the Phase.

use std::sync::Arc;

use bae_gpu::wgpu;
use bae_model::{EffectDef, ParamKind, Value};
use bae_render::{Effect, EffectParams, EncodeContext, GpuImage, IRect, RenderError};

use super::curve_settings::CurveSettings;
use crate::effects::image_grid;
use crate::gpu::{self, Resource, UniformWriter};
use crate::params::Params;
use crate::{Builtin, EffectTarget, TargetEffect, catalog::DefBuilder, drawn, rust_builtin};

const LABEL: &str = "bae.effects.arbitrary-map";
const SOURCE: &str = bae_gpu::wgsl!("arbitrary_map.wgsl");
/// Five tables, for all three colours, red, green, blue and alpha.
const MAPS: usize = 5 * 256;
const HEAD: usize = 64;
/// The maps, as Curves keeps them ([`CurveSettings`]). After Effects has no parameter for
/// them: they are the effect's own data.
pub const MAP_PARAM: u32 = 3;

pub(crate) fn prewarm(rt: &gpu::Runtime, format: wgpu::TextureFormat) -> Result<(), RenderError> {
    kernel(rt, format).map(|_| ())
}

fn kernel(rt: &gpu::Runtime, format: wgpu::TextureFormat) -> Result<Arc<gpu::Kernel>, RenderError> {
    image_grid::kernel_with_inputs(rt, format, LABEL, SOURCE, (HEAD + MAPS) as u32, 1)
}

pub(crate) fn builtin() -> Builtin {
    let mut b = DefBuilder::new(
        "ADBE PS Arbitrary Map",
        "PS Arbitrary Map",
        "Color Correction",
    );
    b.push(
        1,
        "Phase",
        "相位",
        ParamKind::Angle,
        Some(Value::Float(0.0)),
    );
    let mut b = b.checkbox(
        2,
        "Apply Phase Map To Alpha",
        "应用相位映射到 Alpha 通道",
        false,
    );
    b.push(MAP_PARAM, "Map", "映射", ParamKind::ArbitraryData, None);
    let (mut def, names) = b.static_param().build();
    def.params.last_mut().unwrap().match_name = None;
    rust_builtin(
        (Arc::new(ArbitraryMap { def }), names),
        "ps-arbitrary-map",
        "PS 任意映射",
        &["amp", "lookup", "映射", "查找表"],
    )
}

struct ArbitraryMap {
    def: EffectDef,
}

impl Effect for ArbitraryMap {
    fn def(&self) -> &EffectDef {
        &self.def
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

impl TargetEffect for ArbitraryMap {
    fn encode(
        &self,
        target: &mut dyn EffectTarget,
        p: &EffectParams<'_>,
        input: &GpuImage,
        roi: IRect,
    ) -> Result<GpuImage, RenderError> {
        if roi.is_empty() {
            return Ok(input.clone());
        }
        let v = Params::new(&self.def, p);
        let maps = CurveSettings::from_value(v.value(MAP_PARAM)).to_amp();
        let shift = (v.f(1) * 256.0 / 360.0).round().rem_euclid(256.0) as u32;
        let rt = gpu::runtime(target.gpu());
        let kernel = kernel(&rt, target.format())?;
        let grid = image_grid::grid_scale(p, input);
        let out = drawn::output(target, &kernel, image_grid::pixel_rect(roi, grid), grid)?;
        let mut u = UniformWriter::with_size(HEAD + MAPS);
        image_grid::image_coords(&mut u, 0, input, grid);
        u.i32s(32, &image_grid::rect4(roi))
            .u32(48, shift)
            .u32(52, u32::from(v.b(2)))
            .u32(56, p.store() as u32);
        u.bytes[HEAD..].copy_from_slice(&maps);
        let offset = gpu::push_uniform(&rt, &u);
        let resources = [
            Resource::Uniform,
            Resource::View(&input.view),
            Resource::View(&out.view),
        ];
        drawn::run(target, &kernel, &resources, offset, &out, roi.size());
        Ok(out)
    }
}
