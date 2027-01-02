//! 3D model layers ([`crate::graph::MeshNode`], `gpu/mesh.wgsl`): the model's
//! triangles drawn through the comp's camera into the node's target with a
//! depth buffer. Vertex, index and texture data are uploaded once per model
//! and kept (per device) while the model lives. Environment light maps
//! (`exec/env.rs`) live here too: models read them, and the background
//! ([`crate::graph::SkyNode`]) draws them.

mod ink;

use std::sync::{Arc, Weak};

use bae_gpu::wgpu;
use bae_gpu::wgpu::util::DeviceExt;
use glam::{DMat4, DVec3};
use rustc_hash::FxHashMap;

use super::env::{self, EnvPipelines};
use super::pose::{self, GpuBody, GpuPose, MOVING_FLOATS, PosePipelines};
use crate::camera::Projection;
use crate::graph::{MeshModel, MeshNode, SkyNode};
use crate::light::{Falloff, LightKind};
use crate::model::{Model, Shown};
use crate::packed::wgsl;
use crate::source::GpuImage;

const DEPTH: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;
/// Camera depth (hi, lo halves) and alpha of each pixel, for the planes
/// drawn over the models (filterable, so the composite can bind it).
pub(crate) const DEPTH_OUT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
/// Lights a model is lit by at most.
const MAX_LIGHTS: usize = 8;
/// Spot and parallel lights whose shadows fall on models (AE's Advanced 3D
/// casts model shadows from these two kinds), and their depth maps' side.
const MAX_SHADOW_LIGHTS: usize = 4;
const LIGHT_MAP_SIDE: u32 = 2048;
const LIGHT_MAP: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;
/// Sets of light maps kept (several model groups in a frame).
const MAX_LIGHT_MAP_SETS: usize = 2;

/// The light maps of one set of lights and casting models.
struct LightMaps {
    key: u64,
    layers: u32,
    texture: wgpu::Texture,
    view: wgpu::TextureView,
    /// The frame that last used them.
    used: u64,
}
/// Camera depth of the near plane (pixels).
const NEAR: f64 = 1.0;

/// Position, normal and tangent: what a clip of the file moves.
const MOVING: [wgpu::VertexAttribute; 3] =
    wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x3, 4 => Float32x4];
/// Both texture coordinates and the colour.
const FIXED: [wgpu::VertexAttribute; 3] =
    wgpu::vertex_attr_array![2 => Float32x2, 3 => Float32x2, 5 => Float32x4];
const FIXED_FLOATS: usize = 8;

fn vertex_layouts() -> [Option<wgpu::VertexBufferLayout<'static>>; 2] {
    let layout = |floats: usize, attributes| wgpu::VertexBufferLayout {
        array_stride: (floats * size_of::<f32>()) as u64,
        step_mode: wgpu::VertexStepMode::Vertex,
        attributes,
    };
    [
        Some(layout(MOVING_FLOATS, &MOVING)),
        Some(layout(FIXED_FLOATS, &FIXED)),
    ]
}

struct GpuPart {
    /// [`MOVING`] as the file left it.
    rest: wgpu::Buffer,
    /// [`FIXED`].
    fixed: wgpu::Buffer,
    indices: wgpu::Buffer,
    count: u32,
    material: usize,
    centre: DVec3,
}

struct GpuMaterial {
    uniform: wgpu::Buffer,
    group: wgpu::BindGroup,
    blend: bool,
    double_sided: bool,
}

fn draw_part(
    pass: &mut wgpu::RenderPass<'_>,
    part: &GpuPart,
    moving: &wgpu::Buffer,
    material: &GpuMaterial,
    offset: u32,
) {
    pass.set_bind_group(1, &material.group, &[]);
    pass.set_vertex_buffer(0, moving.slice(..));
    pass.set_vertex_buffer(1, part.fixed.slice(..));
    pass.set_index_buffer(part.indices.slice(..), wgpu::IndexFormat::Uint32);
    let index = offset + part.material as u32;
    pass.draw_indexed(0..part.count, 0, index..index + 1);
}

/// A model on the GPU.
struct GpuModel {
    paint: crate::model::Paint,
    model: Weak<Model>,
    parts: Vec<GpuPart>,
    materials: Vec<GpuMaterial>,
    /// What moves in it, uploaded with its first pose.
    bodies: Option<Vec<GpuBody>>,
}

/// What to draw a model with: its data, and its pose's place in
/// [`MeshPipelines::poses`] (while the frame records).
type Drawn = (usize, Option<usize>);

/// Single-pass attachments. Only the resolved colour and depth data survive
/// the pass. On tile GPUs the multisampled textures can stay in tile memory.
struct Attachments {
    size: [u32; 2],
    format: wgpu::TextureFormat,
    count: u32,
    depth: wgpu::TextureView,
    msaa: Option<[wgpu::TextureView; 2]>,
}

impl Attachments {
    fn new(device: &wgpu::Device, size: [u32; 2], format: wgpu::TextureFormat, count: u32) -> Self {
        let attachment = |format| {
            device
                .create_texture(&wgpu::TextureDescriptor {
                    label: Some("bae-render.mesh.transient"),
                    size: wgpu::Extent3d {
                        width: size[0],
                        height: size[1],
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 1,
                    sample_count: count,
                    dimension: wgpu::TextureDimension::D2,
                    format,
                    usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                        | wgpu::TextureUsages::TRANSIENT_ATTACHMENT,
                    view_formats: &[],
                })
                .create_view(&Default::default())
        };
        Self {
            size,
            format,
            count,
            depth: attachment(DEPTH),
            msaa: (count > 1).then(|| [attachment(format), attachment(DEPTH_OUT)]),
        }
    }

    /// `output` is `None` where nobody reads it: only the samples have it.
    fn color<'a>(
        &'a self,
        slot: usize,
        output: Option<&'a wgpu::TextureView>,
    ) -> Option<wgpu::RenderPassColorAttachment<'a>> {
        let (view, resolve_target, store) = match &self.msaa {
            Some(msaa) => (&msaa[slot], output, wgpu::StoreOp::Discard),
            None => (output?, None, wgpu::StoreOp::Store),
        };
        Some(wgpu::RenderPassColorAttachment {
            view,
            depth_slice: None,
            resolve_target,
            ops: wgpu::Operations {
                load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                store,
            },
        })
    }
}

/// The mesh pipelines (per working format) and the models uploaded.
pub(crate) struct MeshPipelines {
    module: wgpu::ShaderModule,
    frame_layout: wgpu::BindGroupLayout,
    material_layout: wgpu::BindGroupLayout,
    env_layout: wgpu::BindGroupLayout,
    pipeline_layout: wgpu::PipelineLayout,
    pipelines: FxHashMap<(wgpu::TextureFormat, Option<wgpu::Face>, u32), wgpu::RenderPipeline>,
    sampler: wgpu::Sampler,
    mips: Option<super::mips::Mips>,
    /// Untextured materials sample it.
    white: Option<wgpu::TextureView>,
    models: FxHashMap<usize, GpuModel>,
    pose: Option<PosePipelines>,
    /// The poses of this frame and the last.
    poses: Vec<GpuPose>,
    attachments: Option<Attachments>,
    ink: FxHashMap<(wgpu::TextureFormat, u32), ink::Ink>,
    env: EnvPipelines,
    /// Bound when no environment light has a picture.
    no_env: wgpu::TextureView,
    /// The hidden light of comps without lights, made when one has models, and
    /// what is bound elsewhere.
    studio: Option<wgpu::TextureView>,
    no_studio: wgpu::TextureView,
    /// Model shadows in receivers' shadow maps.
    shadow: Option<(wgpu::BindGroupLayout, wgpu::RenderPipeline)>,
    /// Light-view depth of the models casting shadows on models.
    caster: Option<wgpu::RenderPipeline>,
    /// Light-view depth of the planes casting shadows on models.
    plane_caster: Option<(wgpu::BindGroupLayout, wgpu::RenderPipeline)>,
    /// Light maps kept across frames (redrawn only when their lights or
    /// casters change).
    light_maps: Vec<LightMaps>,
    frame: u64,
    /// Bound when no light's shadows fall on models.
    no_light_map: wgpu::TextureView,
    compare: wgpu::Sampler,
}

