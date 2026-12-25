//! Generators with image dependencies, temporal parameters or multiple GPU passes.
mod bucket;
mod burst;
mod definitions;
mod eyedropper;
mod rays;
mod waves;

use crate::effects::{image_grid, layer_input};
use crate::{
    EffectTarget, TargetEffect,
    gpu::{self, Resource, UniformWriter},
    params::Params,
};
use bae_gpu::wgpu;
use bae_model::{EffectDef, Value};
use bae_render::{Effect, EffectParams, EncodeContext, GpuImage, IRect, RenderError};
use bucket::PaintBucket;
use burst::LightBurst;
pub(crate) use definitions::{
    cc_light_burst_2_5, cc_light_rays, eyedropper_fill, paint_bucket, radio_waves,
};
use rays::LightRays;
use waves::RadioWaves;

/// In render pixels. One that is not set is where its default is on the layer.
fn point(v: Params<'_>, id: u32) -> [f32; 2] {
    let layer = image_grid::layer_rect(v.p);
    let (origin, size) = match layer.is_empty() {
        // (Drawn without a layer: one of the size the defaults are for.)
        true => ([0.; 2], [640., 360.].map(|n| n * v.p.scale)),
        false => (
            [layer.x0, layer.y0].map(f64::from),
            layer.size().map(f64::from),
        ),
    };
    let at = (v.def.param(id)).and_then(|param| v.render_point(param, origin, size));
    at.unwrap_or_default().map(|x| x as f32)
}
fn color(v: Params<'_>, id: u32) -> [f32; 4] {
    match v.value(id) {
        Some(Value::Color(c)) => c.map(|x| x as f32),
        _ => [1.; 4],
    }
}

struct Pass {
    label: &'static str,
    shader: bae_gpu::Wgsl,
    bytes: u32,
    /// It reads its first image with `fx_filtered`.
    filtered: bool,
}
impl Pass {
    fn kernel(
        &self,
        rt: &gpu::Runtime,
        format: wgpu::TextureFormat,
    ) -> Result<(std::sync::Arc<gpu::Kernel>, bool), RenderError> {
        let (label, shader, bytes) = (self.label, self.shader, self.bytes);
        if self.filtered {
            return image_grid::kernel_filtered(rt, format, label, shader, bytes);
        }
        Ok((image_grid::kernel(rt, format, label, shader, bytes)?, false))
    }
    fn encode(
        &self,
        target: &mut dyn EffectTarget,
        p: &EffectParams<'_>,
        images: [&GpuImage; 2],
        roi: IRect,
        u: UniformWriter,
    ) -> Result<GpuImage, RenderError> {
        let grid = image_grid::grid_scale(p, images[0]);
        let out = target.allocate(image_grid::pixel_rect(roi, grid), grid)?;
        self.encode_into(target, grid, images, roi, u, &out)?;
        Ok(out)
    }

    fn encode_into(
        &self,
        target: &mut dyn EffectTarget,
        grid: f64,
        images: [&GpuImage; 2],
        roi: IRect,
        mut u: UniformWriter,
        out: &GpuImage,
    ) -> Result<(), RenderError> {
        for (i, image) in images.iter().enumerate() {
            image_grid::image_coords(&mut u, i * 32, image, grid);
        }
        u.i32s(64, &image_grid::rect4(roi));
        let rt = gpu::runtime(target.gpu());
        let (kernel, sampler) = self.kernel(&rt, target.format())?;
        let bound = [
            Resource::Uniform,
            Resource::View(&images[0].view),
            Resource::View(&images[1].view),
            Resource::View(&out.view),
            Resource::LinearSampler,
        ];
        let group = rt.bind_group(&kernel, &bound[..if sampler { 5 } else { 4 }]);
        let mut pass = target
            .encoder()
            .begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some(self.label),
                timestamp_writes: None,
            });
        gpu::dispatch(
            &mut pass,
            &kernel,
            &group,
            &[gpu::push_uniform(&rt, &u)],
            roi.size(),
        );
        Ok(())
    }
}
pub(crate) fn prewarm(rt: &gpu::Runtime, format: wgpu::TextureFormat) -> Result<(), RenderError> {
    burst::PASS.kernel(rt, format)?;
    rays::PASS.kernel(rt, format)?;
    waves::PASS.kernel(rt, format)?;
    eyedropper::SAMPLE.kernel(rt, format)?;
    eyedropper::FILL.kernel(rt, format)?;
    bucket::prewarm(rt, format)
}
