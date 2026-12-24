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
    // Windows' compiler takes half a minute for each of these: a package's are
    // compiled side by side.
    r.prewarm
        .extend([warm::<1>, warm::<3>, warm::<4>] as [crate::Prewarm; 3]);
}

fn warm<const ENTRY: usize>(
    rt: &gpu::Runtime,
    format: wgpu::TextureFormat,
) -> Result<(), RenderError> {
    native::stack_kernel(rt, format, native::Entry::ALL[ENTRY]).map(drop)
}

fn prewarm(rt: &gpu::Runtime, format: wgpu::TextureFormat) -> Result<(), RenderError> {
    edge::SHADER.kernel(rt, format)?;
    for entry in native::Entry::ALL {
        native::stack_kernel(rt, format, entry)?;
    }
    if rt.writes_r16f && format == wgpu::TextureFormat::Rgba16Float {
        crate::blur::prewarm_coverage(rt)?;
    } else {
        crate::blur::prewarm_smooth(rt, format)?;
    }
    native::SHADER.kernel_at(rt, format, "raw_values")?;
    native::SHADER.kernel_at(rt, format, "corners")?;
    Ok(())
}