/// What [`MeshPipelines::compile`] makes ready.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Need {
    /// Models of opaque materials, and the picture behind them.
    Opaque(wgpu::TextureFormat),
    /// Models of materials that let light through (their back, then their front).
    SeeThrough(wgpu::TextureFormat),
    /// Shadows on models, and those of models on other layers.
    Shadows,
    /// Models a clip of their file moves.
    Poses,
}

/// Whether `node` draws with [`Need::SeeThrough`]; `true` also where only a
/// texture's pixels tell.
pub(crate) fn maybe_see_through(node: &MeshNode) -> bool {
    use crate::model::AlphaMode;
    node.models
        .iter()
        .flat_map(|m| &m.model.materials)
        .any(|m| {
            m.transmission > 0.
                || match m.alpha_mode {
                    AlphaMode::Auto => m.base_color[3] < 1. || m.base_texture.is_some(),
                    AlphaMode::Blend => true,
                    _ => false,
                }
        })
}

/// Whether lights may cast shadows on `node`'s models.
pub(crate) fn may_have_shadows(node: &MeshNode) -> bool {
    (node.models.iter().any(|m| m.casts_shadows) || !node.planes.is_empty())
        && node
            .models
            .iter()
            .any(|m| m.accepts_shadows && !m.lights.is_empty())
}

/// The pass through the camera, for a key of [`MeshPipelines::pipelines`].
fn camera_pipeline(
    device: &wgpu::Device,
    module: &wgpu::ShaderModule,
    layout: &wgpu::PipelineLayout,
    (format, cull, count): (wgpu::TextureFormat, Option<wgpu::Face>, u32),
    cel: bool,
) -> wgpu::RenderPipeline {
    crate::compiling("3D models");
    let target = |format, blend| {
        Some(wgpu::ColorTargetState {
            format,
            blend,
            write_mask: wgpu::ColorWrites::ALL,
        })
    };
    let targets = [
        target(
            format,
            cull.map(|_| wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
        ),
        target(DEPTH_OUT, None),
        target(DEPTH_OUT, None),
    ];
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("bae-render.mesh"),
        layout: Some(layout),
        vertex: wgpu::VertexState {
            module,
            entry_point: Some(if cel { "vs_cel" } else { "vs_mesh" }),
            compilation_options: Default::default(),
            buffers: &vertex_layouts(),
        },
        primitive: wgpu::PrimitiveState {
            cull_mode: cull,
            ..Default::default()
        },
        depth_stencil: Some(wgpu::DepthStencilState {
            format: DEPTH,
            depth_write_enabled: Some(cull.is_none()),
            depth_compare: Some(wgpu::CompareFunction::Greater),
            stencil: wgpu::StencilState::default(),
            bias: wgpu::DepthBiasState::default(),
        }),
        multisample: wgpu::MultisampleState {
            count,
            ..Default::default()
        },
        fragment: Some(wgpu::FragmentState {
            module,
            entry_point: Some(if cel { "fs_cel" } else { "fs_mesh" }),
            compilation_options: wgpu::PipelineCompilationOptions {
                constants: &[("SAMPLES", f64::from(count))],
                ..Default::default()
            },
            targets: &targets[..if cel { 3 } else { 2 }],
        }),
        multiview_mask: None,
        cache: None,
    })
}

/// See [`MeshPipelines::shadow_pipeline`].
fn shadow_pipeline(
    device: &wgpu::Device,
    material_layout: &wgpu::BindGroupLayout,
) -> (wgpu::BindGroupLayout, wgpu::RenderPipeline) {
    crate::compiling("the shadows of 3D models");
    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("bae-render.mesh.shadow"),
        source: wgpu::ShaderSource::Wgsl(
            [
                wgsl!("../gpu/mesh_material.wgsl"),
                wgsl!("../gpu/model_shadow.wgsl"),
            ]
            .concat()
            .into(),
        ),
    });
    let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("bae-render.mesh.shadow"),
        entries: &[wgpu::BindGroupLayoutEntry {
            binding: 0,
            visibility: wgpu::ShaderStages::VERTEX | wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Uniform,
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        }],
    });
    let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("bae-render.mesh.shadow"),
        bind_group_layouts: &[Some(&layout), Some(material_layout)],
        immediate_size: 0,
    });

    let min = wgpu::BlendComponent {
        src_factor: wgpu::BlendFactor::One,
        dst_factor: wgpu::BlendFactor::One,
        operation: wgpu::BlendOperation::Min,
    };
    let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("bae-render.mesh.shadow"),
        layout: Some(&pipeline_layout),
        vertex: wgpu::VertexState {
            module: &module,
            entry_point: Some("vs_shadow"),
            compilation_options: Default::default(),
            buffers: &vertex_layouts(),
        },
        primitive: wgpu::PrimitiveState::default(),
        depth_stencil: None,
        multisample: wgpu::MultisampleState::default(),
        fragment: Some(wgpu::FragmentState {
            module: &module,
            entry_point: Some("fs_shadow"),
            compilation_options: Default::default(),
            targets: &[Some(wgpu::ColorTargetState {
                format: super::shadowmap::FORMAT,
                blend: Some(wgpu::BlendState {
                    color: min,
                    alpha: min,
                }),
                write_mask: wgpu::ColorWrites::COLOR,
            })],
        }),
        multiview_mask: None,
        cache: None,
    });
    (layout, pipeline)
}

/// See [`MeshPipelines::caster_pipeline`].
fn caster_pipeline(
    device: &wgpu::Device,
    shadow_layout: &wgpu::BindGroupLayout,
    material_layout: &wgpu::BindGroupLayout,
) -> wgpu::RenderPipeline {
    crate::compiling("the shadows of 3D models");
    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("bae-render.mesh.caster"),
        source: wgpu::ShaderSource::Wgsl(
            [
                wgsl!("../gpu/mesh_material.wgsl"),
                wgsl!("../gpu/model_shadow.wgsl"),
            ]
            .concat()
            .into(),
        ),
    });
    let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("bae-render.mesh.caster"),
        bind_group_layouts: &[Some(shadow_layout), Some(material_layout)],
        immediate_size: 0,
    });

    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("bae-render.mesh.caster"),
        layout: Some(&pipeline_layout),
        vertex: wgpu::VertexState {
            module: &module,
            entry_point: Some("vs_shadow"),
            compilation_options: Default::default(),
            buffers: &vertex_layouts(),
        },
        primitive: wgpu::PrimitiveState::default(),
        depth_stencil: Some(wgpu::DepthStencilState {
            format: LIGHT_MAP,
            depth_write_enabled: Some(true),
            depth_compare: Some(wgpu::CompareFunction::Less),
            stencil: wgpu::StencilState::default(),
            // Slope-scaled: no acne on surfaces facing away from the light.
            bias: wgpu::DepthBiasState {
                constant: 2,
                slope_scale: 2.0,
                clamp: 0.0,
            },
        }),
        multisample: wgpu::MultisampleState::default(),
        fragment: Some(wgpu::FragmentState {
            module: &module,
            entry_point: Some("fs_caster"),
            compilation_options: Default::default(),
            targets: &[],
        }),
        multiview_mask: None,
        cache: None,
    })
}

/// See [`MeshPipelines::plane_caster_pipeline`].
fn plane_caster_pipeline(device: &wgpu::Device) -> (wgpu::BindGroupLayout, wgpu::RenderPipeline) {
    crate::compiling("the shadows of 3D models");
    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("bae-render.mesh.plane-caster"),
        source: wgpu::ShaderSource::Wgsl(
            [
                wgsl!("../gpu/mesh_material.wgsl"),
                wgsl!("../gpu/model_shadow.wgsl"),
            ]
            .concat()
            .into(),
        ),
    });
    let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("bae-render.mesh.plane-caster"),
        entries: &[
            wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX | wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 1,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: true },
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 2,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                count: None,
            },
        ],
    });
    let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("bae-render.mesh.plane-caster"),
        bind_group_layouts: &[Some(&layout)],
        immediate_size: 0,
    });
    let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("bae-render.mesh.plane-caster"),
        layout: Some(&pipeline_layout),
        vertex: wgpu::VertexState {
            module: &module,
            entry_point: Some("vs_plane"),
            compilation_options: Default::default(),
            buffers: &[],
        },
        primitive: wgpu::PrimitiveState::default(),
        depth_stencil: Some(wgpu::DepthStencilState {
            format: LIGHT_MAP,
            depth_write_enabled: Some(true),
            depth_compare: Some(wgpu::CompareFunction::Less),
            stencil: wgpu::StencilState::default(),
            bias: wgpu::DepthBiasState {
                constant: 2,
                slope_scale: 2.0,
                clamp: 0.0,
            },
        }),
        multisample: wgpu::MultisampleState::default(),
        fragment: Some(wgpu::FragmentState {
            module: &module,
            entry_point: Some("fs_plane"),
            compilation_options: Default::default(),
            targets: &[],
        }),
        multiview_mask: None,
        cache: None,
    });
    (layout, pipeline)
}

