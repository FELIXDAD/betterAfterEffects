//! Models that move ([`crate::model::motion`]): their vertices at a moment,
//! computed on the graphics card (`gpu/pose.wgsl`) from what is uploaded once
//! per model. A frame only sends the joints' matrices.

use bae_gpu::wgpu;
use bae_gpu::wgpu::util::DeviceExt;
use glam::Mat4;

use crate::model::Part;
use crate::model::motion::{Body, BodyPose, Motion, Pose};

/// Numbers per vertex in the buffer that moves: position, normal, tangent
/// and its side.
pub(super) const MOVING_FLOATS: usize = 10;

/// As in `pose.wgsl`.
const GROUP: u32 = 64;
const ROW: u32 = 65535;

/// The part's moving numbers, vertex by vertex.
pub(super) fn moving(part: &Part) -> Vec<f32> {
    let mut out = Vec::with_capacity(part.positions.len() * MOVING_FLOATS);
    for i in 0..part.positions.len() {
        out.extend(part.positions[i]);
        out.extend(part.normals[i]);
        out.extend(part.tangents.get(i).copied().unwrap_or([1., 0., 0., 1.]));
    }
    out
}

/// A buffer of [`moving`] numbers.
pub(super) fn vertices(device: &wgpu::Device, moving: &[f32]) -> wgpu::Buffer {
    device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("bae-render.pose.vertices"),
        contents: bytemuck::cast_slice(moving),
        usage: wgpu::BufferUsages::VERTEX,
    })
}

#[derive(Clone)]
pub(super) struct PosePipelines {
    layout: wgpu::BindGroupLayout,
    shape: wgpu::ComputePipeline,
    bend: wgpu::ComputePipeline,
}

/// What a moving mesh keeps on the graphics card.
pub(super) struct GpuBody {
    vertices: u32,
    rest: wgpu::Buffer,
    /// Which joints pull each vertex; none: all go with the first.
    pulls: Option<wgpu::Buffer>,
    /// Per shape key: its vertices and how far they go.
    shapes: Vec<(u32, wgpu::Buffer)>,
}

/// A model's vertices at a moment, one buffer per part.
pub(super) struct GpuPose {
    /// The renderer it was made by: only its own later frames are sure to
    /// come after it.
    pub owner: u64,
    pub model: usize,
    pub key: u64,
    pub parts: Vec<wgpu::Buffer>,
    /// The frame that last drew it.
    pub used: u64,
}

pub(super) fn storage(device: &wgpu::Device, label: &str, contents: &[u8]) -> wgpu::Buffer {
    device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some(label),
        contents,
        usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
    })
}

impl GpuBody {
    /// The meshes of `motion` that have faces, in their order.
    pub(super) fn of(device: &wgpu::Device, motion: &Motion) -> Vec<Self> {
        let bodies = motion.bodies.iter().filter(|b| !b.mesh.indices.is_empty());
        bodies.map(|b| Self::new(device, b)).collect()
    }

    fn new(device: &wgpu::Device, body: &Body) -> Self {
        let rest = moving(&body.mesh);
        let pulls = (!body.first.is_empty()).then(|| {
            let mut lists = body.first.clone();
            lists.extend(bytemuck::cast_slice::<_, u32>(&body.pulls));
            storage(
                device,
                "bae-render.pose.pulls",
                bytemuck::cast_slice(&lists),
            )
        });
        let shapes = body
            .shapes
            .iter()
            .map(|s| {
                let mut list: Vec<u32> = Vec::with_capacity(s.vertices.len() * 7);
                for (i, &v) in s.vertices.iter().enumerate() {
                    list.push(v);
                    list.extend(s.positions[i].map(f32::to_bits));
                    let normal = s.normals.get(i).copied().unwrap_or([0.0; 3]);
                    list.extend(normal.map(f32::to_bits));
                }
                let buffer = storage(device, "bae-render.pose.shape", bytemuck::cast_slice(&list));
                (s.vertices.len() as u32, buffer)
            })
            .collect();
        Self {
            vertices: body.mesh.positions.len() as u32,
            rest: storage(device, "bae-render.pose.rest", bytemuck::cast_slice(&rest)),
            pulls,
            shapes,
        }
    }
}

