//! Depth of field of one 3D layer ([`crate::graph::DepthBlurNode`],
//! `gpu/dof.wgsl`): a gather over the camera's iris at full resolution, or for
//! large blurs over a prefiltered copy reduced by a power of two and resolved
//! against the sharp layer. The reduced copies come from the texture pool.
//!
//! Where the working format can be written from a compute shader, the frame's
//! depth-of-field layers wait in a [`Batch`] and run together: one compute
//! pass per step for all of them (`gpu/dof_compute.wgsl`, the same functions
//! at the same texel centres), instead of one to three render passes each.

use bae_gpu::wgpu;
use rustc_hash::FxHashMap;

use crate::error::RenderError;
use crate::graph::DepthBlurNode;
use crate::pool::TexturePool;
use crate::source::GpuImage;

/// Output texels of radius gathered at full resolution; larger blurs gather a
/// reduced copy.
const DIRECT_RADIUS: f64 = 12.0;
/// Largest reduction of the gathered copy.
const MAX_REDUCTION: f64 = 8.0;

/// Bytes of a pass's uniforms (`Params` of dof.wgsl: target, lens and two
/// images).
const PARAMS_BYTES: u64 = (4 + 16 + 8 + 8) * 4;

/// Bytes of a pass's slot in the frame's uniform buffer: its uniforms,
/// aligned for a uniform binding offset.
pub(crate) fn slot_size(device: &wgpu::Device) -> u64 {
    let align = u64::from(device.limits().min_uniform_buffer_offset_alignment).max(1);
    PARAMS_BYTES.div_ceil(align) * align
}

/// A uniform buffer for at least `bytes` of the passes' slots, and its size.
pub(crate) fn buffer(device: &wgpu::Device, bytes: u64) -> (wgpu::Buffer, u64) {
    let size = bytes.next_power_of_two();
    let usage = wgpu::BufferUsages::UNIFORM;
    (super::filled(device, "bae-render.dof", size, usage), size)
}

/// The frame's uniforms of depth-of-field passes: each binds its own slot
/// (uploaded with the frame's other records).
pub(crate) struct Records {
    buffer: wgpu::Buffer,
    capacity: u64,
    slot: u64,
    /// The slots from the start of the buffer, and how many bytes of them are
    /// uploaded.
    data: Vec<u8>,
    flushed: usize,
}

impl Records {
    pub fn new(buffer: wgpu::Buffer, capacity: u64, slot: u64) -> Self {
        Self {
            buffer,
            capacity,
            slot,
            data: Vec::new(),
            flushed: 0,
        }
    }

    pub fn flush(&mut self, later: &bae_gpu::LaterWrites) {
        if self.data.len() > self.flushed {
            let new = &self.data[self.flushed..];
            later.push(&self.buffer, self.flushed as u64, new);
            self.flushed = self.data.len();
        }
    }

    pub fn into_buffer(self) -> (wgpu::Buffer, u64) {
        (self.buffer, self.capacity)
    }
}

/// Where a depth-of-field pass puts its uniforms.
pub(crate) struct Uniforms<'a> {
    pub device: &'a wgpu::Device,
    pub later: &'a bae_gpu::LaterWrites,
    pub records: &'a mut Records,
}

/// The passes of `dof.wgsl`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Pass {
    Down,
    Gather,
    Resolve,
}

impl Pass {
    const ALL: [Pass; 3] = [Pass::Down, Pass::Gather, Pass::Resolve];

    fn entry(self) -> &'static str {
        match self {
            Pass::Down => "fs_down",
            Pass::Gather => "fs_gather",
            Pass::Resolve => "fs_resolve",
        }
    }

    fn compute_entry(self) -> &'static str {
        match self {
            Pass::Down => "cs_down",
            Pass::Gather => "cs_gather",
            Pass::Resolve => "cs_resolve",
        }
    }
}

/// `dof_compute.wgsl`'s name of `format` as a storage texture, when compute
/// shaders can write it.
fn storage_format(device: &wgpu::Device, format: wgpu::TextureFormat) -> Option<&'static str> {
    let name = match format {
        wgpu::TextureFormat::Rgba16Float => "rgba16float",
        wgpu::TextureFormat::Rgba32Float => "rgba32float",
        wgpu::TextureFormat::Rgba8Unorm => "rgba8unorm",
        _ => return None,
    };
    format
        .guaranteed_format_features(device.features())
        .allowed_usages
        .contains(wgpu::TextureUsages::STORAGE_BINDING)
        .then_some(name)
}