impl MeshPipelines {
    pub(crate) fn new(device: &wgpu::Device) -> Self {
        super::studio::texels();
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("bae-render.mesh"),
            source: wgpu::ShaderSource::Wgsl(
                [
                    wgsl!("../gpu/mesh_material.wgsl"),
                    wgsl!("../gpu/surface.wgsl"),
                    wgsl!("../gpu/mesh.wgsl"),
                    wgsl!("../gpu/toon.wgsl"),
                ]
                .concat()
                .into(),
            ),
        });
        let uniform = |binding, visibility| wgpu::BindGroupLayoutEntry {
            binding,
            visibility,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Uniform,
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        };
        let frame_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("bae-render.mesh.frame"),
            entries: &[uniform(
                0,
                wgpu::ShaderStages::VERTEX | wgpu::ShaderStages::FRAGMENT,
            )],
        });
        let sampled_texture = |binding| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Float { filterable: true },
                view_dimension: wgpu::TextureViewDimension::D2,
                multisampled: false,
            },
            count: None,
        };
        let material_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("bae-render.mesh.material"),
            entries: &[
                uniform(0, wgpu::ShaderStages::FRAGMENT),
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
                sampled_texture(2),
                sampled_texture(3),
                sampled_texture(4),
                sampled_texture(5),
                sampled_texture(6),
                sampled_texture(7),
            ],
        });
        let env_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("bae-render.mesh.env"),
            entries: &[
                sampled_texture(0),
                sampled_texture(1),
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Depth,
                        view_dimension: wgpu::TextureViewDimension::D2Array,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 4,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Comparison),
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 5,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D3,
                        multisampled: false,
                    },
                    count: None,
                },
            ],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("bae-render.mesh"),
            bind_group_layouts: &[
                Some(&frame_layout),
                Some(&material_layout),
                Some(&env_layout),
            ],
            immediate_size: 0,
        });
        let no_env = device
            .create_texture(&wgpu::TextureDescriptor {
                label: Some("bae-render.mesh.no-env"),
                size: wgpu::Extent3d {
                    width: 1,
                    height: 1,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: env::FORMAT,
                usage: wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            })
            .create_view(&Default::default());
        let no_light_map = device
            .create_texture(&wgpu::TextureDescriptor {
                label: Some("bae-render.mesh.no-light-map"),
                size: wgpu::Extent3d {
                    width: 1,
                    height: 1,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: LIGHT_MAP,
                usage: wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            })
            .create_view(&wgpu::TextureViewDescriptor {
                dimension: Some(wgpu::TextureViewDimension::D2Array),
                ..Default::default()
            });
        let compare = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("bae-render.mesh.light-map"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            compare: Some(wgpu::CompareFunction::LessEqual),
            ..Default::default()
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("bae-render.mesh"),
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::Repeat,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            anisotropy_clamp: 8,
            ..Default::default()
        });
        Self {
            module,
            frame_layout,
            material_layout,
            env_layout,
            pipeline_layout,
            pipelines: FxHashMap::default(),
            sampler,
            mips: None,
            white: None,
            models: FxHashMap::default(),
            pose: None,
            poses: Vec::new(),
            attachments: None,
            ink: FxHashMap::default(),
            env: EnvPipelines::new(device),
            no_env,
            studio: None,
            no_studio: super::studio::none(device),
            shadow: None,
            caster: None,
            plane_caster: None,
            light_maps: Vec::new(),
            frame: 0,
            no_light_map,
            compare,
        }
    }

    /// Compiles what `need` draws with and `slot` does not have yet. The lock
    /// is not held meanwhile: other threads draw with what there is.
    pub(crate) fn compile(
        slot: &parking_lot::Mutex<Option<Self>>,
        device: &wgpu::Device,
        need: Need,
    ) {
        if slot.lock().is_none() {
            let new = Self::new(device);
            slot.lock().get_or_insert(new);
        }
        let with = |f: &mut dyn FnMut(&mut Self)| f(slot.lock().as_mut().expect("made above"));
        let mut kit = None;
        with(&mut |p| {
            kit = Some((
                p.module.clone(),
                p.pipeline_layout.clone(),
                p.material_layout.clone(),
                p.env.kit(),
            ));
        });
        let (module, layout, material_layout, sky) = kit.expect("set above");
        let camera = |format, culls: &[Option<wgpu::Face>]| {
            // The multisampled ones only where the format resolves.
            let counts: &[u32] = match format {
                wgpu::TextureFormat::Rgba16Float => &[4, 1],
                _ => &[1],
            };
            for &count in counts {
                for &cull in culls {
                    let key = (format, cull, count);
                    if slot
                        .lock()
                        .as_ref()
                        .is_some_and(|p| p.pipelines.contains_key(&key))
                    {
                        continue;
                    }
                    let made = camera_pipeline(device, &module, &layout, key, false);
                    with(&mut |p| {
                        p.pipelines.entry(key).or_insert_with(|| made.clone());
                    });
                }
            }
        };
        match need {
            Need::Poses => {
                let made = PosePipelines::new(device);
                with(&mut |p| {
                    p.pose.get_or_insert_with(|| made.clone());
                });
            }
            Need::Opaque(format) => {
                camera(format, &[None]);
                let made = sky.sky(device, format);
                with(&mut |p| p.env.keep_sky(format, &made));
            }
            Need::SeeThrough(format) => {
                camera(format, &[Some(wgpu::Face::Front), Some(wgpu::Face::Back)]);
            }
            Need::Shadows => {
                let shadow = shadow_pipeline(device, &material_layout);
                let caster = caster_pipeline(device, &shadow.0, &material_layout);
                let plane = plane_caster_pipeline(device);
                with(&mut |p| {
                    // All or none: the caster is laid out as the shadow is.
                    if p.shadow.is_none() && p.caster.is_none() {
                        p.shadow = Some(shadow.clone());
                        p.caster = Some(caster.clone());
                    }
                    p.plane_caster.get_or_insert_with(|| plane.clone());
                });
            }
        }
    }

    /// Light-view depth of planes (alpha-tested quads).
    fn plane_caster_pipeline(
        &mut self,
        device: &wgpu::Device,
    ) -> (wgpu::BindGroupLayout, wgpu::RenderPipeline) {
        self.plane_caster
            .get_or_insert_with(|| plane_caster_pipeline(device))
            .clone()
    }

    /// Light-view depth of models (the light maps).
    fn caster_pipeline(&mut self, device: &wgpu::Device) -> wgpu::RenderPipeline {
        let layout = self.shadow_pipeline(device).0.clone();
        self.caster
            .get_or_insert_with(|| caster_pipeline(device, &layout, &self.material_layout))
            .clone()
    }

    /// The light maps of `key` (lights, their projections and the casting
    /// models), at least `layers` of them, and whether they must be drawn:
    /// kept across frames, so a still scene draws them once.
    fn light_maps(
        &mut self,
        device: &wgpu::Device,
        key: u64,
        layers: u32,
    ) -> (wgpu::Texture, wgpu::TextureView, bool) {
        let frame = self.frame;
        if let Some(m) = self.light_maps.iter_mut().find(|m| m.key == key) {
            m.used = frame;
            return (m.texture.clone(), m.view.clone(), false);
        }
        // Reuse maps no frame needs any more, else make new ones.
        if let Some(m) = self
            .light_maps
            .iter_mut()
            .filter(|m| m.used != frame && m.layers >= layers)
            .min_by_key(|m| m.used)
        {
            m.key = key;
            m.used = frame;
            return (m.texture.clone(), m.view.clone(), true);
        }
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("bae-render.mesh.light-maps"),
            size: wgpu::Extent3d {
                width: LIGHT_MAP_SIDE,
                height: LIGHT_MAP_SIDE,
                depth_or_array_layers: layers,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: LIGHT_MAP,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let view = texture.create_view(&wgpu::TextureViewDescriptor {
            dimension: Some(wgpu::TextureViewDimension::D2Array),
            ..Default::default()
        });
        if self.light_maps.len() >= MAX_LIGHT_MAP_SETS
            && let Some(oldest) = self
                .light_maps
                .iter()
                .enumerate()
                .filter(|(_, m)| m.used != frame)
                .min_by_key(|(_, m)| m.used)
                .map(|(i, _)| i)
        {
            self.light_maps.remove(oldest);
        }
        self.light_maps.push(LightMaps {
            key,
            layers,
            texture: texture.clone(),
            view: view.clone(),
            used: frame,
        });
        (texture, view, true)
    }

    /// The model shadow pipeline (into [`super::shadowmap::FORMAT`] maps).
    fn shadow_pipeline(
        &mut self,
        device: &wgpu::Device,
    ) -> &(wgpu::BindGroupLayout, wgpu::RenderPipeline) {
        self.shadow
            .get_or_insert_with(|| shadow_pipeline(device, &self.material_layout))
    }

    fn pipeline(
        &mut self,
        device: &wgpu::Device,
        format: wgpu::TextureFormat,
        cull: Option<wgpu::Face>,
        count: u32,
    ) -> &wgpu::RenderPipeline {
        let (module, layout) = (&self.module, &self.pipeline_layout);
        let key = (format, cull, count);
        self.pipelines
            .entry(key)
            .or_insert_with(|| camera_pipeline(device, module, layout, key, false))
    }

    /// The model's GPU data (uploaded on first use; models gone are dropped).
    fn upload(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, model: &Arc<Model>) -> usize {
        self.models.retain(|_, g| g.model.strong_count() > 0);
        let key = Arc::as_ptr(model) as usize;
        if self
            .models
            .get(&key)
            .is_some_and(|g| std::ptr::eq(g.model.as_ptr(), Arc::as_ptr(model)))
        {
            return key;
        }
        let white = self
            .white
            .get_or_insert_with(|| texture(device, queue, 1, 1, &[255; 4]))
            .clone();
        // Two views of the same image: hardware decodes sRGB before
        // interpolation of what glows; the base colour's is decoded after it
        // (`albedo`), packed scalar data is linear.
        let mips = self
            .mips
            .get_or_insert_with(|| super::mips::Mips::new(device));
        let colors: Vec<_> = model
            .materials
            .iter()
            .flat_map(|m| [m.base_texture, m.emissive_texture])
            .flatten()
            .map(|t| t.index)
            .collect();
        let textures: Vec<_> = model
            .textures
            .iter()
            .enumerate()
            .map(|(i, t)| {
                let size = [t.width, t.height];
                let texture = mips.texture(device, queue, size, &t.rgba, colors.contains(&i));
                let color = texture.create_view(&wgpu::TextureViewDescriptor {
                    format: Some(wgpu::TextureFormat::Rgba8UnormSrgb),
                    ..Default::default()
                });
                (texture.create_view(&Default::default()), color)
            })
            .collect();
        let materials = model
            .materials
            .iter()
            .map(|m| {
                use crate::model::AlphaMode;
                let blend = match m.alpha_mode {
                    AlphaMode::Auto => {
                        m.base_color[3] < 1.
                            || m.base_texture
                                .and_then(|t| model.textures.get(t.index))
                                .is_some_and(|t| {
                                    t.rgba.as_chunks::<4>().0.iter().any(|c| c[3] < 255)
                                })
                    }
                    AlphaMode::Blend => true,
                    _ => false,
                };
                let cutoff = match m.alpha_mode {
                    AlphaMode::Mask(v) => v.max(0.),
                    _ if blend => -2.,
                    _ => -1.,
                };
                let mut data = Vec::<f32>::with_capacity(64);
                data.extend(m.base_color);
                data.extend([
                    m.metallic,
                    m.roughness,
                    m.normal_scale,
                    m.occlusion_strength,
                ]);
                data.extend(m.emissive);
                data.push(m.ior);
                let flags = [m.double_sided, m.srgb_colors].map(f32::from);
                data.extend([cutoff, m.transmission, flags[0], flags[1]]);
                let maps = [
                    m.base_texture,
                    m.metallic_roughness_texture,
                    m.normal_texture,
                    m.emissive_texture,
                    m.occlusion_texture,
                    m.transmission_texture,
                ];
                let mut entries = Vec::with_capacity(8);
                for (i, map) in maps.into_iter().enumerate() {
                    let mut view = &white;
                    if let Some(t) = map
                        && let Some((linear, color)) = textures.get(t.index)
                    {
                        view = if i == 3 { color } else { linear };
                        data.extend(t.transform[0]);
                        data.push(f32::from(t.uv1));
                        data.extend(t.transform[1]);
                        data.push(1.);
                    } else {
                        data.extend([0.; 8]);
                    }
                    entries.push(wgpu::BindGroupEntry {
                        binding: i as u32 + 2,
                        resource: wgpu::BindingResource::TextureView(view),
                    });
                }
                let uniform = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("bae-render.mesh.material"),
                    contents: bytemuck::cast_slice(&data),
                    usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                });
                entries.push(wgpu::BindGroupEntry {
                    binding: 0,
                    resource: uniform.as_entire_binding(),
                });
                entries.push(wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&self.sampler),
                });
                let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("bae-render.mesh.material"),
                    layout: &self.material_layout,
                    entries: &entries,
                });
                GpuMaterial {
                    uniform,
                    group,
                    blend: blend || m.transmission > 0.,
                    double_sided: m.double_sided,
                }
            })
            .collect();
        let parts = model
            .parts
            .iter()
            .filter(|p| !p.indices.is_empty())
            .map(|p| {
                let mut fixed: Vec<f32> = Vec::with_capacity(p.positions.len() * FIXED_FLOATS);
                for i in 0..p.positions.len() {
                    fixed.extend(p.uvs[i]);
                    fixed.extend(p.uvs1.get(i).copied().unwrap_or([0.; 2]));
                    fixed.extend(p.colors.get(i).copied().unwrap_or([1.; 4]));
                }
                let vertices = |data: &[f32]| {
                    device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                        label: Some("bae-render.mesh.vertices"),
                        contents: bytemuck::cast_slice(data),
                        usage: wgpu::BufferUsages::VERTEX,
                    })
                };
                let ib = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("bae-render.mesh.indices"),
                    contents: bytemuck::cast_slice(&p.indices),
                    usage: wgpu::BufferUsages::INDEX,
                });
                GpuPart {
                    rest: vertices(&pose::moving(p)),
                    fixed: vertices(&fixed),
                    indices: ib,
                    count: p.indices.len() as u32,
                    material: p.material,
                    centre: p
                        .positions
                        .iter()
                        .map(|v| glam::Vec3::from(*v).as_dvec3())
                        .sum::<DVec3>()
                        / p.positions.len() as f64,
                }
            })
            .collect();
        // Poses of a model that was at this place before. (Their own places
        // in the list are known to who draws now: none goes.)
        for pose in self.poses.iter_mut().filter(|p| p.model == key) {
            pose.model = 0;
        }
        self.models.insert(
            key,
            GpuModel {
                paint: Default::default(),
                model: Arc::downgrade(model),
                parts,
                materials,
                bodies: None,
            },
        );
        key
    }

    /// Everything [`Self::parts`] draws `model` with; its pose is computed in
    /// `encoder` unless a frame just had it.
    fn ready(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        owner: u64,
        model: &Shown,
    ) -> Drawn {
        let key = self.upload(device, queue, &model.model);
        let (Some(motion), Some(pose)) = (&model.motion, &model.pose) else {
            return (key, None);
        };
        let wanted = (owner, key, pose.key);
        let held = |p: &GpuPose| (p.owner, p.model, p.key) == wanted;
        if let Some(there) = self.poses.iter().position(held) {
            self.poses[there].used = self.frame;
            return (key, Some(there));
        }
        let gpu = self.models.get_mut(&key).expect("uploaded above");
        let bodies = &*(gpu.bodies).get_or_insert_with(|| GpuBody::of(device, motion));
        let parts = self
            .pose
            .get_or_insert_with(|| PosePipelines::new(device))
            .encode(device, encoder, motion, bodies, pose);
        self.poses.push(GpuPose {
            owner,
            model: key,
            key: pose.key,
            parts,
            used: self.frame,
        });
        (key, Some(self.poses.len() - 1))
    }

    /// The parts of a model made [`Self::ready`], each with the buffer of
    /// its positions.
    fn parts(&self, (model, pose): Drawn) -> impl Iterator<Item = (&GpuPart, &wgpu::Buffer)> {
        let posed = pose.map(|at| &self.poses[at]);
        let parts = self.models[&model].parts.iter().enumerate();
        parts.map(move |(i, part)| {
            let moving = posed.and_then(|p| p.parts.get(i));
            (part, moving.unwrap_or(&part.rest))
        })
    }
}

