//! Shared drawing code for Audio Spectrum and Audio Waveform.
mod geometry;
use crate::{
    Builtin, EffectTarget, TargetEffect,
    catalog::DefBuilder,
    common,
    gpu::{self, Binding, KernelKey, KernelSource, Resource, UniformWriter},
    params::Params,
    rust_builtin,
};
use bae_gpu::{GpuContext, wgpu};
use bae_model::{EffectDef, Value};
use bae_render::{Effect, EffectParams, EncodeContext, GpuImage, IRect, RenderError};
use parking_lot::Mutex;
use std::sync::{Arc, Weak};

struct Display(EffectDef);

/// Geometry buffers of one GPU context that no draw uses, the last one given
/// back at the end. A draw takes one for itself until the GPU has done it:
/// `queue.write_buffer` writes before the whole submission the draw is part
/// of, and that can have any number of them.
type Idle = Arc<Mutex<Vec<wgpu::Buffer>>>;

/// Buffers kept for the next frames.
const KEPT: usize = 16;

static GEOMETRY: Mutex<Vec<(Weak<GpuContext>, Idle)>> = Mutex::new(Vec::new());

fn idle_buffers(gpu: &Arc<GpuContext>) -> Idle {
    let mut pools = GEOMETRY.lock();
    pools.retain(|(ctx, _)| ctx.strong_count() > 0);
    let known = pools
        .iter()
        .find(|(ctx, _)| std::ptr::eq(ctx.as_ptr(), Arc::as_ptr(gpu)));
    if let Some((_, idle)) = known {
        return idle.clone();
    }
    let idle = Idle::default();
    pools.push((Arc::downgrade(gpu), idle.clone()));
    idle
}

/// An idle buffer, or a new one, with `nodes` in it.
fn geometry_buffer(gpu: &GpuContext, idle: &Idle, nodes: &[[f32; 12]]) -> wgpu::Buffer {
    // A binding needs at least one node.
    let mut bytes = vec![0; (nodes.len() * 48).max(48)];
    let values = nodes.iter().flatten();
    for (bytes, v) in bytes.as_chunks_mut::<4>().0.iter_mut().zip(values) {
        *bytes = v.to_le_bytes();
    }
    let size = bytes.len() as u64;
    let kept = {
        let mut idle = idle.lock();
        let large_enough = idle.iter().rposition(|b| b.size() >= size);
        large_enough.map(|i| idle.remove(i))
    };
    let buffer = kept.unwrap_or_else(|| {
        gpu.device().create_buffer(&wgpu::BufferDescriptor {
            label: Some("audio display geometry"),
            size: size.next_power_of_two(),
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        })
    });
    gpu.queue().write_buffer(&buffer, 0, &bytes);
    buffer
}

fn draw_kernel(
    rt: &gpu::Runtime,
    format: wgpu::TextureFormat,
) -> Result<Arc<gpu::Kernel>, RenderError> {
    let key = KernelKey {
        owner: "bae.effects/audio-visual".into(),
        entry: "draw".into(),
        variant: gpu::format_key(format),
    };
    rt.kernel(&key, || {
        Ok(KernelSource {
            label: "bae.effects.audio_visual",
            wgsl: [crate::common::STORED, bae_gpu::wgsl!("display.wgsl")]
                .concat()
                .replace("WORKING_FORMAT", crate::blur::format_name(format)?),
            entry: "draw",
            bindings: vec![
                (0, Binding::Uniform(96)),
                (1, Binding::Texture),
                (2, Binding::ReadBuffer),
                (3, Binding::Storage(format)),
            ],
            workgroup: [8, 8, 1],
        })
    })
}

impl Effect for Display {
    /// It reads the time itself.
    fn varies_with_time(&self, _params: &bae_render::EffectParams<'_>) -> bool {
        true
    }

    fn def(&self) -> &EffectDef {
        &self.0
    }