/// Whether the frame's depth of field runs as compute passes in a [`Batch`]
/// (else one to three render passes per layer, [`encode`]).
pub(crate) fn batches(device: &wgpu::Device, format: wgpu::TextureFormat) -> bool {
    #[cfg(test)]
    if RENDER_PASSES.with(std::cell::Cell::get) {
        return false;
    }
    storage_format(device, format).is_some()
}

#[cfg(test)]
thread_local! {
    /// Tests: the render-pass path (the reference the compute path must match
    /// bit for bit).
    pub(crate) static RENDER_PASSES: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// The depth-of-field pipelines (per working format and pass), created on
/// first use or by the warm-up.
#[derive(Clone)]
pub(crate) struct DofPipelines {
    module: wgpu::ShaderModule,
    layout: wgpu::BindGroupLayout,
    pipeline_layout: wgpu::PipelineLayout,
    sampler: wgpu::Sampler,
    pipelines: FxHashMap<(wgpu::TextureFormat, Pass), wgpu::RenderPipeline>,
    /// Compute pipelines (per storage format and pass) and their layouts.
    compute: FxHashMap<(wgpu::TextureFormat, Pass), wgpu::ComputePipeline>,
    compute_layouts: FxHashMap<
        wgpu::TextureFormat,
        (
            wgpu::BindGroupLayout,
            wgpu::PipelineLayout,
            wgpu::ShaderModule,
        ),
    >,
}

impl DofPipelines {
    pub(crate) fn new(device: &wgpu::Device) -> Self {
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("bae-render.dof"),
            source: wgpu::ShaderSource::Wgsl(crate::packed::wgsl!("../gpu/dof.wgsl").into()),
        });
        let tex = |binding| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Float { filterable: true },
                view_dimension: wgpu::TextureViewDimension::D2,
                multisampled: false,
            },
            count: None,
        };
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("bae-render.dof"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                tex(1),
                tex(2),
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("bae-render.dof"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("bae-render.dof"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        Self {
            module,
            layout,
            pipeline_layout,
            sampler,
            pipelines: FxHashMap::default(),
            compute: FxHashMap::default(),
            compute_layouts: FxHashMap::default(),
        }
    }

    /// The bind group layout and pipeline of compute pass `pass` writing
    /// `format`.
    fn compute(
        &mut self,
        device: &wgpu::Device,
        format: wgpu::TextureFormat,
        pass: Pass,
    ) -> (&wgpu::BindGroupLayout, &wgpu::ComputePipeline) {
        let (layout, pipeline_layout, module) =
            self.compute_layouts.entry(format).or_insert_with(|| {
                let name = storage_format(device, format).expect("a storage format");
                let source = format!(
                    "{}\n{}",
                    crate::packed::wgsl!("../gpu/dof.wgsl").text(),
                    crate::packed::wgsl!("../gpu/dof_compute.wgsl").replace("STORAGE_FORMAT", name)
                );
                let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
                    label: Some("bae-render.dof-compute"),
                    source: wgpu::ShaderSource::Wgsl(source.into()),
                });
                let tex = |binding| wgpu::BindGroupLayoutEntry {
                    binding,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                };
                let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                    label: Some("bae-render.dof-compute"),
                    entries: &[
                        wgpu::BindGroupLayoutEntry {
                            binding: 0,
                            visibility: wgpu::ShaderStages::COMPUTE,
                            ty: wgpu::BindingType::Buffer {
                                ty: wgpu::BufferBindingType::Uniform,
                                has_dynamic_offset: false,
                                min_binding_size: None,
                            },
                            count: None,
                        },
                        tex(1),
                        tex(2),
                        wgpu::BindGroupLayoutEntry {
                            binding: 3,
                            visibility: wgpu::ShaderStages::COMPUTE,
                            ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                            count: None,
                        },
                        wgpu::BindGroupLayoutEntry {
                            binding: 4,
                            visibility: wgpu::ShaderStages::COMPUTE,
                            ty: wgpu::BindingType::StorageTexture {
                                access: wgpu::StorageTextureAccess::WriteOnly,
                                format,
                                view_dimension: wgpu::TextureViewDimension::D2,
                            },
                            count: None,
                        },
                    ],
                });
                let pipeline_layout =
                    device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                        label: Some("bae-render.dof-compute"),
                        bind_group_layouts: &[Some(&layout)],
                        immediate_size: 0,
                    });
                (layout, pipeline_layout, module)
            });
        let pipeline = self.compute.entry((format, pass)).or_insert_with(|| {
            crate::compiling("depth of field");
            device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some("bae-render.dof-compute"),
                layout: Some(pipeline_layout),
                module,
                entry_point: Some(pass.compute_entry()),
                compilation_options: Default::default(),
                cache: None,
            })
        });
        (layout, pipeline)
    }

    /// Keeps what `other`, a copy of `self`, compiled since.
    pub(crate) fn adopt(&mut self, other: Self) {
        self.pipelines.extend(other.pipelines);
        // Each with the layout it was compiled for.
        for (format, layouts) in other.compute_layouts {
            if let std::collections::hash_map::Entry::Vacant(e) = self.compute_layouts.entry(format)
            {
                e.insert(layouts);
                let of = |k: &(wgpu::TextureFormat, Pass)| k.0 == format;
                self.compute.extend(
                    other
                        .compute
                        .iter()
                        .filter(|(k, _)| of(k))
                        .map(|(k, p)| (*k, p.clone())),
                );
            }
        }
    }

    /// Compiles every pass for `format` (the warm-up), as the frame's depth of
    /// field runs ([`batches`]).
    pub(crate) fn warm(&mut self, device: &wgpu::Device, format: wgpu::TextureFormat) {
        for pass in Pass::ALL {
            if batches(device, format) {
                self.compute(device, format, pass);
            } else {
                self.pipeline(device, format, pass);
            }
        }
    }

    fn pipeline(
        &mut self,
        device: &wgpu::Device,
        format: wgpu::TextureFormat,
        pass: Pass,
    ) -> &wgpu::RenderPipeline {
        let (module, layout) = (&self.module, &self.pipeline_layout);
        self.pipelines.entry((format, pass)).or_insert_with(|| {
            crate::compiling("depth of field");
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("bae-render.dof"),
                layout: Some(layout),
                vertex: wgpu::VertexState {
                    module,
                    entry_point: Some("vs_full"),
                    compilation_options: Default::default(),
                    buffers: &[],
                },
                primitive: wgpu::PrimitiveState::default(),
                depth_stencil: None,
                multisample: wgpu::MultisampleState::default(),
                fragment: Some(wgpu::FragmentState {
                    module,
                    entry_point: Some(pass.entry()),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format,
                        blend: None,
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                multiview_mask: None,
                cache: None,
            })
        })
    }
}

