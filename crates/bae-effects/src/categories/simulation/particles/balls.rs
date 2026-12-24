//! CC Ball Action: balls with a depth, so that they cut into each other.
use super::Scene;
use crate::EffectTarget;
use crate::gpu::{self, Binding, KernelKey, KernelSource, Resource, UniformWriter};
use bae_gpu::wgpu;
use bae_render::{GpuImage, IRect, RenderError, effect::Store};
use std::sync::{Arc, Mutex, OnceLock};

const LABEL: &str = "bae.effects.balls";
const BYTES: u64 = 112;
const COLOR: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
const DEPTH: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;

/// Their pipelines, and the depth of the last picture's size.
#[derive(Default)]
pub(super) struct Balls {
    made: OnceLock<Result<[wgpu::RenderPipeline; 2], String>>,
    depth: Mutex<Option<wgpu::Texture>>,
}

impl Balls {
    pub fn pipelines(
        &self,
        device: &wgpu::Device,
    ) -> Result<&[wgpu::RenderPipeline; 2], RenderError> {
        (self.made.get_or_init(|| pipelines(device)).as_ref())
            .map_err(|e| RenderError::Other(e.clone()))
    }

    fn depth(&self, device: &wgpu::Device, like: &wgpu::Texture) -> wgpu::TextureView {
        let mut kept = self.depth.lock().unwrap();
        if kept.as_ref().is_none_or(|t| t.size() != like.size()) {
            *kept = Some(device.create_texture(&wgpu::TextureDescriptor {
                label: Some(LABEL),
                size: like.size(),
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: DEPTH,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
                view_formats: &[],
            }));
        }
        kept.as_ref().unwrap().create_view(&Default::default())
    }
}

fn pipelines(device: &wgpu::Device) -> Result<[wgpu::RenderPipeline; 2], String> {
    let invalid = device.push_error_scope(wgpu::ErrorFilter::Validation);
    let failed = device.push_error_scope(wgpu::ErrorFilter::Internal);
    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some(LABEL),
        source: wgpu::ShaderSource::Wgsl(bae_gpu::wgsl!("balls.wgsl").into()),
    });
    let both = wgpu::ShaderStages::VERTEX_FRAGMENT;
    let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some(LABEL),
        entries: &[
            wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: both,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: true,
                    min_binding_size: std::num::NonZeroU64::new(BYTES),
                },
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 1,
                visibility: wgpu::ShaderStages::VERTEX,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: false },
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
                count: None,
            },
        ],
    });
    let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some(LABEL),
        bind_group_layouts: &[Some(&layout)],
        immediate_size: 0,
    });
    let made = [
        ("inside", None),
        ("rim", Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING)),
    ]
    .map(|(entry, blend)| {
        device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some(LABEL),
            layout: Some(&layout),
            vertex: wgpu::VertexState {
                module: &module,
                entry_point: Some("vertex"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleStrip,
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: DEPTH,
                // The rims do not hide each other.
                depth_write_enabled: Some(blend.is_none()),
                depth_compare: Some(wgpu::CompareFunction::Greater),
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: Default::default(),
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some(entry),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: COLOR,
                    blend,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            multiview_mask: None,
            cache: None,
        })
    });
    let failed = pollster::block_on(failed.pop());
    match pollster::block_on(invalid.pop()).or(failed) {
        Some(e) => Err(format!("{LABEL}: {e}")),
        None => Ok(made),
    }
}

/// What gives each ball its colour.
pub(super) fn cells(rt: &gpu::Runtime) -> Result<Arc<gpu::Kernel>, RenderError> {
    rt.kernel(
        &KernelKey {
            owner: Arc::from("bae.effects/simulation"),
            entry: Arc::from("balls"),
            variant: 0,
        },
        || {
            Ok(KernelSource {
                label: LABEL,
                wgsl: bae_gpu::wgsl!("balls.wgsl").into(),
                entry: "cells",
                bindings: vec![
                    (0, Binding::Uniform(BYTES as u32)),
                    (1, Binding::Texture),
                    (2, Binding::Storage(COLOR)),
                ],
                workgroup: [8, 8, 1],
            })
        },
    )
}

