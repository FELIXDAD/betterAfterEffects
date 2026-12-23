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
use bae_render::{GpuImage, RenderError};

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
        "apply_curves",
        "hue_saturation",
        "levels",
        "histogram",
        "percentiles",
        "around_terms",
        "around_sum",
        "shadow_highlight",
        "scene_compare",
        "mix_temporal_stats",
        "follow_levels",
        "join_levels",
    ] {
        kernel(rt, format, entry)?;
    }
    Ok(())
}

/// Settings of `smooth_levels.wgsl`.
const LEVELS_BYTES: usize = 16;
/// Settings of `temporal_stats.wgsl`.
const TEMPORAL_BYTES: usize = 32;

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
            "apply_curves" => (
                vec![bae_gpu::wgsl!("curves.wgsl")],
                curves::UNIFORM_BYTES,
                1,
            ),
            "levels" => (
                vec![bae_gpu::wgsl!("levels.wgsl")],
                levels::UNIFORM_BYTES,
                1,
            ),
            "hue_saturation" => (
                vec![bae_gpu::wgsl!("hue_saturation.wgsl")],
                hue_saturation::UNIFORM_BYTES,
                1,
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
            "follow_levels" | "join_levels" => {
                (vec![bae_gpu::wgsl!("smooth_levels.wgsl")], LEVELS_BYTES, 4)
            }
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
    let mut bindings = vec![Resource::Uniform, Resource::View(&out.view)];
    bindings.extend(inputs.iter().map(|image| Resource::View(&image.view)));
    let group = rt.bind_group(&kernel, &bindings);
    let offset = gpu::push_uniform(&rt, u);
    let pass = target.compute_pass();
    gpu::dispatch(pass, &kernel, &group, &[offset], size);
    Ok(())
}
