//! What is drawn with a depth, so that one can cut into another: the balls of
//! CC Ball Action and CC Star Burst, and the pieces of CC Pixel Polly.
use crate::EffectTarget;
use crate::gpu;
use bae_gpu::wgpu;
use bae_render::{GpuImage, IRect, RenderError};
use std::sync::{Mutex, OnceLock};

const LABEL: &str = "bae.effects.solid";
/// Of the uniform struct each shader has.
pub(super) const BYTES: u64 = 112;
pub(super) const COLOR: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
const DEPTH: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;

#[derive(Clone, Copy)]
pub(super) enum Shape {
    Ball,
    Star,
    Piece,
}

/// First what is whole, then the rims that go over it.
type Pipelines = [wgpu::RenderPipeline; 2];

/// Their pipelines, and the depth of the last picture's size.
#[derive(Default)]
pub(super) struct Solids {
    made: [OnceLock<Result<Pipelines, String>>; 3],
    depth: Mutex<Option<wgpu::Texture>>,
}

impl Solids {
    pub fn prewarm(&self, device: &wgpu::Device) -> Result<(), RenderError> {
        for shape in [Shape::Ball, Shape::Star, Shape::Piece] {
            self.pipelines(device, shape)?;
        }
        Ok(())
    }

    fn pipelines(&self, device: &wgpu::Device, shape: Shape) -> Result<&Pipelines, RenderError> {
        let made = self.made[shape as usize].get_or_init(|| {
            let (wgsl, vertex) = match shape {
                Shape::Ball => (bae_gpu::wgsl!("balls.wgsl"), "vertex"),
                Shape::Star => (bae_gpu::wgsl!("balls.wgsl"), "star"),
                Shape::Piece => (bae_gpu::wgsl!("pieces.wgsl"), "vertex"),
            };
            pipelines(device, wgsl, vertex)
        });
        (made.as_ref()).map_err(|e| RenderError::Other(e.clone()))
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

    /// `count` of them, a square of four corners each, with the uniforms at `offset`
    /// and `picture` to read from.
    pub fn draw(
        &self,
        target: &mut dyn EffectTarget,
        (shape, count): (Shape, u32),
        offset: u32,
        picture: &GpuImage,
        (roi, pixel_scale): (IRect, f64),
    ) -> Result<GpuImage, RenderError> {
        let rt = gpu::runtime(target.gpu());
        let out = target.allocate_format(roi, pixel_scale, COLOR)?;
        let made = self.pipelines(&rt.device, shape)?;
        let depth = self.depth(&rt.device, &out.texture);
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
                    resource: wgpu::BindingResource::TextureView(&picture.view),
                },
            ],
        });
        let mut pass = (target.encoder()).begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some(LABEL),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &out.view,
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
            pass.draw(0..4, 0..count);
        }
        drop(pass);
        Ok(out)
    }
}

fn pipelines(device: &wgpu::Device, wgsl: &str, vertex: &str) -> Result<Pipelines, String> {
    let invalid = device.push_error_scope(wgpu::ErrorFilter::Validation);
    let failed = device.push_error_scope(wgpu::ErrorFilter::Internal);
    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some(LABEL),
        source: wgpu::ShaderSource::Wgsl(wgsl.into()),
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
                visibility: both,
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
                entry_point: Some(vertex),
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
