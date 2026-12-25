//! Coordinate and pipeline helpers for layer-space GPU effects.

use std::sync::Arc;

use bae_gpu::wgpu;
use bae_render::{EffectParams, GpuImage, IRect, ImageAlpha, RenderError};

use crate::drawn;
use crate::gpu::{self, Binding, Kernel, KernelKey, KernelSource, Runtime, UniformWriter};

pub(crate) const CHANNEL_MATH: bae_gpu::Wgsl = crate::wgsl!("../shaders/channel_math.wgsl");

pub(crate) fn rect4(r: IRect) -> [i32; 4] {
    [r.x0, r.y0, r.x1, r.y1]
}

pub(crate) fn grid_scale(params: &EffectParams<'_>, input: &GpuImage) -> f64 {
    if params.layer_bounds.is_empty() {
        input.pixel_scale
    } else {
        1.0 / params.scale
    }
}

pub(crate) fn layer_rect(params: &EffectParams<'_>) -> IRect {
    let [x0, y0, x1, y1] = rect4(params.layer_bounds).map(|p| f64::from(p) * params.scale);
    IRect::new(
        x0.floor() as i32,
        y0.floor() as i32,
        x1.ceil() as i32,
        y1.ceil() as i32,
    )
}

pub(crate) fn pixel_rect(rect: IRect, scale: f64) -> IRect {
    let [x0, y0, x1, y1] = rect4(rect).map(|p| (f64::from(p) * scale).round() as i32);
    IRect::new(x0, y0, x1, y1)
}

// The shaders use render-grid coordinates. A source can be at a different
// density and have a different origin (e.g. a footage texture at native size).
pub(crate) fn image_coords(w: &mut UniformWriter, at: usize, image: &GpuImage, grid: f64) {
    let [width, height] = image.texel_size();
    w.f32(at, (f64::from(image.rect.x0) / grid) as f32)
        .f32(at + 4, (f64::from(image.rect.y0) / grid) as f32)
        .f32(at + 8, (grid / image.pixel_scale) as f32)
        .u32(
            at + 12,
            match image.alpha {
                ImageAlpha::Premultiplied => 0,
                ImageAlpha::Straight => 1,
                ImageAlpha::Opaque => 2,
            },
        )
        .u32(at + 16, width)
        .u32(at + 20, height);
}

pub(crate) fn kernel(
    rt: &Runtime,
    format: wgpu::TextureFormat,
    label: &'static str,
    source: bae_gpu::Wgsl,
    uniform_size: u32,
) -> Result<Arc<Kernel>, RenderError> {
    kernel_with_inputs(rt, format, label, source, uniform_size, 2)
}

pub(crate) fn kernel_with_inputs(
    rt: &Runtime,
    format: wgpu::TextureFormat,
    label: &'static str,
    source: bae_gpu::Wgsl,
    uniform_size: u32,
    input_count: u32,
) -> Result<Arc<Kernel>, RenderError> {
    kernel_at(
        rt,
        format,
        label,
        &[source],
        "main",
        uniform_size,
        input_count,
    )
}

/// [`kernel_with_inputs`] for a module with its own entry point (a pass that
/// fills workgroup memory before it evaluates pixels), its source in parts
/// (joined only when the kernel is built).
pub(crate) fn kernel_at(
    rt: &Runtime,
    format: wgpu::TextureFormat,
    label: &'static str,
    source: &[bae_gpu::Wgsl],
    entry: &'static str,
    uniform_size: u32,
    input_count: u32,
) -> Result<Arc<Kernel>, RenderError> {
    let workgroup = [8, 8, 1];
    kernel_of(
        rt,
        format,
        label,
        source,
        entry,
        uniform_size,
        input_count,
        workgroup,
    )
}

/// [`kernel_at`] for an entry point with a workgroup of its own size.
#[allow(clippy::too_many_arguments)]
pub(crate) fn kernel_of(
    rt: &Runtime,
    format: wgpu::TextureFormat,
    label: &'static str,
    source: &[bae_gpu::Wgsl],
    entry: &'static str,
    uniform_size: u32,
    input_count: u32,
    workgroup: [u32; 3],
) -> Result<Arc<Kernel>, RenderError> {
    let key = KernelKey {
        owner: Arc::from(label),
        entry: Arc::from(entry),
        variant: gpu::format_key(format),
    };
    rt.kernel(&key, || {
        let format_name = crate::blur::format_name(format)?;
        Ok(KernelSource {
            label,
            wgsl: [
                CHANNEL_MATH,
                crate::common::STORED,
                crate::wgsl!("../shaders/image_grid.wgsl"),
            ]
            .iter()
            .chain(source)
            .map(|part| part.text())
            .collect::<String>()
            .replace("WORKING_FORMAT", format_name),
            entry,
            bindings: std::iter::once((0, Binding::Uniform(uniform_size)))
                .chain((1..=input_count).map(|slot| (slot, Binding::Texture)))
                .chain(std::iter::once((input_count + 1, Binding::Storage(format))))
                .collect(),
            workgroup,
        })
    })
}

