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
//! pass ([`MediaGpu::upload_yuv`]).
//!
//! Every conversion honours [`FrameRequest::downscale`]: each output texel is
//! the mean of `downscale × downscale` source pixels, so reduced-resolution
//! preview moves and caches a quarter of the pixels at Half.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, OnceLock};

use bae_gpu::wgpu::util::DeviceExt as _;
use bae_gpu::{GpuContext, GpuError, transfer, wgpu};

use crate::Orientation;
use crate::compact::Compact;
use crate::frame::{AlphaOutput, CpuFrame, FrameRequest, GpuFrame, PixelFormat, WORKING_FORMAT};
use crate::meta::{AlphaMode, ColorInfo, PixelAspect};
use crate::source::MediaError;
use crate::staging::{Pixels, Staging, stride};
use crate::timing::{self, Stage};
use crate::yuv::{YuvLayout, YuvTransform};

// Work in coded coordinates so chroma siting and the last partial downsample
// block remain tied to the decoder planes. Only the destination is transformed.
const DISPLAY: &str = r"
fn display_xy(xy: vec2<u32>, size: vec2<u32>, flags: u32) -> vec2<u32> {
    let q = select(xy, xy.yx, (flags & 1u) != 0u);
    return select(q, size - 1u - q, (vec2<u32>(flags) & vec2<u32>(2u, 4u)) != vec2<u32>(0u));
}
";
const SHADER: &str = r"
struct Params {
    // 0 = keep, 1 = premultiply, 2 = unpremultiply, 3 = force opaque
    alpha_op: u32,
    // Multiplier applied to the loaded texel (1/65535 for 16-bit uint input).
    scale: f32,
    // An output texel is the mean of downscale × downscale source pixels.
    downscale: u32,
    // Invert Alpha: 0 no, 1 of straight output, 2 of premultiplied output.
    invert: u32,
    // Size of the picture in the source texture (which may be larger).
    width: u32,
    height: u32,
    orientation: u32,
    _pad2: u32,
    // A premultiplied source's matte colour (taken out when a > 0).
    matte: vec4<f32>,
};

@group(0) @binding(0) var src_float: texture_2d<f32>;
@group(0) @binding(1) var dst: texture_storage_2d<rgba16float, write>;
@group(0) @binding(2) var<uniform> params: Params;
@group(0) @binding(3) var src_uint: texture_2d<u32>;

fn finish(texel: vec4<f32>) -> vec4<f32> {
    var c = texel * params.scale;
    if (params.matte.a > 0.0) {
        c = vec4<f32>(max(c.rgb - params.matte.rgb * (1.0 - c.a), vec3<f32>(0.0)), c.a);
    }
    switch params.alpha_op {
        case 1u: { c = vec4<f32>(c.rgb * c.a, c.a); }
        case 2u: { if (c.a > 0.0) { c = vec4<f32>(c.rgb / c.a, c.a); } }
        case 3u: { c.a = 1.0; }
        default: {}
    }
    if (params.invert == 1u) {
        c.a = 1.0 - c.a;
    } else if (params.invert == 2u) {
        var s = vec3<f32>(0.0);
        if (c.a > 0.0) { s = c.rgb / c.a; }
        let a = 1.0 - c.a;
        c = vec4<f32>(s * a, a);
    }
    return c;
}

@compute @workgroup_size(8, 8)
fn convert_float(@builtin(global_invocation_id) id: vec3<u32>) {
    let size = textureDimensions(dst);
    let out_xy = display_xy(id.xy, size, params.orientation);
    if (any(out_xy >= size)) { return; }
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
    textureStore(dst, out_xy, sum / max(n, 1.0));
}

@compute @workgroup_size(8, 8)
fn convert_uint(@builtin(global_invocation_id) id: vec3<u32>) {
    let size = textureDimensions(dst);
    let out_xy = display_xy(id.xy, size, params.orientation);
    if (any(out_xy >= size)) { return; }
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
    textureStore(dst, out_xy, sum / max(n, 1.0));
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
    orientation: u32,
    packing: u32,
    sub_x: u32,
    sub_y: u32,
};

@group(0) @binding(0) var luma_tex: texture_2d<TEXEL>;
@group(0) @binding(2) var<uniform> p: Yuv;
@group(0) @binding(3) var chroma_tex: texture_2d<TEXEL>;

@group(0) @binding(4) var cr_tex: texture_2d<TEXEL>;

fn luma(q: vec2<u32>) -> f32 {
    if (p.packing == 2u) {
        let pair = textureLoad(luma_tex, vec2<u32>(q.x / 2u, q.y), 0);
        return f32(select(pair.r, pair.b, q.x % 2u == 1u)) * p.to_code;
    }
    return f32(textureLoad(luma_tex, q, 0).r) * p.to_code;
}

fn chroma(q: vec2<i32>) -> vec2<f32> {
    let uv = textureLoad(chroma_tex, q, 0);
    if (p.packing == 2u) { return vec2<f32>(uv.ga) * p.to_code; }
    if (p.packing == 1u) {
        return vec2<f32>(f32(uv.r), f32(textureLoad(cr_tex, q, 0).r)) * p.to_code;
    }
    return vec2<f32>(uv.rg) * p.to_code;
}

// Texel `id` of the picture as it is coded, from `d` × `d` luma samples.
fn converted(id: vec2<u32>, d: u32) -> vec4<f32> {
    var y = 0.0;
    if (d == 1u) {
        y = luma(id);
    } else {
        var n = 0.0;
        for (var j = 0u; j < d; j++) {
            for (var i = 0u; i < d; i++) {
                let q = id * d + vec2<u32>(i, j);
                if (q.x < p.width && q.y < p.height) {
                    y += luma(q);
                    n += 1.0;
                }
            }
        }
        y /= max(n, 1.0);
    }
    let centre = vec2<f32>(id * d) + vec2<f32>(f32(d - 1u) * 0.5);
    // Chroma column i at luma column 2i, chroma row j at luma row 2j + 1/4:
    // where After Effects reads 4:2:0 (measured, #1138).
    let step = vec2<u32>(p.sub_x, p.sub_y);
    let pos = centre / vec2<f32>(step) - vec2<f32>(0.0, select(0.0, 0.125, p.sub_y == 2u));
    let last = vec2<i32>((vec2<u32>(p.width, p.height) + step - 1u) / step) - 1;
    let base = floor(pos);
    let f = pos - base;
    let c0 = clamp(vec2<i32>(base), vec2<i32>(0), last);
    let c1 = clamp(vec2<i32>(base) + 1, vec2<i32>(0), last);
    let top = mix(chroma(c0), chroma(vec2<i32>(c1.x, c0.y)), f.x);
    let bottom = mix(chroma(vec2<i32>(c0.x, c1.y)), chroma(c1), f.x);
    let c = (mix(top, bottom, f.y) - vec2<f32>(p.c_offset)) * p.c_scale;
    let v = vec3<f32>((y - p.y_offset) * p.y_scale, c);
    let rgb = vec3<f32>(dot(p.row_r.xyz, v), dot(p.row_g.xyz, v), dot(p.row_b.xyz, v));
    return vec4<f32>(clamp(rgb, vec3<f32>(0.0), vec3<f32>(1.0)), 1.0);
}
";

