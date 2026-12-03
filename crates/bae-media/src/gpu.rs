//! GPU side of decoding: uploads CPU frames and converts decoder textures into
//! the `Rgba16Float` working format ([`WORKING_FORMAT`]).
//!
//! One [`MediaGpu`] per [`GpuContext`]; it holds the conversion pipelines. The
//! conversion is a compute pass that reads the source texel (8-bit unorm, BGRA,
//! 16-bit uint, half or float), scales it to `0..1`, applies the alpha
//! conversion (premultiply / unpremultiply / force opaque) and stores half
//! floats. Values are not color-converted (that is `bae-color`'s job).
//!
//! Hardware video decoders hand their native textures (IOSurface-backed Metal
//! textures, D3D shared textures) to [`MediaGpu::convert_texture`], so a frame
//! goes from the decoder to the working texture without touching the CPU.
//! 4:2:0 decoder output (NV12 / P010) converts to R'G'B' in the same kind of
//! pass ([`MediaGpu::convert_yuv`], [`MediaGpu::upload_yuv`]).
//!
//! Every conversion honours [`FrameRequest::downscale`]: each output texel is
//! the mean of `downscale × downscale` source pixels, so reduced-resolution
//! preview moves and caches a quarter of the pixels at Half.

use std::sync::Arc;

use bae_gpu::wgpu::util::DeviceExt as _;
use bae_gpu::{GpuContext, GpuError, transfer, wgpu};

use crate::frame::{AlphaOutput, CpuFrame, FrameRequest, GpuFrame, PixelFormat, WORKING_FORMAT};
use crate::meta::{AlphaMode, ColorInfo, PixelAspect};
use crate::source::MediaError;
use crate::timing::{self, Stage};
use crate::yuv::{YuvLayout, YuvTransform};

const SHADER: &str = r"
struct Params {
    // 0 = keep, 1 = premultiply, 2 = unpremultiply, 3 = force opaque
    alpha_op: u32,
    // Multiplier applied to the loaded texel (1/65535 for 16-bit uint input).
    scale: f32,
    // An output texel is the mean of downscale × downscale source pixels.
    downscale: u32,
    _pad0: u32,
    // Size of the picture in the source texture (which may be larger).
    width: u32,
    height: u32,
    _pad1: u32,
    _pad2: u32,
};

@group(0) @binding(0) var src_float: texture_2d<f32>;
@group(0) @binding(1) var dst: texture_storage_2d<rgba16float, write>;
@group(0) @binding(2) var<uniform> params: Params;
@group(0) @binding(3) var src_uint: texture_2d<u32>;

fn finish(texel: vec4<f32>) -> vec4<f32> {
    var c = texel * params.scale;
    switch params.alpha_op {
        case 1u: { c = vec4<f32>(c.rgb * c.a, c.a); }
        case 2u: { if (c.a > 0.0) { c = vec4<f32>(c.rgb / c.a, c.a); } }
        case 3u: { c.a = 1.0; }
        default: {}
    }
    return c;
}

@compute @workgroup_size(8, 8)
fn convert_float(@builtin(global_invocation_id) id: vec3<u32>) {
    let size = textureDimensions(dst);
    if (id.x >= size.x || id.y >= size.y) { return; }
    let d = params.downscale;
    var sum = vec4<f32>(0.0);
    var n = 0.0;
    for (var j = 0u; j < d; j++) {
        for (var i = 0u; i < d; i++) {
            let p = id.xy * d + vec2<u32>(i, j);
            if (p.x < params.width && p.y < params.height) {
                sum += finish(textureLoad(src_float, p, 0));
                n += 1.0;
            }
        }
    }
    textureStore(dst, id.xy, sum / max(n, 1.0));
}

@compute @workgroup_size(8, 8)
fn convert_uint(@builtin(global_invocation_id) id: vec3<u32>) {
    let size = textureDimensions(dst);
    if (id.x >= size.x || id.y >= size.y) { return; }
    let d = params.downscale;
    var sum = vec4<f32>(0.0);
    var n = 0.0;
    for (var j = 0u; j < d; j++) {
        for (var i = 0u; i < d; i++) {
            let p = id.xy * d + vec2<u32>(i, j);
            if (p.x < params.width && p.y < params.height) {
                sum += finish(vec4<f32>(textureLoad(src_uint, p, 0)));
                n += 1.0;
            }
        }
    }
    textureStore(dst, id.xy, sum / max(n, 1.0));
}
";

/// 4:2:0 → R'G'B' (`TEXEL` is `f32` for unorm planes, `u32` for uint
/// planes). Luma is averaged over the downscale block; chroma is
/// interpolated at the block's centre, co-sited with even columns and centred
/// between row pairs, like [`crate::yuv::to_rgb`].
const YUV_SHADER: &str = r"
struct Yuv {
    row_r: vec4<f32>,
    row_g: vec4<f32>,
    row_b: vec4<f32>,
    // Loaded texel → code value.
    to_code: f32,
    y_offset: f32,
    y_scale: f32,
    c_offset: f32,
    c_scale: f32,
    downscale: u32,
    width: u32,
    height: u32,
};

@group(0) @binding(0) var luma_tex: texture_2d<TEXEL>;
@group(0) @binding(1) var dst: texture_storage_2d<rgba16float, write>;
@group(0) @binding(2) var<uniform> p: Yuv;
@group(0) @binding(3) var chroma_tex: texture_2d<TEXEL>;

