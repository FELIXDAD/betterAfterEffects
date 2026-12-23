//! Per-device GPU state shared by every built-in effect (and by declarative
//! plugin effects run through [`crate::DeclarativeEffect`]): compute pipelines,
//! a uniform ring with dynamic offsets and a placeholder texture.
//!
//! Hot-path rules (plugin spec §22.2): no buffer is created per frame (uniforms
//! go through the rings), pipelines are created once per (kernel, format) and
//! looked up by key, and every effect encodes all of its dispatches into one
//! compute pass.

use std::num::NonZeroU64;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, OnceLock, Weak};

use bae_gpu::{GpuContext, wgpu};
use bae_render::RenderError;
use parking_lot::Mutex;
use rustc_hash::FxHashMap;

/// Size of a uniform ring. 4 MiB = 16384 slots of 256 bytes: far more than one
/// frame uses. A thread submits all of a frame before it draws the next.
const RING_SIZE: u64 = 4 << 20;

/// Threads with a ring of their own; any more share the last one.
const RINGS: usize = 32;

/// What a binding of a kernel is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Binding {
    /// A uniform struct of `size` bytes, bound with a dynamic offset into the ring.
    Uniform(u32),
    /// A sampled float texture (read with `textureLoad`, never filtered).
    Texture,
    /// A filterable 2D image and its bilinear sampler.
    FilterableTexture,
    LinearSampler,
    /// Read-only structured data used by a compute kernel.
    ReadBuffer,
    /// An unfiltered 3D lookup texture.
    Texture3d,
    /// Raw scalar planes from a multi-channel footage frame.
    UintTextureArray,
    /// A write-only storage texture.
    Storage(wgpu::TextureFormat),
    /// Read-write structured data used by a compute kernel.
    ReadWriteBuffer,
}

/// A compute pipeline and its bind group layout.
#[derive(Debug)]
pub(crate) struct Kernel {
    pub pipeline: wgpu::ComputePipeline,
    pub layout: wgpu::BindGroupLayout,
    pub bindings: Vec<(u32, Binding)>,
    pub workgroup: [u32; 3],
}

impl Kernel {
    /// Workgroups needed to cover `size` invocations.
    pub fn groups(&self, size: [u32; 2]) -> [u32; 3] {
        [
            size[0].div_ceil(self.workgroup[0]),
            size[1].div_ceil(self.workgroup[1]),
            1,
        ]
    }
}

/// Everything needed to build a kernel.
pub(crate) struct KernelSource {
    pub label: &'static str,
    pub wgsl: String,
    pub entry: &'static str,
    pub bindings: Vec<(u32, Binding)>,
    pub workgroup: [u32; 3],
}

/// Cache key of a kernel: owner (effect id or module name), entry point, and
/// the variant (target format or another discriminator).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct KernelKey {
    pub owner: Arc<str>,
    pub entry: Arc<str>,
    pub variant: u64,
}

/// Kernel-cache discriminator of a texture format.
pub(crate) fn format_key(format: wgpu::TextureFormat) -> u64 {
    hash_key(&format)
}

/// Kernel-cache discriminator of whatever tells two variants apart.
pub(crate) fn hash_key(variant: &impl std::hash::Hash) -> u64 {
    use std::hash::Hasher;
    let mut h = rustc_hash::FxHasher::default();
    variant.hash(&mut h);
    h.finish()
}

/// A resource bound to a kernel binding.
#[derive(Clone, Copy)]
pub(crate) enum Resource<'a> {
    /// Ring uniform (the dynamic offset is passed at dispatch).
    Uniform,
    View(&'a wgpu::TextureView),
    LinearSampler,
    Buffer(&'a wgpu::Buffer),
}

/// Uniform ring: one buffer, slots handed out round-robin and written together
/// before the next submission ([`bae_gpu::LaterWrites`]).
///
/// Every thread has its own. A heavy frame's commands wait seconds for the GPU
/// before they are submitted; what other threads draw meanwhile can be more
/// than a ring holds, and writes reach the GPU before whatever is submitted
/// next: in one ring they would replace the waiting frame's parameters.
struct UniformRing {
    buffer: wgpu::Buffer,
    cursor: AtomicU64,
}

impl UniformRing {
    fn new(device: &wgpu::Device) -> Self {
        let buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("bae.effects.uniform_ring"),
            size: RING_SIZE,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            // Created mapped (zeroed) so wgpu considers the whole ring
            // initialized: otherwise its lazy zero fill of "uninitialized"
            // bound ranges can race with slots written by other threads.
            mapped_at_creation: true,
        });
        buffer.unmap();
        Self {
            buffer,
            cursor: AtomicU64::new(0),
        }
    }

    fn push(&self, bytes: &[u8], align: u64, later: &bae_gpu::LaterWrites) -> u32 {
        let len = (bytes.len().max(16) as u64).div_ceil(align) * align;
        loop {
            let at = self.cursor.fetch_add(len, Ordering::Relaxed) % RING_SIZE;
            if at + len <= RING_SIZE {
                // The whole slot, so that the next one follows it.
                let mut slot = bytes.to_vec();
                slot.resize(len as usize, 0);
                later.push(&self.buffer, at, &slot);
                return at as u32;
            }
        }
    }
}

