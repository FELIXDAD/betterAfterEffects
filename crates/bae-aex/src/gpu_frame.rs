//! BAE's working pixels to and from the frames AE plug-ins render, on the GPU
//! (spec §3.6, §6.4): compute passes write a texture as AE's ARGB pixels (8
//! bits, 16 bits with white at 32768, or 32-bit float, premultiplied) into a
//! buffer, and read them back into a texture. The buffer is the runner's
//! frame memory itself where the GPU can address it, so a frame crosses to
//! the plug-in with no copy on the CPU.

use std::sync::{Arc, OnceLock, Weak};

use bae_aex_host::ipc::Depth;
use bae_gpu::GpuContext;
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
    // AE's worlds are premultiplied; straight colour is multiplied in.
    if (p.alpha == 1u) {
        rgb = rgb * a;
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
    textureStore(dst, vec2<i32>(p.origin + vec2<u32>(id.x, id.y + p.first_row)), argb.yzwx);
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
    /// `depth` into `dst` from byte `offset` (rows packed, premultiplied).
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
    /// packed) into `dst` (Rgba16Float or Rgba32Float) from texel `origin`.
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