fn luma(q: vec2<u32>) -> f32 {
    return f32(textureLoad(luma_tex, q, 0).r) * p.to_code;
}

fn chroma(q: vec2<i32>) -> vec2<f32> {
    return vec2<f32>(textureLoad(chroma_tex, q, 0).rg) * p.to_code;
}

@compute @workgroup_size(8, 8)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    let size = textureDimensions(dst);
    if (id.x >= size.x || id.y >= size.y) { return; }
    let d = p.downscale;
    var y = 0.0;
    var n = 0.0;
    for (var j = 0u; j < d; j++) {
        for (var i = 0u; i < d; i++) {
            let q = id.xy * d + vec2<u32>(i, j);
            if (q.x < p.width && q.y < p.height) {
                y += luma(q);
                n += 1.0;
            }
        }
    }
    y /= max(n, 1.0);
    let centre = vec2<f32>(id.xy * d) + vec2<f32>(f32(d - 1u) * 0.5);
    let pos = vec2<f32>(centre.x * 0.5, centre.y * 0.5 - 0.25);
    let last = vec2<i32>((vec2<u32>(p.width, p.height) + 1u) / 2u) - 1;
    let base = floor(pos);
    let f = pos - base;
    let c0 = clamp(vec2<i32>(base), vec2<i32>(0), last);
    let c1 = clamp(vec2<i32>(base) + 1, vec2<i32>(0), last);
    let top = mix(chroma(c0), chroma(vec2<i32>(c1.x, c0.y)), f.x);
    let bottom = mix(chroma(vec2<i32>(c0.x, c1.y)), chroma(c1), f.x);
    let c = (mix(top, bottom, f.y) - vec2<f32>(p.c_offset)) * p.c_scale;
    let v = vec3<f32>((y - p.y_offset) * p.y_scale, c);
    let rgb = vec3<f32>(dot(p.row_r.xyz, v), dot(p.row_g.xyz, v), dot(p.row_b.xyz, v));
    textureStore(dst, id.xy, vec4<f32>(clamp(rgb, vec3<f32>(0.0), vec3<f32>(1.0)), 1.0));
}
";

/// Alpha operation of the conversion pass.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
enum AlphaOp {
    Keep = 0,
    Premultiply = 1,
    Unpremultiply = 2,
    ForceOpaque = 3,
}