/// The uniforms of a pass writing `target` (`Params` of dof.wgsl).
fn params(
    target: &GpuImage,
    src: &GpuImage,
    low: &GpuImage,
    reduction: f64,
    lens: &[f32; 16],
) -> Vec<f32> {
    let mut params = vec![
        target.rect.x0 as f32,
        target.rect.y0 as f32,
        target.pixel_scale as f32,
        reduction as f32,
    ];
    params.extend(lens);
    params.extend(image_params(src));
    params.extend(image_params(low));
    params
}

impl Uniforms<'_> {
    /// Appends a pass's uniforms in a slot of its own; returns its offset in
    /// the buffer [`Self::binding`] binds until the next is appended.
    fn push(&mut self, params: &[f32]) -> u64 {
        let r = &mut *self.records;
        let mut offset = (r.data.len() as u64).div_ceil(r.slot) * r.slot;
        if offset + PARAMS_BYTES > r.capacity {
            super::uncounted("depth of field", offset + PARAMS_BYTES, r.capacity);
            r.flush(self.later);
            (r.buffer, r.capacity) = buffer(self.device, 2 * r.capacity.max(PARAMS_BYTES));
            r.data.clear();
            (r.flushed, offset) = (0, 0);
        }
        r.data.resize(offset as usize, 0);
        r.data.extend(params.iter().flat_map(|v| v.to_le_bytes()));
        offset
    }

    fn binding(&self, offset: u64) -> wgpu::BindingResource<'_> {
        wgpu::BindingResource::Buffer(wgpu::BufferBinding {
            buffer: &self.records.buffer,
            offset,
            size: std::num::NonZeroU64::new(PARAMS_BYTES),
        })
    }
}

/// `Img` of dof.wgsl.
fn image_params(image: &GpuImage) -> [f32; 8] {
    let r = image.rect;
    [
        r.x0 as f32,
        r.y0 as f32,
        r.x1 as f32,
        r.y1 as f32,
        image.pixel_scale as f32,
        1.0 / image.texture.width() as f32,
        1.0 / image.texture.height() as f32,
        0.0,
    ]
}