/// [`YUV_SHADER`] into a storage texture.
const YUV_COMPUTE: &str = r"
@group(0) @binding(1) var dst: texture_storage_2d<rgba16float, write>;

@compute @workgroup_size(8, 8)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    let size = textureDimensions(dst);
    let out_xy = display_xy(id.xy, size, p.orientation);
    if (any(out_xy >= size)) { return; }
    textureStore(dst, out_xy, converted(id.xy, p.downscale));
}
";

/// [`YUV_SHADER`] as a draw, for pictures that need no turning. Apple's GPUs
/// compress what they draw, which halves the time, and again a third of that of
/// the pass that reads it. (`SCALE` is the downscale.)
const YUV_DRAW: &str = r"
@vertex
fn vs(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    return vec4<f32>(f32(i & 1u) * 4.0 - 1.0, 1.0 - f32(i & 2u) * 2.0, 0.0, 1.0);
}

@fragment
fn fs(@builtin(position) at: vec4<f32>) -> @location(0) vec4<f32> {
    return converted(vec2<u32>(at.xy), SCALEu);
}
";

/// The downscales (Full, Half, Quarter) that have a pipeline of [`YUV_DRAW`].
const YUV_DRAW_SCALES: [u32; 3] = [1, 2, 4];

/// Alpha operation of the conversion pass.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
enum AlphaOp {
    Keep = 0,
    Premultiply = 1,
    Unpremultiply = 2,
    ForceOpaque = 3,
}

/// What the conversion pass does to alpha.
#[derive(Clone, Copy, Debug, PartialEq)]
struct AlphaPass {
    op: AlphaOp,
    /// Interpret Footage ▸ Invert Alpha: the shader's `invert`.
    invert: u32,
    /// The matte colour taken out of a premultiplied source (alpha 1), or
    /// none (all 0).
    matte: [f32; 4],
}

impl AlphaPass {
    /// For `request` of a source with `source` alpha; with the alpha tag of
    /// the result.
    fn new(request: &FrameRequest, source: AlphaMode) -> (Self, AlphaMode) {
        let (op, output) = alpha_plan(source, request.alpha_output);
        let invert = match (request.invert_alpha, output) {
            (true, AlphaMode::Premultiplied) => 2,
            (true, AlphaMode::Straight) => 1,
            _ => 0,
        };
        let matte = match (request.matte, source) {
            (Some(rgb), AlphaMode::Premultiplied) => {
                let [r, g, b] = rgb.map(|v| f32::from(v) / 65535.0);
                [r, g, b, 1.0]
            }
            _ => [0.0; 4],
        };
        (Self { op, invert, matte }, output)
    }

    /// Nothing to do: a frame already in the working format is copied.
    fn is_identity(&self) -> bool {
        self.op == AlphaOp::Keep && self.invert == 0 && self.matte[3] == 0.0
    }
}

/// For a source with `source` alpha: whether nobody sees the colours of transparent pixels
/// in what `request` gets, and whether that is made of the means of the source's pixels
/// just the same (by their alpha, if the first).
pub(crate) fn alpha_in(request: &FrameRequest, source: AlphaMode) -> (bool, bool) {
    let (pass, _) = AlphaPass::new(request, request.alpha_override.unwrap_or(source));
    let plain = pass.invert == 0 && pass.matte[3] == 0.0;
    let covers = plain && pass.op == AlphaOp::Premultiply;
    (covers, plain && pass.op != AlphaOp::Unpremultiply)
}

/// Where `frame` has anything ([`CpuFrame::ink`]) once it is as `request` wants it, if
/// what is transparent in it is so then.
pub(crate) fn ink_of(frame: &CpuFrame, request: &FrameRequest) -> Option<[u32; 4]> {
    let source_alpha = request.alpha_override.unwrap_or(frame.alpha);
    let (pass, alpha) = AlphaPass::new(request, source_alpha);
    // (Taking a colour out from under transparent pixels leaves some of it.)
    let kept = alpha == AlphaMode::Premultiplied && pass.invert == 0 && pass.matte[3] == 0.0;
    kept.then(|| frame.ink(source_alpha == AlphaMode::Straight))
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
    invert: u32,
    width: u32,
    height: u32,
    orientation: u32,
    _pad: u32,
    matte: [f32; 4],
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
    orientation: u32,
    packing: u32,
    sub_x: u32,
    sub_y: u32,
}

/// The downscale factor of `request` (1 = full size).
fn downscale_of(request: &FrameRequest) -> u32 {
    u32::from(request.downscale.clamp(1, 16))
}

#[derive(Debug)]
struct YuvPipeline<P> {
    layout: wgpu::BindGroupLayout,
    pipeline: P,
}

/// A frame on the GPU, a hardware decoder's output (NV12, P010) as two plane
/// views, for [`MediaGpu::convert_planes`].
#[derive(Clone, Debug)]
pub struct YuvTextures<'a> {
    /// Transform after unpacking the coded picture.
    pub orientation: Orientation,
    /// The luma plane: `R8Unorm` / `R16Unorm`, or `R8Uint` / `R16Uint`.
    pub luma: &'a wgpu::TextureView,
    /// The Cb Cr plane: `Rg8Unorm` / `Rg16Unorm`, or `Rg8Uint` / `Rg16Uint`.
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

/// What is on its way to the card: a picture is written to memory the card reads,
/// copied to a texture and converted, and all of that is there until the card has
/// come to it. A decoder is often faster: 31 pictures of 3840 x 2160 took 2 GiB that
/// no budget knew of.
#[derive(Debug, Default)]
struct Uploads {
    bytes: AtomicU64,
    /// The most there were at a time.
    most: AtomicU64,
}

/// A share of [`Uploads`], given back when dropped.
#[derive(Debug)]
pub(crate) struct Uploading {
    ctx: Arc<GpuContext>,
    uploads: Arc<Uploads>,
    bytes: u64,
}

impl Drop for Uploading {
    fn drop(&mut self) {
        self.uploads.bytes.fetch_sub(self.bytes, Ordering::AcqRel);
    }
}

