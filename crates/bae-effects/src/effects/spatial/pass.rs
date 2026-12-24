//! Texture-to-texture compute passes. Both sampled images keep their render-space origins.
use super::*;
use crate::drawn;
use crate::gpu::{
    self, Binding, Kernel, KernelKey, KernelSource, Resource, Runtime, UniformWriter,
};
use bae_gpu::wgpu;
use std::sync::Arc;

const UNIFORM_SIZE: u32 = 160;
const SOURCE: &str = bae_gpu::wgsl!("spatial.wgsl");
const PIXEL: &str = bae_gpu::wgsl!("pixel.wgsl");
/// Glow's two ends, run inside its blur.
pub(super) const GLOW: blur::Pixels = blur::Pixels {
    name: "bae.effects/glow",
    first: true,
    alone: false,
    wgsl: &[PIXEL, bae_gpu::wgsl!("glow.wgsl")],
};
/// Drop Shadow's: what goes over the original.
pub(super) const SHADOW: blur::Pixels = blur::Pixels {
    name: "bae.effects/drop_shadow",
    first: false,
    alone: true,
    wgsl: &[bae_gpu::wgsl!("shadow.wgsl")],
};
/// Unsharp Mask's: straight colours in, the original sharpened out.
pub(super) const UNSHARP: blur::Pixels = blur::Pixels {
    name: "bae.effects/unsharp",
    first: true,
    alone: false,
    wgsl: &[PIXEL, bae_gpu::wgsl!("unsharp.wgsl")],
};
const ENTRIES: &[&str] = &[
    "matte_choke",
    "directional",
    "radial",
    "cc_radial",
    "mosaic_rows",
    "mosaic_cells",
    "mosaic_output",
    "emboss",
    "cartoon_smooth",
    "cartoon_fill",
    "cartoon_luma",
    "cartoon_stroke",
    "cartoon_finish",
    "rough_output",
    "tile_resize",
    "motion_tile",
    "radial_shadow_project",
    "radial_shadow_over",
    "wipe_matte",
    "wipe_apply",
];

/// The entries that read `src` between its pixels many times over.
const SAMPLING: &[&str] = &["directional", "radial", "cc_radial"];

/// `src_inside` read by the hardware's filter, a quarter of the reads. The
/// texture can be larger than the image in it, and hold what others left
/// there: see `GpuContext::loads_edge_texels`.
const FILTERED: &str = "
override LOAD_EDGE_TEXELS: bool = false;
@group(0) @binding(4) var src_filter: sampler;
fn src_inside(pos: vec2<f32>) -> vec4<f32> {
    if LOAD_EDGE_TEXELS && any(pos > vec2<f32>(f.src.zw - 1) - 1.0 / 64.0) { return bilinear(src, f.src, pos); }
    return textureSampleLevel(src, src_filter, (pos - vec2<f32>(f.src.xy) + 0.5) * f.texel, 0.0);
}
";
const UNFILTERED: &str = "
fn src_inside(pos: vec2<f32>) -> vec4<f32> { return bilinear(src, f.src, pos); }
";

/// Every texture of the app's: it works in 32-bit floats only on devices that
/// filter them.
pub(crate) fn filterable(rt: &Runtime, format: wgpu::TextureFormat) -> bool {
    let kind = format.sample_type(None, Some(rt.device.features()));
    matches!(
        kind,
        Some(wgpu::TextureSampleType::Float { filterable: true })
    )
}

fn pipeline(
    rt: &Runtime,
    format: wgpu::TextureFormat,
    entry: &'static str,
    filtered: bool,
) -> Result<Arc<Kernel>, RenderError> {
    let filtered = filtered && SAMPLING.contains(&entry);
    let key = KernelKey {
        owner: if filtered {
            "bae.effects/spatial filtered"
        } else {
            "bae.effects/spatial"
        }
        .into(),
        entry: entry.into(),
        variant: gpu::format_key(format),
    };
    rt.kernel(&key, || {
        let mut bindings = vec![
            (0, Binding::Uniform(UNIFORM_SIZE)),
            (1, Binding::Texture),
            (2, Binding::Texture),
            (3, Binding::Storage(format)),
        ];
        if filtered {
            bindings[1].1 = Binding::FilterableTexture;
            bindings.push((4, Binding::LinearSampler));
        }
        Ok(KernelSource {
            label: "bae.effects.spatial",
            wgsl: [
                SOURCE,
                PIXEL,
                common::STORED,
                crate::categories::noise_grain::LATTICE,
                bae_gpu::wgsl!("stylize/stylize.wgsl"),
                if filtered { FILTERED } else { UNFILTERED },
            ]
            .concat()
            .replace("WORKING_FORMAT", blur::format_name(format)?),
            entry,
            bindings,
            workgroup: [8, 8, 1],
        })
    })
}

