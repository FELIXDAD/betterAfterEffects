//! Many flat pictures over each other: the bubbles of Foam, the particles of Particle
//! Playground.
use super::solid::COLOR;
use crate::EffectTarget;
use crate::gpu::{self, UniformWriter};
use bae_gpu::wgpu;
use bae_render::{GpuImage, IRect, RenderError};
use std::sync::OnceLock;

/// How they are drawn. The shader has `corner` for the corners of one, `near` for one over
/// the others, and for those that are not `clear` and `together`, `everywhere`.
pub(super) struct Look {
    pub label: &'static str,
    pub wgsl: fn() -> String,
    /// Of the uniforms.
    pub bytes: usize,
    /// How many numbers each of a sprite's attributes has.
    pub numbers: &'static [usize],
    /// Whether there may be some of which none is the nearest.
    pub through: bool,
}

impl Look {
    /// The numbers of a sprite.
    pub fn size(&self) -> usize {
        self.numbers.iter().sum()
    }
}

/// What is drawn.
pub(super) struct Drawn<'a> {
    pub sprites: &'a [f32],
    /// About how many pixels each has.
    pub pixels: f64,
    pub uniforms: &'a UniformWriter,
    pub pictures: &'a [GpuImage; 2],
    /// Whether none of them is the nearest.
    pub through: bool,
}

struct Pipelines {
    layout: wgpu::BindGroupLayout,
    /// One over another.
    over: wgpu::RenderPipeline,
    /// All of them as if none were the nearest, and what puts that together.
    through: Option<[wgpu::RenderPipeline; 2]>,
}

/// What draws them.
#[derive(Default)]
pub(crate) struct Flat(OnceLock<Result<Pipelines, String>>);

impl Flat {
    pub fn prewarm(&self, look: &Look, rt: &gpu::Runtime) -> Result<(), RenderError> {
        self.pipelines(look, &rt.device).map(|_| ())
    }

    fn pipelines(&self, look: &Look, device: &wgpu::Device) -> Result<&Pipelines, RenderError> {
        let made = self.0.get_or_init(|| pipelines(look, device));
        (made.as_ref()).map_err(|e| RenderError::Other(e.clone()))
    }

    /// The first of the sprites is drawn first.
    pub fn draw(
        &self,
        look: &Look,
        target: &mut dyn EffectTarget,
        drawn: &Drawn<'_>,
        (roi, pixel_scale): (IRect, f64),
    ) -> Result<GpuImage, RenderError> {
        let &Drawn {
            sprites,
            pixels,
            uniforms,
            pictures,
            through,
        } = drawn;
        let label = Some(look.label);
        use wgpu::util::DeviceExt;
        let rt = gpu::runtime(target.gpu());
        let made = self.pipelines(look, &rt.device)?;
        let bytes: Vec<u8> = sprites.iter().flat_map(|v| v.to_ne_bytes()).collect();
        let buffer = (rt.device).create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label,
            contents: if bytes.is_empty() { &[0; 256] } else { &bytes },
            usage: wgpu::BufferUsages::VERTEX,
        });
        let count = (sprites.len() / look.size()) as u32;
        let out = target.allocate_drawn(roi, pixel_scale, COLOR)?;
        let sums = match through && look.through {
            true => Some([
                target.allocate_drawn(roi, pixel_scale, COLOR)?,
                target.allocate_drawn(roi, pixel_scale, COLOR)?,
            ]),
            false => None,
        };
        let group = |[one, other]: [&wgpu::TextureView; 2]| {
            let picture = |binding, view| wgpu::BindGroupEntry {
                binding,
                resource: wgpu::BindingResource::TextureView(view),
            };
            rt.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label,
                layout: &made.layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: rt.uniform_binding(look.bytes as u64),
                    },
                    picture(1, one),
                    picture(2, other),
                ],
            })
        };
        let bind = group([&pictures[0].view, &pictures[1].view]);
        // As the other sprites: no submission takes a slow GPU so long that Windows resets
        // it, and in no pass an Apple GPU runs out of room for them.
        let [width, height] = roi.size().map(f64::from);
        let most = (1. / (1. / 1_048_576. + pixels.min(width * height) / 600e6)).ceil() as u32;
        let pace = bae_gpu::Pace::default();
        let (mut first, mut recorded) = (0, 0);
        loop {
            let end = (first + most.min(8192)).min(count);
            if recorded > 0 && recorded + end - first > most {
                target.flush_part(&pace)?;
                recorded = 0;
            }
            recorded += end - first;
            let offset = gpu::push_uniform(&rt, uniforms);
            let begin = |view, clear| {
                Some(wgpu::RenderPassColorAttachment {
                    view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: match first {
                            0 => wgpu::LoadOp::Clear(clear),
                            _ => wgpu::LoadOp::Load,
                        },
                        store: wgpu::StoreOp::Store,
                    },
                })
            };
            let (none, all) = (wgpu::Color::TRANSPARENT, wgpu::Color::WHITE);
            let attachments = match &sums {
                Some([sum, left]) => vec![begin(&sum.view, none), begin(&left.view, all)],
                None => vec![begin(&out.view, none)],
            };
            let mut pass = (target.encoder()).begin_render_pass(&wgpu::RenderPassDescriptor {
                label,
                color_attachments: &attachments,
                ..Default::default()
            });
            pass.set_viewport(0., 0., width as f32, height as f32, 0., 1.);
            pass.set_pipeline(match (&made.through, through) {
                (Some([clear, _]), true) => clear,
                _ => &made.over,
            });
            pass.set_bind_group(0, &bind, &[offset]);
            pass.set_vertex_buffer(0, buffer.slice(..));
            pass.draw(0..4, first..end);
            first = end;
            if first >= count {
                break;
            }
        }
        if let (Some([sum, left]), Some([_, mix])) = (&sums, &made.through) {
            let bind = group([&sum.view, &left.view]);
            let offset = gpu::push_uniform(&rt, uniforms);
            let mut pass = (target.encoder()).begin_render_pass(&wgpu::RenderPassDescriptor {
                label,
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &out.view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                ..Default::default()
            });
            pass.set_viewport(0., 0., width as f32, height as f32, 0., 1.);
            pass.set_pipeline(mix);
            pass.set_bind_group(0, &bind, &[offset]);
            pass.draw(0..3, 0..1);
        }
        Ok(out)
    }
}