/// The calling thread's number: the lowest no other running thread has.
fn thread_number() -> usize {
    static TAKEN: Mutex<Vec<bool>> = Mutex::new(Vec::new());
    struct Number(usize);
    impl Drop for Number {
        fn drop(&mut self) {
            TAKEN.lock()[self.0] = false;
        }
    }
    thread_local! {
        static NUMBER: Number = {
            let mut taken = TAKEN.lock();
            let free = taken.iter().position(|t| !t).unwrap_or(taken.len());
            if free == taken.len() {
                taken.push(true);
            } else {
                taken[free] = true;
            }
            Number(free)
        };
    }
    NUMBER.with(|n| n.0)
}

/// GPU state for one device.
pub(crate) struct Runtime {
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
    pub particles: OnceLock<Result<crate::categories::simulation::Engine, String>>,
    pub mesh_upload: OnceLock<Mutex<wgpu::util::StagingBelt>>,
    /// By [`thread_number`], made when the thread first draws.
    rings: [OnceLock<UniformRing>; RINGS],
    align: u64,
    later: Arc<bae_gpu::LaterWrites>,
    /// [`GpuContext::loads_edge_texels`].
    load_edge_texels: bool,
    /// [`bae_gpu::GpuCapabilities::r16f_storage`].
    pub writes_r16f: bool,
    placeholder: wgpu::TextureView,
    linear: OnceLock<wgpu::Sampler>,
    kernels: Mutex<FxHashMap<KernelKey, Arc<Kernel>>>,
    /// Kernels being compiled in the background for the UI thread, and the
    /// ones that failed there.
    pending: Mutex<FxHashMap<KernelKey, Option<String>>>,
    this: Weak<Runtime>,
    scratch: Mutex<FxHashMap<&'static str, wgpu::Buffer>>,
}

impl std::fmt::Debug for Runtime {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Runtime")
            .field("kernels", &self.kernels.lock().len())
            .finish_non_exhaustive()
    }
}

/// Runtimes by GPU context. Keyed by the context itself, not by
/// `wgpu::Device` equality: device ids are per wgpu instance, so devices of
/// two contexts can compare equal.
static RUNTIMES: Mutex<Vec<(Weak<GpuContext>, Arc<Runtime>)>> = Mutex::new(Vec::new());

/// The runtime of `gpu` (created on first use, dropped with the context).
pub(crate) fn runtime(gpu: &Arc<GpuContext>) -> Arc<Runtime> {
    let mut list = RUNTIMES.lock();
    list.retain(|(ctx, _)| ctx.strong_count() > 0);
    if let Some((_, rt)) = list
        .iter()
        .find(|(ctx, _)| std::ptr::eq(ctx.as_ptr(), Arc::as_ptr(gpu)))
    {
        return rt.clone();
    }
    let rt = Arc::new_cyclic(|this| Runtime::new(gpu, this.clone()));
    list.push((Arc::downgrade(gpu), rt.clone()));
    rt
}

