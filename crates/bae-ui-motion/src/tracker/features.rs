//! Follows image features through a shot for the camera solve.
//!
//! Everything but the measured positions stays on the GPU, features' state
//! included, so frames are handed over without waiting for the ones before:
//! the measurements arrive [`AHEAD`] frames later.
use bae_gpu::{GpuContext, wgpu};
use bae_motion::camera_track::Sample;
use std::{collections::VecDeque, sync::mpsc};

/// Frames on their way through the GPU.
const AHEAD: usize = 4;
/// Longest side of the copy the wide search runs in, and its reach there:
/// motion up to 8 % of the picture per frame.
const WIDE: u32 = 320;
const REACH: u32 = 20;
/// Longest side features are matched at, exact to a small part of a pixel.
pub(super) const FINE: u32 = 2400; // (`pyramid.wgsl`)
/// Values of a feature's reference patches (3 levels of 17 x 17).
const ANCHOR: u64 = 3 * 17 * 17;
const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rg16Float;

pub(super) struct Features {
    brightness: wgpu::RenderPipeline,
    smaller: wgpu::RenderPipeline,
    picture_layout: wgpu::BindGroupLayout,
    smaller_layout: wgpu::BindGroupLayout,
    layout: wgpu::BindGroupLayout,
    search: wgpu::ComputePipeline,
    follow: wgpu::ComputePipeline,
    detect: wgpu::ComputePipeline,
    assign: wgpu::ComputePipeline,
    finish: wgpu::ComputePipeline,
    sampler: wgpu::Sampler,
}

