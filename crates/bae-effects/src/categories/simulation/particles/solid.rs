//! What is drawn with a depth, so that one can cut into another: the balls of
//! CC Ball Action and CC Star Burst, and the pieces of CC Pixel Polly. CC Hair's hairs
//! only go over each other.
use crate::EffectTarget;
use crate::gpu;
use bae_gpu::wgpu;
use bae_render::{GpuImage, IRect, RenderError};
use std::sync::{Mutex, OnceLock};

const LABEL: &str = "bae.effects.solid";
/// Of the uniform struct each shader has.
pub(super) const BYTES: u64 = 176;
pub(super) const COLOR: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
pub(super) const DEPTH: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;
/// In how many parts a hair bends (`PARTS` there).
const HAIR_PARTS: u32 = 12;

#[derive(Clone, Copy)]
pub(super) enum Shape {
    Ball,
    Star,
    Piece,
    Hair,
}

/// First what is whole, then the rims that go over it (all there is of a hair).
type Pipelines = Vec<wgpu::RenderPipeline>;

/// Their pipelines, and the depth of the last picture's size.
#[derive(Default)]
pub(super) struct Solids {
    made: [OnceLock<Result<Pipelines, String>>; 4],
    depth: Mutex<Option<wgpu::Texture>>,
}

impl Solids {
    pub fn prewarm(&self, device: &wgpu::Device) -> Result<(), RenderError> {
        for shape in [Shape::Ball, Shape::Star, Shape::Piece, Shape::Hair] {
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
                Shape::Hair => (bae_gpu::wgsl!("hair.wgsl"), "vertex"),
            };
            pipelines(device, wgsl, vertex, matches!(shape, Shape::Hair))
        });
        (made.as_ref()).map_err(|e| RenderError::Other(e.clone()))
    }

    fn depth(&self, device: &wgpu::Device, like: &wgpu::Texture) -> wgpu::TextureView {
        let mut kept = self.depth.lock().unwrap();
        if kept.as_ref().is_none_or(|t| t.size() != like.size()) {
            *kept = Some(new_depth(device, like));
        }
        kept.as_ref().unwrap().create_view(&Default::default())
    }

    /// `count` of them, of about `pixels` each of the picture drawn, with `uniforms`
    /// and `pictures` to read from.
    pub fn draw(
        &self,
        target: &mut dyn EffectTarget,
        (shape, count, pixels): (Shape, u32, f64),
        uniforms: &[u8],
        pictures: [&GpuImage; 2],
        (roi, pixel_scale): (IRect, f64),
    ) -> Result<GpuImage, RenderError> {
        let rt = gpu::runtime(target.gpu());
        let out = target.allocate_format(roi, pixel_scale, COLOR)?;
        let made = self.pipelines(&rt.device, shape)?;
        let [width, height] = roi.size().map(f64::from);
        // As the sprites: no submission takes a slow GPU so long that Windows resets it.
        let (corners, most) = match shape {
            Shape::Hair => (2 * (HAIR_PARTS + 1), 65_536.),
            _ => (4, 1_048_576.),
        };
        let at_once = (1. / (1. / most + pixels.min(width * height) / 600e6)).ceil() as u32;
        let steps: Vec<_> = (0..made.len())
            .flat_map(|k| {
                (0..count.max(1))
                    .step_by(at_once as usize)
                    .map(move |i| (k, i))
            })
            .collect();
        // (Another frame may be drawn between two submissions.)
        let whole = steps.len() <= made.len();
        let depth = match whole {
            true => self.depth(&rt.device, &out.texture),
            false => new_depth(&rt.device, &out.texture).create_view(&Default::default()),
        };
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
                    resource: wgpu::BindingResource::TextureView(&pictures[0].view),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(&pictures[1].view),
                },
            ],
        });
        let pace = bae_gpu::Pace::default();
        let mut parts = steps.chunks(if whole { steps.len() } else { 1 }).peekable();
        let mut first = true;
        while let Some(part) = parts.next() {
            if !first {
                target.flush_part(&pace)?;
            }
            // Again in every submission: other frames use the uniforms' ring, too.
            let offset = rt.uniform(uniforms);
            let (color, near) = match first {
                true => (
                    wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                    wgpu::LoadOp::Clear(0.),
                ),
                false => (wgpu::LoadOp::Load, wgpu::LoadOp::Load),
            };
            let mut pass = (target.encoder()).begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some(LABEL),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &out.view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: color,
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &depth,
                    depth_ops: Some(wgpu::Operations {
                        load: near,
                        store: match parts.peek() {
                            Some(_) => wgpu::StoreOp::Store,
                            None => wgpu::StoreOp::Discard,
                        },
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_viewport(0., 0., width as f32, height as f32, 0., 1.);
            pass.set_bind_group(0, &group, &[offset]);
            for &(pipeline, from) in part {
                pass.set_pipeline(&made[pipeline]);
                pass.draw(0..corners, from..from.saturating_add(at_once).min(count));
            }
            first = false;
        }
        Ok(out)
    }
}

pub(super) fn new_depth(device: &wgpu::Device, like: &wgpu::Texture) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some(LABEL),
        size: like.size(),
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: DEPTH,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
        view_formats: &[],
    })
}

fn pipelines(
    device: &wgpu::Device,
    wgsl: &str,
    vertex: &str,
    only_rims: bool,
) -> Result<Pipelines, String> {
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
            wgpu::BindGroupLayoutEntry {
                binding: 2,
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
    let rim = Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING);
    let passes = [("inside", None), ("rim", rim)];
    let made = passes.into_iter().skip(usize::from(only_rims));
    let made = made.map(|(entry, blend)| {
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
    let made: Vec<_> = made.collect();
    let failed = pollster::block_on(failed.pop());
    match pollster::block_on(invalid.pop()).or(failed) {
        Some(e) => Err(format!("{LABEL}: {e}")),
        None => Ok(made),
    }
}
