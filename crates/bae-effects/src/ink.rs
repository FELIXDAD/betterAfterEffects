//! Effects that need no more of a shape or text than its own pixels: the
//! render graph draws them there instead of on the whole composition
//! ([`Effect::ink_output`]).

use std::sync::Arc;

use bae_model::{EffectDef, PrimPath, Time};
use bae_render::effect::{LayerDependency, MaskSelect};
use bae_render::{Effect, EffectParams, EncodeContext, GpuImage, IRect, RenderEffect, RenderError};

use crate::effects::color::levels;
use crate::params::Params;

/// Effects that leave transparent pixels transparent and read no further than
/// their margins (or the whole picture, for its colours only). The ones that
/// blur or move the picture say so themselves
/// ([`Effect::filters_transformed_vectors`]). `tests/ink.rs` checks each.
const FROM_INK: &[&str] = &[
    // Blur & Sharpen
    "ADBE Bilateral",
    "ADBE Reduce Interlace Flicker",
    "ADBE Sharpen",
    "ADBE Smart Blur",
    // Channel
    "ADBE Arithmetic",
    "ADBE Invert",
    "ADBE Minimax",
    "ADBE Remove Color Matting",
    "ADBE Shift Channels",
    // Color Correction
    "ADBE Black&White",
    "ADBE Brightness & Contrast 2",
    "ADBE Broadcast Colors",
    "ADBE CHANNEL MIXER",
    "ADBE Change Color",
    "ADBE Change To Color",
    "ADBE Color Balance (HLS)",
    "ADBE Color Balance 2",
    "ADBE CurvesCustom",
    "ADBE DigitalVideoLimiter",
    "ADBE Easy Levels2",
    "ADBE Exposure2",
    "ADBE Gamma/Pedestal/Gain2",
    "ADBE HUE SATURATION",
    "ADBE Leave Color",
    "ADBE Lumetri",
    "ADBE OCIO CDL Transform",
    "ADBE OCIO Color Space Transform",
    "ADBE OCIO Display Transform",
    "ADBE OCIO FILE Transform",
    "ADBE OCIO Look Transform",
    "ADBE PhotoFilterPS",
    "ADBE Pro Levels2",
    "ADBE SelectiveColor",
    "ADBE Tint",
    "ADBE Tritone",
    "ADBE Vibrance",
    "CC Color Offset",
    "CC Toner",
    // Generate
    "ADBE 4ColorGradient",
    "ADBE Ramp",
    "CC Light Sweep",
    // Keying
    "ADBE Color Range",
    "ADBE Extract",
    "ADBE Spill2",
    "ADBE Unmult",
    // Matte
    "ADBE Simple Choker",
    // Noise & Grain
    "ADBE AIF Perlin Noise 3D",
    "ADBE Fractal Noise",
    "ADBE Noise HLS Auto2",
    "ADBE Noise HLS2",
    "ADBE Noise2",
    "ADBE PS Median",
    // Perspective
    "ADBE Bevel Alpha",
    "ADBE Bevel Edges",
    // Stylize
    "ADBE Cartoonify",
    "ADBE Color Emboss",
    "ADBE Emboss",
    "ADBE Find Edges",
    "ADBE Posterize",
    "ADBE Roughen Edges",
    "ADBE Threshold2",
    "CC Burn Film",
    "CC Threshold",
    "CC Threshold RGB",
    "CS Vignette",
    // Transition
    "ADBE Block Dissolve",
    "ADBE IRIS_WIPE",
    "ADBE Linear Wipe",
    "ADBE Radial Wipe",
    "ADBE Venetian Blinds",
    "CC Grid Wipe",
    "CC Jaws",
    "CC Light Wipe",
    "CS LineSweep",
    // Utility
    "ADBE Apply Color LUT2",
    "ADBE Cineon Converter2",
    "CC Overbrights",
];

pub(crate) fn draws_from_ink(match_name: &str) -> bool {
    FROM_INK.contains(&match_name)
}

/// Whether transparent pixels stay so with the controls at `params`.
fn keeps_transparency(def: &EffectDef, params: &EffectParams<'_>) -> bool {
    let p = Params::new(def, params);
    match def.match_name.as_str() {
        "ADBE Easy Levels2" => levels::at(&p)[4] == levels::DEFAULT,
        "ADBE Pro Levels2" => [32, 33, 34, 35, 36].map(|id| p.f(id)) == levels::DEFAULT,
        // The channel is Alpha.
        "ADBE Invert" => p.popup(1) != 16,
        "CC Threshold" => p.popup(2) != 4,
        _ => true,
    }
}

