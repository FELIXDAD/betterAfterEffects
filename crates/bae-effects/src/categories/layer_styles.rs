//! Photoshop shading of a layer's alpha silhouette.
mod edge;
mod native;
mod outline;
mod photoshop;

use crate::{Registry, gpu};
use bae_gpu::wgpu;
use bae_render::RenderError;

pub(crate) fn register(r: &mut Registry) {
    r.native(prewarm, photoshop::entries());
    r.native(prewarm, [native::builtin()]);
}

fn prewarm(rt: &gpu::Runtime, format: wgpu::TextureFormat) -> Result<(), RenderError> {
    edge::SHADER.kernel(rt, format)?;
    for entry in [
        native::Entry::Main,
        native::Entry::Plain,
        native::Entry::Light,
    ] {
        native::stack_kernel(rt, format, entry)?;
    }
    if rt.writes_r16f && format == wgpu::TextureFormat::Rgba16Float {
        crate::blur::prewarm_coverage(rt)?;
    }
    native::SHADER.kernel_at(rt, format, "raw_values")?;
    Ok(())
}
