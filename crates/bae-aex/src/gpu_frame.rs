//! BAE's working pixels to and from the frames AE plug-ins render, on the GPU
//! (spec §3.6, §6.4): compute passes write a texture as AE's ARGB pixels (8
//! bits, 16 bits with white at 32768, or 32-bit float, straight colour as
//! AE's worlds hold it) into a buffer, and read them back into a texture
//! (premultiplied, as BAE's images are). The buffer is the runner's
//! frame memory itself where the GPU can address it, so a frame crosses to
//! the plug-in with no copy on the CPU.

use std::sync::{Arc, OnceLock, Weak};

use std::ops::Range;

use bae_aex_host::ipc::{Depth, FrameMemory};
use bae_gpu::GpuContext;
use bae_gpu::external::ExternalMemory;
use bae_gpu::wgpu;
use bae_gpu::wgpu::util::DeviceExt;
use bae_render::ImageAlpha;
use parking_lot::Mutex;

const WORKGROUP: u32 = 16;

const COMMON: &str = r#"
struct Params {
    size: vec2<u32>,
    origin: vec2<u32>,
    depth: u32,
    alpha: u32,
    first_row: u32,
    _pad: u32,
};
@group(0) @binding(2) var<uniform> p: Params;
"#;

const TO_AE: &str = r#"
@group(0) @binding(0) var src: texture_2d<f32>;
@group(0) @binding(1) var<storage, read_write> dst: array<u32>;

@compute @workgroup_size(16, 16)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    if (id.x >= p.size.x || id.y >= p.size.y) {
        return;
    }
    let c = textureLoad(src, vec2<i32>(p.origin + vec2<u32>(id.x, id.y + p.first_row)), 0);
    var a = clamp(c.a, 0.0, 1.0);
    if (p.alpha == 2u) {
        a = 1.0;
    }
    var rgb = c.rgb;
    // AE's worlds hold straight colour: premultiplied colour is divided by
    // its alpha (none where it is transparent).
    if (p.alpha == 0u) {
        rgb = select(vec3<f32>(0.0), rgb / c.a, c.a > 0.0);
    }
    let argb = vec4<f32>(a, rgb);
    let i = id.y * p.size.x + id.x;
    if (p.depth == 8u) {
        let q = vec4<u32>(round(clamp(argb, vec4<f32>(0.0), vec4<f32>(1.0)) * 255.0));
        dst[i] = q.x | (q.y << 8u) | (q.z << 16u) | (q.w << 24u);
    } else if (p.depth == 16u) {
        let q = vec4<u32>(round(clamp(argb, vec4<f32>(0.0), vec4<f32>(1.0)) * 32768.0));
        dst[2u * i] = q.x | (q.y << 16u);
        dst[2u * i + 1u] = q.z | (q.w << 16u);
    } else {
        dst[4u * i] = bitcast<u32>(argb.x);
        dst[4u * i + 1u] = bitcast<u32>(argb.y);
        dst[4u * i + 2u] = bitcast<u32>(argb.z);
        dst[4u * i + 3u] = bitcast<u32>(argb.w);
    }
}
"#;

const FROM_AE: &str = r#"
@group(0) @binding(0) var<storage, read> src: array<u32>;
@group(0) @binding(1) var dst: texture_storage_2d<FORMAT, write>;