/// An effect of [`FROM_INK`].
pub(crate) struct FromInk(pub(crate) Arc<dyn Effect>);

impl Effect for FromInk {
    fn ink_output(&self, params: &EffectParams<'_>, ink: IRect) -> Option<IRect> {
        keeps_transparency(self.0.def(), params).then(|| self.0.output_bounds(params, ink))
    }

    fn filters_transformed_vectors(&self, instance: &RenderEffect) -> bool {
        self.0.filters_transformed_vectors(instance)
    }

    fn repeats_edges(&self, instance: &RenderEffect) -> bool {
        self.0.repeats_edges(instance)
    }

    fn scene_lights(&self, p: &EffectParams<'_>) -> bool {
        self.0.scene_lights(p)
    }

    fn def(&self) -> &EffectDef {
        self.0.def()
    }

    fn renders_pixels(&self) -> bool {
        self.0.renders_pixels()
    }

    fn resolve_alias(&self, instance: &RenderEffect) -> Option<(Arc<dyn Effect>, RenderEffect)> {
        self.0.resolve_alias(instance)
    }

    fn output_bounds(&self, params: &EffectParams<'_>, input: IRect) -> IRect {
        self.0.output_bounds(params, input)
    }

    fn input_roi(&self, params: &EffectParams<'_>, output_roi: IRect) -> IRect {
        self.0.input_roi(params, output_roi)
    }

    fn required_input(&self, params: &EffectParams<'_>, output: IRect, available: IRect) -> IRect {
        self.0.required_input(params, output, available)
    }

    fn uses_scene(&self, p: &EffectParams<'_>) -> bool {
        self.0.uses_scene(p)
    }

    fn uses_comp_layers(&self) -> bool {
        self.0.uses_comp_layers()
    }

    fn uses_layer_trees(&self) -> bool {
        self.0.uses_layer_trees()
    }

    fn parameter_times(&self, p: &EffectParams<'_>) -> Vec<Time> {
        self.0.parameter_times(p)
    }

    fn parameter_keys(&self) -> bool {
        self.0.parameter_keys()
    }
    fn parameter_ids(&self) -> &'static [u32] {
        self.0.parameter_ids()
    }
    fn integrated_parameters(&self) -> &'static [u32] {
        self.0.integrated_parameters()
    }
    fn feedback_source(&self, p: &EffectParams<'_>, stack: &[RenderEffect]) -> Option<PrimPath> {
        self.0.feedback_source(p, stack)
    }

    fn full_surface(&self) -> bool {
        self.0.full_surface()
    }

    fn varies_with_time(&self, params: &EffectParams<'_>) -> bool {
        self.0.varies_with_time(params)
    }

    fn layer_dependencies(&self, params: &EffectParams<'_>) -> Vec<LayerDependency> {
        self.0.layer_dependencies(params)
    }

    fn accepts_aligned_layer_roi(&self) -> bool {
        self.0.accepts_aligned_layer_roi()
    }

    fn mask_dependencies(&self, params: &EffectParams<'_>) -> Vec<MaskSelect> {
        self.0.mask_dependencies(params)
    }

    fn path_dependencies(&self, params: &EffectParams<'_>) -> Option<MaskSelect> {
        self.0.path_dependencies(params)
    }

    fn premultiplies_input(&self, params: &EffectParams<'_>, input: &GpuImage) -> bool {
        self.0.premultiplies_input(params, input)
    }

    fn parameter_sample_times(&self, params: &EffectParams<'_>) -> Vec<Time> {
        self.0.parameter_sample_times(params)
    }

    fn prepare(&self) {
        self.0.prepare();
    }

    fn may_wait(&self) -> bool {
        self.0.may_wait()
    }

    fn render(
        &self,
        ctx: &mut EncodeContext<'_>,
        params: &EffectParams<'_>,
        input: &GpuImage,
        output_roi: IRect,
    ) -> Result<GpuImage, RenderError> {
        self.0.render(ctx, params, input, output_roi)
    }
}