pub(super) fn render(
    target: &mut dyn EffectTarget,
    scene: &Scene<'_>,
    input: &GpuImage,
    roi: IRect,
    balls: &Balls,
) -> Result<GpuImage, RenderError> {
    let rt = gpu::runtime(target.gpu());
    let p = scene.p;
    let scale = p.p.scale as f32;
    let f = |id| p.f(id) as f32;
    let overlay = target.allocate_format(roi, input.pixel_scale, COLOR)?;
    let spacing = p.f(6).max(0.).round();
    let cell = spacing + 1.;
    // Those whose middle is on the layer.
    let [columns, rows] = scene
        .size
        .map(|size| (f64::from(size) / (2. * cell) + 0.5).floor().max(1.) as u32);
    let mut u = UniformWriter::with_size(BYTES as usize);
    u.f32s(
        0,
        &[
            roi.x0 as f32 / scale - scene.origin[0],
            roi.y0 as f32 / scale - scene.origin[1],
            roi.width() as f32 / scale,
            roi.height() as f32 / scale,
        ],
    )
    .f32s(
        16,
        &[
            scene.origin[0] * scale - input.rect.x0 as f32,
            scene.origin[1] * scale - input.rect.y0 as f32,
            input.rect.width() as f32,
            input.rect.height() as f32,
        ],
    )
    .f32s(32, &scene.size)
    .f32s(
        40,
        &[
            scale,
            cell as f32,
            (0.02 * p.f(7).max(0.) * cell) as f32,
            f(3).to_radians(),
            f(5).to_radians(),
            f(11),
            f(1),
            // (Every four turns it starts anew.)
            0.25 * f(8).to_radians(),
            f(10) * 0.01,
        ],
    )
    .u32(76, p.p.seed as u32)
    .u32(80, columns);
    for (i, id) in [9, 2, 4, 12].into_iter().enumerate() {
        u.u32(84 + 4 * i, p.popup(id) as u32);
    }
    if p.p.store() == Store::Whole8 {
        u.f32(100, 255.);
    }
    let offset = rt.uniform(&u.bytes);
    let kernel = cells(&rt)?;
    let grid = [columns, rows];
    let colors = target.allocate_format(
        IRect::new(0, 0, columns as i32, rows as i32),
        input.pixel_scale,
        COLOR,
    )?;
    let group = rt.bind_group(
        &kernel,
        &[
            Resource::Uniform,
            Resource::View(&input.view),
            Resource::View(&colors.view),
        ],
    );
    let mut pass = target.encoder().begin_compute_pass(&Default::default());
    gpu::dispatch(&mut pass, &kernel, &group, &[offset], grid);
    drop(pass);
    let made = balls.pipelines(&rt.device)?;
    let depth = balls.depth(&rt.device, &overlay.texture);
    let group = rt.device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some(LABEL),
        layout: &made[0].get_bind_group_layout(0),
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: rt.uniform_binding(BYTES),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::TextureView(&colors.view),
            },
        ],
    });
    let mut pass = (target.encoder()).begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some(LABEL),
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view: &overlay.view,
            depth_slice: None,
            resolve_target: None,
            ops: wgpu::Operations {
                load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                store: wgpu::StoreOp::Store,
            },
        })],
        depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
            view: &depth,
            depth_ops: Some(wgpu::Operations {
                load: wgpu::LoadOp::Clear(0.),
                store: wgpu::StoreOp::Discard,
            }),
            stencil_ops: None,
        }),
        timestamp_writes: None,
        occlusion_query_set: None,
        multiview_mask: None,
    });
    pass.set_viewport(0., 0., roi.width() as f32, roi.height() as f32, 0., 1.);
    pass.set_bind_group(0, &group, &[offset]);
    for pipeline in made {
        pass.set_pipeline(pipeline);
        pass.draw(0..4, 0..columns * rows);
    }
    drop(pass);
    Ok(overlay)
}
