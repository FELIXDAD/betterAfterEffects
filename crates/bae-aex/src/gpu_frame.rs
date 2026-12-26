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
    padding: u32,
    alpha: u32,
    first_row: u32,
    // Pixels from one row of the plug-in's to the next.
    row: u32,
};
@group(0) @binding(2) var<uniform> p: Params;
"#;

// Keep a whole ARGB pixel in one storage element in both directions.
// In particular, avoid strided scalar accesses to a file-mapped D3D12 heap.
const PIXEL8: &str = r#"
alias Pixel = u32;
fn pack_pixel(argb: vec4<f32>) -> Pixel {
    let q = vec4<u32>(round(clamp(argb, vec4<f32>(0.0), vec4<f32>(1.0)) * 255.0));
    return q.x | (q.y << 8u) | (q.z << 16u) | (q.w << 24u);
}
fn unpack_pixel(v: Pixel) -> vec4<f32> {
    return vec4<f32>(f32(v & 255u), f32((v >> 8u) & 255u),
                     f32((v >> 16u) & 255u), f32(v >> 24u)) / 255.0;
}
"#;

const PIXEL16: &str = r#"
alias Pixel = vec2<u32>;
fn pack_pixel(argb: vec4<f32>) -> Pixel {
    let q = vec4<u32>(round(clamp(argb, vec4<f32>(0.0), vec4<f32>(1.0)) * 32768.0));
    return vec2<u32>(q.x | (q.y << 16u), q.z | (q.w << 16u));
}
fn unpack_pixel(v: Pixel) -> vec4<f32> {
    let q = vec4<u32>(v.x & 65535u, v.x >> 16u, v.y & 65535u, v.y >> 16u);
    return vec4<f32>(min(q, vec4<u32>(32768u))) / 32768.0;
}
"#;

const PIXEL32: &str = r#"
alias Pixel = vec4<f32>;
fn pack_pixel(argb: vec4<f32>) -> Pixel { return argb; }
fn unpack_pixel(v: Pixel) -> vec4<f32> { return v; }
"#;

const TO_AE: &str = r#"
@group(0) @binding(0) var src: texture_2d<f32>;
@group(0) @binding(1) var<storage, read_write> dst: array<Pixel>;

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
    dst[id.y * p.row + id.x] = pack_pixel(argb);
}
"#;

const FROM_AE: &str = r#"
@group(0) @binding(0) var<storage, read> src: array<Pixel>;
@group(0) @binding(1) var dst: texture_storage_2d<FORMAT, write>;

@compute @workgroup_size(16, 16)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    if (id.x >= p.size.x || id.y >= p.size.y) {
        return;
    }
    let argb = unpack_pixel(src[id.y * p.row + id.x]);
    // The plug-in's straight colour, premultiplied.
    let rgba = vec4<f32>(argb.yzw * argb.x, argb.x);
    textureStore(dst, vec2<i32>(p.origin + vec2<u32>(id.x, id.y + p.first_row)), rgba);
}
"#;

/// The passes of each device.
type Built = Vec<(Weak<GpuContext>, Arc<FramePasses>)>;

/// The passes' pipelines on one device.
pub struct FramePasses {
    by_depth: [PixelPasses; 3],
    /// Largest range a pass binds of its buffer.
    max_binding: u64,
    /// Alignment of a bound range's start.
    binding_alignment: u64,
}

struct PixelPasses {
    to_ae: wgpu::ComputePipeline,
    /// By output format: Rgba16Float, Rgba32Float.
    from_ae: [wgpu::ComputePipeline; 2],
}