impl PosePipelines {
    pub(super) fn new(device: &wgpu::Device) -> Self {
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("bae-render.pose"),
            source: wgpu::ShaderSource::Wgsl(
                bae_gpu::wgsl_str!(include_str!("../gpu/pose.wgsl")).into(),
            ),
        });
        let entry = |binding, ty| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::COMPUTE,
            ty: wgpu::BindingType::Buffer {
                ty,
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        };
        let read = wgpu::BufferBindingType::Storage { read_only: true };
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("bae-render.pose"),
            entries: &[
                entry(0, wgpu::BufferBindingType::Uniform),
                entry(1, read),
                entry(2, wgpu::BufferBindingType::Storage { read_only: false }),
                entry(3, read),
                entry(4, read),
            ],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("bae-render.pose"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let pipeline = |entry| {
            device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some("bae-render.pose"),
                layout: Some(&pipeline_layout),
                module: &module,
                entry_point: Some(entry),
                compilation_options: Default::default(),
                cache: None,
            })
        };
        Self {
            shape: pipeline("cs_shape"),
            bend: pipeline("cs_bend"),
            layout,
        }
    }

    /// Records what computes the vertices of `bodies` (of `motion`) at
    /// `pose`, a buffer each.
    pub(super) fn encode(
        &self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        motion: &Motion,
        bodies: &[GpuBody],
        pose: &Pose,
    ) -> Vec<wgpu::Buffer> {
        let shown = motion.bodies.iter().zip(&pose.bodies);
        let shown = shown.filter(|(b, _)| !b.mesh.indices.is_empty());
        let most = device.limits().max_storage_buffer_binding_size;
        bodies
            .iter()
            .zip(shown)
            .map(|(gpu, (body, pose))| {
                let list = |b: &wgpu::Buffer| b.size() <= most;
                if list(&gpu.rest) && gpu.pulls.iter().all(list) {
                    self.bend(device, encoder, gpu, pose)
                } else {
                    // More than the graphics card reads at once.
                    let part = body.bent(&pose.joints, &pose.shapes);
                    vertices(device, &moving(&part))
                }
            })
            .collect()
    }

    fn bend(
        &self,
        device: &wgpu::Device,
        encoder: &mut wgpu::CommandEncoder,
        gpu: &GpuBody,
        pose: &BodyPose,
    ) -> wgpu::Buffer {
        let shapes = gpu.shapes.iter().zip(&pose.shapes);
        let shapes: Vec<_> = shapes.filter(|(_, amount)| **amount != 0.0).collect();
        let moved = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("bae-render.pose.vertices"),
            size: gpu.rest.size(),
            usage: wgpu::BufferUsages::VERTEX
                | wgpu::BufferUsages::STORAGE
                | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        if !shapes.is_empty() {
            encoder.copy_buffer_to_buffer(&gpu.rest, 0, &moved, 0, gpu.rest.size());
        }
        let rows: Vec<[[f32; 4]; 6]> = pose.joints.iter().map(rows).collect();
        let joints = storage(
            device,
            "bae-render.pose.joints",
            bytemuck::cast_slice(&rows),
        );
        let group = |count: u32, amount: f32, lists: Option<&wgpu::Buffer>| {
            let job = [
                count,
                amount.to_bits(),
                u32::from(!shapes.is_empty()),
                u32::from(lists.is_some()),
            ];
            let uniform = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("bae-render.pose.job"),
                contents: bytemuck::cast_slice(&job),
                usage: wgpu::BufferUsages::UNIFORM,
            });
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("bae-render.pose"),
                layout: &self.layout,
                entries: &[
                    entry(0, &uniform),
                    entry(1, &gpu.rest),
                    entry(2, &moved),
                    entry(3, &joints),
                    entry(4, lists.unwrap_or(&joints)),
                ],
            })
        };
        let shape_groups: Vec<_> = shapes
            .iter()
            .map(|((count, buffer), amount)| (*count, group(*count, **amount, Some(buffer))))
            .collect();
        let bend = group(gpu.vertices, 1.0, gpu.pulls.as_ref());
        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("bae-render.pose"),
            timestamp_writes: None,
        });
        let bent = std::iter::once((gpu.vertices, &bend, &self.bend));
        let shaped = shape_groups.iter().map(|(n, g)| (*n, g, &self.shape));
        for (count, group, pipeline) in shaped.chain(bent) {
            let groups = count.div_ceil(GROUP);
            pass.set_pipeline(pipeline);
            pass.set_bind_group(0, group, &[]);
            // Past one row the last is computed whole: the shader stops at
            // the last vertex.
            pass.dispatch_workgroups(groups.min(ROW), groups.div_ceil(ROW), 1);
        }
        drop(pass);
        moved
    }
}

fn entry(binding: u32, buffer: &wgpu::Buffer) -> wgpu::BindGroupEntry<'_> {
    wgpu::BindGroupEntry {
        binding,
        resource: buffer.as_entire_binding(),
    }
}

/// The rows of a joint's matrix, and of what turns the normals with it.
pub(super) fn rows(joint: &Mat4) -> [[f32; 4]; 6] {
    let turn = crate::model::motion::turn(joint);
    let across = joint.transpose();
    let turn = turn.transpose();
    [
        across.x_axis.to_array(),
        across.y_axis.to_array(),
        across.z_axis.to_array(),
        turn.x_axis.extend(0.0).to_array(),
        turn.y_axis.extend(0.0).to_array(),
        turn.z_axis.extend(0.0).to_array(),
    ]
}