fn texture(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    w: u32,
    h: u32,
    rgba: &[u8],
) -> wgpu::TextureView {
    device
        .create_texture_with_data(
            queue,
            &wgpu::TextureDescriptor {
                label: Some("bae-render.mesh.texture"),
                size: wgpu::Extent3d {
                    width: w.max(1),
                    height: h.max(1),
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8Unorm,
                usage: wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[wgpu::TextureFormat::Rgba8UnormSrgb],
            },
            wgpu::util::TextureDataOrder::LayerMajor,
            rgba,
        )
        .create_view(&Default::default())
}

/// Camera space → clip space of a target covering `rect` (texels at
/// `scale` comp pixels each) of a `comp` pixels comp: AE's projection, depth
/// reversed (`near / z`).
fn clip_matrix(node: &MeshNode, rect: [f64; 4], scale: f64) -> DMat4 {
    let [rx, ry, rw, rh] = rect;
    let (w, h) = (f64::from(node.comp_size[0]), f64::from(node.comp_size[1]));
    let bx = 2.0 / rw * (w / 2.0 / scale - rx) - 1.0;
    let by = 1.0 - 2.0 / rh * (h / 2.0 / scale - ry);
    let rows = match node.camera.projection {
        Projection::Perspective => {
            let (ax, ay) = (
                2.0 * node.camera.zoom / (scale * rw),
                2.0 * node.camera.zoom / (scale * rh),
            );
            [
                [ax, 0.0, bx, 0.0],
                [0.0, -ay, by, 0.0],
                [0.0, 0.0, 0.0, NEAR],
                [0.0, 0.0, 1.0, 0.0],
            ]
        }
        Projection::Orthographic { scale: s } => {
            let (ax, ay) = (2.0 * s / (scale * rw), 2.0 * s / (scale * rh));
            [
                [ax, 0.0, 0.0, bx],
                [0.0, -ay, 0.0, by],
                [0.0, 0.0, -1e-5, 0.5],
                [0.0, 0.0, 0.0, 1.0],
            ]
        }
    };
    DMat4::from_cols_array_2d(&rows).transpose()
}

/// The frame uniform of `mesh.wgsl` (`levels`: the environment map's level
/// count, 0 without one).
/// `shadows`: the lights with a light map (layer = index) and their
/// view-projections.
fn frame_uniform(
    node: &MeshNode,
    model: &MeshModel,
    target: &GpuImage,
    linear: bool,
    levels: u32,
    shadows: &[(crate::light::Light, DMat4)],
) -> Vec<u8> {
    let s = target.pixel_scale;
    let r = target.rect;
    let rect = [
        f64::from(r.x0) / s,
        f64::from(r.y0) / s,
        f64::from(r.x1 - r.x0) / s,
        f64::from(r.y1 - r.y0) / s,
    ];
    let clip = clip_matrix(node, rect, s);
    let view = node.camera.view();
    let normal = model.matrix.inverse().transpose();
    let mut out: Vec<f32> = Vec::with_capacity(200);
    for m in [clip, view, model.matrix, normal] {
        out.extend(m.to_cols_array().map(|v| v as f32));
    }
    let eye: DVec3 = node.camera.eye();
    // An environment light lights through its picture's maps, or is the
    // hidden light.
    let lights: Vec<_> = model
        .lights
        .iter()
        .filter(|l| l.kind != LightKind::Environment)
        .take(MAX_LIGHTS)
        .collect();
    out.extend([
        eye.x as f32,
        eye.y as f32,
        eye.z as f32,
        lights.len() as f32,
    ]);
    let mat = model.material;
    out.extend([
        f32::from(!linear),
        model.opacity,
        mat.metal / 100.,
        model.matrix.determinant().signum() as f32,
    ]);
    out.extend([
        if mat.accepts_lights {
            mat.ambient / 100.
        } else {
            -1.
        },
        mat.diffuse / 50.,
        mat.specular_intensity / 50.,
        (6. / (mat.specular_shininess.max(0.) + 1.)).sqrt(),
    ]);
    match model.environment.as_ref().filter(|_| levels > 0) {
        Some(e) => {
            out.extend(e.rotation.to_cols_array().map(|v| v as f32));
            out.extend([e.tint[0], e.tint[1], e.tint[2], levels as f32]);
        }
        None => {
            out.extend(DMat4::IDENTITY.to_cols_array().map(|v| v as f32));
            out.extend(crate::light::studio_tint(&model.lights));
            out.push(0.0);
        }
    }
    for i in 0..MAX_LIGHTS {
        let Some(l) = lights.get(i) else {
            out.extend([0.0; 16]);
            out.extend(DMat4::IDENTITY.to_cols_array().map(|v| v as f32));
            out.extend([-1.0, 0.0, 0.0, 0.0]);
            continue;
        };
        let kind = match l.kind {
            LightKind::Ambient | LightKind::Environment => 0.0,
            LightKind::Parallel => 1.0,
            LightKind::Point => 2.0,
            LightKind::Spot => 3.0,
        };
        let falloff = match l.falloff {
            Falloff::None => 0.0,
            Falloff::Smooth => 1.0,
            Falloff::InverseSquareClamped => 2.0,
        };
        // A lamp below 0 takes no light from a model (After Effects 26.2.1).
        let k = (l.intensity / 100.0).max(0.0);
        let outer = (f64::from(l.cone_angle) / 2.0).to_radians();
        let inner = outer * (1.0 - f64::from(l.cone_feather) / 100.0);
        let p = l.position();
        let d = l.direction();
        out.extend([p.x as f32, p.y as f32, p.z as f32, kind]);
        out.extend([d.x as f32, d.y as f32, d.z as f32, falloff]);
        out.extend([l.color[0] * k, l.color[1] * k, l.color[2] * k, l.radius]);
        out.extend([
            outer.cos() as f32,
            inner.cos() as f32,
            l.falloff_distance,
            0.0,
        ]);
        match shadows
            .iter()
            .position(|(s, _)| s == *l)
            .filter(|_| model.accepts_shadows)
        {
            Some(layer) => {
                out.extend(shadows[layer].1.to_cols_array().map(|v| v as f32));
                out.extend([
                    layer as f32,
                    (l.shadow_darkness / 100.0).clamp(0.0, 1.0),
                    // Comparison bias in light-map depth.
                    2e-4,
                    1.0 / LIGHT_MAP_SIDE as f32,
                ]);
            }
            None => {
                out.extend(DMat4::IDENTITY.to_cols_array().map(|v| v as f32));
                out.extend([-1.0, 0.0, 0.0, 0.0]);
            }
        }
    }
    bytemuck::cast_slice(&out).to_vec()
}

/// The light-view projection of `light` covering `points` (comp space):
/// orthographic for a parallel light, a perspective cone for a spot light;
/// depth 0 near, 1 far. `None` for other lights or nothing in front.
fn light_view_projection(light: &crate::light::Light, points: &[DVec3]) -> Option<DMat4> {
    let z = light.direction();
    let up = if z.y.abs() > 0.99 { DVec3::Z } else { DVec3::Y };
    let x = up.cross(z).normalize();
    let y = z.cross(x);
    let eye = match light.kind {
        LightKind::Spot => light.position(),
        LightKind::Parallel => DVec3::ZERO,
        _ => return None,
    };
    let view =
        DMat4::from_cols(x.extend(0.0), y.extend(0.0), z.extend(0.0), eye.extend(1.0)).inverse();
    let local: Vec<DVec3> = points.iter().map(|p| view.transform_point3(*p)).collect();
    let (mut lo, mut hi) = (DVec3::splat(f64::MAX), DVec3::splat(f64::MIN));
    for p in &local {
        lo = lo.min(*p);
        hi = hi.max(*p);
    }
    if lo.x > hi.x {
        return None;
    }
    let rows = match light.kind {
        LightKind::Parallel => {
            let pad = (hi - lo).max_element() * 0.02 + 1.0;
            let (lo, hi) = (lo - DVec3::splat(pad), hi + DVec3::splat(pad));
            [
                [
                    2.0 / (hi.x - lo.x),
                    0.0,
                    0.0,
                    -(hi.x + lo.x) / (hi.x - lo.x),
                ],
                [
                    0.0,
                    2.0 / (hi.y - lo.y),
                    0.0,
                    -(hi.y + lo.y) / (hi.y - lo.y),
                ],
                [0.0, 0.0, 1.0 / (hi.z - lo.z), -lo.z / (hi.z - lo.z)],
                [0.0, 0.0, 0.0, 1.0],
            ]
        }
        _ => {
            if hi.z <= 1.0 {
                return None;
            }
            let far = hi.z * 1.01;
            let near = lo.z.max(far * 1e-3).max(1.0);
            let fov = (f64::from(light.cone_angle) + 10.0)
                .clamp(1.0, 170.0)
                .to_radians();
            let f = 1.0 / (fov / 2.0).tan();
            [
                [f, 0.0, 0.0, 0.0],
                [0.0, f, 0.0, 0.0],
                [0.0, 0.0, far / (far - near), -near * far / (far - near)],
                [0.0, 0.0, 1.0, 0.0],
            ]
        }
    };
    Some(DMat4::from_cols_array_2d(&rows).transpose() * view)
}

/// The samples per pixel of `node`'s pass.
pub(crate) fn samples(node: &MeshNode, format: wgpu::TextureFormat) -> u32 {
    // RGBA32F has no portable hardware resolve. The graph supersamples
    // those projects at four subpixel positions instead.
    if node.msaa && format == wgpu::TextureFormat::Rgba16Float {
        4
    } else {
        1
    }
}

/// Records the models of `node` into `target`, with each pixel's camera
/// depth and alpha into `depth_out` ([`DEPTH_OUT`], same size; `None`, with
/// several [`samples`] only: nothing reads it).
/// `environments`: per model, its environment picture's node key and image
/// (`None` when its maps are built). Returns the number of draws.
#[allow(clippy::too_many_arguments)]
pub(crate) fn encode(
    pipelines: &mut Option<MeshPipelines>,
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    encoder: &mut wgpu::CommandEncoder,
    owner: u64,
    format: wgpu::TextureFormat,
    node: &MeshNode,
    environments: &[Option<(u64, Option<GpuImage>)>],
    planes: &[(u64, Option<GpuImage>)],
    target: &GpuImage,
    depth_out: Option<&GpuImage>,
) -> usize {
    let p = pipelines.get_or_insert_with(|| MeshPipelines::new(device));
    let size = target.texture_size();
    let samples = samples(node, format);
    p.pipeline(device, format, None, samples);
    let shadows = light_shadows(node);
    let (light_maps, map_draws) = if shadows.is_empty() {
        (p.no_light_map.clone(), 0)
    } else {
        draw_light_maps(p, device, queue, encoder, owner, node, planes, &shadows)
    };
    // Per model: its GPU data, frame bind group and environment bind group.
    let mut draws = Vec::with_capacity(node.models.len());
    for (i, model) in node.models.iter().enumerate() {
        let drawn = p.ready(device, queue, encoder, owner, &model.model);
        let gpu = p.models.get_mut(&drawn.0).expect("prepared above");
        if gpu.paint != model.paint {
            for (material, uploaded) in model.model.materials.iter().zip(&gpu.materials) {
                if let Some(slot) = material.paint_slot
                    && gpu.paint.color(slot) != model.paint.color(slot)
                {
                    let [r, g, b, _] = material.base_color;
                    let rgb = model.paint.color(slot).unwrap_or([r, g, b]);
                    queue.write_buffer(&uploaded.uniform, 0, bytemuck::bytes_of(&rgb));
                }
            }
            gpu.paint = model.paint;
        }
        let map = match (
            &model.environment,
            environments.get(i).and_then(Option::as_ref),
        ) {
            (Some(e), Some((key, image))) => {
                p.env
                    .map(device, encoder, *key, image.as_ref(), e.width, node.linear)
            }
            _ => None,
        };
        // As the shader has it: no light with a picture.
        let lit = crate::light::studio_tint(&model.lights) != [0.0; 3];
        let studio = match (map.is_some(), lit) {
            (false, true) => &*p
                .studio
                .get_or_insert_with(|| super::studio::upload(device, queue)),
            _ => &p.no_studio,
        };
        let env_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("bae-render.mesh.env"),
            layout: &p.env_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(
                        map.as_ref().map_or(&p.no_env, |m| &m.view),
                    ),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(
                        map.as_ref().map_or(&p.no_env, |m| &m.irradiance),
                    ),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::Sampler(&p.env.sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::TextureView(&light_maps),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: wgpu::BindingResource::Sampler(&p.compare),
                },
                wgpu::BindGroupEntry {
                    binding: 5,
                    resource: wgpu::BindingResource::TextureView(studio),
                },
            ],
        });
        let levels = map.as_ref().map_or(0, |m| m.levels);
        let uniform = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("bae-render.mesh.frame"),
            contents: &frame_uniform(node, model, target, node.linear, levels, &shadows),
            usage: wgpu::BufferUsages::UNIFORM,
        });
        let frame = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("bae-render.mesh.frame"),
            layout: &p.frame_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: uniform.as_entire_binding(),
            }],
        });
        draws.push((drawn, frame, env_group));
    }
    let mut transparent = Vec::new();
    for (i, ((key, _), _, _)) in draws.iter().enumerate() {
        let gpu = &p.models[key];
        let matrix = node.models[i].matrix;
        for (part_id, part) in gpu.parts.iter().enumerate() {
            if gpu.materials[part.material].blend {
                let z = (node.camera.view() * matrix)
                    .transform_point3(part.centre)
                    .z;
                transparent.push((z, i, part_id, matrix.determinant() < 0.));
            }
        }
    }
    if !transparent.is_empty() {
        transparent.sort_by(|a, b| b.0.total_cmp(&a.0));
        for face in [wgpu::Face::Front, wgpu::Face::Back] {
            p.pipeline(device, format, Some(face), samples);
        }
    }
    let [w, h] = target.texel_size();
    if p.attachments
        .as_ref()
        .is_none_or(|a| (a.size, a.format, a.count) != (size, format, samples))
    {
        p.attachments = Some(Attachments::new(device, size, format, samples));
    }
    let cel = node.models.iter().any(|m| m.toon.is_some());
    let mut cameras = FxHashMap::default();
    let ink = if cel {
        let ink = p.ink.entry((format, samples)).or_insert_with(|| {
            ink::Ink::new(
                device,
                format,
                samples,
                size,
                [&p.frame_layout, &p.material_layout, &p.env_layout],
            )
        });
        for side in [None, Some(wgpu::Face::Front), Some(wgpu::Face::Back)] {
            if side.is_none() || !transparent.is_empty() {
                cameras.insert(side, ink.camera(device, &p.module, format, side, samples));
            }
        }
        Some(ink.prepare(device, node, target, samples))
    } else {
        None
    };
    let pipeline = |side| {
        cameras
            .get(&side)
            .unwrap_or_else(|| &p.pipelines[&(format, side, samples)])
    };
    let attachments = p.attachments.as_ref().unwrap();
    let features = cel.then(|| wgpu::RenderPassColorAttachment {
        view: &p.ink[&(format, samples)].features,
        depth_slice: None,
        resolve_target: None,
        ops: wgpu::Operations {
            load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
            store: wgpu::StoreOp::Store,
        },
    });
    let targets = [
        attachments.color(0, Some(&target.view)),
        attachments.color(1, depth_out.map(|d| &d.view)),
        features,
    ];
    let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some("bae-render.mesh"),
        color_attachments: &targets[..if cel { 3 } else { 2 }],
        depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
            view: &attachments.depth,
            depth_ops: Some(wgpu::Operations {
                load: wgpu::LoadOp::Clear(0.0),
                store: wgpu::StoreOp::Discard,
            }),
            stencil_ops: None,
        }),
        timestamp_writes: None,
        occlusion_query_set: None,
        multiview_mask: None,
    });
    pass.set_viewport(0.0, 0.0, w.max(1) as f32, h.max(1) as f32, 0.0, 1.0);
    pass.set_scissor_rect(0, 0, w.max(1), h.max(1));
    pass.set_pipeline(pipeline(None));
    if let Some(draw) = &ink {
        pass.set_bind_group(3, &draw.palette, &[]);
    }
    let offset = |i: usize| ink.as_ref().map_or(0, |draw| draw.offsets[i]);
    let mut count = map_draws;
    for (i, (drawn, frame, env_group)) in draws.iter().enumerate() {
        pass.set_bind_group(0, frame, &[]);
        pass.set_bind_group(2, env_group, &[]);
        let gpu = &p.models[&drawn.0];
        for (part, moving) in p.parts(*drawn) {
            let material = &gpu.materials[part.material];
            if !material.blend {
                draw_part(&mut pass, part, moving, material, offset(i));
                count += 1;
            }
        }
    }
    // Back-to-front transparency tests against opaque depth without
    // rejecting other blended surfaces. Draw both sides of thin shells.
    for (_, i, part_id, mirrored) in transparent {
        let (drawn, frame, env_group) = &draws[i];
        let gpu = &p.models[&drawn.0];
        let Some((part, moving)) = p.parts(*drawn).nth(part_id) else {
            continue;
        };
        let material = &gpu.materials[part.material];
        pass.set_bind_group(0, frame, &[]);
        pass.set_bind_group(2, env_group, &[]);
        for back in [true, false] {
            if back && !material.double_sided {
                continue;
            }
            let cull = if back != mirrored {
                wgpu::Face::Front
            } else {
                wgpu::Face::Back
            };
            pass.set_pipeline(pipeline(Some(cull)));
            draw_part(&mut pass, part, moving, material, offset(i));
            count += 1;
        }
    }
    drop(pass);
    if let Some(draw) = ink {
        count += p.ink[&(format, samples)].paint(encoder, target, draw);
    }
    count
}

