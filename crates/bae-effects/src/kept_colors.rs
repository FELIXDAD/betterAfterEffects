//! Puts the colours an effect made transparent back under its picture, for an
//! effect that makes it visible again ([`bae_render::effect::Transparency`]).

use std::sync::{Arc, OnceLock};

use bae_model::EffectDef;
use bae_render::{Effect, EffectParams, EncodeContext, GpuImage, IRect, RenderError};

use crate::common::premultiplied;
use crate::drawn;
use crate::effects::image_grid;
use crate::gpu::{self, Binding, KernelKey, KernelSource, Resource, UniformWriter};
use crate::target::{EffectTarget, in_texel_space, texel_aligned};

const SOURCE: bae_gpu::Wgsl = crate::wgsl!("shaders/kept_colors.wgsl");

/// The effect that does it; the colours are the image of the layer it names as
/// its own path.
pub(crate) fn put_back() -> Arc<dyn Effect> {
    static EFFECT: OnceLock<Arc<KeptColors>> = OnceLock::new();
    let effect = EFFECT.get_or_init(|| {
        Arc::new(KeptColors(EffectDef {
            match_name: "bae.effects/kept-colors".into(),
            name: "Kept Colors".into(),
            category: String::new(),
            plugin: None,
            params: Vec::new(),
            thread_safe: true,
            gpu: true,
        }))
    });
    effect.clone()
}

struct KeptColors(EffectDef);

impl Effect for KeptColors {
    fn def(&self) -> &EffectDef {
        &self.0
    }

    fn render(
        &self,
        target: &mut EncodeContext<'_>,
        params: &EffectParams<'_>,
        input: &GpuImage,
        output_roi: IRect,
    ) -> Result<GpuImage, RenderError> {
        let Some(colors) = target.effect_input(&params.effect.path).cloned() else {
            return Ok(input.clone());
        };
        in_texel_space(target, params, input, output_roi, |target, input, _| {
            // Footage may have its own grid: on the render's, like the input.
            let grid = image_grid::grid_scale(params, &colors);
            let rect = bae_render::graph::units(&colors.rect.to_rect(), grid);
            let mut colors = if texel_aligned(params, &colors) {
                colors
            } else {
                image_grid::sample_grid(target, &colors, rect, grid)?
            };
            (colors.rect, colors.pixel_scale) = (rect, 1.0);
            encode(target, input, &colors, params.effect.param(1).is_some())
        })
    }
}

/// Both in render pixels. `opaque`: all colours there are, and no alpha.
fn encode(
    target: &mut dyn EffectTarget,
    input: &GpuImage,
    colors: &GpuImage,
    opaque: bool,
) -> Result<GpuImage, RenderError> {
    let colors = premultiplied(target, colors)?;
    let input = premultiplied(target, input)?;
    let rt = gpu::runtime(target.gpu());
    let format = target.format();
    let name = crate::blur::format_name(format)?;
    let key = KernelKey {
        owner: Arc::from("bae.effects/kept-colors"),
        entry: Arc::from("with_colors"),
        variant: gpu::format_key(format),
    };
    let kernel = rt.kernel(&key, || {
        Ok(KernelSource {
            label: "bae.effects.kept_colors",
            wgsl: SOURCE.replace("WORKING_FORMAT", name),
            entry: "with_colors",
            bindings: vec![
                (0, Binding::Uniform(32)),
                (1, Binding::Texture),
                (2, Binding::Texture),
                (3, Binding::Storage(format)),
            ],
            workgroup: [8, 8, 1],
        })
    })?;
    let out = drawn::output(target, &kernel, input.rect, input.pixel_scale)?;
    let size = |image: &GpuImage| image.texel_size().map(|v| v as i32);
    let mut w = UniformWriter::with_size(32);
    w.i32s(0, &size(&input))
        .i32s(
            8,
            &[
                input.rect.x0 - colors.rect.x0,
                input.rect.y0 - colors.rect.y0,
            ],
        )
        .i32s(16, &size(&colors))
        .i32s(24, &[i32::from(opaque)]);
    let offset = gpu::push_uniform(&rt, &w);
    let resources = [
        Resource::Uniform,
        Resource::View(&input.view),
        Resource::View(&colors.view),
        Resource::View(&out.view),
    ];
    let size = input.texel_size();
    drawn::run(target, &kernel, &resources, offset, &out, size);
    Ok(out)
}