impl Uploading {
    /// Given back once the card is done with what was submitted so far.
    pub(crate) fn until_done(self) {
        let ctx = self.ctx.clone();
        ctx.queue().on_submitted_work_done(move || drop(self));
    }
}

/// Per-device media resources: conversion pipelines.
#[derive(Debug)]
pub struct MediaGpu {
    ctx: Arc<GpuContext>,
    uploads: Arc<Uploads>,
    staging: Arc<Staging>,
    float_layout: wgpu::BindGroupLayout,
    uint_layout: wgpu::BindGroupLayout,
    float_pipeline: wgpu::ComputePipeline,
    uint_pipeline: wgpu::ComputePipeline,
    /// [`Self::float_pipeline`] into 32-bit floats ([`FrameRequest::full_floats`]),
    /// created on first use.
    full_float: OnceLock<(wgpu::BindGroupLayout, wgpu::ComputePipeline)>,
    /// 4:2:0 conversion for unorm and uint planes, created on first use (on
    /// a decoder thread).
    yuv_pipelines: [OnceLock<YuvPipeline<wgpu::ComputePipeline>>; 2],
    /// The same as draws, for each of [`YUV_DRAW_SCALES`].
    yuv_draws: [[OnceLock<YuvPipeline<wgpu::RenderPipeline>>; YUV_DRAW_SCALES.len()]; 2],
}

/// Description of a texture to convert with [`MediaGpu::convert_texture`].
#[derive(Clone, Debug)]
pub struct SourceTexture<'a> {
    /// Transform after unpacking the coded picture.
    pub orientation: Orientation,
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

/// The bindings of [`SHADER`]: a source of `sample_type` at `src_binding`, into a
/// texture of `format`.
fn convert_layout(
    device: &wgpu::Device,
    src_binding: u32,
    sample_type: wgpu::TextureSampleType,
    format: wgpu::TextureFormat,
) -> wgpu::BindGroupLayout {
    let entry = |binding, ty| wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::COMPUTE,
        ty,
        count: None,
    };
    let view_dimension = wgpu::TextureViewDimension::D2;
    let source = wgpu::BindingType::Texture {
        sample_type,
        view_dimension,
        multisampled: false,
    };
    let target = wgpu::BindingType::StorageTexture {
        access: wgpu::StorageTextureAccess::WriteOnly,
        format,
        view_dimension,
    };
    let params = wgpu::BindingType::Buffer {
        ty: wgpu::BufferBindingType::Uniform,
        has_dynamic_offset: false,
        min_binding_size: None,
    };
    device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("bae.media.convert"),
        entries: &[
            entry(src_binding, source),
            entry(1, target),
            entry(2, params),
        ],
    })
}

fn convert_pipeline(
    device: &wgpu::Device,
    module: &wgpu::ShaderModule,
    layout: &wgpu::BindGroupLayout,
    entry: &str,
) -> wgpu::ComputePipeline {
    let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("bae.media.convert"),
        bind_group_layouts: &[Some(layout)],
        immediate_size: 0,
    });
    device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
        label: Some("bae.media.convert"),
        layout: Some(&layout),
        module,
        entry_point: Some(entry),
        compilation_options: wgpu::PipelineCompilationOptions::default(),
        cache: None,
    })
}