impl Runtime {
    fn new(gpu: &GpuContext, this: Weak<Runtime>) -> Self {
        let (device, queue) = (gpu.device().clone(), gpu.queue().clone());
        let align = u64::from(device.limits().min_uniform_buffer_offset_alignment).max(16);
        let placeholder = device
            .create_texture(&wgpu::TextureDescriptor {
                label: Some("bae.effects.placeholder"),
                size: wgpu::Extent3d {
                    width: 1,
                    height: 1,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba16Float,
                usage: wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            })
            .create_view(&wgpu::TextureViewDescriptor::default());
        Self {
            mesh_upload: OnceLock::new(),
            device,
            queue,
            particles: OnceLock::new(),
            rings: [const { OnceLock::new() }; RINGS],
            align,
            later: gpu.later_writes().clone(),
            load_edge_texels: gpu.loads_edge_texels(),
            writes_r16f: gpu.capabilities().r16f_storage,
            placeholder,
            linear: OnceLock::new(),
            kernels: Mutex::new(FxHashMap::default()),
            pending: Mutex::new(FxHashMap::default()),
            this,
            scratch: Mutex::new(FxHashMap::default()),
        }
    }

    /// The grow-only storage buffer `name` of at least `size` bytes, shared by
    /// every user on this device. Only for passes that fill it on the GPU (or
    /// with `clear_buffer`) in the command buffer that reads it: commands on
    /// one queue run in order, so sharing is safe. Never write it from the CPU.
    pub fn scratch(&self, name: &'static str, size: u64) -> wgpu::Buffer {
        let mut buffers = self.scratch.lock();
        if let Some(buffer) = buffers.get(name)
            && buffer.size() >= size
        {
            return buffer.clone();
        }
        let buffer = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some(name),
            size,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        buffers.insert(name, buffer.clone());
        buffer
    }

    /// The calling thread's ring.
    fn ring(&self) -> &UniformRing {
        self.rings[thread_number().min(RINGS - 1)].get_or_init(|| UniformRing::new(&self.device))
    }

    /// Writes `bytes` into a ring slot; returns its dynamic offset, for bind
    /// groups made on the same thread ([`Self::bind_group`]).
    pub fn uniform(&self, bytes: &[u8]) -> u32 {
        self.ring().push(bytes, self.align, &self.later)
    }

    /// Submits commands recorded outside a frame's encoder, and not in the
    /// middle of one: this thread's parameters are written now.
    pub fn submit(&self, commands: wgpu::CommandBuffer) {
        self.later.flush(&self.queue);
        self.queue.submit([commands]);
    }

    /// Uniform ring binding for a pipeline with a dynamic viewport offset
    /// ([`Self::uniform`] on the same thread).
    pub fn uniform_binding(&self, size: u64) -> wgpu::BindingResource<'_> {
        wgpu::BindingResource::Buffer(wgpu::BufferBinding {
            buffer: &self.ring().buffer,
            offset: 0,
            size: NonZeroU64::new(size),
        })
    }

    /// The kernels compiled so far.
    #[cfg(test)]
    pub fn compiled(&self) -> Vec<String> {
        let mut all: Vec<_> = (self.kernels.lock().keys())
            .map(|k| format!("{} {} {}", k.owner, k.entry, k.variant))
            .collect();
        all.sort();
        all
    }

    /// The kernel for `key`, built from `source` on first use.
    pub fn kernel(
        &self,
        key: &KernelKey,
        source: impl FnOnce() -> Result<KernelSource, RenderError>,
    ) -> Result<Arc<Kernel>, RenderError> {
        if let Some(k) = self.kernels.lock().get(key) {
            return Ok(k.clone());
        }
        // The UI thread never compiles: the kernel is compiled in the
        // background right away (ahead of the warm-up's queue) and the frame
        // is drawn without the effect until it is ready.
        if bae_render::is_interactive_thread() {
            return self.compile_in_background(key, source);
        }
        let src = source()?;
        let kernel = Arc::new(self.build(&src)?);
        self.kernels.lock().insert(key.clone(), kernel.clone());
        Ok(kernel)
    }

    fn compile_in_background(
        &self,
        key: &KernelKey,
        source: impl FnOnce() -> Result<KernelSource, RenderError>,
    ) -> Result<Arc<Kernel>, RenderError> {
        let mut pending = self.pending.lock();
        match pending.get(key) {
            Some(Some(failed)) => return Err(RenderError::Pipeline(failed.clone())),
            Some(None) => return Err(bae_render::warming_up("an effect pipeline")),
            None => {}
        }
        let (Some(rt), Ok(src)) = (self.this.upgrade(), source()) else {
            return Err(bae_render::warming_up("an effect pipeline"));
        };
        pending.insert(key.clone(), None);
        drop(pending);
        let key = key.clone();
        let spawned = std::thread::Builder::new()
            .name("bae-effects-compile".into())
            .spawn(move || {
                match rt.build(&src) {
                    Ok(kernel) => {
                        rt.kernels.lock().insert(key.clone(), Arc::new(kernel));
                        rt.pending.lock().remove(&key);
                    }
                    Err(e) => {
                        rt.pending.lock().insert(key, Some(e.to_string()));
                    }
                }
                bae_gpu::warm_up::request_redraw();
            });
        if let Err(e) = spawned {
            tracing::warn!("effect pipeline compile thread: {e}");
        }
        Err(bae_render::warming_up("an effect pipeline"))
    }

