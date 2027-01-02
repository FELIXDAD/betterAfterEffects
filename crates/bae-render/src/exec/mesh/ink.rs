//! Screen-space ink from a per-sample normal and material buffer. Non-cel
//! frames use the two original transient color attachments unchanged.
use super::*;

pub(super) struct Ink {
    cameras: FxHashMap<Option<wgpu::Face>, wgpu::RenderPipeline>,
    layout: wgpu::PipelineLayout,
    palette: wgpu::BindGroupLayout,
    outline: wgpu::RenderPipeline,
    pub features: wgpu::TextureView,
    size: [u32; 2],
}

pub(super) struct Draw {
    pub offsets: Vec<u32>,
    pub palette: wgpu::BindGroup,
    lines: Option<wgpu::BindGroup>,
}

fn features(device: &wgpu::Device, size: [u32; 2], sample_count: u32) -> wgpu::TextureView {
    device
        .create_texture(&wgpu::TextureDescriptor {
            label: Some("bae-render.mesh.features"),
            size: wgpu::Extent3d {
                width: size[0],
                height: size[1],
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count,
            dimension: wgpu::TextureDimension::D2,
            format: DEPTH_OUT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        })
        .create_view(&Default::default())
}

impl Ink {
    pub(super) fn new(
        device: &wgpu::Device,
        format: wgpu::TextureFormat,
        samples: u32,
        size: [u32; 2],
        base: [&wgpu::BindGroupLayout; 3],
    ) -> Self {
        let palette = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("bae-render.cel.palette"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Storage { read_only: true },
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("bae-render.cel.camera"),
            bind_group_layouts: &[Some(base[0]), Some(base[1]), Some(base[2]), Some(&palette)],
            immediate_size: 0,
        });
        let tex = if samples > 1 {
            "texture_multisampled_2d"
        } else {
            "texture_2d"
        };
        let shader=device.create_shader_module(wgpu::ShaderModuleDescriptor{
            label:Some("bae-render.cel.ink"),
            source:wgpu::ShaderSource::Wgsl(format!("@group(0) @binding(1) var features:{tex}<f32>;\nconst nsamples:i32={samples};\n{}",wgsl!("../../gpu/ink.wgsl").text()).into()),
        });
        let outline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("bae-render.cel.ink"),
            layout: None,
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: Some(wgpu::BlendState {
                        color: wgpu::BlendComponent {
                            src_factor: wgpu::BlendFactor::DstAlpha,
                            dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
                            operation: wgpu::BlendOperation::Add,
                        },
                        alpha: wgpu::BlendComponent::REPLACE,
                    }),
                    write_mask: wgpu::ColorWrites::COLOR,
                })],
            }),
            multiview_mask: None,
            cache: None,
        });
        Self {
            layout,
            palette,
            cameras: FxHashMap::default(),
            outline,
            features: features(device, size, samples),
            size,
        }
    }

    pub(super) fn prepare(
        &mut self,
        device: &wgpu::Device,
        node: &MeshNode,
        target: &GpuImage,
        samples: u32,
    ) -> Draw {
        let size = target.texture_size();
        if self.size != size {
            self.features = features(device, size, samples);
            self.size = size;
        }
        let mut offsets = Vec::new();
        let mut styles = Vec::new();
        let mut lines = false;
        let focal = if matches!(node.camera.projection, Projection::Perspective) {
            node.camera.zoom as f32
        } else {
            0.
        };
        for model in &node.models {
            offsets.push(styles.len() as u32);
            for (slot, source) in model.model.materials.iter().enumerate() {
                let style = model.toon.as_ref().map_or_else(Default::default, |t| {
                    let j = t.at(&source.name, slot);
                    let mut data=crate::toon::record(&j, node.linear, 1. / target.pixel_scale as f32, focal);
                    let [x,y,z]=model.model.centre;
                    data[14]=[x,y,z,model.model.size];
                    data
                });
                lines |= style[10..13].iter().any(|l| l[3] != 0.);
                styles.push(style);
            }
        }
        if styles.is_empty() {
            styles.push(Default::default());
        }
        let buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("bae-render.cel.colors"),
            contents: bytemuck::cast_slice(&styles),
            usage: wgpu::BufferUsages::STORAGE,
        });
        let palette = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("bae-render.cel.materials"),
            layout: &self.palette,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: buffer.as_entire_binding(),
            }],
        });
        let lines = lines.then(|| {
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("bae-render.cel.ink"),
                layout: &self.outline.get_bind_group_layout(0),
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: buffer.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::TextureView(&self.features),
                    },
                ],
            })
        });
        Draw {
            offsets,
            palette,
            lines,
        }
    }

    pub(super) fn camera(
        &mut self,
        device: &wgpu::Device,
        module: &wgpu::ShaderModule,
        format: wgpu::TextureFormat,
        cull: Option<wgpu::Face>,
        samples: u32,
    ) -> wgpu::RenderPipeline {
        self.cameras
            .entry(cull)
            .or_insert_with(|| {
                camera_pipeline(device, module, &self.layout, (format, cull, samples), true)
            })
            .clone()
    }

    pub(super) fn paint(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        target: &GpuImage,
        draw: Draw,
    ) -> usize {
        let Some(group) = draw.lines else {
            return 0;
        };
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("bae-render.cel.ink"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &target.view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Load,
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        let [w, h] = target.texel_size();
        pass.set_scissor_rect(0, 0, w.max(1), h.max(1));
        pass.set_pipeline(&self.outline);
        pass.set_bind_group(0, &group, &[]);
        pass.draw(0..3, 0..1);
        1
    }
}