/// Draws an environment light's picture behind the layers into `target`
/// (`key`: the picture node's key; its maps are built once, `image` is
/// `None` when they were already built).
#[allow(clippy::too_many_arguments)]
pub(crate) fn encode_sky(
    pipelines: &mut Option<MeshPipelines>,
    device: &wgpu::Device,
    encoder: &mut wgpu::CommandEncoder,
    format: wgpu::TextureFormat,
    node: &SkyNode,
    key: u64,
    image: Option<&GpuImage>,
    target: &GpuImage,
) {
    let p = pipelines.get_or_insert_with(|| MeshPipelines::new(device));
    let e = &node.environment;
    let map = p.env.map(device, encoder, key, image, e.width, node.linear);
    p.env
        .sky(device, encoder, format, node, map.as_ref(), target);
}

impl MeshPipelines {
    /// Starts a frame for the environment maps.
    pub(crate) fn begin_frame(&mut self) {
        self.env.begin_frame();
        self.frame += 1;
        let frame = self.frame;
        self.poses.retain(|p| p.used + 2 > frame);
    }

    /// Whether the maps of environment picture node `key` are built.
    pub(crate) fn has_env(&mut self, key: u64, width: u32, linear: bool) -> bool {
        self.env.has(key, width, linear)
    }
}