pub(crate) fn prewarm(rt: &Runtime, format: wgpu::TextureFormat) -> Result<(), RenderError> {
    for &entry in ENTRIES {
        pipeline(rt, format, entry, filterable(rt, format))?;
    }
    let (first, last, both) = ((true, false), (false, true), (true, true));
    for (pixels, steps) in [
        (
            &GLOW,
            &[
                ("conv_line", first, false),
                ("conv_line", last, false),
                ("conv_line", both, false),
                ("still", both, false),
                ("downsample", first, false),
                ("upsample", last, false),
            ][..],
        ),
        (
            &SHADOW,
            &[
                ("still", both, false),
                ("box_rounds", first, false),
                ("box_rounds", last, false),
                ("downsample", first, false),
                ("upsample", last, false),
            ],
        ),
        (
            &UNSHARP,
            &[
                ("conv_line", first, false),
                ("conv_line", first, true),
                ("conv_line", last, false),
                ("downsample", first, false),
                ("downsample", first, true),
                ("upsample", last, false),
            ],
        ),
    ] {
        blur::prewarm_between(rt, format, pixels, steps)?;
    }
    if rt.metal {
        super::rect_shadow::prewarm(rt, format)?;
    }
    super::spread::prewarm(rt)
}

pub(crate) fn dispatch(
    target: &mut dyn EffectTarget,
    entry: &'static str,
    input: &GpuImage,
    aux: &GpuImage,
    out: IRect,
    coefficients: &[[f32; 4]],
    how: Store,
) -> Result<GpuImage, RenderError> {
    let rt = gpu::runtime(target.gpu());
    let filtered = filterable(&rt, input.texture.format());
    let kernel = pipeline(&rt, target.format(), entry, filtered)?;
    let image = drawn::output(target, &kernel, out, input.pixel_scale)?;
    dispatch_to(target, entry, input, aux, &image, coefficients, how)?;
    Ok(image)
}

pub(super) fn dispatch_to(
    target: &mut dyn EffectTarget,
    entry: &'static str,
    input: &GpuImage,
    aux: &GpuImage,
    image: &GpuImage,
    coefficients: &[[f32; 4]],
    how: Store,
) -> Result<(), RenderError> {
    let out = image.rect;
    let rt = gpu::runtime(target.gpu());
    let kernel = pipeline(
        &rt,
        target.format(),
        entry,
        filterable(&rt, input.texture.format()),
    )?;
    let mut w = UniformWriter::with_size(UNIFORM_SIZE as usize);
    for (index, r) in [input.rect, aux.rect, out].iter().enumerate() {
        w.i32s(index * 16, &[r.x0, r.y0, r.x1, r.y1]);
    }
    let size = input.texture.size();
    w.u32(48, how as u32)
        .f32(56, 1.0 / size.width as f32)
        .f32(60, 1.0 / size.height as f32);
    for (i, row) in coefficients.iter().enumerate() {
        for (j, v) in row.iter().enumerate() {
            w.f32(64 + i * 16 + j * 4, *v);
        }
    }
    let offset = gpu::push_uniform(&rt, &w);
    let resources = [
        Resource::Uniform,
        Resource::View(&input.view),
        Resource::View(&aux.view),
        Resource::View(&image.view),
        Resource::LinearSampler,
    ];
    let resources = &resources[..kernel.bindings.len()];
    drawn::run(target, &kernel, resources, offset, image, out.size());
    Ok(())
}