@compute @workgroup_size(16, 16)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    if (id.x >= p.size.x || id.y >= p.size.y) {
        return;
    }
    let i = id.y * p.size.x + id.x;
    var argb: vec4<f32>;
    if (p.depth == 8u) {
        let v = src[i];
        argb = vec4<f32>(
            f32(v & 0xffu), f32((v >> 8u) & 0xffu), f32((v >> 16u) & 0xffu), f32(v >> 24u)
        ) / 255.0;
    } else if (p.depth == 16u) {
        let v0 = src[2u * i];
        let v1 = src[2u * i + 1u];
        let q = vec4<u32>(v0 & 0xffffu, v0 >> 16u, v1 & 0xffffu, v1 >> 16u);
        argb = vec4<f32>(min(q, vec4<u32>(32768u))) / 32768.0;
    } else {
        argb = vec4<f32>(
            bitcast<f32>(src[4u * i]), bitcast<f32>(src[4u * i + 1u]),
            bitcast<f32>(src[4u * i + 2u]), bitcast<f32>(src[4u * i + 3u])
        );
    }
    // The plug-in's straight colour, premultiplied.
    let rgba = vec4<f32>(argb.yzw * argb.x, argb.x);
    textureStore(dst, vec2<i32>(p.origin + vec2<u32>(id.x, id.y + p.first_row)), rgba);
}
"#;

/// The passes of each device.
type Built = Vec<(Weak<GpuContext>, Arc<FramePasses>)>;

/// The passes' pipelines on one device.
pub struct FramePasses {
    to_ae: wgpu::ComputePipeline,
    /// By output format: Rgba16Float, Rgba32Float.
    from_ae: [wgpu::ComputePipeline; 2],
    /// Largest range a pass binds of its buffer.
    max_binding: u64,
    /// Alignment of a bound range's start.
    binding_alignment: u64,
}

/// Bytes of one AE pixel at `depth`.
fn pixel_bytes(depth: Depth) -> u64 {
    depth.pixel_bytes() as u64
}

fn depth_code(depth: Depth) -> u32 {
    match depth {
        Depth::Eight => 8,
        Depth::Sixteen => 16,
        Depth::Float => 32,
    }
}

