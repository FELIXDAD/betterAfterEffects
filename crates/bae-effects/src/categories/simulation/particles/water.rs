use crate::{EffectTarget, effects::sampled::Shader, gpu, params::Params};
use bae_gpu::wgpu;
use bae_render::{GpuImage, IRect, RenderError};

static FLOW: Shader = Shader {
    label: "bae.effects.foam_flow_map",
    source: &[
        bae_gpu::wgsl!("../../../effects/sampled.wgsl"),
        bae_gpu::wgsl!("foam_flow.wgsl"),
    ],
};
pub(super) fn flow_background(
    target: &mut dyn EffectTarget,
    p: Params<'_>,
    input: &GpuImage,
    map: &GpuImage,
    roi: IRect,
) -> Result<GpuImage, RenderError> {
    FLOW.dispatch(target, p, roi, input, [Some(map)], [0, 0])
}

pub(super) fn prewarm(rt: &gpu::Runtime, format: wgpu::TextureFormat) -> Result<(), RenderError> {
    FLOW.kernel(rt, format).map(|_| ())
}
