pub(crate) mod definitions;
use crate::effects::{image_grid, sampled::Shader};
use crate::{Builtin, EffectTarget, TargetEffect, blur, params::Params, rust_builtin};
use bae_model::{EffectDef, ParamKind, Value};
use bae_render::{
    Effect, EffectParams, EncodeContext, GpuImage, IRect, RenderError, effect::MaskSelect,
};
use std::sync::Arc;

macro_rules! shader {
    ($name:literal) => {
        Shader {
            label: concat!("bae.effects.keying.", $name),
            source: &[
                bae_gpu::wgsl!("../../../effects/sampled.wgsl"),
                include_str!(concat!($name, ".wgsl")),
            ],
        }
    };
}
pub(crate) fn prewarm(
    rt: &crate::gpu::Runtime,
    format: bae_gpu::wgpu::TextureFormat,
) -> Result<(), RenderError> {
    shader!("keylight").kernel(rt, format)?;
    Ok(())
}

struct Keyer {
    def: EffectDef,
}

pub(crate) fn builtin() -> Builtin {
    let (def, names) = definitions::keylight().build();
    rust_builtin(
        (Arc::new(Keyer { def }), names),
        "keylight",
        "Keylight (1.2)",
        &["keylight", "绿幕"],
    )
}

fn mask(p: &EffectParams<'_>, id: u32) -> Option<MaskSelect> {
    match p.value(id) {
        Some(Value::PrimRef(path)) => Some(MaskSelect::One(path.clone())),
        _ => None,
    }
}

mod screen;

impl Effect for Keyer {
    fn def(&self) -> &EffectDef {
        &self.def
    }
    fn mask_dependencies(&self, p: &EffectParams<'_>) -> Vec<MaskSelect> {
        self.def
            .params
            .iter()
            .filter(|d| d.kind == ParamKind::Path)
            .filter_map(|d| mask(p, d.id))
            .collect()
    }
    fn input_roi(&self, p: &EffectParams<'_>, roi: IRect) -> IRect {
        screen::read(Params::new(&self.def, p), roi)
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
// Run the shared blur planner in render-grid texels, then restore layer coordinates.
fn filter(
    target: &mut dyn EffectTarget,
    image: &GpuImage,
    plan: blur::Plan,
) -> Result<GpuImage, RenderError> {
    let grid = image.pixel_scale;
    let mut texels = image.clone();
    texels.rect = image_grid::pixel_rect(image.rect, 1. / grid);
    texels.pixel_scale = 1.;
    let mut out = plan.encode(target, &texels)?;
    out.rect = image_grid::pixel_rect(out.rect, grid);
    out.pixel_scale = grid;
    Ok(out)
}

impl TargetEffect for Keyer {
    fn encode(
        &self,
        target: &mut dyn EffectTarget,
        p: &EffectParams<'_>,
        input: &GpuImage,
        roi: IRect,
    ) -> Result<GpuImage, RenderError> {
        screen::encode(target, Params::new(&self.def, p), input, roi)
    }
}