/// Lens parameters shared by every pass (`plane`, `lens`, `iris`, `light`).
fn lens_params(node: &DepthBlurNode) -> [f32; 16] {
    let iris = &node.iris;
    // Fast Rectangle: an upright square, neither turned nor rounded.
    let (blades, rotation, roundness) = if iris.shape >= 3 {
        (
            iris.shape as f32,
            iris.rotation.to_radians() as f32,
            (iris.roundness / 100.0).clamp(0.0, 1.0) as f32,
        )
    } else {
        (4.0, 0.0, 0.0)
    };
    [
        node.inv_depth[0] as f32,
        node.inv_depth[1] as f32,
        node.inv_depth[2] as f32,
        node.focus as f32,
        node.coc as f32,
        node.max_radius as f32,
        blades,
        rotation,
        roundness,
        iris.aspect_ratio.clamp(0.01, 100.0) as f32,
        (iris.diffraction_fringe / 100.0).clamp(0.0, 5.0) as f32,
        0.0,
        (iris.highlight_gain * 0.05).max(0.0) as f32,
        iris.highlight_threshold.clamp(0.0, 1.0) as f32,
        (iris.highlight_saturation / 100.0).clamp(0.0, 1.0) as f32,
        0.0,
    ]
}

struct Encoder<'a> {
    pipelines: &'a mut DofPipelines,
    device: &'a wgpu::Device,
    uniforms: Uniforms<'a>,
    encoder: &'a mut wgpu::CommandEncoder,
    format: wgpu::TextureFormat,
    lens: [f32; 16],
}

impl Encoder<'_> {
    fn pass(
        &mut self,
        pass: Pass,
        target: &GpuImage,
        src: &GpuImage,
        low: &GpuImage,
        reduction: f64,
    ) {
        let offset = self
            .uniforms
            .push(&params(target, src, low, reduction, &self.lens));
        let group = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("bae-render.dof"),
            layout: &self.pipelines.layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: self.uniforms.binding(offset),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&src.view),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(&low.view),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::Sampler(&self.pipelines.sampler),
                },
            ],
        });
        let pipeline = self.pipelines.pipeline(self.device, self.format, pass);
        // The whole attachment: texels past the rect turn transparent, so
        // bilinear reads at its edge stay clean.
        let mut rp = self.encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("bae-render.dof"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &target.view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        rp.set_pipeline(pipeline);
        rp.set_bind_group(0, &group, &[]);
        rp.draw(0..3, 0..1);
    }
}

/// Records the depth-of-field blur of `input` into `target`. Returns the
/// number of passes.
#[allow(clippy::too_many_arguments)]
pub(crate) fn encode(
    pipelines: &mut Option<DofPipelines>,
    device: &wgpu::Device,
    uniforms: Uniforms<'_>,
    encoder: &mut wgpu::CommandEncoder,
    pool: &mut TexturePool,
    format: wgpu::TextureFormat,
    node: &DepthBlurNode,
    input: &GpuImage,
    target: &GpuImage,
) -> Result<usize, RenderError> {
    let pipelines = pipelines.get_or_insert_with(|| DofPipelines::new(device));
    let mut enc = Encoder {
        pipelines,
        device,
        uniforms,
        encoder,
        format,
        lens: lens_params(node),
    };
    match reduced(device, pool, format, node, target)? {
        None => {
            enc.pass(Pass::Gather, target, input, input, 1.0);
            Ok(1)
        }
        Some((low, blurred, reduction)) => {
            enc.pass(Pass::Down, &low, input, input, reduction);
            enc.pass(Pass::Gather, &blurred, &low, &low, reduction);
            enc.pass(Pass::Resolve, target, input, &blurred, reduction);
            Ok(3)
        }
    }
}

/// For a blur too large to gather at full resolution: the reduced copy and
/// its gathered blur (from the pool), and the reduction.
fn reduced(
    device: &wgpu::Device,
    pool: &mut TexturePool,
    format: wgpu::TextureFormat,
    node: &DepthBlurNode,
    target: &GpuImage,
) -> Result<Option<(GpuImage, GpuImage, f64)>, RenderError> {
    let texels = node.max_radius / target.pixel_scale;
    if texels <= DIRECT_RADIUS {
        return Ok(None);
    }
    let reduction = (texels / DIRECT_RADIUS)
        .log2()
        .ceil()
        .exp2()
        .min(MAX_REDUCTION);
    let scale = target.pixel_scale * reduction;
    let low = pool.acquire(device, format, target.rect, scale)?;
    let blurred = pool.acquire(device, format, target.rect, scale)?;
    Ok(Some((low, blurred, reduction)))
}

/// One compute dispatch of a [`Batch`]: `target` from `src` and `low`.
#[derive(Clone, Copy)]
struct Dispatch<'a> {
    target: &'a GpuImage,
    src: &'a GpuImage,
    low: &'a GpuImage,
    reduction: f64,
    lens: &'a [f32; 16],
}