/// What the conversion does to alpha, and the alpha tag of the result.
fn alpha_plan(source: AlphaMode, output: AlphaOutput) -> (AlphaOp, AlphaMode) {
    match (source, output) {
        (AlphaMode::Opaque | AlphaMode::Ignore, _) => (AlphaOp::ForceOpaque, AlphaMode::Opaque),
        (AlphaMode::Straight, AlphaOutput::Premultiplied) => {
            (AlphaOp::Premultiply, AlphaMode::Premultiplied)
        }
        (AlphaMode::Straight, AlphaOutput::Straight) => (AlphaOp::Keep, AlphaMode::Straight),
        (AlphaMode::Premultiplied, AlphaOutput::Premultiplied) => {
            (AlphaOp::Keep, AlphaMode::Premultiplied)
        }
        (AlphaMode::Premultiplied, AlphaOutput::Straight) => {
            (AlphaOp::Unpremultiply, AlphaMode::Straight)
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Params {
    alpha_op: u32,
    scale: f32,
    downscale: u32,
    _pad0: u32,
    width: u32,
    height: u32,
    _pad1: [u32; 2],
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct YuvParams {
    rows: [[f32; 4]; 3],
    to_code: f32,
    y_offset: f32,
    y_scale: f32,
    c_offset: f32,
    c_scale: f32,
    downscale: u32,
    width: u32,
    height: u32,
}

/// The downscale factor of `request` (1 = full size).
fn downscale_of(request: &FrameRequest) -> u32 {
    u32::from(request.downscale.clamp(1, 16))
}

#[derive(Debug)]
struct YuvPipeline {
    layout: wgpu::BindGroupLayout,
    pipeline: wgpu::ComputePipeline,
}

/// A 4:2:0 frame on the GPU, a hardware decoder's NV12 / P010 output as two
/// plane views, for [`MediaGpu::convert_yuv`].
#[derive(Clone, Debug)]
pub struct YuvTextures<'a> {
    /// The luma plane: `R8Unorm` / `R16Unorm`, or `R8Uint` / `R16Uint`.
    pub luma: &'a wgpu::TextureView,
    /// The Cb Cr plane (half the size): `Rg8Unorm` / `Rg16Unorm`, or `Rg8Uint`
    /// / `Rg16Uint`.
    pub chroma: &'a wgpu::TextureView,
    /// Format of the luma view; says how texels are read.
    pub format: wgpu::TextureFormat,
    /// Significant bits per sample: 8 for NV12, 10 for P010 (16-bit
    /// samples hold the value in their high bits).
    pub bits: u8,
    /// Size of the picture (the planes may be larger, e.g. 1088 coded lines).
    pub width: u32,
    /// See [`Self::width`].
    pub height: u32,
    /// Color tags of the source; its matrix and range decide the conversion.
    pub color: ColorInfo,
    /// Pixel aspect passed through to the frame.
    pub pixel_aspect: PixelAspect,
}

/// Per-device media resources: conversion pipelines.
#[derive(Debug)]
pub struct MediaGpu {
    ctx: Arc<GpuContext>,
    float_layout: wgpu::BindGroupLayout,
    uint_layout: wgpu::BindGroupLayout,
    float_pipeline: wgpu::ComputePipeline,
    uint_pipeline: wgpu::ComputePipeline,
    /// 4:2:0 conversion for unorm and uint planes, created on first use (on
    /// a decoder thread).
    yuv_pipelines: [std::sync::OnceLock<YuvPipeline>; 2],
    /// Export conversion pipelines, created on first use per output format.
    export_pipelines: parking_lot::Mutex<
        std::collections::HashMap<PixelFormat, (wgpu::BindGroupLayout, wgpu::ComputePipeline)>,
    >,
}

const EXPORT_SHADER: &str = r"
struct Params {
    // 0 keep, 1 premultiply, 2 unpremultiply, 3 force opaque,
    // 4 premultiply then force opaque (straight → RGB over black)
    op: u32,
    _p0: u32,
    _p1: u32,
    _p2: u32,
};

@group(0) @binding(0) var src: texture_2d<f32>;
@group(0) @binding(1) var dst: texture_storage_2d<FORMAT, write>;
@group(0) @binding(2) var<uniform> params: Params;

@compute @workgroup_size(8, 8)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    let size = textureDimensions(dst);
    if (id.x >= size.x || id.y >= size.y) { return; }
    var c = textureLoad(src, id.xy, 0);
    switch params.op {
        case 1u: { c = vec4<f32>(c.rgb * c.a, c.a); }
        case 2u: { if (c.a > 0.0) { c = vec4<f32>(c.rgb / c.a, c.a); } }
        case 3u: { c.a = 1.0; }
        case 4u: { c = vec4<f32>(c.rgb * c.a, 1.0); }
        default: {}
    }
    textureStore(dst, id.xy, STORE);
}
";

/// Storage format, store expression and texture format of an export target.
fn export_target(format: PixelFormat) -> (&'static str, &'static str, wgpu::TextureFormat) {
    match format {
        PixelFormat::Rgba8 => ("rgba8unorm", "c", wgpu::TextureFormat::Rgba8Unorm),
        // Swizzled into an RGBA8 texture: the bytes come out B G R A, no
        // BGRA storage feature needed.
        PixelFormat::Bgra8 => ("rgba8unorm", "c.bgra", wgpu::TextureFormat::Rgba8Unorm),
        PixelFormat::Rgba16 => (
            "rgba16uint",
            "vec4<u32>(round(clamp(c, vec4<f32>(0.0), vec4<f32>(1.0)) * 65535.0))",
            wgpu::TextureFormat::Rgba16Uint,
        ),
        PixelFormat::Rgba16Float => ("rgba16float", "c", wgpu::TextureFormat::Rgba16Float),
        PixelFormat::Rgba32Float => ("rgba32float", "c", wgpu::TextureFormat::Rgba32Float),
    }
}

/// The alpha operation turning `from` into `to` for export.
fn export_alpha_op(from: AlphaMode, to: AlphaMode) -> u32 {
    let from_opaque = matches!(from, AlphaMode::Opaque | AlphaMode::Ignore);
    match to {
        AlphaMode::Opaque | AlphaMode::Ignore if from == AlphaMode::Straight => 4,
        AlphaMode::Opaque | AlphaMode::Ignore => 3,
        _ if from_opaque => 3,
        AlphaMode::Straight if from == AlphaMode::Premultiplied => 2,
        AlphaMode::Premultiplied if from == AlphaMode::Straight => 1,
        _ => 0,
    }
}

/// A frame converted for an encoder on the GPU, ready to be read back
/// ([`FrameReadback::submit_export`](crate::FrameReadback::submit_export)).
#[derive(Clone, Debug)]
pub struct ExportTexture {
    /// The converted texture (`COPY_SRC`).
    pub texture: wgpu::Texture,
    /// Memory layout of the texture's bytes.
    pub format: PixelFormat,
    /// Alpha of the converted pixels.
    pub alpha: AlphaMode,
    /// Color tags (unchanged).
    pub color: ColorInfo,
    /// Pixel aspect (unchanged).
    pub pixel_aspect: PixelAspect,
}

/// Description of a texture to convert with [`MediaGpu::convert_texture`].
#[derive(Clone, Debug)]
pub struct SourceTexture<'a> {
    /// A view of the decoder's texture. Float-sampled formats (`*Unorm`,
    /// `*Float`) and `Rgba16Uint` are accepted.
    pub view: &'a wgpu::TextureView,
    /// Format of the viewed texture.
    pub format: wgpu::TextureFormat,
    /// Size of the picture (may be smaller than the texture, e.g. 1080 lines in
    /// a 1088-line decoder buffer).
    pub width: u32,
    /// See [`Self::width`].
    pub height: u32,
    /// Alpha of the texels.
    pub alpha: AlphaMode,
    /// Color tags passed through to the frame.
    pub color: ColorInfo,
    /// Pixel aspect passed through to the frame.
    pub pixel_aspect: PixelAspect,
}

impl MediaGpu {
    /// Creates the pipelines on `ctx`'s device.
    pub fn new(ctx: Arc<GpuContext>) -> Self {
        #[cfg(windows)]
        crate::media_foundation::use_adapter(ctx.adapter_info().vendor, ctx.adapter_info().device);
        #[cfg(target_vendor = "apple")]
        crate::apple::use_gpu(&ctx);
        crate::memory::use_gpu(&ctx);
        let device = ctx.device();
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("bae.media.convert"),
            source: wgpu::ShaderSource::Wgsl(SHADER.into()),
        });
        let layout = |label: &str, src_binding: u32, sample_type: wgpu::TextureSampleType| {
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some(label),
                entries: &[
                    wgpu::BindGroupLayoutEntry {
                        binding: src_binding,
                        visibility: wgpu::ShaderStages::COMPUTE,
                        ty: wgpu::BindingType::Texture {
                            sample_type,
                            view_dimension: wgpu::TextureViewDimension::D2,
                            multisampled: false,
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 1,
                        visibility: wgpu::ShaderStages::COMPUTE,
                        ty: wgpu::BindingType::StorageTexture {
                            access: wgpu::StorageTextureAccess::WriteOnly,
                            format: WORKING_FORMAT,
                            view_dimension: wgpu::TextureViewDimension::D2,
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 2,
                        visibility: wgpu::ShaderStages::COMPUTE,
                        ty: wgpu::BindingType::Buffer {
                            ty: wgpu::BufferBindingType::Uniform,
                            has_dynamic_offset: false,
                            min_binding_size: None,
                        },
                        count: None,
                    },
                ],
            })
        };
        let float_layout = layout(
            "bae.media.convert.float",
            0,
            wgpu::TextureSampleType::Float { filterable: false },
        );
        let uint_layout = layout("bae.media.convert.uint", 3, wgpu::TextureSampleType::Uint);
        let pipeline = |label: &str, bind_layout: &wgpu::BindGroupLayout, entry: &str| {
            let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some(label),
                bind_group_layouts: &[Some(bind_layout)],
                immediate_size: 0,
            });
            device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some(label),
                layout: Some(&pipeline_layout),
                module: &module,
                entry_point: Some(entry),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                cache: None,
            })
        };
        let float_pipeline = pipeline("bae.media.convert.float", &float_layout, "convert_float");
        let uint_pipeline = pipeline("bae.media.convert.uint", &uint_layout, "convert_uint");
        MediaGpu {
            ctx,
            float_layout,
            uint_layout,
            float_pipeline,
            uint_pipeline,
            yuv_pipelines: [std::sync::OnceLock::new(), std::sync::OnceLock::new()],
            export_pipelines: parking_lot::Mutex::new(std::collections::HashMap::new()),
        }
    }

    /// The 4:2:0 pipeline for unorm (`uint == false`) or uint planes.
    fn yuv_pipeline(&self, uint: bool) -> &YuvPipeline {
        self.yuv_pipelines[usize::from(uint)].get_or_init(|| {
            let device = self.ctx.device();
            let label = if uint {
                "bae.media.yuv.uint"
            } else {
                "bae.media.yuv.float"
            };
            let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some(label),
                source: wgpu::ShaderSource::Wgsl(
                    YUV_SHADER
                        .replace("TEXEL", if uint { "u32" } else { "f32" })
                        .into(),
                ),
            });
            let sample_type = if uint {
                wgpu::TextureSampleType::Uint
            } else {
                wgpu::TextureSampleType::Float { filterable: false }
            };
            let plane = |binding| wgpu::BindGroupLayoutEntry {
                binding,
                visibility: wgpu::ShaderStages::COMPUTE,
                ty: wgpu::BindingType::Texture {
                    sample_type,
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
                count: None,
            };
            let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some(label),
                entries: &[
                    plane(0),
                    wgpu::BindGroupLayoutEntry {
                        binding: 1,
                        visibility: wgpu::ShaderStages::COMPUTE,
                        ty: wgpu::BindingType::StorageTexture {
                            access: wgpu::StorageTextureAccess::WriteOnly,
                            format: WORKING_FORMAT,
                            view_dimension: wgpu::TextureViewDimension::D2,
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 2,
                        visibility: wgpu::ShaderStages::COMPUTE,
                        ty: wgpu::BindingType::Buffer {
                            ty: wgpu::BufferBindingType::Uniform,
                            has_dynamic_offset: false,
                            min_binding_size: None,
                        },
                        count: None,
                    },
                    plane(3),
                ],
            });
            let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some(label),
                bind_group_layouts: &[Some(&layout)],
                immediate_size: 0,
            });
            let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some(label),
                layout: Some(&pipeline_layout),
                module: &module,
                entry_point: Some("main"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                cache: None,
            });
            YuvPipeline { layout, pipeline }
        })
    }

    fn export_pipeline(
        &self,
        format: PixelFormat,
    ) -> (wgpu::BindGroupLayout, wgpu::ComputePipeline) {
        let mut pipelines = self.export_pipelines.lock();
        if let Some(entry) = pipelines.get(&format) {
            return entry.clone();
        }
        let (storage, store, texture_format) = export_target(format);
        let device = self.ctx.device();
        let source = EXPORT_SHADER
            .replace("FORMAT", storage)
            .replace("STORE", store);
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("bae.media.export"),
            source: wgpu::ShaderSource::Wgsl(source.into()),
        });
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("bae.media.export"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: false },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::StorageTexture {
                        access: wgpu::StorageTextureAccess::WriteOnly,
                        format: texture_format,
                        view_dimension: wgpu::TextureViewDimension::D2,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
            ],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("bae.media.export"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("bae.media.export"),
            layout: Some(&pipeline_layout),
            module: &module,
            entry_point: Some("main"),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            cache: None,
        });
        pipelines.insert(format, (layout.clone(), pipeline.clone()));
        (layout, pipeline)
    }

    /// Converts a frame on the GPU into the layout and alpha an encoder wants
    /// ([`Encoder::input_format`](crate::Encoder::input_format)), so readback
    /// moves only the final bytes and the CPU does no per-pixel work.
    /// `AlphaMode::Opaque` keeps color premultiplied over black and sets alpha
    /// to 1 (AE's "RGB" output).
    pub fn convert_for_export(
        &self,
        frame: &GpuFrame,
        format: PixelFormat,
        alpha: AlphaMode,
    ) -> Result<ExportTexture, MediaError> {
        let (layout, pipeline) = self.export_pipeline(format);
        let (_, _, texture_format) = export_target(format);
        let device = self.ctx.device();
        let size = wgpu::Extent3d {
            width: frame.width(),
            height: frame.height(),
            depth_or_array_layers: 1,
        };
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("bae.media.export"),
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: texture_format,
            usage: wgpu::TextureUsages::STORAGE_BINDING | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let params: [u32; 4] = [export_alpha_op(frame.alpha, alpha), 0, 0, 0];
        let uniform = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("bae.media.export.params"),
            contents: bytemuck::cast_slice(&params),
            usage: wgpu::BufferUsages::UNIFORM,
        });
        let src = frame.view();
        let dst = texture.create_view(&wgpu::TextureViewDescriptor::default());
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("bae.media.export"),
            layout: &layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&src),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&dst),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: uniform.as_entire_binding(),
                },
            ],
        });
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("bae.media.export"),
        });
        {
            let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("bae.media.export"),
                timestamp_writes: None,
            });
            pass.set_pipeline(&pipeline);
            pass.set_bind_group(0, &bind_group, &[]);
            pass.dispatch_workgroups(size.width.div_ceil(8), size.height.div_ceil(8), 1);
        }
        self.ctx.queue().submit([encoder.finish()]);
        Ok(ExportTexture {
            texture,
            format,
            alpha: if alpha == AlphaMode::Ignore {
                AlphaMode::Opaque
            } else {
                alpha
            },
            color: frame.color.clone(),
            pixel_aspect: frame.pixel_aspect,
        })
    }

    /// The shared GPU context.
    pub fn context(&self) -> &Arc<GpuContext> {
        &self.ctx
    }

    /// Creates an empty working-format texture.
    pub fn create_frame_texture(
        &self,
        width: u32,
        height: u32,
    ) -> Result<wgpu::Texture, MediaError> {
        let max = self.ctx.limits().max_texture_dimension_2d;
        if width == 0 || height == 0 || width > max || height > max {
            return Err(MediaError::Unsupported(format!(
                "{width}×{height} frame (GPU texture limit {max})"
            )));
        }
        Ok(self.ctx.device().create_texture(&wgpu::TextureDescriptor {
            label: Some("bae.media.frame"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: WORKING_FORMAT,
            usage: wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::STORAGE_BINDING
                | wgpu::TextureUsages::COPY_SRC
                | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        }))
    }

    /// Uploads a CPU frame and converts it to the working format, honoring
    /// `request.alpha_override` and `request.alpha_output`.
    pub fn upload(&self, frame: &CpuFrame, request: &FrameRequest) -> Result<GpuFrame, MediaError> {
        if frame.data.len() != frame.expected_len() {
            return Err(MediaError::Unsupported(format!(
                "{} bytes for a {}×{} {:?} frame",
                frame.data.len(),
                frame.width,
                frame.height,
                frame.format
            )));
        }
        let source_alpha = request.alpha_override.unwrap_or(frame.alpha);
        let (op, alpha) = alpha_plan(source_alpha, request.alpha_output);
        let d = downscale_of(request);
        let out = self.create_frame_texture(frame.width.div_ceil(d), frame.height.div_ceil(d))?;
        let gpu_frame = GpuFrame {
            channels: None,
            texture: out,
            alpha,
            color: frame.color.clone(),
            pixel_aspect: frame.pixel_aspect,
        };
        let full = transfer::TextureRegion::full(&gpu_frame.texture);
        if frame.format == PixelFormat::Rgba16Float && op == AlphaOp::Keep && d == 1 {
            // Already in the working format: one copy, no pass.
            transfer::upload_texture(&self.ctx, &gpu_frame.texture, full, &frame.data)?;
            return Ok(gpu_frame);
        }
        let upload_format = frame.format.upload_format();
        let upload_started = std::time::Instant::now();
        let staging = transfer::create_texture_with_data(
            &self.ctx,
            &wgpu::TextureDescriptor {
                label: Some("bae.media.upload"),
                size: wgpu::Extent3d {
                    width: frame.width,
                    height: frame.height,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: upload_format,
                usage: wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            },
            &frame.data,
        )?;
        timing::record(Stage::Upload, upload_started.elapsed());
        timing::time(Stage::Convert, || {
            let view = staging.create_view(&wgpu::TextureViewDescriptor::default());
            let mut encoder =
                self.ctx
                    .device()
                    .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                        label: Some("bae.media.upload"),
                    });
            let picture = (frame.width, frame.height, d);
            self.record_convert(
                &mut encoder,
                &view,
                upload_format,
                picture,
                &gpu_frame.texture,
                op,
            )?;
            self.ctx.queue().submit([encoder.finish()]);
            Ok(gpu_frame)
        })
    }

    /// Converts a decoder texture into a new working-format frame (the zero-copy
    /// path of hardware video decoders). Submits its own command buffer.
    pub fn convert_texture(
        &self,
        source: &SourceTexture<'_>,
        request: &FrameRequest,
    ) -> Result<GpuFrame, MediaError> {
        let _timed = timing::Timed::new(Stage::Convert);
        let source_alpha = request.alpha_override.unwrap_or(source.alpha);
        let (op, alpha) = alpha_plan(source_alpha, request.alpha_output);
        let d = downscale_of(request);
        let texture =
            self.create_frame_texture(source.width.div_ceil(d), source.height.div_ceil(d))?;
        let mut encoder =
            self.ctx
                .device()
                .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                    label: Some("bae.media.convert"),
                });
        let picture = (source.width, source.height, d);
        self.record_convert(
            &mut encoder,
            source.view,
            source.format,
            picture,
            &texture,
            op,
        )?;
        self.ctx.queue().submit([encoder.finish()]);
        Ok(GpuFrame {
            channels: None,
            texture,
            alpha,
            color: source.color.clone(),
            pixel_aspect: source.pixel_aspect,
        })
    }

    /// Uploads a 4:2:0 frame (`data`, laid out as `layout`; its top-left
    /// `width × height` is the picture) and converts it to the working
    /// format (the CPU-readback path of hardware video decoders).
    #[allow(clippy::too_many_arguments)]
    pub fn upload_yuv(
        &self,
        data: &[u8],
        layout: YuvLayout,
        width: u32,
        height: u32,
        color: &ColorInfo,
        pixel_aspect: PixelAspect,
        request: &FrameRequest,
    ) -> Result<GpuFrame, MediaError> {
        if data.len() < layout.len() || width > layout.width || height > layout.height {
            return Err(MediaError::Unsupported(format!(
                "{} bytes for a {}×{} {}-bit 4:2:0 frame showing {width}×{height}",
                data.len(),
                layout.width,
                layout.height,
                layout.bits
            )));
        }
        let deep = layout.bits > 8;
        let (luma_format, chroma_format) = if deep {
            (wgpu::TextureFormat::R16Uint, wgpu::TextureFormat::Rg16Uint)
        } else {
            (wgpu::TextureFormat::R8Unorm, wgpu::TextureFormat::Rg8Unorm)
        };
        let plane = |label, format, (width, height), bytes: &[u8]| {
            transfer::create_texture_with_data(
                &self.ctx,
                &wgpu::TextureDescriptor {
                    label: Some(label),
                    size: wgpu::Extent3d {
                        width,
                        height,
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format,
                    usage: wgpu::TextureUsages::TEXTURE_BINDING,
                    view_formats: &[],
                },
                bytes,
            )
        };
        let (luma, chroma) = timing::time(Stage::Upload, || {
            let split = layout.luma_len();
            let luma = plane(
                "bae.media.luma",
                luma_format,
                (layout.width, layout.height),
                &data[..split],
            )?;
            let chroma = plane(
                "bae.media.chroma",
                chroma_format,
                layout.chroma_size(),
                &data[split..layout.len()],
            )?;
            Ok::<_, GpuError>((luma, chroma))
        })?;
        let view = |t: &wgpu::Texture| t.create_view(&wgpu::TextureViewDescriptor::default());
        self.convert_yuv(
            &YuvTextures {
                luma: &view(&luma),
                chroma: &view(&chroma),
                format: luma_format,
                bits: layout.bits,
                width,
                height,
                color: color.clone(),
                pixel_aspect,
            },
            request,
        )
    }

    /// Converts a 4:2:0 frame on the GPU into a new working-format frame
    /// (R'G'B' in the source's transfer curve, full range, opaque). Submits
    /// its own command buffer.
    pub fn convert_yuv(
        &self,
        source: &YuvTextures<'_>,
        request: &FrameRequest,
    ) -> Result<GpuFrame, MediaError> {
        self.convert_yuv_submitted(source, request)
            .map(|(frame, _)| frame)
    }

    /// [`Self::convert_yuv`], and the submission to wait for before `source`
    /// may change.
    pub(crate) fn convert_yuv_submitted(
        &self,
        source: &YuvTextures<'_>,
        request: &FrameRequest,
    ) -> Result<(GpuFrame, wgpu::SubmissionIndex), MediaError> {
        let _timed = timing::Timed::new(Stage::Convert);
        let container =
            |bits: u32| f32::from(1u16 << (bits - u32::from(source.bits.clamp(8, bits as u8))));
        let (uint, to_code) = match source.format {
            wgpu::TextureFormat::R8Unorm => (false, 255.0),
            wgpu::TextureFormat::R16Unorm => (false, 65535.0 / container(16)),
            wgpu::TextureFormat::R8Uint => (true, 1.0),
            wgpu::TextureFormat::R16Uint => (true, 1.0 / container(16)),
            format => {
                return Err(MediaError::Unsupported(format!(
                    "4:2:0 conversion from {format:?}"
                )));
            }
        };
        let (_, alpha) = alpha_plan(
            request.alpha_override.unwrap_or(AlphaMode::Opaque),
            request.alpha_output,
        );
        let d = downscale_of(request);
        let texture =
            self.create_frame_texture(source.width.div_ceil(d), source.height.div_ceil(d))?;
        let transform = YuvTransform::new(&source.color, source.bits, source.width, source.height);
        let row = |r: [f32; 3]| [r[0], r[1], r[2], 0.0];
        let params = YuvParams {
            rows: transform.rows.map(row),
            to_code,
            y_offset: transform.y_offset,
            y_scale: transform.y_scale,
            c_offset: transform.c_offset,
            c_scale: transform.c_scale,
            downscale: d,
            width: source.width,
            height: source.height,
        };
        let YuvPipeline { layout, pipeline } = self.yuv_pipeline(uint);
        let device = self.ctx.device();
        let uniform = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("bae.media.yuv.params"),
            contents: bytemuck::bytes_of(&params),
            usage: wgpu::BufferUsages::UNIFORM,
        });
        let dst = texture.create_view(&wgpu::TextureViewDescriptor::default());
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("bae.media.yuv"),
            layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(source.luma),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&dst),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: uniform.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::TextureView(source.chroma),
                },
            ],
        });
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("bae.media.yuv"),
        });
        {
            let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("bae.media.yuv"),
                timestamp_writes: None,
            });
            pass.set_pipeline(pipeline);
            pass.set_bind_group(0, &bind_group, &[]);
            pass.dispatch_workgroups(texture.width().div_ceil(8), texture.height().div_ceil(8), 1);
        }
        let submitted = self.ctx.queue().submit([encoder.finish()]);
        let frame = GpuFrame {
            channels: None,
            texture,
            alpha,
            color: ColorInfo {
                matrix: crate::meta::MatrixCoefficients::Identity,
                range: crate::meta::ColorRange::Full,
                ..source.color.clone()
            },
            pixel_aspect: source.pixel_aspect,
        };
        Ok((frame, submitted))
    }

    /// Records the conversion of the `picture` (width, height, downscale) at
    /// the top left of `src` into `dst`.
    fn record_convert(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        src: &wgpu::TextureView,
        src_format: wgpu::TextureFormat,
        picture: (u32, u32, u32),
        dst: &wgpu::Texture,
        op: AlphaOp,
    ) -> Result<(), MediaError> {
        let (layout, pipeline, src_binding, scale) = match src_format.sample_type(None, None) {
            Some(wgpu::TextureSampleType::Float { .. }) => {
                (&self.float_layout, &self.float_pipeline, 0, 1.0)
            }
            Some(wgpu::TextureSampleType::Uint)
                if src_format == wgpu::TextureFormat::Rgba16Uint =>
            {
                (&self.uint_layout, &self.uint_pipeline, 3, 1.0 / 65535.0)
            }
            _ => {
                return Err(MediaError::Unsupported(format!(
                    "conversion from {src_format:?}"
                )));
            }
        };
        let (width, height, downscale) = picture;
        let params = Params {
            alpha_op: op as u32,
            scale,
            downscale,
            _pad0: 0,
            width,
            height,
            _pad1: [0; 2],
        };
        let device = self.ctx.device();
        let uniform = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("bae.media.convert.params"),
            contents: bytemuck::bytes_of(&params),
            usage: wgpu::BufferUsages::UNIFORM,
        });
        let dst_view = dst.create_view(&wgpu::TextureViewDescriptor::default());
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("bae.media.convert"),
            layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: src_binding,
                    resource: wgpu::BindingResource::TextureView(src),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&dst_view),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: uniform.as_entire_binding(),
                },
            ],
        });
        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("bae.media.convert"),
            timestamp_writes: None,
        });
        pass.set_pipeline(pipeline);
        pass.set_bind_group(0, &bind_group, &[]);
        pass.dispatch_workgroups(dst.width().div_ceil(8), dst.height().div_ceil(8), 1);
        Ok(())
    }

    /// Reads a frame back to the CPU (blocking): thumbnails, tests, Agent
    /// screenshots. The result is [`PixelFormat::Rgba16Float`].
    pub fn read_back(&self, frame: &GpuFrame) -> Result<CpuFrame, MediaError> {
        let image = transfer::read_texture(&self.ctx, &frame.texture)?;
        if image.format != WORKING_FORMAT {
            return Err(GpuError::Unsupported(format!("read back {:?}", image.format)).into());
        }
        Ok(CpuFrame {
            width: image.width,
            height: image.height,
            format: PixelFormat::Rgba16Float,
            data: image.data,
            alpha: frame.alpha,
            color: frame.color.clone(),
            pixel_aspect: frame.pixel_aspect,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn alpha_plans() {
        use AlphaMode as M;
        use AlphaOutput as O;
        assert_eq!(
            alpha_plan(M::Straight, O::Premultiplied),
            (AlphaOp::Premultiply, M::Premultiplied)
        );
        assert_eq!(
            alpha_plan(M::Premultiplied, O::Straight),
            (AlphaOp::Unpremultiply, M::Straight)
        );
        assert_eq!(
            alpha_plan(M::Premultiplied, O::Premultiplied),
            (AlphaOp::Keep, M::Premultiplied)
        );
        assert_eq!(
            alpha_plan(M::Ignore, O::Straight),
            (AlphaOp::ForceOpaque, M::Opaque)
        );
        assert_eq!(alpha_plan(M::Opaque, O::Premultiplied).1, M::Opaque);
    }

    #[test]
    fn yuv_on_the_gpu_matches_the_cpu_conversion() {
        use crate::meta::{ColorRange, MatrixCoefficients};
        let Some(ctx) = bae_gpu::testing::shared_context() else {
            return;
        };
        let gpu = MediaGpu::new(ctx);
        let color = ColorInfo {
            matrix: MatrixCoefficients::Bt709,
            range: ColorRange::Limited,
            ..ColorInfo::default()
        };
        for bits in [8u8, 10] {
            // 8×6 coded, a 7×5 picture; codes spread over the legal range.
            let layout = YuvLayout {
                width: 8,
                height: 6,
                bits,
            };
            let mut data = Vec::new();
            let mut push = |code: u32| {
                if bits > 8 {
                    data.extend_from_slice(&(((code * 4) << 6) as u16).to_le_bytes());
                } else {
                    data.push(code as u8);
                }
            };
            (0..48).for_each(|i| push(16 + i * 37 % 219));
            (0..12).for_each(|i| {
                push(16 + i * 53 % 224);
                push(16 + i * 91 % 224);
            });
            let request = FrameRequest::new(0);
            let frame = gpu
                .upload_yuv(&data, layout, 7, 5, &color, PixelAspect::SQUARE, &request)
                .unwrap();
            assert_eq!(frame.color.matrix, MatrixCoefficients::Identity);
            let back = gpu.read_back(&frame).unwrap();
            assert_eq!((back.width, back.height), (7, 5));
            let transform = YuvTransform::new(&color, bits, 7, 5);
            let (format, rgb) = crate::yuv::to_rgb(&data, layout, 7, 5, &transform).unwrap();
            let cpu = CpuFrame {
                width: 7,
                height: 5,
                format,
                data: rgb,
                alpha: AlphaMode::Opaque,
                color: ColorInfo::default(),
                pixel_aspect: PixelAspect::SQUARE,
            };
            for y in 0..5 {
                for x in 0..7 {
                    let (g, c) = (back.pixel_f32(x, y), cpu.pixel_f32(x, y));
                    for i in 0..4 {
                        assert!(
                            (g[i] - c[i]).abs() < 0.004,
                            "{bits}-bit ({x}, {y}): {g:?} {c:?}"
                        );
                    }
                }
            }
            let half = FrameRequest {
                downscale: 2,
                ..request
            };
            let small = gpu
                .upload_yuv(&data, layout, 7, 5, &color, PixelAspect::SQUARE, &half)
                .unwrap();
            assert_eq!((small.width(), small.height()), (4, 3));
        }
    }

    #[test]
    fn downscaled_frames_average_their_pixels() {
        let Some(ctx) = bae_gpu::testing::shared_context() else {
            return;
        };
        let gpu = MediaGpu::new(ctx);
        // 3×2: a 2×2 block of 0 / 255 / 51 / 153 and a lone 102 column.
        let row = |a: u8, b: u8, c: u8| [[a, a, a, 255], [b, b, b, 255], [c, c, c, 255]];
        let data: Vec<u8> = [row(0, 255, 102), row(51, 153, 102)]
            .iter()
            .flatten()
            .flatten()
            .copied()
            .collect();
        let frame = CpuFrame {
            width: 3,
            height: 2,
            format: PixelFormat::Rgba8,
            data,
            alpha: AlphaMode::Opaque,
            color: ColorInfo::default(),
            pixel_aspect: PixelAspect::SQUARE,
        };
        let request = FrameRequest {
            downscale: 2,
            ..FrameRequest::new(0)
        };
        let back = gpu
            .read_back(&gpu.upload(&frame, &request).unwrap())
            .unwrap();
        assert_eq!((back.width, back.height), (2, 1));
        let [a, ..] = back.pixel_f32(0, 0);
        let [b, ..] = back.pixel_f32(1, 0);
        assert!(
            (a - 0.45).abs() < 0.002 && (b - 0.4).abs() < 0.002,
            "{a} {b}"
        );
    }

    #[test]
    fn export_alpha_ops() {
        use AlphaMode as M;
        assert_eq!(export_alpha_op(M::Premultiplied, M::Opaque), 3);
        assert_eq!(export_alpha_op(M::Straight, M::Opaque), 4);
        assert_eq!(export_alpha_op(M::Premultiplied, M::Straight), 2);
        assert_eq!(export_alpha_op(M::Straight, M::Premultiplied), 1);
        assert_eq!(export_alpha_op(M::Premultiplied, M::Premultiplied), 0);
        assert_eq!(export_alpha_op(M::Opaque, M::Straight), 3);
    }
}