impl FramePasses {
    fn new(gpu: &GpuContext) -> FramePasses {
        let device = gpu.device();
        let uniform = wgpu::BindGroupLayoutEntry {
            binding: 2,
            visibility: wgpu::ShaderStages::COMPUTE,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Uniform,
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        };
        let storage = |binding: u32, read_only: bool| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::COMPUTE,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Storage { read_only },
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        };
        let compile = |label: &str, source: String, entries: &[wgpu::BindGroupLayoutEntry]| {
            let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some(label),
                source: wgpu::ShaderSource::Wgsl(source.into()),
            });
            let group = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some(label),
                entries,
            });
            let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some(label),
                bind_group_layouts: &[Some(&group)],
                immediate_size: 0,
            });
            device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some(label),
                layout: Some(&layout),
                module: &module,
                entry_point: Some("main"),
                compilation_options: Default::default(),
                cache: None,
            })
        };
        // Any float texture: working formats, 8-bit sources, unfilterable
        // 32-bit float.
        let texture = wgpu::BindGroupLayoutEntry {
            binding: 0,
            visibility: wgpu::ShaderStages::COMPUTE,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Float { filterable: false },
                view_dimension: wgpu::TextureViewDimension::D2,
                multisampled: false,
            },
            count: None,
        };
        let to_ae = compile(
            "bae.aex-to-ae",
            format!("{COMMON}{TO_AE}"),
            &[texture, storage(1, false), uniform],
        );
        let from = |name: &str, format: wgpu::TextureFormat| {
            let target = wgpu::BindGroupLayoutEntry {
                binding: 1,
                visibility: wgpu::ShaderStages::COMPUTE,
                ty: wgpu::BindingType::StorageTexture {
                    access: wgpu::StorageTextureAccess::WriteOnly,
                    format,
                    view_dimension: wgpu::TextureViewDimension::D2,
                },
                count: None,
            };
            compile(
                "bae.aex-from-ae",
                format!("{COMMON}{}", FROM_AE.replace("FORMAT", name)),
                &[storage(0, true), target, uniform],
            )
        };
        let limits = device.limits();
        FramePasses {
            to_ae,
            from_ae: [
                from("rgba16float", wgpu::TextureFormat::Rgba16Float),
                from("rgba32float", wgpu::TextureFormat::Rgba32Float),
            ],
            max_binding: limits.max_storage_buffer_binding_size,
            binding_alignment: u64::from(limits.min_storage_buffer_offset_alignment),
        }
    }

    /// The passes on `gpu`'s device, compiled on first use (the warm-up
    /// does it at startup).
    pub fn get(gpu: &Arc<GpuContext>) -> Arc<FramePasses> {
        static BUILT: OnceLock<Mutex<Built>> = OnceLock::new();
        let mut built = BUILT.get_or_init(Default::default).lock();
        built.retain(|(g, _)| g.strong_count() > 0);
        if let Some((_, p)) = built
            .iter()
            .find(|(g, _)| std::ptr::eq(g.as_ptr(), Arc::as_ptr(gpu)))
        {
            return p.clone();
        }
        let passes = Arc::new(FramePasses::new(gpu));
        built.push((Arc::downgrade(gpu), passes.clone()));
        passes
    }

    /// Row bands of `rows` rows of `row_bytes` that each fit a binding and
    /// start at an aligned offset from `offset` (itself aligned): the first
    /// row, the rows, where the band starts and its bytes.
    fn bands(&self, offset: u64, row_bytes: u64, rows: u32) -> Vec<(u32, u32, u64, u64)> {
        let mut step = 1u64;
        while !(step * row_bytes).is_multiple_of(self.binding_alignment) {
            step += 1;
        }
        let fit = (self.max_binding / row_bytes.max(1)) / step * step;
        let band = fit.max(step).min(u64::from(rows)).max(1) as u32;
        (0..rows)
            .step_by(band as usize)
            .map(|y0| {
                let n = band.min(rows - y0);
                (
                    y0,
                    n,
                    offset + u64::from(y0) * row_bytes,
                    u64::from(n) * row_bytes,
                )
            })
            .collect()
    }

    /// One pass of `pipeline` over `rows` rows with `params`; its bindings
    /// 0 and 1.
    fn dispatch(
        &self,
        gpu: &GpuContext,
        encoder: &mut wgpu::CommandEncoder,
        pipeline: &wgpu::ComputePipeline,
        bindings: [wgpu::BindingResource<'_>; 2],
        params: [u32; 8],
        rows: u32,
    ) {
        let uniform = gpu
            .device()
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("bae.aex-frame-params"),
                contents: words_bytes(&params),
                usage: wgpu::BufferUsages::UNIFORM,
            });
        let [first, second] = bindings;
        let bind = gpu.device().create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("bae.aex-frame"),
            layout: &pipeline.get_bind_group_layout(0),
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: first,
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: second,
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: uniform.as_entire_binding(),
                },
            ],
        });
        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("bae.aex-frame"),
            timestamp_writes: None,
        });
        pass.set_pipeline(pipeline);
        pass.set_bind_group(0, &bind, &[]);
        pass.dispatch_workgroups(params[0].div_ceil(WORKGROUP), rows.div_ceil(WORKGROUP), 1);
    }

    /// Records: `size` texels of `src` from texel `origin` as AE pixels at
    /// `depth` into `dst` from byte `offset` (rows packed, straight colour).
    #[allow(clippy::too_many_arguments)]
    pub fn to_ae(
        &self,
        gpu: &GpuContext,
        encoder: &mut wgpu::CommandEncoder,
        src: &wgpu::Texture,
        origin: [u32; 2],
        size: [u32; 2],
        alpha: ImageAlpha,
        depth: Depth,
        dst: &wgpu::Buffer,
        offset: u64,
    ) {
        let view = src.create_view(&wgpu::TextureViewDescriptor::default());
        let alpha = match alpha {
            ImageAlpha::Premultiplied => 0,
            ImageAlpha::Straight => 1,
            ImageAlpha::Opaque => 2,
        };
        let row_bytes = u64::from(size[0]) * pixel_bytes(depth);
        for (y0, n, at, len) in self.bands(offset, row_bytes, size[1]) {
            let params = [
                size[0],
                n,
                origin[0],
                origin[1],
                depth_code(depth),
                alpha,
                y0,
                0,
            ];
            let range = buffer_range(dst, at, len);
            let bindings = [wgpu::BindingResource::TextureView(&view), range];
            self.dispatch(gpu, encoder, &self.to_ae, bindings, params, n);
        }
    }

    /// Records: `size` AE pixels at `depth` from `src` (byte `offset`, rows
    /// packed, straight colour) into `dst` (Rgba16Float or Rgba32Float,
    /// premultiplied) from texel `origin`.
    #[allow(clippy::too_many_arguments)]
    pub fn from_ae(
        &self,
        gpu: &GpuContext,
        encoder: &mut wgpu::CommandEncoder,
        src: &wgpu::Buffer,
        offset: u64,
        size: [u32; 2],
        depth: Depth,
        dst: &wgpu::Texture,
        origin: [u32; 2],
    ) {
        let pipeline = &self.from_ae[usize::from(dst.format() == wgpu::TextureFormat::Rgba32Float)];
        let view = dst.create_view(&wgpu::TextureViewDescriptor::default());
        let row_bytes = u64::from(size[0]) * pixel_bytes(depth);
        for (y0, n, at, len) in self.bands(offset, row_bytes, size[1]) {
            let params = [
                size[0],
                n,
                origin[0],
                origin[1],
                depth_code(depth),
                0,
                y0,
                0,
            ];
            let range = buffer_range(src, at, len);
            let bindings = [range, wgpu::BindingResource::TextureView(&view)];
            self.dispatch(gpu, encoder, pipeline, bindings, params, n);
        }
    }
}

