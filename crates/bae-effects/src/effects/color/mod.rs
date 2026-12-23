//! Per-channel curves and spatial tone correction.
pub(crate) mod auto;
pub(crate) mod colorama;
pub(crate) mod colorama_definition;
mod colorama_palettes;
pub mod curve_settings;
mod curves;
pub(crate) mod hue_saturation;
pub(crate) mod levels;
pub(crate) mod lumetri;
mod shadow;
mod temporal_stats;

use crate::gpu::{self, Binding, KernelKey, KernelSource, Resource, UniformWriter};
use crate::target::EffectTarget;
use bae_gpu::wgpu;
use bae_plugin::declarative::PixelFunction;
use bae_render::{EffectParams, GpuImage, IRect, RenderError};

pub(crate) use curves::Curves;
pub(crate) use hue_saturation::HueSaturation;
pub(crate) use levels::Levels;
pub(crate) use shadow::ShadowHighlight;

pub(crate) fn prewarm(rt: &gpu::Runtime, format: wgpu::TextureFormat) -> Result<(), RenderError> {
    for entry in [
        "colorama",
        "auto_histogram",
        "auto_mapping",
        "auto_midtones",
        "auto_snap",
        "auto_apply",
        "histogram",
        "percentiles",
        "around_terms",
        "around_sum",
        "shadow_highlight",
        "scene_compare",
        "mix_temporal_stats",
    ] {
        kernel(rt, format, entry)?;
    }
    for code in [&curves::CODE, &hue_saturation::CODE, &levels::CODE] {
        pixel_kernel(rt, format, code)?;
    }
    Ok(())
}

/// Settings of `temporal_stats.wgsl`.
const TEMPORAL_BYTES: usize = 32;

/// The shader of an effect that changes each pixel by itself.
pub(super) struct PixelCode {
    /// `struct <uniform>`, which starts with the `origin` of the output in the
    /// input, and `fn <function>(c: vec4<f32>) -> vec4<f32>` that reads it as `u`.
    source: &'static str,
    uniform: &'static str,
    function: &'static str,
    bytes: usize,
}