impl Features {
    pub fn new(d: &wgpu::Device) -> Self {
        use wgpu::ShaderStages as S;
        let entry = |binding, visibility, ty| wgpu::BindGroupLayoutEntry {
            binding,
            visibility,
            ty,
            count: None,
        };
        let texture = |filterable| wgpu::BindingType::Texture {
            sample_type: wgpu::TextureSampleType::Float { filterable },
            view_dimension: wgpu::TextureViewDimension::D2,
            multisampled: false,
        };
        let buffer = |ty| wgpu::BindingType::Buffer {
            ty,
            has_dynamic_offset: false,
            min_binding_size: None,
        };
        let sampler = wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering);
        let group = |label, entries: &[_]| {
            d.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some(label),
                entries,
            })
        };
        let picture_layout = group(
            "Camera track picture",
            &[entry(0, S::FRAGMENT, texture(false))],
        );
        let smaller_layout = group(
            "Camera track copy",
            &[
                entry(0, S::FRAGMENT, texture(true)),
                entry(1, S::FRAGMENT, sampler),
            ],
        );
        let storage = buffer(wgpu::BufferBindingType::Storage { read_only: false });
        let layout = group(
            "Camera track points",
            &[
                entry(0, S::COMPUTE, texture(true)),
                entry(1, S::COMPUTE, texture(true)),
                entry(2, S::COMPUTE, sampler),
                entry(3, S::COMPUTE, buffer(wgpu::BufferBindingType::Uniform)),
                entry(4, S::COMPUTE, storage),
                entry(5, S::COMPUTE, storage),
                entry(6, S::COMPUTE, storage),
                entry(7, S::COMPUTE, storage),
                entry(8, S::COMPUTE, storage),
            ],
        );
        let pipeline_layout = |layout| {
            d.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("Camera track"),
                bind_group_layouts: &[Some(layout)],
                immediate_size: 0,
            })
        };
        let module = |label, text: &'static str| {
            d.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some(label),
                source: wgpu::ShaderSource::Wgsl(text.into()),
            })
        };
        let copies = module(
            "Camera track copies",
            crate::packed::wgsl!("pyramid.wgsl").text(),
        );
        let copy = |entry, layout| {
            d.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(entry),
                layout: Some(&pipeline_layout(layout)),
                vertex: wgpu::VertexState {
                    module: &copies,
                    entry_point: Some("cover"),
                    compilation_options: Default::default(),
                    buffers: &[],
                },
                fragment: Some(wgpu::FragmentState {
                    module: &copies,
                    entry_point: Some(entry),
                    compilation_options: Default::default(),
                    targets: &[Some(FORMAT.into())],
                }),
                primitive: Default::default(),
                depth_stencil: None,
                multisample: Default::default(),
                multiview_mask: None,
                cache: None,
            })
        };
        let points = module(
            "Camera track points",
            crate::packed::wgsl!("features.wgsl").text(),
        );
        let points_layout = pipeline_layout(&layout);
        let compute = |entry| {
            d.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some(entry),
                layout: Some(&points_layout),
                module: &points,
                entry_point: Some(entry),
                compilation_options: wgpu::PipelineCompilationOptions {
                    // Written before they are read.
                    zero_initialize_workgroup_memory: false,
                    ..Default::default()
                },
                cache: None,
            })
        };
        Self {
            brightness: copy("brightness", &picture_layout),
            smaller: copy("smaller", &smaller_layout),
            search: compute("search"),
            follow: compute("follow"),
            detect: compute("detect"),
            assign: compute("assign"),
            finish: compute("finish"),
            picture_layout,
            smaller_layout,
            layout,
            sampler: d.create_sampler(&wgpu::SamplerDescriptor {
                mag_filter: wgpu::FilterMode::Linear,
                min_filter: wgpu::FilterMode::Linear,
                ..Default::default()
            }),
        }
    }

    /// Starts following a shot of pictures of `size`.
    pub fn start<'a>(&'a self, gpu: &'a GpuContext, size: [u32; 2], detailed: bool) -> Shot<'a> {
        use wgpu::BufferUsages as U;
        let d = gpu.device();
        let picture = size;
        let halvings = |most: u32| {
            let long = picture[0].max(picture[1]);
            (0..).find(|&n| long >> n <= most).unwrap_or(0)
        };
        let shrunk = halvings(FINE);
        let size = picture.map(|n| (n >> shrunk).max(1));
        let top = halvings(WIDE) - shrunk;
        let wanted = if detailed { 900. } else { 400. };
        let cell = (f64::from(size[0]) * f64::from(size[1]) / wanted).sqrt();
        let grid = size.map(|n| ((f64::from(n) / cell).round() as u32).max(1));
        let count = grid[0] * grid[1];
        let slots = (count * 3 / 2).next_multiple_of(32);
        let buffer = |label, size, usage| {
            d.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size,
                usage,
                mapped_at_creation: false,
            })
        };
        let params = buffer("Camera track settings", 40, U::UNIFORM | U::COPY_DST);
        let floats = |v: [f32; 2]| v.map(f32::to_bits);
        let bytes: Vec<u8> = [
            floats(size.map(|n| n as f32)),
            grid,
            [slots, top],
            [REACH, ((1 << shrunk) as f32).to_bits()],
            floats(picture.map(|n| n as f32 * 0.5)),
        ]
        .into_iter()
        .flatten()
        .flat_map(u32::to_le_bytes)
        .collect();
        gpu.queue().write_buffer(&params, 0, &bytes);
        let tracks = buffer("Camera tracks", u64::from(slots) * 48, U::STORAGE);
        let anchors = buffer(
            "Camera track anchors",
            u64::from(slots) * ANCHOR * 4,
            U::STORAGE,
        );
        let cells = buffer(
            "Camera track cells",
            u64::from(count + 1) * 4,
            U::STORAGE | U::COPY_DST,
        );
        let corners = buffer("Camera track corners", u64::from(count) * 16, U::STORAGE);
        let found = buffer(
            "Camera track positions",
            u64::from(slots) * 16,
            U::STORAGE | U::COPY_SRC,
        );
        let copies = [(); 2].map(|()| {
            d.create_texture(&wgpu::TextureDescriptor {
                label: Some("Camera track copies"),
                size: wgpu::Extent3d {
                    width: size[0],
                    height: size[1],
                    depth_or_array_layers: 1,
                },
                mip_level_count: (top + 3).min(size[0].max(size[1]).ilog2() + 1),
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: FORMAT,
                usage: wgpu::TextureUsages::TEXTURE_BINDING
                    | wgpu::TextureUsages::RENDER_ATTACHMENT,
                view_formats: &[],
            })
        });
        let groups = [1, 0].map(|before: usize| {
            let views =
                [&copies[before], &copies[1 - before]].map(|t| t.create_view(&Default::default()));
            let resources = [
                wgpu::BindingResource::TextureView(&views[0]),
                wgpu::BindingResource::TextureView(&views[1]),
                wgpu::BindingResource::Sampler(&self.sampler),
                params.as_entire_binding(),
                tracks.as_entire_binding(),
                anchors.as_entire_binding(),
                cells.as_entire_binding(),
                corners.as_entire_binding(),
                found.as_entire_binding(),
            ];
            d.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("Camera track points"),
                layout: &self.layout,
                entries: &std::array::from_fn::<_, 9, _>(|i| wgpu::BindGroupEntry {
                    binding: i as u32,
                    resource: resources[i].clone(),
                }),
            })
        });
        let levels = copies.map(|t| {
            let views: Vec<_> = (0..t.mip_level_count())
                .map(|level| {
                    t.create_view(&wgpu::TextureViewDescriptor {
                        base_mip_level: level,
                        mip_level_count: Some(1),
                        ..Default::default()
                    })
                })
                .collect();
            let sources = views[..views.len() - 1]
                .iter()
                .map(|v| {
                    d.create_bind_group(&wgpu::BindGroupDescriptor {
                        label: Some("Camera track copy"),
                        layout: &self.smaller_layout,
                        entries: &[
                            wgpu::BindGroupEntry {
                                binding: 0,
                                resource: wgpu::BindingResource::TextureView(v),
                            },
                            wgpu::BindGroupEntry {
                                binding: 1,
                                resource: wgpu::BindingResource::Sampler(&self.sampler),
                            },
                        ],
                    })
                })
                .collect();
            Copies { views, sources }
        });
        Shot {
            features: self,
            gpu,
            size: picture,
            grid,
            slots,
            frame: 0,
            levels,
            groups,
            cells,
            found,
            waiting: VecDeque::new(),
            spare: Vec::new(),
        }
    }
}

