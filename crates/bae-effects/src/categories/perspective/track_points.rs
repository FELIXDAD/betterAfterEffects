use crate::{
    EffectTarget, TargetEffect,
    effects::image_grid,
    gpu::{self, Resource, UniformWriter},
};
use bae_anim::camera_points::marks;
use bae_gpu::wgpu;
use bae_model::effect::camera_tracks::{self, DISPLAY_POINTS};
use bae_model::{EffectDef, Value};
use bae_render::{Effect, EffectParams, EncodeContext, GpuImage, IRect, RenderError};
use std::sync::Arc;
/// More than a detailed analysis measures in a frame.
const CAPACITY: usize = 1024;
const BYTES: usize = 48 + CAPACITY * 16;

pub(super) struct TrackPoints(pub EffectDef);
fn kernel(rt: &gpu::Runtime, format: wgpu::TextureFormat) -> Result<Arc<gpu::Kernel>, RenderError> {
    image_grid::kernel_with_inputs(
        rt,
        format,
        "bae.effects/camera_track_points",
        bae_gpu::wgsl!("track_points.wgsl"),
        BYTES as u32,
        1,
    )
}
pub(super) fn prewarm(rt: &gpu::Runtime, format: wgpu::TextureFormat) -> Result<(), RenderError> {
    kernel(rt, format).map(|_| ())
}
impl Effect for TrackPoints {
    fn def(&self) -> &EffectDef {
        &self.0
    }
    fn render(
        &self,
        t: &mut EncodeContext<'_>,
        p: &EffectParams<'_>,
        input: &GpuImage,
        roi: IRect,
    ) -> Result<GpuImage, RenderError> {
        self.encode(t, p, input, roi)
    }
}
impl TargetEffect for TrackPoints {
    fn encode(
        &self,
        t: &mut dyn EffectTarget,
        p: &EffectParams<'_>,
        input: &GpuImage,
        roi: IRect,
    ) -> Result<GpuImage, RenderError> {
        if p.value(406) != Some(&Value::Bool(true)) || roi.is_empty() {
            return Ok(input.clone());
        }
        // The window goes on while they are being read, and draws again.
        let wait = !bae_render::is_interactive_thread();
        let found = marks(p.value(DISPLAY_POINTS), wait)
            .map_err(|_| bae_render::warming_up("the track points"))?;
        let Some(marks) = found else {
            return Ok(input.clone());
        };
        let grid = image_grid::grid_scale(p, input);
        let size = p.value(407).and_then(Value::as_f64).unwrap_or(100.) / 100. / grid;
        if size <= 0. {
            return Ok(input.clone());
        }
        let source = p.value(405).and_then(Value::as_f64) == Some(1.);
        let mut u = UniformWriter::with_size(BYTES);
        image_grid::image_coords(&mut u, 0, input, grid);
        u.i32s(32, &[roi.x0, roi.y0]);
        let mut n = 0;
        for point in marks.points {
            let Some([x, y]) = point.position(source) else {
                continue;
            };
            if n >= CAPACITY {
                break;
            }
            let [r, g, b] = camera_tracks::color(point.id);
            u.f32s(
                48 + n * 16,
                &[
                    x / grid as f32,
                    y / grid as f32,
                    // The shader reads the bits; this top byte keeps them an
                    // ordinary number.
                    f32::from_bits(u32::from_be_bytes([0x3f, r, g, b])),
                    size as f32 * point.size(marks.shot),
                ],
            );
            n += 1;
        }
        if n == 0 {
            return Ok(input.clone());
        }
        u.u32(40, n as u32).u32(44, p.store() as u32);
        let rt = gpu::runtime(t.gpu());
        let pipeline = kernel(&rt, t.format())?;
        let out = t.allocate(image_grid::pixel_rect(roi, grid), grid)?;
        let group = rt.bind_group(
            &pipeline,
            &[
                Resource::Uniform,
                Resource::View(&input.view),
                Resource::View(&out.view),
            ],
        );
        let offset = gpu::push_uniform(&rt, &u);
        {
            let mut pass = t.encoder().begin_compute_pass(&Default::default());
            gpu::dispatch(&mut pass, &pipeline, &group, &[offset], out.texel_size());
        }
        Ok(out)
    }
}