fn buffer_range(buffer: &wgpu::Buffer, offset: u64, len: u64) -> wgpu::BindingResource<'_> {
    wgpu::BindingResource::Buffer(wgpu::BufferBinding {
        buffer,
        offset,
        size: wgpu::BufferSize::new(len),
    })
}

fn words_bytes(v: &[u32; 8]) -> &[u8] {
    // SAFETY: eight u32s are 32 initialized bytes.
    unsafe { std::slice::from_raw_parts(v.as_ptr().cast(), 32) }
}

/// A runner's frame memory as the GPU sees it.
#[derive(Clone)]
pub enum FrameBuffers {
    /// The memory itself.
    Direct(wgpu::Buffer),
    /// Where the GPU cannot use the memory itself ([`direct_frames`]):
    /// buffers as big as it; the passes use `gpu`, and one copy each way
    /// carries the bytes (through `readback` to the memory, through
    /// `upload` from it).
    Staged {
        gpu: wgpu::Buffer,
        readback: wgpu::Buffer,
        upload: wgpu::Buffer,
    },
}

impl FrameBuffers {
    /// Buffers for `memory`, as [`direct_frames`] says.
    pub fn new(gpu: &Arc<GpuContext>, memory: FrameMemory) -> Result<FrameBuffers, String> {
        if !direct_frames(gpu) {
            let buffer = |label, usage| {
                gpu.device().create_buffer(&wgpu::BufferDescriptor {
                    label: Some(label),
                    size: memory.len as u64,
                    usage,
                    mapped_at_creation: false,
                })
            };
            return Ok(FrameBuffers::Staged {
                gpu: buffer(
                    "bae.aex-frame-staged",
                    wgpu::BufferUsages::STORAGE
                        | wgpu::BufferUsages::COPY_SRC
                        | wgpu::BufferUsages::COPY_DST,
                ),
                readback: buffer(
                    "bae.aex-frame-readback",
                    wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
                ),
                upload: buffer(
                    "bae.aex-frame-upload",
                    wgpu::BufferUsages::MAP_WRITE | wgpu::BufferUsages::COPY_SRC,
                ),
            });
        }
        // SAFETY: the runner's frame memory: whole pages, mapped until the
        // runner or a larger memory replaces it, and then these buffers go
        // first; BAE and the plug-in take turns with it, request by reply.
        unsafe { gpu.buffer_over_memory(external(memory), wgpu::BufferUsages::STORAGE) }
            .map(FrameBuffers::Direct)
            .map_err(|e| format!("the frame memory on the GPU: {e}"))
    }