/// Draws the shadows of the 3D models of `lighting` into the slots `slots`
/// (slot index, light index) of its shadow map `target` (each slot
/// `size` texels; the map spans `lighting.rect` in layer pixels). Returns
/// the number of draws.
#[allow(clippy::too_many_arguments)]
pub(crate) fn encode_shadows(
    pipelines: &mut Option<MeshPipelines>,
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    encoder: &mut wgpu::CommandEncoder,
    owner: u64,
    lighting: &crate::light::Lighting,
    slots: &[(u32, usize)],
    size: [u32; 2],
    target: &GpuImage,
) -> usize {
    let p = pipelines.get_or_insert_with(|| MeshPipelines::new(device));
    let drawn: Vec<Drawn> = lighting
        .models
        .iter()
        .map(|m| p.ready(device, queue, encoder, owner, &m.model))
        .collect();
    let (layout, pipeline) = p.shadow_pipeline(device).clone();
    let mut draws = Vec::new();
    for &(slot, li) in slots {
        let Some(light) = lighting.lights.get(li) else {
            continue;
        };
        let Some((clip, side)) = shadow_projection(lighting, light) else {
            continue;
        };
        let darkness = (light.shadow_darkness / 100.0).clamp(0.0, 1.0);
        for (m, drawn) in lighting.models.iter().zip(&drawn) {
            let mut data: Vec<f32> = Vec::with_capacity(40);
            data.extend(clip.to_cols_array().map(|v| v as f32));
            data.extend(m.matrix.to_cols_array().map(|v| v as f32));
            data.extend(side.map(|v| v as f32));
            // What passes the model: its Shadow Color (black by default).
            let [r, g, b] = m
                .shadow_color
                .map(|c| 1.0 - darkness * m.opacity * (1.0 - c));
            data.extend([r, g, b, m.metal / 100.]);
            let uniform = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("bae-render.mesh.shadow"),
                contents: bytemuck::cast_slice(&data),
                usage: wgpu::BufferUsages::UNIFORM,
            });
            let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("bae-render.mesh.shadow"),
                layout: &layout,
                entries: &[wgpu::BindGroupEntry {
                    binding: 0,
                    resource: uniform.as_entire_binding(),
                }],
            });
            draws.push((slot, *drawn, group));
        }
    }
    if draws.is_empty() {
        return 0;
    }
    let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some("bae-render.mesh.shadow"),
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
    pass.set_pipeline(&pipeline);
    let [w, h] = size;
    let mut count = 0;
    for (slot, drawn, group) in &draws {
        pass.set_viewport((slot * w) as f32, 0.0, w as f32, h as f32, 0.0, 1.0);
        pass.set_scissor_rect(slot * w, 0, w, h);
        pass.set_bind_group(0, group, &[]);
        for (part, moving) in p.parts(*drawn) {
            let material = &p.models[&drawn.0].materials[part.material];
            draw_part(&mut pass, part, moving, material, 0);
            count += 1;
        }
    }
    count
}