    /// AE draws on the whole layer, past what its masks leave of it.
    fn output_bounds(&self, p: &EffectParams<'_>, input: IRect) -> IRect {
        input.union(&crate::effects::image_grid::layer_rect(p))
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
impl TargetEffect for Display {
    fn encode(
        &self,
        target: &mut dyn EffectTarget,
        p: &EffectParams<'_>,
        input: &GpuImage,
        roi: IRect,
    ) -> Result<GpuImage, RenderError> {
        // Written for full resolution: run on the input's texels.
        crate::target::in_texel_space(target, p, input, roi, |target, input, roi| {
            self.encode_texels(target, p, input, roi)
        })
    }
}

impl Display {
    fn encode_texels(
        &self,
        target: &mut dyn EffectTarget,
        p: &EffectParams<'_>,
        input: &GpuImage,
        roi: IRect,
    ) -> Result<GpuImage, RenderError> {
        let out = input.rect.intersect(&roi);
        if out.is_empty() {
            return Ok(input.clone());
        }
        let spec = self.0.match_name == "ADBE AudSpect";
        let p = Params::new(&self.0, p);
        let radius = (p.f(if spec { 12 } else { 9 }) * p.p.scale * 0.5) as f32;
        let softness = p.f(if spec { 13 } else { 10 }) as f32;
        let nodes = if radius > 0.0 {
            // How far a stroke's soft edge reaches.
            let reach = radius + 0.5 * (softness * 2.0 * radius + 1.0 - softness);
            geometry::nodes(p, spec, radius, reach)
        } else {
            Vec::new()
        };
        let input = common::premultiplied(target, input)?;
        let output = target.allocate(out, input.pixel_scale)?;
        let format = target.format();
        let rt = gpu::runtime(target.gpu());
        let kernel = draw_kernel(&rt, format)?;
        let mut w = UniformWriter::with_size(96);
        for (i, r) in [input.rect, out].iter().enumerate() {
            w.i32s(i * 16, &[r.x0, r.y0, r.x1, r.y1]);
        }
        for (offset, id) in [
            (32, if spec { 14 } else { 12 }),
            (48, if spec { 15 } else { 13 }),
        ] {
            if let Some(Value::Color(rgb)) = p.value(id) {
                w.f32s(offset, &rgb.map(|v| v as f32));
            }
        }
        w.f32(64, radius)
            .f32(68, softness)
            .u32(72, u32::from(p.b(if spec { 23 } else { 16 })))
            .u32(76, u32::from(spec && p.b(16)))
            .u32(80, nodes.len() as u32)
            .u32(84, p.p.store() as u32);
        let offset = gpu::push_uniform(&rt, &w);
        let idle = idle_buffers(target.gpu());
        let data = geometry_buffer(target.gpu(), &idle, &nodes);
        let group = rt.bind_group(
            &kernel,
            &[
                Resource::Uniform,
                Resource::View(&input.view),
                Resource::Buffer(&data),
                Resource::View(&output.view),
            ],
        );
        let mut pass = target
            .encoder()
            .begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("audio display"),
                timestamp_writes: None,
            });
        gpu::dispatch(&mut pass, &kernel, &group, &[offset], out.size());
        drop(pass);
        target.encoder().on_submitted_work_done(move || {
            let mut idle = idle.lock();
            if idle.len() == KEPT {
                idle.remove(0);
            }
            idle.push(data);
        });
        Ok(output)
    }
}

fn builtin(slug: &str, zh: &str, builder: DefBuilder, fixed: &[u32]) -> Builtin {
    let (mut def, names) = builder.reference_points().build();
    for p in &mut def.params {
        if fixed.contains(&p.id) {
            p.flags.cannot_time_vary = true;
            p.flags.cannot_animate = true;
        }
    }
    rust_builtin((Arc::new(Display(def)), names), slug, zh, &["audio", zh])
}

mod spectrum;
mod waveform;
pub(crate) fn register(registry: &mut crate::Registry) {
    registry.native(
        |rt, format| {
            bae_render::anim::prewarm_audio_analysis();
            draw_kernel(rt, format).map(drop)
        },
        [waveform::effect(), spectrum::effect()],
    );
}