    fn build(&self, src: &KernelSource) -> Result<Kernel, RenderError> {
        let dev = &self.device;
        let invalid = dev.push_error_scope(wgpu::ErrorFilter::Validation);
        // What Windows' shader compiler does not take is an internal error.
        let failed = dev.push_error_scope(wgpu::ErrorFilter::Internal);
        let module = dev.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some(src.label),
            source: wgpu::ShaderSource::Wgsl(src.wgsl.as_str().into()),
        });
        let entries: Vec<wgpu::BindGroupLayoutEntry> = src
            .bindings
            .iter()
            .map(|&(binding, kind)| wgpu::BindGroupLayoutEntry {
                binding,
                visibility: wgpu::ShaderStages::COMPUTE,
                ty: match kind {
                    Binding::Uniform(size) => wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: true,
                        min_binding_size: NonZeroU64::new(u64::from(size)),
                    },
                    Binding::UintTextureArray => wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Uint,
                        view_dimension: wgpu::TextureViewDimension::D2Array,
                        multisampled: false,
                    },
                    Binding::LinearSampler => {
                        wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering)
                    }
                    Binding::Texture | Binding::FilterableTexture | Binding::Texture3d => {
                        wgpu::BindingType::Texture {
                            sample_type: wgpu::TextureSampleType::Float {
                                filterable: matches!(kind, Binding::FilterableTexture),
                            },
                            view_dimension: if matches!(kind, Binding::Texture3d) {
                                wgpu::TextureViewDimension::D3
                            } else {
                                wgpu::TextureViewDimension::D2
                            },
                            multisampled: false,
                        }
                    }
                    Binding::ReadBuffer | Binding::ReadWriteBuffer => wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage {
                            read_only: matches!(kind, Binding::ReadBuffer),
                        },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    Binding::Storage(format) => wgpu::BindingType::StorageTexture {
                        access: wgpu::StorageTextureAccess::WriteOnly,
                        format,
                        view_dimension: wgpu::TextureViewDimension::D2,
                    },
                },
                count: None,
            })
            .collect();
        let layout = dev.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some(src.label),
            entries: &entries,
        });
        let pipeline_layout = dev.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some(src.label),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let constants = [("LOAD_EDGE_TEXELS", f64::from(self.load_edge_texels))];
        let reads_edges = src.wgsl.contains("override LOAD_EDGE_TEXELS");
        let pipeline = dev.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some(src.label),
            layout: Some(&pipeline_layout),
            module: &module,
            entry_point: Some(src.entry),
            // Every kernel writes its workgroup memory before reading it; the
            // default zero fill costs a serial store loop per workgroup.
            compilation_options: wgpu::PipelineCompilationOptions {
                zero_initialize_workgroup_memory: false,
                constants: if reads_edges { &constants } else { &[] },
            },
            cache: None,
        });
        let failed = pollster::block_on(failed.pop());
        if let Some(err) = pollster::block_on(invalid.pop()).or(failed) {
            return Err(RenderError::Pipeline(format!(
                "{} ({}): pipeline creation failed: {err}",
                src.label, src.entry
            )));
        }
        Ok(Kernel {
            pipeline,
            layout,
            bindings: src.bindings.clone(),
            workgroup: src.workgroup,
        })
    }

    /// A bind group for `kernel` with `resources` in binding order.
    pub fn bind_group(&self, kernel: &Kernel, resources: &[Resource<'_>]) -> wgpu::BindGroup {
        debug_assert_eq!(kernel.bindings.len(), resources.len());
        let entries: Vec<wgpu::BindGroupEntry<'_>> = kernel
            .bindings
            .iter()
            .zip(resources)
            .map(|(&(binding, kind), res)| wgpu::BindGroupEntry {
                binding,
                resource: match (kind, res) {
                    (Binding::Uniform(size), _) => self.uniform_binding(u64::from(size)),
                    (_, Resource::LinearSampler) => {
                        wgpu::BindingResource::Sampler(self.linear.get_or_init(|| {
                            self.device.create_sampler(&wgpu::SamplerDescriptor {
                                label: Some("bae.effects.linear"),
                                mag_filter: wgpu::FilterMode::Linear,
                                min_filter: wgpu::FilterMode::Linear,
                                ..Default::default()
                            })
                        }))
                    }
                    (_, Resource::Buffer(b)) => b.as_entire_binding(),
                    (_, Resource::View(v)) => wgpu::BindingResource::TextureView(v),
                    (_, Resource::Uniform) => wgpu::BindingResource::TextureView(&self.placeholder),
                },
            })
            .collect();
        self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &kernel.layout,
            entries: &entries,
        })
    }
}

/// Little-endian packing of uniform structs.
#[derive(Clone, Default)]
pub(crate) struct UniformWriter {
    pub bytes: Vec<u8>,
}