/// Comp space → shadow map slot clip space for `light` on the receiver of
/// `lighting`: the planar projection from the light onto the receiver
/// plane, then the receiver's layer pixels, then the slot. With the plane
/// as `a·x + b·y + c·z + d`, positive on the light's side. `None` for lights
/// without a position or direction (ambient, environment) or a degenerate
/// receiver.
fn shadow_projection(
    lighting: &crate::light::Lighting,
    light: &crate::light::Light,
) -> Option<(DMat4, [f64; 4])> {
    use glam::DVec4;
    let m = lighting.matrix;
    let n = m.x_axis.truncate().cross(m.y_axis.truncate());
    if n.length_squared() < 1e-18 {
        return None;
    }
    let plane = DVec4::from((n, -n.dot(m.w_axis.truncate())));
    let source = match light.kind {
        LightKind::Point | LightKind::Spot => DVec4::from((light.position(), 1.0)),
        LightKind::Parallel => DVec4::from((-light.direction(), 0.0)),
        LightKind::Ambient | LightKind::Environment => return None,
    };
    let along = plane.dot(source);
    if along.abs() < 1e-12 {
        return None;
    }
    // Blinn's planar shadow matrix: (π·L) I − L πᵀ, signed so that points
    // between the light and the plane keep w > 0.
    let s = along.signum();
    let project = DMat4::from_cols(
        DVec4::X * along - source * plane.x,
        DVec4::Y * along - source * plane.y,
        DVec4::Z * along - source * plane.z,
        DVec4::W * along - source * plane.w,
    ) * s;
    let to_layer = m.inverse();
    let r = lighting.rect;
    let (rw, rh) = (r.x1 - r.x0, r.y1 - r.y0);
    if rw <= 0.0 || rh <= 0.0 {
        return None;
    }
    let to_slot = DMat4::from_cols_array_2d(&[
        [2.0 / rw, 0.0, 0.0, -1.0 - 2.0 * r.x0 / rw],
        [0.0, -2.0 / rh, 0.0, 1.0 + 2.0 * r.y0 / rh],
        [0.0, 0.0, 0.0, 0.5],
        [0.0, 0.0, 0.0, 1.0],
    ])
    .transpose();
    let side = plane * s;
    Some((to_slot * to_layer * project, side.to_array()))
}