/// `fx_filtered`: [`FxImage`]'s premultiplied pixels between texel centres, clear
/// beyond its edges, read with one sample of the GPU's. The texture can be larger
/// than the image in it, and hold what others left there: see
/// `GpuContext::loads_edge_texels`.
const FILTERED: &str = "
override LOAD_EDGE_TEXELS: bool = false;
@group(0) @binding(4) var fx_linear: sampler;
fn fx_filtered(t: texture_2d<f32>, img: FxImage, p: vec2f) -> vec4f {
    let texel = (p - img.origin) * img.scale;
    let size = vec2f(img.size);
    if LOAD_EDGE_TEXELS && any(texel > size - (0.5 + 1.0 / 64.0)) { return fx_bilinear(t, img, p, false); }
    let inside = saturate(min(texel, size - texel) + 0.5);
    let at = clamp(texel, vec2f(0.5), size - 0.5) / vec2f(textureDimensions(t));
    return textureSampleLevel(t, fx_linear, at, 0.0) * inside.x * inside.y;
}
";
/// The same on a device that does not filter floats.
const UNFILTERED: &str = "
fn fx_filtered(t: texture_2d<f32>, img: FxImage, p: vec2f) -> vec4f {
    return fx_bilinear(t, img, p, false);
}
";

/// [`kernel`] for a shader that reads its first input with `fx_filtered`; the
/// sampler comes after the output (binding 4) where the second value is true.
pub(crate) fn kernel_filtered(
    rt: &Runtime,
    format: wgpu::TextureFormat,
    label: &'static str,
    source: bae_gpu::Wgsl,
    uniform_size: u32,
) -> Result<(Arc<Kernel>, bool), RenderError> {
    let filtered = rt.filterable(format);
    let key = KernelKey {
        owner: Arc::from(label),
        entry: Arc::from(if filtered { "main filtered" } else { "main" }),
        variant: gpu::format_key(format),
    };
    let kernel = rt.kernel(&key, || {
        let mut bindings = vec![
            (0, Binding::Uniform(uniform_size)),
            (1, Binding::Texture),
            (2, Binding::Texture),
            (3, Binding::Storage(format)),
        ];
        if filtered {
            bindings[1].1 = Binding::FilterableTexture;
            bindings.push((4, Binding::LinearSampler));
        }
        Ok(KernelSource {
            label,
            wgsl: [
                CHANNEL_MATH,
                crate::common::STORED,
                crate::wgsl!("../shaders/image_grid.wgsl"),
                bae_gpu::Wgsl::plain(if filtered { FILTERED } else { UNFILTERED }),
                source,
            ]
            .concat()
            .replace("WORKING_FORMAT", crate::blur::format_name(format)?),
            entry: "main",
            bindings,
            workgroup: [8, 8, 1],
        })
    })?;
    Ok((kernel, filtered))
}

/// Re-samples a source at the layer-aligned render texel centres. The returned
/// image is addressed in render texels even when the source has a cropped ROI.
pub(crate) fn sample_grid(
    target: &mut dyn crate::EffectTarget,
    input: &GpuImage,
    rect: IRect,
    grid: f64,
) -> Result<GpuImage, RenderError> {
    let rt = gpu::runtime(target.gpu());
    let k = kernel_with_inputs(
        &rt,
        target.format(),
        "bae.effects.sample_grid",
        crate::wgsl!("../shaders/sample_grid.wgsl"),
        48,
        1,
    )?;
    let out = drawn::output(target, &k, rect, 1.)?;
    let mut params = UniformWriter::with_size(48);
    image_coords(&mut params, 0, input, grid);
    params.i32s(32, &rect4(rect));
    let offset = gpu::push_uniform(&rt, &params);
    let resources = [
        gpu::Resource::Uniform,
        gpu::Resource::View(&input.view),
        gpu::Resource::View(&out.view),
    ];
    drawn::run(target, &k, &resources, offset, &out, rect.size());
    Ok(out)
}

/// Reduce a premultiplied texture on a layer-aligned two-by-two grid.
pub(crate) fn half_level(
    target: &mut dyn crate::EffectTarget,
    source: &GpuImage,
    layer: IRect,
    grid: f64,
    repeat: bool,
) -> Result<GpuImage, RenderError> {
    let scale = source.pixel_scale;
    let [x, y] = [source.rect.x0, source.rect.y0];
    let grid_offset = |origin: i32, bound: i32| {
        ((f64::from(origin) - f64::from(bound) * grid) / scale).round() as i32
    };
    let lx = grid_offset(x, layer.x0);
    let ly = grid_offset(y, layer.y0);
    let [w, h] = source.texel_size();
    let mut texels = source.clone();
    texels.rect = IRect::new(lx, ly, lx + w as i32, ly + h as i32);
    texels.pixel_scale = 1.;
    let mut base = crate::blur::reduce_level(target, &texels, [2, 2], repeat)?;
    let in_layer = |v: i32, offset: i32, origin: i32| {
        (f64::from(2 * v - offset) * scale + f64::from(origin)).round() as i32
    };
    base.rect = IRect::new(
        in_layer(base.rect.x0, lx, x),
        in_layer(base.rect.y0, ly, y),
        in_layer(base.rect.x1, lx, x),
        in_layer(base.rect.y1, ly, y),
    );
    base.pixel_scale = 2. * scale;
    Ok(base)
}