impl PixelCode {
    /// What a chain of such effects ([`Effect::per_pixel`]) draws with.
    fn in_chain(
        &self,
        uniform: impl Fn(&EffectParams<'_>) -> Option<UniformWriter> + Send + Sync + 'static,
    ) -> PixelFunction {
        PixelFunction {
            source: self.source,
            entry: self.function,
            uniform: self.uniform,
            bytes: Box::new(move |p| uniform(p).map(|u| u.bytes)),
        }
    }

    /// `input` drawn through it; `uniform`'s origin is filled in here.
    fn draw(
        &self,
        target: &mut dyn EffectTarget,
        mut uniform: UniformWriter,
        input: &GpuImage,
        roi: IRect,
    ) -> Result<GpuImage, RenderError> {
        let input = crate::common::premultiplied(target, input)?;
        let out = target.allocate(roi, input.pixel_scale)?;
        uniform.i32s(0, &[roi.x0 - input.rect.x0, roi.y0 - input.rect.y0]);
        let rt = gpu::runtime(target.gpu());
        let kernel = pixel_kernel(&rt, target.format(), self)?;
        run(target, &rt, &kernel, &uniform, &[&input], &out, roi.size());
        Ok(out)
    }
}

fn pixel_kernel(
    rt: &gpu::Runtime,
    format: wgpu::TextureFormat,
    code: &PixelCode,
) -> Result<std::sync::Arc<gpu::Kernel>, RenderError> {
    let key = KernelKey {
        owner: "bae.effects/color".into(),
        entry: code.function.into(),
        variant: gpu::format_key(format),
    };
    rt.kernel(&key, || {
        let over = bae_gpu::wgsl!("pixels.wgsl")
            .replace("UNIFORM", code.uniform)
            .replace("FUNCTION", code.function)
            .replace("WORKING_FORMAT", crate::blur::format_name(format)?);
        Ok(KernelSource {
            label: code.function,
            wgsl: [code.source, &over].concat(),
            entry: "pixels",
            bindings: vec![
                (0, Binding::Uniform(code.bytes as u32)),
                (1, Binding::Storage(format)),
                (2, Binding::Texture),
            ],
            workgroup: [8, 8, 1],
        })
    })
}

fn kernel(
    rt: &gpu::Runtime,
    format: wgpu::TextureFormat,
    entry: &'static str,
) -> Result<std::sync::Arc<gpu::Kernel>, RenderError> {
    let key = KernelKey {
        owner: "bae.effects/color".into(),
        entry: entry.into(),
        variant: gpu::format_key(format),
    };
    rt.kernel(&key, || {
        let (source, bytes, inputs) = match entry {
            "auto_histogram" | "auto_mapping" | "auto_midtones" | "auto_snap" | "auto_apply" => (
                vec![
                    super::image_grid::CHANNEL_MATH,
                    bae_gpu::wgsl!("../../shaders/image_grid.wgsl"),
                    bae_gpu::wgsl!("auto.wgsl"),
                ],
                80,
                if matches!(entry, "auto_histogram" | "auto_mapping") {
                    1
                } else {
                    2
                },
            ),
            "colorama" => (
                vec![
                    super::image_grid::CHANNEL_MATH,
                    bae_gpu::wgsl!("../../shaders/image_grid.wgsl"),
                    bae_gpu::wgsl!("colorama.wgsl"),
                ],
                colorama::BYTES,
                3,
            ),
            "histogram" | "percentiles" | "around_terms" => (
                vec![bae_gpu::wgsl!("shadow.wgsl")],
                shadow::UNIFORM_BYTES,
                1,
            ),
            "around_sum" => (
                vec![bae_gpu::wgsl!("shadow.wgsl")],
                shadow::UNIFORM_BYTES,
                2,
            ),
            "shadow_highlight" => (
                vec![bae_gpu::wgsl!("shadow.wgsl")],
                shadow::UNIFORM_BYTES,
                4,
            ),
            "scene_compare" | "mix_temporal_stats" => (
                vec![bae_gpu::wgsl!("temporal_stats.wgsl")],
                TEMPORAL_BYTES,
                3,
            ),
            _ => unreachable!(),
        };
        let mut bindings = vec![
            (0, Binding::Uniform(bytes as u32)),
            (1, Binding::Storage(format)),
        ];
        bindings.extend((0..inputs).map(|i| (i + 2, Binding::Texture)));
        Ok(KernelSource {
            label: entry,
            wgsl: source
                .concat()
                .replace("WORKING_FORMAT", crate::blur::format_name(format)?),
            entry,
            bindings,
            workgroup: [8, 8, 1],
        })
    })
}

fn dispatch(
    target: &mut dyn EffectTarget,
    entry: &'static str,
    u: &UniformWriter,
    inputs: &[&GpuImage],
    out: &GpuImage,
    size: [u32; 2],
) -> Result<(), RenderError> {
    let rt = gpu::runtime(target.gpu());
    let kernel = kernel(&rt, target.format(), entry)?;
    run(target, &rt, &kernel, u, inputs, out, size);
    Ok(())
}

fn run(
    target: &mut dyn EffectTarget,
    rt: &gpu::Runtime,
    kernel: &gpu::Kernel,
    u: &UniformWriter,
    inputs: &[&GpuImage],
    out: &GpuImage,
    size: [u32; 2],
) {
    let mut bindings = vec![Resource::Uniform, Resource::View(&out.view)];
    bindings.extend(inputs.iter().map(|image| Resource::View(&image.view)));
    let group = rt.bind_group(kernel, &bindings);
    let offset = gpu::push_uniform(rt, u);
    let pass = target.compute_pass();
    gpu::dispatch(pass, kernel, &group, &[offset], size);
}