/// The spot and parallel lights whose shadows fall on the models of
/// `node` (at most [`MAX_SHADOW_LIGHTS`]), with view-projections covering
/// every model. Empty when no model casts or accepts shadows.
fn light_shadows(node: &MeshNode) -> Vec<(crate::light::Light, DMat4)> {
    if !(node.models.iter().any(|m| m.casts_shadows) || !node.planes.is_empty())
        || !node.models.iter().any(|m| m.accepts_shadows)
    {
        return Vec::new();
    }
    // The light's view covers the models and the planes casting on them.
    let points: Vec<DVec3> = node
        .models
        .iter()
        .flat_map(|m| m.model.corners(&m.matrix))
        .chain(node.planes.iter().flat_map(|p| {
            let r = p.rect;
            [(r.x0, r.y0), (r.x1, r.y0), (r.x0, r.y1), (r.x1, r.y1)]
                .map(|(x, y)| p.matrix.transform_point3(DVec3::new(x, y, 0.0)))
        }))
        .collect();
    let mut out: Vec<(crate::light::Light, DMat4)> = Vec::new();
    for l in node
        .models
        .iter()
        .filter(|m| m.accepts_shadows)
        .flat_map(|m| m.lights.iter())
    {
        if out.len() >= MAX_SHADOW_LIGHTS {
            break;
        }
        if !l.casts_shadows
            || !matches!(l.kind, LightKind::Spot | LightKind::Parallel)
            || out.iter().any(|(o, _)| o == l)
        {
            continue;
        }
        if let Some(vp) = light_view_projection(l, &points) {
            out.push((*l, vp));
        }
    }
    out
}

/// The depth of the models that cast shadows, one light map per light of
/// `shadows`: drawn when the lights or the casting models change, else
/// the maps of an earlier frame. Returns a view of all of them and the
/// number of draws.
/// `planes`: per plane caster of `node`, its pixels' node key and image.
#[allow(clippy::too_many_arguments)]
fn draw_light_maps(
    p: &mut MeshPipelines,
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    encoder: &mut wgpu::CommandEncoder,
    owner: u64,
    node: &MeshNode,
    planes: &[(u64, Option<GpuImage>)],
    shadows: &[(crate::light::Light, DMat4)],
) -> (wgpu::TextureView, usize) {
    use std::hash::{Hash, Hasher};
    let mut h = rustc_hash::FxHasher::default();
    for (light, vp) in shadows {
        crate::input::hash_light(light, &mut h);
        vp.to_cols_array().map(f64::to_bits).hash(&mut h);
    }
    for m in node
        .models
        .iter()
        .filter(|m| m.casts_shadows && m.opacity > 0.0)
    {
        m.model.key().hash(&mut h);
        m.matrix.to_cols_array().map(f64::to_bits).hash(&mut h);
        m.opacity.to_bits().hash(&mut h);
        m.material.metal.to_bits().hash(&mut h);
    }
    for (plane, (key, _)) in node.planes.iter().zip(planes) {
        plane.matrix.to_cols_array().map(f64::to_bits).hash(&mut h);
        let r = plane.rect;
        [r.x0, r.y0, r.x1, r.y1].map(f64::to_bits).hash(&mut h);
        key.hash(&mut h);
    }
    let (texture, all, draw) = p.light_maps(device, h.finish(), shadows.len() as u32);
    if !draw {
        return (all, 0);
    }
    let mut draws = 0;
    let pipeline = p.caster_pipeline(device);
    let layout = p.shadow_pipeline(device).0.clone();
    let (plane_layout, plane_pipeline) = p.plane_caster_pipeline(device);
    let white = p
        .white
        .get_or_insert_with(|| self::texture(device, queue, 1, 1, &[255; 4]))
        .clone();
    let casters: Vec<_> = node
        .models
        .iter()
        .filter(|m| m.casts_shadows && m.opacity > 0.0)
        .map(|m| (p.ready(device, queue, encoder, owner, &m.model), m))
        .collect();
    for (layer, (_, vp)) in shadows.iter().enumerate() {
        let groups: Vec<(Drawn, wgpu::BindGroup)> = casters
            .iter()
            .map(|(drawn, caster)| {
                let mut data: Vec<f32> = Vec::with_capacity(40);
                data.extend(vp.to_cols_array().map(|v| v as f32));
                data.extend(caster.matrix.to_cols_array().map(|v| v as f32));
                data.extend([0.0; 4]);
                data.extend([caster.opacity, 0., 0., caster.material.metal / 100.]);
                let uniform = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("bae-render.mesh.caster"),
                    contents: bytemuck::cast_slice(&data),
                    usage: wgpu::BufferUsages::UNIFORM,
                });
                let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("bae-render.mesh.caster"),
                    layout: &layout,
                    entries: &[wgpu::BindGroupEntry {
                        binding: 0,
                        resource: uniform.as_entire_binding(),
                    }],
                });
                (*drawn, group)
            })
            .collect();
        let plane_groups: Vec<wgpu::BindGroup> = node
            .planes
            .iter()
            .zip(planes)
            .map(|(plane, (_, image))| {
                let r = plane.rect;
                let mut data: Vec<f32> = Vec::with_capacity(40);
                data.extend(vp.to_cols_array().map(|v| v as f32));
                data.extend(plane.matrix.to_cols_array().map(|v| v as f32));
                data.extend([r.x0, r.y0, r.x1, r.y1].map(|v| v as f32));
                // Layer pixel → texture uv (texels `pixel_scale` layer pixels
                // apart from the image's origin).
                data.extend(match image {
                    Some(img) => {
                        let [tw, th] = img.texture_size();
                        let (sx, sy) = (
                            img.pixel_scale * f64::from(tw.max(1)),
                            img.pixel_scale * f64::from(th.max(1)),
                        );
                        [
                            (1.0 / sx) as f32,
                            (-f64::from(img.rect.x0) / sx) as f32,
                            (1.0 / sy) as f32,
                            (-f64::from(img.rect.y0) / sy) as f32,
                        ]
                    }
                    None => [0.0; 4],
                });
                let uniform = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("bae-render.mesh.plane-caster"),
                    contents: bytemuck::cast_slice(&data),
                    usage: wgpu::BufferUsages::UNIFORM,
                });
                device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("bae-render.mesh.plane-caster"),
                    layout: &plane_layout,
                    entries: &[
                        wgpu::BindGroupEntry {
                            binding: 0,
                            resource: uniform.as_entire_binding(),
                        },
                        wgpu::BindGroupEntry {
                            binding: 1,
                            resource: wgpu::BindingResource::TextureView(
                                image.as_ref().map_or(&white, |i| &i.view),
                            ),
                        },
                        wgpu::BindGroupEntry {
                            binding: 2,
                            resource: wgpu::BindingResource::Sampler(&p.sampler),
                        },
                    ],
                })
            })
            .collect();
        let view = texture.create_view(&wgpu::TextureViewDescriptor {
            dimension: Some(wgpu::TextureViewDimension::D2),
            base_array_layer: layer as u32,
            array_layer_count: Some(1),
            ..Default::default()
        });
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("bae-render.mesh.light-map"),
            color_attachments: &[],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: &view,
                depth_ops: Some(wgpu::Operations {
                    load: wgpu::LoadOp::Clear(1.0),
                    store: wgpu::StoreOp::Store,
                }),
                stencil_ops: None,
            }),
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_pipeline(&pipeline);
        for (drawn, group) in &groups {
            pass.set_bind_group(0, group, &[]);
            for (part, moving) in p.parts(*drawn) {
                let material = &p.models[&drawn.0].materials[part.material];
                draw_part(&mut pass, part, moving, material, 0);
                draws += 1;
            }
        }
        if !plane_groups.is_empty() {
            pass.set_pipeline(&plane_pipeline);
            for group in &plane_groups {
                pass.set_bind_group(0, group, &[]);
                pass.draw(0..6, 0..1);
                draws += 1;
            }
        }
    }
    (all, draws)
}