    /// The buffer the passes read and write.
    pub fn target(&self) -> &wgpu::Buffer {
        match self {
            FrameBuffers::Direct(b) => b,
            FrameBuffers::Staged { gpu, .. } => gpu,
        }
    }

    /// Records, after the passes that wrote `range`: its copy toward the
    /// memory.
    pub fn record_written(&self, encoder: &mut wgpu::CommandEncoder, range: Range<usize>) {
        if let FrameBuffers::Staged { gpu, readback, .. } = self
            && !range.is_empty()
        {
            let len = range.len() as u64;
            encoder.copy_buffer_to_buffer(
                gpu,
                range.start as u64,
                readback,
                range.start as u64,
                len,
            );
        }
    }

    /// Once the GPU finished the recorded copy: `range` into the memory.
    pub fn deliver(
        &self,
        gpu: &GpuContext,
        memory: FrameMemory,
        range: Range<usize>,
    ) -> Result<(), String> {
        let FrameBuffers::Staged { readback, .. } = self else {
            return Ok(());
        };
        if range.is_empty() {
            return Ok(());
        }
        let slice = readback.slice(range.start as u64..range.end as u64);
        map(gpu, &slice, wgpu::MapMode::Read)?;
        {
            let bytes = slice
                .get_mapped_range()
                .map_err(|e| format!("reading the frame back: {e}"))?;
            // SAFETY: `range` is inside the memory (as long as the buffers),
            // which is BAE's until the next request.
            unsafe { copy_parallel(memory.ptr.add(range.start), &bytes) };
        }
        readback.unmap();
        Ok(())
    }

    /// Records, before passes read `range`: its bytes from the memory.
    pub fn fetch(
        &self,
        gpu: &GpuContext,
        encoder: &mut wgpu::CommandEncoder,
        memory: FrameMemory,
        range: Range<usize>,
    ) -> Result<(), String> {
        let FrameBuffers::Staged {
            gpu: target,
            upload,
            ..
        } = self
        else {
            return Ok(());
        };
        if range.is_empty() {
            return Ok(());
        }
        let slice = upload.slice(range.start as u64..range.end as u64);
        map(gpu, &slice, wgpu::MapMode::Write)?;
        {
            let mut view = slice
                .get_mapped_range_mut()
                .map_err(|e| format!("writing the frame: {e}"))?;
            let to = view.slice(..).as_raw_element_ptr();
            // SAFETY: the mapping holds `range.len()` bytes; `range` is
            // inside the memory, which is BAE's until the next request.
            unsafe {
                let from = std::slice::from_raw_parts(memory.ptr.add(range.start), range.len());
                copy_parallel(to.as_ptr(), from);
            }
        }
        upload.unmap();
        let (at, len) = (range.start as u64, range.len() as u64);
        encoder.copy_buffer_to_buffer(upload, at, target, at, len);
        Ok(())
    }
}

/// Maps `slice` (of a buffer the GPU no longer uses) and waits for it.
fn map(gpu: &GpuContext, slice: &wgpu::BufferSlice<'_>, mode: wgpu::MapMode) -> Result<(), String> {
    let (sender, receiver) = std::sync::mpsc::channel();
    slice.map_async(mode, move |r| {
        let _ = sender.send(r);
    });
    gpu.device()
        .poll(wgpu::PollType::wait_indefinitely())
        .map_err(|e| format!("waiting for the GPU: {e}"))?;
    receiver
        .recv()
        .map_err(|e| e.to_string())?
        .map_err(|e| format!("mapping the frame buffer: {e}"))
}