impl FramePasses {
    fn pixel_passes(&self, depth: Depth) -> &PixelPasses {
        &self.by_depth[match depth {
            Depth::Eight => 0,
            Depth::Sixteen => 1,
            Depth::Float => 2,
        }]
    }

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
        let words = std::env::var_os("BAE_X_WORDS").is_some_and(|v| v == "1");
        eprintln!("XPIXELS words={words}");
        let by_depth = [(PIXEL8, 1), (PIXEL16, 2), (PIXEL32, 4)].map(|(pixel, n)| {
            let by_words = |s: String| -> String {
                if !words || n == 1 {
                    return s;
                }
                let at = |k: usize| format!("(id.y * p.row + id.x) * {n}u + {k}u");
                let put: String = (0..n)
                    .map(|k| format!("dst[{}] = bitcast<u32>(v[{k}]);\n", at(k)))
                    .collect();
                let get: Vec<String> = (0..n).map(|k| format!("src[{}]", at(k))).collect();
                let get = if n == 2 {
                    format!("vec2<u32>({})", get.join(", "))
                } else {
                    format!("bitcast<vec4<f32>>(vec4<u32>({}))", get.join(", "))
                };
                s.replace("array<Pixel>", "array<u32>")
                    .replace(
                        "dst[id.y * p.row + id.x] = pack_pixel(argb);",
                        &format!("let v = pack_pixel(argb);\n{put}"),
                    )
                    .replace("src[id.y * p.row + id.x]", &get)
            };
            let to_ae = compile(
                "bae.aex-to-ae",
                by_words(format!("{COMMON}{pixel}{TO_AE}")),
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
                    by_words(format!(
                        "{COMMON}{pixel}{}",
                        FROM_AE.replace("FORMAT", name)
                    )),
                    &[storage(0, true), target, uniform],
                )
            };
            PixelPasses {
                to_ae,
                from_ae: [
                    from("rgba16float", wgpu::TextureFormat::Rgba16Float),
                    from("rgba32float", wgpu::TextureFormat::Rgba32Float),
                ],
            }
        });
        let limits = device.limits();
        FramePasses {
            by_depth,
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
    /// `depth` into `dst` from byte `offset` (rows as in AE's worlds,
    /// [`Depth::row_bytes`]; straight colour).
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
        let row_bytes = depth.row_bytes(size[0]) as u64;
        for (y0, n, at, len) in self.bands(offset, row_bytes, size[1]) {
            let params = [
                size[0],
                n,
                origin[0],
                origin[1],
                0,
                alpha,
                y0,
                (row_bytes / depth.pixel_bytes() as u64) as u32,
            ];
            let range = buffer_range(dst, at, len);
            let bindings = [wgpu::BindingResource::TextureView(&view), range];
            self.dispatch(
                gpu,
                encoder,
                &self.pixel_passes(depth).to_ae,
                bindings,
                params,
                n,
            );
        }
    }

    /// Records: `size` AE pixels at `depth` from `src` (byte `offset`, rows
    /// as in AE's worlds, straight colour) into `dst` (Rgba16Float or Rgba32Float,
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
        let pipeline = &self.pixel_passes(depth).from_ae
            [usize::from(dst.format() == wgpu::TextureFormat::Rgba32Float)];
        let view = dst.create_view(&wgpu::TextureViewDescriptor::default());
        let row_bytes = depth.row_bytes(size[0]) as u64;
        for (y0, n, at, len) in self.bands(offset, row_bytes, size[1]) {
            let params = [
                size[0],
                n,
                origin[0],
                origin[1],
                0,
                0,
                y0,
                (row_bytes / depth.pixel_bytes() as u64) as u32,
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

#[cfg(test)]
mod tests {
    use super::*;

    /// A frame of an odd width there and back: AE's rows are multiples of 64
    /// bytes, with nothing written between the pixels and the next row.
    #[test]
    fn frames_have_ae_s_rows() {
        let Some(gpu) = bae_gpu::testing::shared_context() else {
            return;
        };
        let size = [5u32, 3u32];
        let rect = bae_render::IRect::from_size(size[0], size[1]);
        let pixel = |x: u32, y: u32| {
            let v = |n: u32| f32::from((n * 32) as u16) / 256.0;
            let alpha = [0.0, 0.5, 1.0][y as usize];
            [v(x) * alpha, v(y + 1) * alpha, v(x + y) * alpha, alpha]
        };
        let pixels: Vec<[f32; 4]> = (0..size[1])
            .flat_map(|y| (0..size[0]).map(move |x| pixel(x, y)))
            .collect();
        let image = bae_render::testing::upload(&gpu, rect, 1.0, &pixels).unwrap();
        let device = gpu.device();
        for depth in [Depth::Eight, Depth::Sixteen, Depth::Float] {
            let row = depth.row_bytes(size[0]);
            assert_eq!(row, if depth == Depth::Float { 128 } else { 64 });
            let len = depth.world_bytes(size[0], size[1]) as u64;
            let buffer = |usage| {
                device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("bae.aex-frame-test"),
                    size: len,
                    usage,
                    mapped_at_creation: false,
                })
            };
            let world = buffer(wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC);
            let read = buffer(wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST);
            let back = bae_render::testing::upload(&gpu, rect, 1.0, &[[0.0; 4]; 15]).unwrap();
            let passes = FramePasses::get(&gpu);
            let mut encoder = device.create_command_encoder(&Default::default());
            passes.to_ae(
                &gpu,
                &mut encoder,
                &image.texture,
                [0, 0],
                size,
                ImageAlpha::Premultiplied,
                depth,
                &world,
                0,
            );
            encoder.copy_buffer_to_buffer(&world, 0, &read, 0, len);
            passes.from_ae(
                &gpu,
                &mut encoder,
                &world,
                0,
                size,
                depth,
                &back.texture,
                [0, 0],
            );
            gpu.queue().submit([encoder.finish()]);
            let slice = read.slice(..);
            map(&gpu, &slice, wgpu::MapMode::Read).unwrap();
            let bytes = slice.get_mapped_range().unwrap();
            for y in 0..size[1] {
                let at = |x: u32| &bytes[y as usize * row + x as usize * depth.pixel_bytes()..];
                for x in 0..size[0] {
                    let [r, g, b, a] = pixel(x, y);
                    let is = |k: usize| match depth {
                        Depth::Eight => f32::from(at(x)[k]) / 255.0,
                        Depth::Sixteen => {
                            f32::from(u16::from_ne_bytes([at(x)[2 * k], at(x)[2 * k + 1]]))
                                / 32768.0
                        }
                        Depth::Float => {
                            f32::from_ne_bytes(at(x)[4 * k..4 * k + 4].try_into().unwrap())
                        }
                    };
                    let straight = |v: f32| if a == 0.0 { 0.0 } else { v / a };
                    for (k, v) in [a, straight(r), straight(g), straight(b)]
                        .into_iter()
                        .enumerate()
                    {
                        assert!(
                            (is(k) - v).abs() < 0.003,
                            "{depth:?} {x},{y} {k}: {}",
                            is(k)
                        );
                    }
                }
                let end = (y as usize + 1) * row;
                let padding = &bytes[y as usize * row + 5 * depth.pixel_bytes()..end];
                assert!(!padding.is_empty() && padding.iter().all(|b| *b == 0));
            }
            let there = bae_render::testing::read_pixels(&gpu, &back).unwrap();
            for (is, was) in there.iter().zip(&pixels) {
                assert!(
                    (0..4).all(|k| (is[k] - was[k]).abs() < 0.003),
                    "{is:?} {was:?}"
                );
            }
        }
    }
}