impl UniformWriter {
    pub fn with_size(size: usize) -> Self {
        Self {
            bytes: vec![0; size.div_ceil(16) * 16],
        }
    }

    fn put(&mut self, offset: usize, data: &[u8]) {
        let end = offset + data.len();
        if self.bytes.len() < end {
            self.bytes.resize(end.div_ceil(16) * 16, 0);
        }
        self.bytes[offset..end].copy_from_slice(data);
    }

    pub fn f32(&mut self, offset: usize, v: f32) -> &mut Self {
        self.put(offset, &v.to_le_bytes());
        self
    }

    pub fn i32(&mut self, offset: usize, v: i32) -> &mut Self {
        self.put(offset, &v.to_le_bytes());
        self
    }

    pub fn u32(&mut self, offset: usize, v: u32) -> &mut Self {
        self.put(offset, &v.to_le_bytes());
        self
    }

    pub fn f32s(&mut self, offset: usize, values: &[f32]) -> &mut Self {
        for (i, x) in values.iter().enumerate() {
            self.f32(offset + 4 * i, *x);
        }
        self
    }

    pub fn i32s(&mut self, offset: usize, v: &[i32]) -> &mut Self {
        for (i, x) in v.iter().enumerate() {
            self.i32(offset + 4 * i, *x);
        }
        self
    }
}

/// Uploads a uniform struct and returns its dynamic offset.
pub(crate) fn push_uniform(rt: &Runtime, w: &UniformWriter) -> u32 {
    rt.uniform(&w.bytes)
}

/// Records one dispatch in an open compute pass.
pub(crate) fn dispatch(
    pass: &mut wgpu::ComputePass<'_>,
    kernel: &Kernel,
    group: &wgpu::BindGroup,
    offsets: &[u32],
    size: [u32; 2],
) {
    if size[0] == 0 || size[1] == 0 {
        return;
    }
    let [x, y, z] = kernel.groups(size);
    pass.set_pipeline(&kernel.pipeline);
    pass.set_bind_group(0, group, offsets);
    pass.dispatch_workgroups(x, y, z);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Commands wait for the GPU before they are submitted while other threads
    /// go on drawing (an export's heavy frame, and the preview): what those
    /// write must not end up in the waiting commands.
    #[test]
    fn commands_not_submitted_yet_keep_their_parameters() {
        let Some(gpu) = bae_gpu::testing::shared_context() else {
            return;
        };
        let rt = runtime(&gpu);
        let source = || {
            Ok(KernelSource {
                label: "test.parameter",
                wgsl: "@group(0) @binding(0) var<uniform> value: vec4<u32>;\n\
                       @group(0) @binding(1) var<storage, read_write> out: array<u32>;\n\
                       @compute @workgroup_size(1)\n\
                       fn main() { out[0] = value.x; }"
                    .into(),
                entry: "main",
                bindings: vec![(0, Binding::Uniform(16)), (1, Binding::ReadWriteBuffer)],
                workgroup: [1; 3],
            })
        };
        let key = KernelKey {
            owner: "test".into(),
            entry: "parameter".into(),
            variant: 0,
        };
        let kernel = rt.kernel(&key, source).unwrap();
        let buffer = |usage| {
            rt.device.create_buffer(&wgpu::BufferDescriptor {
                label: None,
                size: 4,
                usage,
                mapped_at_creation: false,
            })
        };
        let out = buffer(wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC);
        let read = buffer(wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ);
        let parameter = |value: u32| rt.uniform(&[value; 4].map(u32::to_ne_bytes).concat());

        let mut encoder = rt.device.create_command_encoder(&Default::default());
        let offset = parameter(7);
        let group = rt.bind_group(&kernel, &[Resource::Uniform, Resource::Buffer(&out)]);
        let mut pass = encoder.begin_compute_pass(&Default::default());
        dispatch(&mut pass, &kernel, &group, &[offset], [1, 1]);
        drop(pass);
        encoder.copy_buffer_to_buffer(&out, 0, &read, 0, 4);
        std::thread::scope(|scope| {
            scope.spawn(|| {
                for _ in 0..=RING_SIZE / 16 {
                    parameter(9);
                }
                gpu.flush_writes();
            });
        });
        rt.submit(encoder.finish());

        read.slice(..)
            .map_async(wgpu::MapMode::Read, |r| r.unwrap());
        gpu.wait_idle().unwrap();
        let bytes = read.slice(..).get_mapped_range().unwrap().to_vec();
        assert_eq!(bytes, 7u32.to_ne_bytes());
    }
}