/// `src` to `dst` on all cores (frames are hundreds of MB).
///
/// # Safety
/// `dst` holds `src.len()` writable bytes no one else touches meanwhile.
unsafe fn copy_parallel(dst: *mut u8, src: &[u8]) {
    use rayon::prelude::*;
    const CHUNK: usize = 1 << 20;
    let dst = dst as usize;
    src.par_chunks(CHUNK).enumerate().for_each(|(i, s)| {
        // SAFETY: chunk `i` of `dst`, as the caller accepts.
        unsafe {
            std::ptr::copy_nonoverlapping(s.as_ptr(), (dst as *mut u8).add(i * CHUNK), s.len())
        }
    });
}

fn external(memory: FrameMemory) -> ExternalMemory {
    ExternalMemory {
        ptr: memory.ptr.cast(),
        len: memory.len as u64,
        #[cfg(windows)]
        mapping: memory.mapping,
    }
}

/// Whether the GPU writes and reads the runners' frame memory itself:
/// probed once (by the warm-up at startup) by converting a pixel into a
/// small frame memory; else frames go through [`FrameBuffers::Staged`].
/// `BAE_AEX_STAGED=1` asks for that.
pub fn direct_frames(gpu: &Arc<GpuContext>) -> bool {
    static DIRECT: OnceLock<bool> = OnceLock::new();
    *DIRECT.get_or_init(|| {
        if std::env::var_os("BAE_AEX_STAGED").is_some_and(|v| v == "1") {
            tracing::info!("AE plug-in frames are copied through GPU buffers (BAE_AEX_STAGED=1)");
            return false;
        }
        match probe(gpu) {
            Ok(()) => true,
            Err(e) => {
                tracing::warn!(
                    "the GPU cannot use plug-in frame memory itself ({e}); frames are copied through GPU buffers"
                );
                false
            }
        }
    })
}

/// A pixel converted on the GPU straight into a frame memory, read there.
fn probe(gpu: &Arc<GpuContext>) -> Result<(), String> {
    let mut shm = bae_ipc::shm::Shm::create(bae_aex_host::ipc::REGION_ALIGN)
        .map_err(|e| format!("frame memory: {e}"))?;
    let memory = FrameMemory {
        ptr: shm.map.as_mut_ptr(),
        len: shm.map.len(),
        id: 0,
        #[cfg(windows)]
        mapping: shm.map.section(),
    };
    let device = gpu.device();
    let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
    // SAFETY: `shm` outlives the buffer, dropped (with the GPU done) below.
    let buffer = unsafe { gpu.buffer_over_memory(external(memory), wgpu::BufferUsages::STORAGE) }
        .map_err(|e| e.to_string())?;
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("bae.aex-frame-probe"),
        size: wgpu::Extent3d {
            width: 1,
            height: 1,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba32Float,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    let rgba = [1.0f32, 0.5, 0.25, 1.0];
    let bytes: Vec<u8> = rgba.iter().flat_map(|v| v.to_ne_bytes()).collect();
    gpu.queue().write_texture(
        texture.as_image_copy(),
        &bytes,
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(16),
            rows_per_image: None,
        },
        wgpu::Extent3d {
            width: 1,
            height: 1,
            depth_or_array_layers: 1,
        },
    );
    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
        label: Some("bae.aex-frame-probe"),
    });
    FramePasses::get(gpu).to_ae(
        gpu,
        &mut encoder,
        &texture,
        [0, 0],
        [1, 1],
        ImageAlpha::Premultiplied,
        Depth::Float,
        &buffer,
        0,
    );
    let index = gpu.queue().submit([encoder.finish()]);
    device
        .poll(wgpu::PollType::Wait {
            submission_index: Some(index),
            timeout: None,
        })
        .map_err(|e| e.to_string())?;
    if let Some(error) = pollster::block_on(scope.pop()) {
        return Err(error.to_string());
    }
    drop(buffer);
    let argb: Vec<f32> = shm.map[..16]
        .as_chunks::<4>()
        .0
        .iter()
        .map(|c| f32::from_ne_bytes(*c))
        .collect();
    if argb != [1.0, 1.0, 0.5, 0.25] {
        return Err(format!(
            "the GPU's pixel did not reach the memory ({argb:?})"
        ));
    }
    Ok(())
}