fn pipelines(look: &Look, device: &wgpu::Device) -> Result<Pipelines, String> {
    let label = Some(look.label);
    let invalid = device.push_error_scope(wgpu::ErrorFilter::Validation);
    let failed = device.push_error_scope(wgpu::ErrorFilter::Internal);
    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label,
        source: wgpu::ShaderSource::Wgsl((look.wgsl)().into()),
    });
    let entry = |binding, ty| wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
        ty,
        count: None,
    };
    let picture = wgpu::BindingType::Texture {
        sample_type: wgpu::TextureSampleType::Float { filterable: false },
        view_dimension: wgpu::TextureViewDimension::D2,
        multisampled: false,
    };
    let uniform = wgpu::BindingType::Buffer {
        ty: wgpu::BufferBindingType::Uniform,
        has_dynamic_offset: true,
        min_binding_size: std::num::NonZeroU64::new(look.bytes as u64),
    };
    let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label,
        entries: &[entry(0, uniform), entry(1, picture), entry(2, picture)],
    });
    let all = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label,
        bind_group_layouts: &[Some(&layout)],
        immediate_size: 0,
    });
    let to = |blend| {
        Some(wgpu::ColorTargetState {
            format: COLOR,
            blend,
            write_mask: wgpu::ColorWrites::ALL,
        })
    };
    let mut offset = 0;
    let attributes = look.numbers.iter().zip(0..).map(|(n, shader_location)| {
        let format = match n {
            1 => wgpu::VertexFormat::Float32,
            2 => wgpu::VertexFormat::Float32x2,
            3 => wgpu::VertexFormat::Float32x3,
            _ => wgpu::VertexFormat::Float32x4,
        };
        let attribute = wgpu::VertexAttribute {
            format,
            offset,
            shader_location,
        };
        offset += format.size();
        attribute
    });
    let attributes: Vec<_> = attributes.collect();
    let make = |vertex, fragment, targets: &[Option<wgpu::ColorTargetState>]| {
        let buffers = [Some(wgpu::VertexBufferLayout {
            array_stride: 4 * look.size() as u64,
            step_mode: wgpu::VertexStepMode::Instance,
            attributes: &attributes,
        })];
        let sprites = vertex == "corner";
        device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label,
            layout: Some(&all),
            vertex: wgpu::VertexState {
                module: &module,
                entry_point: Some(vertex),
                compilation_options: Default::default(),
                buffers: if sprites { &buffers } else { &[] },
            },
            primitive: wgpu::PrimitiveState {
                topology: match sprites {
                    true => wgpu::PrimitiveTopology::TriangleStrip,
                    false => wgpu::PrimitiveTopology::TriangleList,
                },
                ..Default::default()
            },
            depth_stencil: None,
            multisample: Default::default(),
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some(fragment),
                compilation_options: Default::default(),
                targets,
            }),
            multiview_mask: None,
            cache: None,
        })
    };
    let blend = |src_factor, dst_factor| {
        let component = wgpu::BlendComponent {
            src_factor,
            dst_factor,
            operation: wgpu::BlendOperation::Add,
        };
        Some(wgpu::BlendState {
            color: component,
            alpha: component,
        })
    };
    use wgpu::BlendFactor::{One, OneMinusSrc, Zero};
    let over = Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING);
    let made = Pipelines {
        over: make("corner", "near", &[to(over)]),
        through: look.through.then(|| {
            [
                make(
                    "corner",
                    "clear",
                    &[to(blend(One, One)), to(blend(Zero, OneMinusSrc))],
                ),
                make("everywhere", "together", &[to(None)]),
            ]
        }),
        layout,
    };
    let failed = pollster::block_on(failed.pop());
    match pollster::block_on(invalid.pop()).or(failed) {
        Some(e) => Err(format!("{}: {e}", look.label)),
        None => Ok(made),
    }
}