/// One picture's smaller and smaller copies.
struct Copies {
    views: Vec<wgpu::TextureView>,
    /// Binds a level for drawing the next.
    sources: Vec<wgpu::BindGroup>,
}

type Mapped = mpsc::Receiver<Result<(), wgpu::BufferAsyncError>>;

/// The features of a shot under analysis.
pub(super) struct Shot<'a> {
    features: &'a Features,
    gpu: &'a GpuContext,
    pub size: [u32; 2],
    grid: [u32; 2],
    slots: u32,
    frame: usize,
    /// This frame's and the previous one's, in turn.
    levels: [Copies; 2],
    groups: [wgpu::BindGroup; 2],
    cells: wgpu::Buffer,
    found: wgpu::Buffer,
    waiting: VecDeque<(wgpu::Buffer, Mapped)>,
    spare: Vec<wgpu::Buffer>,
}

impl Shot<'_> {
    /// Hands the next frame to the GPU, and returns the oldest measurements
    /// if enough frames are under way.
    pub fn push(&mut self, picture: &wgpu::Texture) -> Result<Option<Vec<Sample>>, String> {
        let d = self.gpu.device();
        let f = self.features;
        let turn = self.frame % 2;
        self.frame += 1;
        let source = d.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("Camera track picture"),
            layout: &f.picture_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(
                    &picture.create_view(&Default::default()),
                ),
            }],
        });
        let mut encoder = d.create_command_encoder(&Default::default());
        let copies = &self.levels[turn];
        for (level, view) in copies.views.iter().enumerate() {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("Camera track copy"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                ..Default::default()
            });
            if level == 0 {
                pass.set_pipeline(&f.brightness);
                pass.set_bind_group(0, &source, &[]);
            } else {
                pass.set_pipeline(&f.smaller);
                pass.set_bind_group(0, &copies.sources[level - 1], &[]);
            }
            pass.draw(0..3, 0..1);
        }
        let count = self.grid[0] * self.grid[1];
        encoder.clear_buffer(&self.cells, 0, Some(u64::from(count) * 4));
        {
            let mut pass = encoder.begin_compute_pass(&Default::default());
            pass.set_bind_group(0, &self.groups[turn], &[]);
            for (pipeline, x, y) in [
                (&f.search, self.slots, 1),
                // Four features to a group, and a lane each.
                (&f.follow, self.slots / 4, 1),
                (&f.detect, self.grid[0], self.grid[1]),
                (&f.assign, 1, 1),
                (&f.finish, self.slots / 32, 1),
            ] {
                pass.set_pipeline(pipeline);
                pass.dispatch_workgroups(x, y, 1);
            }
        }
        let staging = self.spare.pop().unwrap_or_else(|| {
            d.create_buffer(&wgpu::BufferDescriptor {
                label: Some("Camera track measurements"),
                size: self.found.size(),
                usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            })
        });
        encoder.copy_buffer_to_buffer(&self.found, 0, &staging, 0, self.found.size());
        self.gpu.queue().submit([encoder.finish()]);
        let (send, mapped) = mpsc::channel();
        staging.map_async(wgpu::MapMode::Read, .., move |result| {
            let _ = send.send(result);
        });
        self.waiting.push_back((staging, mapped));
        if self.waiting.len() > AHEAD {
            self.next()
        } else {
            Ok(None)
        }
    }

    /// The oldest frame's measurements still under way.
    pub fn next(&mut self) -> Result<Option<Vec<Sample>>, String> {
        let Some((staging, mapped)) = self.waiting.pop_front() else {
            return Ok(None);
        };
        // Without holding the device lock the UI's presents need.
        let mut got = None;
        self.gpu
            .wait_until(|| {
                got = mapped.try_recv().ok();
                got.is_some()
            })
            .map_err(|e| e.to_string())?;
        got.expect("ready").map_err(|e| e.to_string())?;
        let data = staging.get_mapped_range(..).map_err(|e| e.to_string())?;
        let samples = data
            .as_chunks::<16>()
            .0
            .iter()
            .filter_map(|chunk| {
                let word = |k: usize| {
                    u32::from_le_bytes(chunk[k * 4..k * 4 + 4].try_into().expect("four bytes"))
                };
                let texel = f32::from_bits(word(3));
                (texel > 0.).then(|| Sample {
                    id: word(2),
                    pixel: [f32::from_bits(word(0)), f32::from_bits(word(1))],
                })
            })
            .collect();
        drop(data);
        staging.unmap();
        self.spare.push(staging);
        Ok(Some(samples))
    }
}
