//! Per-device GPU state shared by every built-in effect (and by declarative
//! plugin effects run through [`crate::DeclarativeEffect`]): compute pipelines,
//! the uniform rings ([`bae_gpu::Uniforms`]) with dynamic offsets and a
//! placeholder texture.
//!
//! Hot-path rules (plugin spec §22.2): no buffer is created per frame (uniforms
//! go through the rings), pipelines are created once per (kernel, format) and
//! looked up by key, and every effect encodes all of its dispatches into one
//! compute pass.

use std::num::NonZeroU64;
use std::sync::{Arc, OnceLock, Weak};

use bae_gpu::{GpuContext, wgpu};
use bae_render::RenderError;
use parking_lot::Mutex;
use rustc_hash::FxHashMap;

use crate::drawn::Twin;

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
    /// The same as a draw, where that is faster ([`crate::drawn`]).
    pub twin: Option<Twin>,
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
#[derive(Debug)]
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

/// GPU state for one device.
pub(crate) struct Runtime {
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
    pub particles: OnceLock<Result<crate::categories::simulation::Engine, String>>,
    pub mesh_upload: OnceLock<Mutex<wgpu::util::StagingBelt>>,
    /// Of Smear and Reshape, by the format they draw into.
    pub elastic: Mutex<Vec<(wgpu::TextureFormat, wgpu::RenderPipeline)>>,
    uniforms: Arc<bae_gpu::Uniforms>,
    later: Arc<bae_gpu::LaterWrites>,
    /// [`GpuContext::loads_edge_texels`].
    pub load_edge_texels: bool,
    /// [`bae_gpu::GpuCapabilities::r16f_storage`].
    pub writes_r16f: bool,
    /// [`bae_gpu::draws::pays`].
    draws: bool,
    /// Whether this is Metal, where loops that surely end go without a counter
    /// ([`crate::finite_loops`]).
    pub metal: bool,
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
            elastic: Mutex::default(),
            device,
            queue,
            particles: OnceLock::new(),
            uniforms: gpu.uniforms().clone(),
            later: gpu.later_writes().clone(),
            load_edge_texels: gpu.loads_edge_texels(),
            writes_r16f: gpu.capabilities().r16f_storage,
            draws: bae_gpu::draws::pays(gpu),
            metal: gpu.adapter_info().backend == wgpu::Backend::Metal,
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
            usage: wgpu::BufferUsages::STORAGE
                | wgpu::BufferUsages::COPY_DST
                | wgpu::BufferUsages::INDIRECT,
            mapped_at_creation: false,
        });
        buffers.insert(name, buffer.clone());
        buffer
    }

    /// Writes `bytes` into a ring slot; returns its dynamic offset, for bind
    /// groups made on the same thread ([`Self::bind_group`]).
    pub fn uniform(&self, bytes: &[u8]) -> u32 {
        self.uniforms.push(bytes) as u32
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
        self.uniforms.binding(0, size)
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
        let kernel = Arc::new(self.build(src)?);
        // One for all, where threads made it at once: what is only drawn into
        // takes the kernel it was made for.
        Ok((self.kernels.lock().entry(key.clone()))
            .or_insert(kernel)
            .clone())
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
                match rt.build(src) {
                    Ok(kernel) => {
                        let mut kernels = rt.kernels.lock();
                        kernels.entry(key.clone()).or_insert(Arc::new(kernel));
                        drop(kernels);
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

    fn build(&self, src: KernelSource) -> Result<Kernel, RenderError> {
        let dev = &self.device;
        let invalid = dev.push_error_scope(wgpu::ErrorFilter::Validation);
        // What Windows' shader compiler does not take is an internal error.
        let failed = dev.push_error_scope(wgpu::ErrorFilter::Internal);
        let module = self.module(&src);
        let layout = self.layout(src.label, &src.bindings, wgpu::ShaderStages::COMPUTE);
        let pipeline_layout = dev.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some(src.label),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let constants = self.constants(&src.wgsl);
        let pipeline = dev.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some(src.label),
            layout: Some(&pipeline_layout),
            module: &module,
            entry_point: Some(src.entry),
            // Every kernel writes its workgroup memory before reading it; the
            // default zero fill costs a serial store loop per workgroup.
            compilation_options: wgpu::PipelineCompilationOptions {
                zero_initialize_workgroup_memory: false,
                constants: &constants,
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
            twin: (self.draws).then(|| Twin::new(src)).flatten(),
        })
    }

    /// The shader of `src`, which is a kernel or its twin ([`crate::drawn`]).
    pub fn module(&self, src: &KernelSource) -> wgpu::ShaderModule {
        let shader = wgpu::ShaderModuleDescriptor {
            label: Some(src.label),
            source: wgpu::ShaderSource::Wgsl(src.wgsl.as_str().into()),
        };
        if self.metal && crate::finite_loops::has_only(src.label, src.entry) {
            let checks = wgpu::ShaderRuntimeChecks {
                force_loop_bounding: false,
                ..wgpu::ShaderRuntimeChecks::checked()
            };
            // SAFETY: every loop this kernel can reach was read and ends for any
            // parameters and pictures: `finite_loops` says why for each. All
            // other checks stay.
            unsafe { self.device.create_shader_module_trusted(shader, checks) }
        } else {
            self.device.create_shader_module(shader)
        }
    }

    /// The constants `wgsl` leaves to the device.
    pub fn constants(&self, wgsl: &str) -> Vec<(&'static str, f64)> {
        let edges = ("LOAD_EDGE_TEXELS", f64::from(self.load_edge_texels));
        (wgsl.contains("override LOAD_EDGE_TEXELS").then_some(edges))
            .into_iter()
            .collect()
    }

    /// Whether images of `format` can be read between their texels. (Every texture of
    /// the app's can: it works in 32-bit floats only on devices that filter them.)
    pub fn filterable(&self, format: wgpu::TextureFormat) -> bool {
        matches!(
            format.sample_type(None, Some(self.device.features())),
            Some(wgpu::TextureSampleType::Float { filterable: true })
        )
    }

    /// The layout of `bindings`.
    pub fn layout(
        &self,
        label: &str,
        bindings: &[(u32, Binding)],
        visibility: wgpu::ShaderStages,
    ) -> wgpu::BindGroupLayout {
        let entries: Vec<wgpu::BindGroupLayoutEntry> = bindings
            .iter()
            .map(|&(binding, kind)| wgpu::BindGroupLayoutEntry {
                binding,
                visibility,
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
        (self.device).create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some(label),
            entries: &entries,
        })
    }

    /// A bind group for `kernel` with `resources` in binding order.
    pub fn bind_group(&self, kernel: &Kernel, resources: &[Resource<'_>]) -> wgpu::BindGroup {
        self.bind(&kernel.layout, &kernel.bindings, resources, |_| true)
    }

    /// A bind group of `layout` with those of `bindings` it has.
    pub fn bind(
        &self,
        layout: &wgpu::BindGroupLayout,
        bindings: &[(u32, Binding)],
        resources: &[Resource<'_>],
        has: impl Fn(Binding) -> bool,
    ) -> wgpu::BindGroup {
        debug_assert_eq!(bindings.len(), resources.len());
        let entries: Vec<wgpu::BindGroupEntry<'_>> = bindings
            .iter()
            .zip(resources)
            .filter(|((_, kind), _)| has(*kind))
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
            layout,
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
                for _ in 0..=bae_gpu::RING_SIZE / 16 {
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