impl MediaGpu {
    /// [`Self::float_pipeline`] into 32-bit floats.
    fn full_float(&self) -> &(wgpu::BindGroupLayout, wgpu::ComputePipeline) {
        self.full_float.get_or_init(|| {
            let device = self.ctx.device();
            let shader = SHADER.replace("rgba16float", "rgba32float");
            let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("bae.media.convert.full"),
                source: wgpu::ShaderSource::Wgsl(format!("{DISPLAY}{shader}").into()),
            });
            let float = wgpu::TextureSampleType::Float { filterable: false };
            let full = wgpu::TextureFormat::Rgba32Float;
            let layout = convert_layout(device, 0, float, full);
            let pipeline = convert_pipeline(device, &module, &layout, "convert_float");
            (layout, pipeline)
        })
    }

    /// Creates the pipelines on `ctx`'s device.
    pub fn new(ctx: Arc<GpuContext>) -> Self {
        #[cfg(windows)]
        crate::media_foundation::use_adapter(ctx.adapter_info().vendor, ctx.adapter_info().device);
        #[cfg(windows)]
        crate::memory::look_at_the_card();
        #[cfg(target_vendor = "apple")]
        crate::apple::use_gpu(&ctx);
        let device = ctx.device();
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("bae.media.convert"),
            source: wgpu::ShaderSource::Wgsl(format!("{DISPLAY}{SHADER}").into()),
        });
        let float = wgpu::TextureSampleType::Float { filterable: false };
        let float_layout = convert_layout(device, 0, float, WORKING_FORMAT);
        let uint = wgpu::TextureSampleType::Uint;
        let uint_layout = convert_layout(device, 3, uint, WORKING_FORMAT);
        let float_pipeline = convert_pipeline(device, &module, &float_layout, "convert_float");
        let uint_pipeline = convert_pipeline(device, &module, &uint_layout, "convert_uint");
        MediaGpu {
            ctx,
            uploads: Arc::default(),
            staging: Staging::new(),
            float_layout,
            uint_layout,
            float_pipeline,
            uint_pipeline,
            full_float: OnceLock::new(),
            yuv_pipelines: Default::default(),
            yuv_draws: Default::default(),
        }
    }

    /// The 4:2:0 pipeline for unorm (`uint == false`) or uint planes.
    fn yuv_pipeline(&self, uint: bool) -> &YuvPipeline<wgpu::ComputePipeline> {
        self.yuv_pipelines[usize::from(uint)].get_or_init(|| {
            let label = if uint {
                "bae.media.yuv.uint"
            } else {
                "bae.media.yuv.float"
            };
            let (layout, module, pipeline_layout) = self.yuv_shader(label, YUV_COMPUTE, uint);
            let device = self.ctx.device();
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

    /// [`YUV_DRAW`] for the downscale at `scale` of [`YUV_DRAW_SCALES`].
    fn yuv_draw(&self, uint: bool, scale: usize) -> &YuvPipeline<wgpu::RenderPipeline> {
        self.yuv_draws[usize::from(uint)][scale].get_or_init(|| {
            let label = "bae.media.yuv.draw";
            let entries = YUV_DRAW.replace("SCALE", &YUV_DRAW_SCALES[scale].to_string());
            let (layout, module, pipeline_layout) = self.yuv_shader(label, &entries, uint);
            let device = self.ctx.device();
            let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(&pipeline_layout),
                vertex: wgpu::VertexState {
                    module: &module,
                    entry_point: Some("vs"),
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                    buffers: &[],
                },
                fragment: Some(wgpu::FragmentState {
                    module: &module,
                    entry_point: Some("fs"),
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                    targets: &[Some(WORKING_FORMAT.into())],
                }),
                primitive: wgpu::PrimitiveState::default(),
                depth_stencil: None,
                multisample: wgpu::MultisampleState::default(),
                multiview_mask: None,
                cache: None,
            });
            YuvPipeline { layout, pipeline }
        })
    }

    /// [`YUV_SHADER`] with the entry points `entries`, and what it binds.
    fn yuv_shader(
        &self,
        label: &str,
        entries: &str,
        uint: bool,
    ) -> (
        wgpu::BindGroupLayout,
        wgpu::ShaderModule,
        wgpu::PipelineLayout,
    ) {
        let device = self.ctx.device();
        let draws = !entries.contains("@compute");
        let mut code = format!("{DISPLAY}{YUV_SHADER}{entries}")
            .replace("TEXEL", if uint { "u32" } else { "f32" });
        if draws {
            // Only two planes are drawn.
            code = code.replace("p.packing", "0u");
        }
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some(label),
            source: wgpu::ShaderSource::Wgsl(code.into()),
        });
        let sample_type = if uint {
            wgpu::TextureSampleType::Uint
        } else {
            wgpu::TextureSampleType::Float { filterable: false }
        };
        let entry = |binding, ty| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: if draws {
                wgpu::ShaderStages::FRAGMENT
            } else {
                wgpu::ShaderStages::COMPUTE
            },
            ty,
            count: None,
        };
        let plane = wgpu::BindingType::Texture {
            sample_type,
            view_dimension: wgpu::TextureViewDimension::D2,
            multisampled: false,
        };
        let params = wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Uniform,
            has_dynamic_offset: false,
            min_binding_size: None,
        };
        let mut layout = vec![
            entry(0, plane),
            entry(2, params),
            entry(3, plane),
            entry(4, plane),
        ];
        if !draws {
            let dst = wgpu::BindingType::StorageTexture {
                access: wgpu::StorageTextureAccess::WriteOnly,
                format: WORKING_FORMAT,
                view_dimension: wgpu::TextureViewDimension::D2,
            };
            layout.push(entry(1, dst));
        }
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some(label),
            entries: &layout,
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some(label),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        (layout, module, pipeline_layout)
    }

    /// The shared GPU context.
    pub fn context(&self) -> &Arc<GpuContext> {
        &self.ctx
    }

    /// Bytes on their way to the card now, and the most there were at a time.
    pub fn uploads(&self) -> (u64, u64) {
        let read = |n: &AtomicU64| n.load(Ordering::Acquire);
        (read(&self.uploads.bytes), read(&self.uploads.most))
    }

    /// `bytes` more (what is written for the card and the texture it is copied to) are
    /// about to be uploaded: waits for others where there are too many. Keep what it
    /// returns until the conversion is submitted, then [`Uploading::until_done`].
    pub(crate) fn uploading(&self, bytes: u64) -> Result<Uploading, MediaError> {
        self.uploading_within(bytes, crate::memory::room_for_uploads())
    }

    fn uploading_within(&self, bytes: u64, most: u64) -> Result<Uploading, MediaError> {
        let uploads = self.uploads.clone();
        let mut now = 0;
        self.ctx.wait_until(|| {
            let one_more = |n: u64| (n == 0 || n + bytes <= most).then_some(n + bytes);
            let taken = (uploads.bytes).try_update(Ordering::AcqRel, Ordering::Acquire, one_more);
            now = taken.map_or(0, |before| before + bytes);
            taken.is_ok()
        })?;
        let most = uploads.most.fetch_max(now, Ordering::AcqRel);
        if now >> 26 > most >> 26 {
            tracing::debug!("media: {} MiB on their way to the card", now >> 20);
        }
        let ctx = self.ctx.clone();
        Ok(Uploading {
            ctx,
            uploads,
            bytes,
        })
    }

    /// Creates an empty working-format texture.
    pub fn create_frame_texture(
        &self,
        width: u32,
        height: u32,
    ) -> Result<wgpu::Texture, MediaError> {
        self.texture(
            width,
            height,
            WORKING_FORMAT,
            wgpu::TextureUsages::STORAGE_BINDING,
        )
    }

    /// One of `format` that is written as `target`, too.
    fn texture(
        &self,
        width: u32,
        height: u32,
        format: wgpu::TextureFormat,
        target: wgpu::TextureUsages,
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
            format,
            usage: target
                | wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_SRC
                | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        }))
    }

    /// [`Self::upload`] of a picture that does not move: it is worth a look where it has
    /// anything ([`GpuFrame::ink`]).
    pub fn upload_still(
        &self,
        frame: &CpuFrame,
        request: &FrameRequest,
    ) -> Result<GpuFrame, MediaError> {
        let ink = ink_of(frame, request);
        let uploaded = self.upload(frame, request)?;
        Ok(GpuFrame { ink, ..uploaded })
    }

    /// [`Self::upload_still`] of one that is as small as it can be kept, or as it was.
    pub(crate) fn upload_compact(
        &self,
        compact: &Compact,
        request: &FrameRequest,
    ) -> Result<GpuFrame, MediaError> {
        let (frame, part, ink) = (&compact.frame, compact.part, compact.ink);
        if !compact.as_stored {
            let frame = self.upload(frame, request)?;
            return Ok(GpuFrame { part, ink, ..frame });
        }
        let uploading = self.uploading(frame.data.len() as u64)?;
        let started = std::time::Instant::now();
        let format = frame.format.upload_format();
        let texture = self.texture(
            frame.width,
            frame.height,
            format,
            wgpu::TextureUsages::empty(),
        )?;
        let full = transfer::TextureRegion::full(&texture);
        transfer::upload_texture(&self.ctx, &texture, full, &frame.data)?;
        uploading.until_done();
        timing::record(Stage::Upload, started.elapsed());
        Ok(GpuFrame {
            channels: None,
            texture,
            part,
            ink,
            alpha: frame.alpha,
            color: frame.color.clone(),
            pixel_aspect: frame.pixel_aspect,
        })
    }

    /// Memory for pictures to upload.
    pub(crate) fn staging(&self) -> &Arc<Staging> {
        &self.staging
    }

    /// [`Self::upload`] of 16-bit RGBA `pixels` of `video`, `width` × `height` of them in
    /// rows [`stride`] apart, which `request` makes smaller.
    pub(crate) fn upload_pixels(
        &self,
        pixels: Pixels,
        [width, height]: [u32; 2],
        video: &crate::VideoInfo,
        orientation: Orientation,
        request: &FrameRequest,
    ) -> Result<GpuFrame, MediaError> {
        let _timed = timing::Timed::new(Stage::Convert);
        let source_alpha = request.alpha_override.unwrap_or(video.alpha);
        let (pass, alpha) = AlphaPass::new(request, source_alpha);
        let d = downscale_of(request);
        let shown = orientation.size(width, height);
        let texture = self.create_frame_texture(shown.0.div_ceil(d), shown.1.div_ceil(d))?;
        let format = wgpu::TextureFormat::Rgba16Uint;
        pixels.upload(self, [(0, format, width, height)], |[view]| {
            let mut encoder = (self.ctx.device()).create_command_encoder(&Default::default());
            let picture = (width, height, d, orientation);
            self.record_convert(&mut encoder, view, format, picture, &texture, pass)?;
            self.ctx.queue().submit([encoder.finish()]);
            Ok(())
        })?;
        Ok(GpuFrame {
            channels: None,
            ink: None,
            part: None,
            texture,
            alpha,
            color: video.color.clone(),
            pixel_aspect: orientation.aspect(video.pixel_aspect),
        })
    }

    /// The planes (Y, Cb, Cr: 16-bit code values, rows [`stride`] apart, one after the
    /// other) of a picture of `video` that was written into `pixels`, converted; `sub`:
    /// pixels to a chroma sample across and down.
    pub(crate) fn upload_pixel_planes(
        &self,
        pixels: Pixels,
        video: &crate::VideoInfo,
        sub: [u32; 2],
        orientation: Orientation,
        request: &FrameRequest,
    ) -> Result<GpuFrame, MediaError> {
        let format = wgpu::TextureFormat::R16Uint;
        let (width, height) = (video.width, video.height);
        let chroma = [width.div_ceil(sub[0]), height.div_ceil(sub[1])];
        let bytes = |[w, h]: [u32; 2]| u64::from(stride(2 * w)) * u64::from(h);
        let (luma, one) = (bytes([width, height]), bytes(chroma));
        let [cw, ch] = chroma;
        let planes = [
            (0, format, width, height),
            (luma, format, cw, ch),
            (luma + one, format, cw, ch),
        ];
        pixels.upload(self, planes, |[y, cb, cr]| {
            let source = YuvTextures {
                orientation,
                luma: y,
                chroma: cb,
                format,
                bits: 16,
                width,
                height,
                color: video.color.clone(),
                pixel_aspect: video.pixel_aspect,
            };
            Ok(self
                .convert_planes(&source, request, Some(cr), sub, None)?
                .0)
        })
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
        let (pass, alpha) = AlphaPass::new(request, source_alpha);
        let d = downscale_of(request);
        let target = match request.full_floats && frame.format == PixelFormat::Rgba32Float {
            true => wgpu::TextureFormat::Rgba32Float,
            false => WORKING_FORMAT,
        };
        let out = self.texture(
            frame.width.div_ceil(d),
            frame.height.div_ceil(d),
            target,
            wgpu::TextureUsages::STORAGE_BINDING,
        )?;
        let gpu_frame = GpuFrame {
            channels: None,
            ink: None,
            part: None,
            texture: out,
            alpha,
            color: frame.color.clone(),
            pixel_aspect: frame.pixel_aspect,
        };
        let full = transfer::TextureRegion::full(&gpu_frame.texture);
        if frame.format.upload_format() == target && pass.is_identity() && d == 1 {
            // Already in that format: one copy, no pass.
            transfer::upload_texture(&self.ctx, &gpu_frame.texture, full, &frame.data)?;
            return Ok(gpu_frame);
        }
        let upload_format = frame.format.upload_format();
        let uploading = self.uploading(2 * frame.data.len() as u64)?;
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
            let picture = (frame.width, frame.height, d, Orientation::default());
            self.record_convert(
                &mut encoder,
                &view,
                upload_format,
                picture,
                &gpu_frame.texture,
                pass,
            )?;
            self.ctx.queue().submit([encoder.finish()]);
            uploading.until_done();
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
        let (pass, alpha) = AlphaPass::new(request, source_alpha);
        let d = downscale_of(request);
        let (w, h) = source.orientation.size(source.width, source.height);
        let texture = self.create_frame_texture(w.div_ceil(d), h.div_ceil(d))?;
        let mut encoder =
            self.ctx
                .device()
                .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                    label: Some("bae.media.convert"),
                });
        let picture = (source.width, source.height, d, source.orientation);
        self.record_convert(
            &mut encoder,
            source.view,
            source.format,
            picture,
            &texture,
            pass,
        )?;
        self.ctx.queue().submit([encoder.finish()]);
        Ok(GpuFrame {
            channels: None,
            ink: None,
            part: None,
            texture,
            alpha,
            color: source.color.clone(),
            pixel_aspect: source.orientation.aspect(source.pixel_aspect),
        })
    }

    /// Preserve native strides. Y210 pairs become RGBA16Uint texels,
    /// planar streams keep Y, U and V separate. No RGB staging buffer.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn upload_planes(
        &self,
        planes: &[(&[u8], u32)],
        video: &crate::VideoInfo,
        bits: u8,
        shift: u8,
        sub: [u32; 2],
        orientation: Orientation,
        request: &FrameRequest,
    ) -> Result<GpuFrame, MediaError> {
        use wgpu::TextureFormat::*;
        let deep = bits > 8;
        let packed = planes.len() == 1;
        let single = if deep { R16Uint } else { R8Uint };
        let fmt = if packed { Rgba16Uint } else { single };
        let cw = video.width.div_ceil(sub[0]);
        let ch = video.height.div_ceil(sub[1]);
        let upload = |index: usize, format: wgpu::TextureFormat, width, height| {
            let (data, stride) = planes[index];
            let row = width * format.block_copy_size(None).unwrap();
            if stride < row || data.len() < (height - 1) as usize * stride as usize + row as usize {
                return Err(MediaError::Unsupported("short video plane".into()));
            }
            let size = wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            };
            let tex = self.ctx.device().create_texture(&wgpu::TextureDescriptor {
                label: Some("bae.media.native-plane"),
                size,
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage: wgpu::TextureUsages::COPY_DST | wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            });
            if stride == row {
                let full = transfer::TextureRegion::full(&tex);
                transfer::upload_texture(&self.ctx, &tex, full, &data[..(height * row) as usize])?;
            } else {
                self.ctx.queue().write_texture(
                    tex.as_image_copy(),
                    data,
                    wgpu::TexelCopyBufferLayout {
                        offset: 0,
                        bytes_per_row: Some(stride),
                        rows_per_image: None,
                    },
                    size,
                );
            }
            Ok(tex.create_view(&Default::default()))
        };
        let bytes: usize = planes.iter().map(|(data, _)| data.len()).sum();
        let uploading = self.uploading(2 * bytes as u64)?;
        let y = upload(0, fmt, if packed { cw } else { video.width }, video.height)?;
        let uv = match planes.len() {
            1 => None,
            2 => Some(upload(1, if deep { Rg16Uint } else { Rg8Uint }, cw, ch)?),
            _ => Some(upload(1, single, cw, ch)?),
        };
        let cr = if planes.len() == 3 {
            Some(upload(2, single, cw, ch)?)
        } else {
            None
        };
        self.convert_planes(
            &YuvTextures {
                orientation,
                luma: &y,
                chroma: uv.as_ref().unwrap_or(&y),
                format: fmt,
                bits,
                width: video.width,
                height: video.height,
                color: video.color.clone(),
                pixel_aspect: video.pixel_aspect,
            },
            request,
            cr.as_ref(),
            sub,
            Some(1.0 / (1u32 << shift) as f32),
        )
        .map(|(frame, _)| {
            uploading.until_done();
            frame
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
        orientation: Orientation,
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
        let uploading = self.uploading(2 * layout.len() as u64)?;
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
        let converted = self.convert_planes(
            &YuvTextures {
                orientation,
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
            None,
            layout.sub.map(u32::from),
            None,
        );
        converted.map(|(frame, _)| {
            uploading.until_done();
            frame
        })
    }

    /// [`Self::convert_planes`] of a 4:2:0 frame.
    #[cfg(windows)]
    pub(crate) fn convert_yuv_submitted(
        &self,
        source: &YuvTextures<'_>,
        request: &FrameRequest,
    ) -> Result<(GpuFrame, wgpu::SubmissionIndex), MediaError> {
        self.convert_planes(source, request, None, [2, 2], None)
    }

    /// Converts a frame on the GPU into a new working-format frame (R'G'B' in
    /// the source's transfer curve, full range, opaque). Submits its own
    /// command buffer: the submission is the one to wait for before `source`
    /// may change. `sub`: luma columns and rows per chroma sample.
    pub(crate) fn convert_planes(
        &self,
        source: &YuvTextures<'_>,
        request: &FrameRequest,
        cr: Option<&wgpu::TextureView>,
        sub: [u32; 2],
        scale: Option<f32>,
    ) -> Result<(GpuFrame, wgpu::SubmissionIndex), MediaError> {
        let _timed = timing::Timed::new(Stage::Convert);
        let container =
            |bits: u32| f32::from(1u16 << (bits - u32::from(source.bits.clamp(8, bits as u8))));
        let (uint, to_code) = match source.format {
            wgpu::TextureFormat::R8Unorm => (false, 255.0),
            wgpu::TextureFormat::R16Unorm => (false, 65535.0 / container(16)),
            wgpu::TextureFormat::R8Uint => (true, 1.0),
            wgpu::TextureFormat::R16Uint | wgpu::TextureFormat::Rgba16Uint => {
                (true, 1.0 / container(16))
            }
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
        let (w, h) = source.orientation.size(source.width, source.height);
        let packed = source.format == wgpu::TextureFormat::Rgba16Uint;
        // (Measured on Apple's GPUs only.)
        let draws = self.ctx.adapter_info().backend == wgpu::Backend::Metal;
        #[cfg(test)]
        let draws = draws && !tests::COMPUTE.get();
        let draws =
            draws && source.orientation == Orientation::default() && cr.is_none() && !packed;
        let draw = YUV_DRAW_SCALES
            .iter()
            .position(|&scale| draws && scale == d)
            .map(|scale| self.yuv_draw(uint, scale));
        let target = match draw {
            Some(_) => wgpu::TextureUsages::RENDER_ATTACHMENT,
            None => wgpu::TextureUsages::STORAGE_BINDING,
        };
        let texture = self.texture(w.div_ceil(d), h.div_ceil(d), WORKING_FORMAT, target)?;
        let transform = YuvTransform::new(&source.color, source.bits, source.width, source.height);
        let row = |r: [f32; 3]| [r[0], r[1], r[2], 0.0];
        let params = YuvParams {
            rows: transform.rows.map(row),
            to_code: scale.unwrap_or(to_code),
            y_offset: transform.y_offset,
            y_scale: transform.y_scale,
            c_offset: transform.c_offset,
            c_scale: transform.c_scale,
            downscale: d,
            width: source.width,
            height: source.height,
            orientation: source.orientation.0,
            packing: if packed { 2 } else { u32::from(cr.is_some()) },
            sub_x: sub[0],
            sub_y: sub[1],
        };
        let device = self.ctx.device();
        let uniform = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("bae.media.yuv.params"),
            contents: bytemuck::bytes_of(&params),
            usage: wgpu::BufferUsages::UNIFORM,
        });
        let dst = texture.create_view(&wgpu::TextureViewDescriptor::default());
        let group = |layout, target: Option<&wgpu::TextureView>| {
            let planes = [
                (0, source.luma),
                (3, source.chroma),
                (4, cr.unwrap_or(source.chroma)),
            ];
            let mut entries = vec![wgpu::BindGroupEntry {
                binding: 2,
                resource: uniform.as_entire_binding(),
            }];
            let views = planes.into_iter().chain(target.map(|view| (1, view)));
            entries.extend(views.map(|(binding, view)| wgpu::BindGroupEntry {
                binding,
                resource: wgpu::BindingResource::TextureView(view),
            }));
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("bae.media.yuv"),
                layout,
                entries: &entries,
            })
        };
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("bae.media.yuv"),
        });
        if let Some(YuvPipeline { layout, pipeline }) = draw {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("bae.media.yuv"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &dst,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                ..Default::default()
            });
            pass.set_pipeline(pipeline);
            pass.set_bind_group(0, &group(layout, None), &[]);
            pass.draw(0..3, 0..1);
        } else {
            let YuvPipeline { layout, pipeline } = self.yuv_pipeline(uint);
            let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("bae.media.yuv"),
                timestamp_writes: None,
            });
            pass.set_pipeline(pipeline);
            pass.set_bind_group(0, &group(layout, Some(&dst)), &[]);
            pass.dispatch_workgroups(
                source.width.div_ceil(d * 8),
                source.height.div_ceil(d * 8),
                1,
            );
        }
        let submitted = self.ctx.queue().submit([encoder.finish()]);
        let frame = GpuFrame {
            channels: None,
            ink: None,
            part: None,
            texture,
            alpha,
            color: ColorInfo {
                matrix: crate::meta::MatrixCoefficients::Identity,
                range: crate::meta::ColorRange::Full,
                ..source.color.clone()
            },
            pixel_aspect: source.orientation.aspect(source.pixel_aspect),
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
        picture: (u32, u32, u32, Orientation),
        dst: &wgpu::Texture,
        pass: AlphaPass,
    ) -> Result<(), MediaError> {
        let full = dst.format() == wgpu::TextureFormat::Rgba32Float;
        let (layout, pipeline, src_binding, scale) = match src_format.sample_type(None, None) {
            Some(wgpu::TextureSampleType::Float { .. }) if full => {
                let (layout, pipeline) = self.full_float();
                (layout, pipeline, 0, 1.0)
            }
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
        let (width, height, downscale, orientation) = picture;
        let params = Params {
            alpha_op: pass.op as u32,
            scale,
            downscale,
            invert: pass.invert,
            width,
            height,
            orientation: orientation.0,
            _pad: 0,
            matte: pass.matte,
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
        pass.dispatch_workgroups(
            width.div_ceil(downscale * 8),
            height.div_ceil(downscale * 8),
            1,
        );
        Ok(())
    }

    /// Reads a frame back to the CPU (blocking): thumbnails, tests, Agent
    /// screenshots. The result is [`PixelFormat::Rgba16Float`], or
    /// [`PixelFormat::Rgba32Float`] of a frame of those.
    pub fn read_back(&self, frame: &GpuFrame) -> Result<CpuFrame, MediaError> {
        let image = transfer::read_texture(&self.ctx, &frame.texture)?;
        let format = match image.format {
            WORKING_FORMAT => PixelFormat::Rgba16Float,
            wgpu::TextureFormat::Rgba32Float => PixelFormat::Rgba32Float,
            other => return Err(GpuError::Unsupported(format!("read back {other:?}")).into()),
        };
        Ok(CpuFrame {
            width: image.width,
            height: image.height,
            format,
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
    fn pictures_wait_until_the_card_took_those_before() {
        let Some(ctx) = bae_gpu::testing::shared_context() else {
            return;
        };
        let gpu = MediaGpu::new(ctx);
        // One larger than all of it has to get through, too.
        gpu.uploading_within(1000, 250).unwrap().until_done();
        let one = gpu.uploading_within(100, 250).unwrap();
        let two = gpu.uploading_within(100, 250).unwrap();
        assert_eq!(gpu.uploads(), (200, 1000));
        std::thread::scope(|s| {
            let three = s.spawn(|| gpu.uploading_within(100, 250).unwrap());
            std::thread::sleep(std::time::Duration::from_millis(20));
            assert!(!three.is_finished());
            one.until_done();
            drop(three.join().unwrap());
        });
        drop(two);
        assert_eq!(gpu.uploads().0, 0);
        // As they are used.
        let frame = CpuFrame {
            width: 64,
            height: 64,
            format: PixelFormat::Rgba8,
            data: vec![9; 64 * 64 * 4],
            alpha: AlphaMode::Straight,
            color: ColorInfo::srgb(),
            pixel_aspect: PixelAspect::SQUARE,
        };
        gpu.upload(&frame, &FrameRequest::new(0)).unwrap();
        gpu.context().wait_idle().unwrap();
        assert_eq!(gpu.uploads().0, 0);
    }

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
        let subs = [crate::yuv::HALF, [2, 1], [1, 1]];
        for (bits, sub) in [8u8, 10].into_iter().flat_map(|b| subs.map(|s| (b, s))) {
            // 8×6 coded, a 7×5 picture; codes spread over the legal range.
            let layout = YuvLayout {
                width: 8,
                height: 6,
                bits,
                sub,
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
            let (columns, rows) = layout.chroma_size();
            (0..columns * rows).for_each(|i| {
                push(16 + i * 53 % 224);
                push(16 + i * 91 % 224);
            });
            let request = FrameRequest::new(0);
            let frame = gpu
                .upload_yuv(
                    &data,
                    layout,
                    7,
                    5,
                    &color,
                    PixelAspect::SQUARE,
                    Orientation::default(),
                    &request,
                )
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
                .upload_yuv(
                    &data,
                    layout,
                    7,
                    5,
                    &color,
                    PixelAspect::SQUARE,
                    Orientation::default(),
                    &half,
                )
                .unwrap();
            assert_eq!((small.width(), small.height()), (4, 3));
        }
    }

    thread_local! {
        /// Converts 4:2:0 in compute passes, whatever the GPU.
        pub(super) static COMPUTE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    }

    /// Drawing a picture gives the bits of the compute pass: 8 bits and 10, as
    /// numbers and as unorm, every chroma layout, at Full, Half and Quarter,
    /// coded larger than it is.
    #[test]
    fn drawn_pictures_have_the_bits_of_computed_ones() {
        let Some(ctx) = bae_gpu::testing::shared_context() else {
            return;
        };
        let gpu = MediaGpu::new(ctx.clone());
        use wgpu::TextureFormat::{R8Uint, R8Unorm, R16Uint, Rg8Uint, Rg8Unorm, Rg16Uint};
        let mut seed = 1u32;
        let mut noise = |bytes: usize| -> Vec<u8> {
            let next = || {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                (seed >> 24) as u8
            };
            std::iter::repeat_with(next).take(bytes).collect()
        };
        let (width, height) = (64, 40);
        for (luma, chroma, bits) in [
            (R8Uint, Rg8Uint, 8),
            (R8Unorm, Rg8Unorm, 8),
            (R16Uint, Rg16Uint, 10),
        ] {
            for (sub, d) in [[2, 2], [2, 1], [1, 1]]
                .into_iter()
                .flat_map(|sub| [1, 2, 4].map(|d| (sub, d)))
            {
                let mut plane = |format: wgpu::TextureFormat, sub: [u32; 2]| {
                    let (width, height) = (width / sub[0], height / sub[1]);
                    let bytes = format.block_copy_size(None).unwrap() * width * height;
                    let desc = wgpu::TextureDescriptor {
                        label: None,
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
                    };
                    transfer::create_texture_with_data(&ctx, &desc, &noise(bytes as usize))
                        .unwrap()
                        .create_view(&wgpu::TextureViewDescriptor::default())
                };
                let source = YuvTextures {
                    orientation: Orientation::default(),
                    luma: &plane(luma, [1, 1]),
                    chroma: &plane(chroma, sub),
                    format: luma,
                    bits,
                    width: 61,
                    height: 37,
                    color: ColorInfo::default(),
                    pixel_aspect: PixelAspect::SQUARE,
                };
                let request = FrameRequest {
                    downscale: d,
                    ..FrameRequest::new(0)
                };
                let [computed, drawn] = [true, false].map(|compute| {
                    COMPUTE.set(compute);
                    let (frame, _) = gpu
                        .convert_planes(&source, &request, None, sub, None)
                        .unwrap();
                    COMPUTE.set(false);
                    gpu.read_back(&frame).unwrap()
                });
                assert_eq!(
                    (computed.width, computed.height),
                    (drawn.width, drawn.height)
                );
                assert!(computed.data == drawn.data, "{luma:?} {sub:?} 1/{d}");
            }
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

    /// Interpret Footage ▸ Invert Alpha: alpha becomes 1 − alpha of the
    /// straight colours, premultiplied again (and as is for straight output).
    #[test]
    fn inverted_alpha_keeps_the_straight_colours() {
        let Some(ctx) = bae_gpu::testing::shared_context() else {
            return;
        };
        let gpu = MediaGpu::new(ctx);
        // Straight red at a quarter alpha.
        let frame = CpuFrame {
            width: 1,
            height: 1,
            format: PixelFormat::Rgba8,
            data: vec![255, 0, 0, 64],
            alpha: AlphaMode::Straight,
            color: ColorInfo::default(),
            pixel_aspect: PixelAspect::SQUARE,
        };
        let invert = FrameRequest {
            invert_alpha: true,
            ..FrameRequest::new(0)
        };
        let back = |request: &FrameRequest| {
            let px = gpu
                .read_back(&gpu.upload(&frame, request).unwrap())
                .unwrap()
                .pixel_f32(0, 0);
            px.map(|v| (v * 1000.0).round() / 1000.0)
        };
        let a = 1.0 - 64.0 / 255.0;
        let [r, g, _, alpha] = back(&invert);
        assert!(
            (alpha - a).abs() < 0.002 && (r - a).abs() < 0.002 && g == 0.0,
            "{r} {alpha}"
        );
        let [r, _, _, alpha] = back(&invert.straight());
        assert!(
            (alpha - a).abs() < 0.002 && (r - 1.0).abs() < 0.002,
            "{r} {alpha}"
        );
    }

    /// A frame says where it has anything, where its transparent pixels stay so.
    #[test]
    fn an_uploaded_frame_knows_its_margins() {
        let Some(ctx) = bae_gpu::testing::shared_context() else {
            return;
        };
        let gpu = MediaGpu::new(ctx);
        let mut frame = CpuFrame {
            width: 9,
            height: 7,
            format: PixelFormat::Rgba8,
            data: [40, 50, 60, 0].repeat(9 * 7),
            alpha: AlphaMode::Straight,
            color: ColorInfo::default(),
            pixel_aspect: PixelAspect::SQUARE,
        };
        for [x, y] in [[3, 2], [5, 4]] {
            frame.data[(y * 9 + x) * 4 + 3] = 200;
        }
        let ink = |frame: &CpuFrame, request: FrameRequest| {
            gpu.upload_still(frame, &request).unwrap().ink
        };
        let plain = FrameRequest::new(0);
        assert_eq!(ink(&frame, plain), Some([3, 2, 6, 5]));
        let half = FrameRequest {
            downscale: 2,
            ..plain
        };
        assert_eq!(ink(&frame, half), Some([3, 2, 6, 5]));
        let inverted = FrameRequest {
            invert_alpha: true,
            ..plain
        };
        assert_eq!(ink(&frame, inverted), None);
        assert_eq!(ink(&frame, plain.straight()), None);
        let taken_for = |alpha| FrameRequest {
            alpha_override: Some(alpha),
            ..plain
        };
        // (There is colour everywhere.)
        let premultiplied = taken_for(AlphaMode::Premultiplied);
        assert_eq!(ink(&frame, premultiplied), Some([0, 0, 9, 7]));
        assert_eq!(ink(&frame, taken_for(AlphaMode::Ignore)), None);
        let matted = FrameRequest {
            matte: Some([65535; 3]),
            ..premultiplied
        };
        assert_eq!(ink(&frame, matted), None);
    }

    /// Where a picture has anything is still known when its frame is dropped, also that
    /// nobody looked.
    #[test]
    fn a_picture_s_margins_outlast_its_frame() {
        let Some(ctx) = bae_gpu::testing::shared_context() else {
            return;
        };
        let gpu = MediaGpu::new(ctx);
        let mut data = vec![0; 8 * 8 * 4];
        data[(3 * 8 + 5) * 4 + 3] = 255;
        let frame = CpuFrame {
            width: 8,
            height: 8,
            format: PixelFormat::Rgba8,
            data,
            alpha: AlphaMode::Straight,
            color: ColorInfo::default(),
            pixel_aspect: PixelAspect::SQUARE,
        };
        let cache = crate::cache::FrameCache::new(1 << 20);
        let request = FrameRequest::new(0);
        let [picture, movie, other] =
            [1, 2, 3].map(|source| crate::cache::FrameKey::new(source, &request));
        cache.insert(picture, gpu.upload_still(&frame, &request).unwrap(), false);
        cache.insert(movie, gpu.upload(&frame, &request).unwrap(), true);
        cache.clear();
        assert!(!cache.contains(&picture));
        assert_eq!(cache.ink(&picture), Some((Some([5, 3, 6, 4]), [8, 8])));
        assert_eq!(cache.ink(&movie), Some((None, [8, 8])));
        assert_eq!(cache.ink(&other), None);
    }

    /// Interpret Footage ▸ Premultiplied – Matted With Color: half-covered
    /// red premultiplied over white comes out as red premultiplied over
    /// black; the matte is not taken out of straight footage.
    #[test]
    fn a_premultiplied_matte_colour_is_taken_out() {
        let Some(ctx) = bae_gpu::testing::shared_context() else {
            return;
        };
        let gpu = MediaGpu::new(ctx);
        // Red at half alpha over white: (1, 0.5, 0.5, 0.5).
        let frame = CpuFrame {
            width: 1,
            height: 1,
            format: PixelFormat::Rgba8,
            data: vec![255, 128, 128, 128],
            alpha: AlphaMode::Premultiplied,
            color: ColorInfo::default(),
            pixel_aspect: PixelAspect::SQUARE,
        };
        let white = FrameRequest {
            matte: Some([65535; 3]),
            ..FrameRequest::new(0)
        };
        let back = |frame: &CpuFrame| {
            gpu.read_back(&gpu.upload(frame, &white).unwrap())
                .unwrap()
                .pixel_f32(0, 0)
        };
        let [r, g, b, a] = back(&frame);
        assert!(
            (r - 0.5).abs() < 0.01 && g < 0.01 && b < 0.01,
            "{r} {g} {b}"
        );
        assert!((a - 0.5).abs() < 0.01, "{a}");
        let straight = CpuFrame {
            alpha: AlphaMode::Straight,
            ..frame
        };
        let [_, g, ..] = back(&straight);
        assert!(g > 0.2, "{g}");
    }
}