/// One layer's depth of field waiting in a [`Batch`].
struct Item {
    lens: [f32; 16],
    input: GpuImage,
    target: GpuImage,
    /// Large blurs: the reduced copy, its gathered blur and the reduction.
    reduced: Option<(GpuImage, GpuImage, f64)>,
}

/// The frame's depth-of-field layers not encoded yet ([`batches`]): they run
/// together, one compute pass per step, before the first node reading one of
/// them. Holding them keeps their inputs out of the pool until then.
#[derive(Default)]
pub(crate) struct Batch {
    items: Vec<Item>,
}

impl Batch {
    pub(crate) fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    /// Adds `node`'s blur of `input` into `target` (acquiring its reduced
    /// copies now, as [`encode`] does).
    pub(crate) fn push(
        &mut self,
        device: &wgpu::Device,
        pool: &mut TexturePool,
        format: wgpu::TextureFormat,
        node: &DepthBlurNode,
        input: GpuImage,
        target: GpuImage,
    ) -> Result<(), RenderError> {
        let reduced = reduced(device, pool, format, node, &target)?;
        self.items.push(Item {
            lens: lens_params(node),
            input,
            target,
            reduced,
        });
        Ok(())
    }

    /// Encodes every waiting layer: the reduced copies, then every gather,
    /// then the resolves, a compute pass each. Returns the number of passes.
    pub(crate) fn flush(
        &mut self,
        pipelines: &mut Option<DofPipelines>,
        device: &wgpu::Device,
        mut uniforms: Uniforms<'_>,
        encoder: &mut wgpu::CommandEncoder,
        format: wgpu::TextureFormat,
    ) -> usize {
        let pipelines = pipelines.get_or_insert_with(|| DofPipelines::new(device));
        let items = std::mem::take(&mut self.items);
        // Every dispatch, by step.
        let mut steps: [Vec<Dispatch<'_>>; 3] = Default::default();
        for item in &items {
            let lens = &item.lens;
            match &item.reduced {
                None => steps[1].push(Dispatch {
                    target: &item.target,
                    src: &item.input,
                    low: &item.input,
                    reduction: 1.0,
                    lens,
                }),
                Some((low, blurred, reduction)) => {
                    let reduction = *reduction;
                    steps[0].push(Dispatch {
                        target: low,
                        src: &item.input,
                        low: &item.input,
                        reduction,
                        lens,
                    });
                    steps[1].push(Dispatch {
                        target: blurred,
                        src: low,
                        low,
                        reduction,
                        lens,
                    });
                    steps[2].push(Dispatch {
                        target: &item.target,
                        src: &item.input,
                        low: blurred,
                        reduction,
                        lens,
                    });
                }
            }
        }
        let mut passes = 0;
        for (pass, dispatches) in Pass::ALL.into_iter().zip(&steps) {
            if dispatches.is_empty() {
                continue;
            }
            let (layout, pipeline) = {
                let (layout, pipeline) = pipelines.compute(device, format, pass);
                (layout.clone(), pipeline.clone())
            };
            let sampler = &pipelines.sampler;
            let groups: Vec<(wgpu::BindGroup, [u32; 2])> = dispatches
                .iter()
                .map(|d| {
                    let Dispatch {
                        target,
                        src,
                        low,
                        reduction,
                        lens,
                    } = *d;
                    let offset = uniforms.push(&params(target, src, low, reduction, lens));
                    let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
                        label: Some("bae-render.dof-compute"),
                        layout: &layout,
                        entries: &[
                            wgpu::BindGroupEntry {
                                binding: 0,
                                resource: uniforms.binding(offset),
                            },
                            wgpu::BindGroupEntry {
                                binding: 1,
                                resource: wgpu::BindingResource::TextureView(&src.view),
                            },
                            wgpu::BindGroupEntry {
                                binding: 2,
                                resource: wgpu::BindingResource::TextureView(&low.view),
                            },
                            wgpu::BindGroupEntry {
                                binding: 3,
                                resource: wgpu::BindingResource::Sampler(sampler),
                            },
                            wgpu::BindGroupEntry {
                                binding: 4,
                                resource: wgpu::BindingResource::TextureView(&target.view),
                            },
                        ],
                    });
                    // Every texel of the texture, as the full-screen triangle.
                    let [w, h] = target.texture_size();
                    (group, [w.div_ceil(8), h.div_ceil(8)])
                })
                .collect();
            let mut cp = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("bae-render.dof"),
                timestamp_writes: None,
            });
            cp.set_pipeline(&pipeline);
            for (group, [x, y]) in &groups {
                cp.set_bind_group(0, group, &[]);
                cp.dispatch_workgroups(*x, *y, 1);
            }
            passes += 1;
        }
        passes
    }
}
