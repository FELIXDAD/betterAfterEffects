use crate::categories::simulation::glue;
use crate::{Builtin, EffectTarget, Registry, TargetEffect, catalog::DefBuilder, rust_builtin};
use crate::{effects::image_grid, params::Params};
use bae_model::{EffectDef, ParamKind, Time, Value};
use bae_render::RenderError;
use bae_render::{Effect, EffectParams, EncodeContext, GpuImage, IRect};
use std::sync::Arc;

fn layer(p: Params<'_>, roi: IRect) -> IRect {
    roi.union(&image_grid::layer_rect(p.p))
}

pub(super) fn register(registry: &mut Registry) {
    // (The particles' engine, which it draws with, has its own warm-up.)
    registry.native(|_, _| Ok(()), [cc_glue_gun()]);
}

fn cc_glue_gun() -> Builtin {
    let mut b = DefBuilder::new("CC Glue Gun", "CC Glue Gun", "Generate");
    b.push(
        1,
        "Brush Position",
        "Brush Position",
        ParamKind::Point,
        Some(Value::Vec2([320.0, 180.0])),
    );
    b = b.slider(
        2,
        "Stroke Width",
        "Stroke Width",
        4.0,
        [0.0, 1024.0],
        [0.0, 1024.0],
        2,
        "none",
    );
    b = b.slider(
        3,
        "Density",
        "Density",
        25.0,
        [0.0, 200.0],
        [0.0, 200.0],
        2,
        "none",
    );
    b = b.slider(
        4,
        "Time Span (sec)",
        "Time Span (sec)",
        0.0,
        [0.0, 3000.0],
        [0.0, 3000.0],
        2,
        "none",
    );
    b = b.slider(
        5,
        "Reflection",
        "Reflection",
        100.0,
        [0.0, 200.0],
        [0.0, 200.0],
        2,
        "none",
    );
    b = b.slider(
        6,
        "Strength",
        "Strength",
        100.0,
        [0.0, 100.0],
        [0.0, 100.0],
        2,
        "percent",
    );
    b.push(7, "Style", "Style", ParamKind::GroupStart, None);
    b = b.popup(8, "Paint Style", "Paint Style", 1, &["Plain", "Wobbly"]);
    b = b.slider(
        9,
        "Wobble Width",
        "Wobble Width",
        2.5,
        [0.0, 1024.0],
        [0.0, 1024.0],
        2,
        "none",
    );
    b = b.slider(
        10,
        "Wobble Height",
        "Wobble Height",
        2.5,
        [0.0, 1024.0],
        [0.0, 1024.0],
        2,
        "none",
    );
    b = b.slider(
        11,
        "Wobble Speed",
        "Wobble Speed",
        100.0,
        [0.0, 30000.0],
        [0.0, 30000.0],
        2,
        "none",
    );
    b.push(12, "", "", ParamKind::GroupEnd, None);
    b.push(13, "Light", "Light", ParamKind::GroupStart, None);
    b = b.popup(28, "Using", "Using", 1, &["Effect Light", "AE Lights"]);
    b = b.slider(
        14,
        "Light Intensity",
        "Light Intensity",
        100.0,
        [0.0, 1000.0],
        [0.0, 1000.0],
        2,
        "none",
    );
    b.push(
        15,
        "Light Color",
        "Light Color",
        ParamKind::Color,
        Some(Value::Color([1.0, 1.0, 1.0, 1.0])),
    );
    b = b.popup(
        16,
        "Light Type",
        "Light Type",
        1,
        &["Distant Light", "Point Light"],
    );
    b = b.slider(
        17,
        "Light Height",
        "Light Height",
        65.0,
        [-100.0, 100.0],
        [-100.0, 100.0],
        2,
        "pixels",
    );
    b.push(
        18,
        "Light Position",
        "Light Position",
        ParamKind::Point,
        Some(Value::Vec2([160.0, 90.0])),
    );
    b.push(
        19,
        "Light Direction",
        "Light Direction",
        ParamKind::Angle,
        Some(Value::Float(-45.0)),
    );
    b.push(20, "", "", ParamKind::GroupEnd, None);
    b.push(21, "Shading", "Shading", ParamKind::GroupStart, None);
    b = b.slider(
        22,
        "Ambient",
        "Ambient",
        100.0,
        [0.0, 200.0],
        [0.0, 200.0],
        2,
        "none",
    );
    b = b.slider(
        23,
        "Diffuse",
        "Diffuse",
        25.0,
        [0.0, 100.0],
        [0.0, 100.0],
        2,
        "none",
    );
    b = b.slider(
        24,
        "Specular",
        "Specular",
        100.0,
        [0.0, 100.0],
        [0.0, 100.0],
        2,
        "none",
    );
    b = b.slider(
        25,
        "Roughness",
        "Roughness",
        0.024994,
        [0.000992, 0.5],
        [0.000992, 0.5],
        4,
        "none",
    );
    b = b.slider(
        26,
        "Metal",
        "Metal",
        100.0,
        [0.0, 100.0],
        [0.0, 100.0],
        2,
        "none",
    );
    b.push(27, "", "", ParamKind::GroupEnd, None);
    let (def, labels) = b.reference_points().build();
    rust_builtin(
        (Arc::new(GlueGun(def)), labels),
        "cc-glue-gun",
        "CC Glue Gun",
        &["CC Glue Gun", "生成"],
    )
}

struct GlueGun(EffectDef);

impl Effect for GlueGun {
    /// It reads the time itself.
    fn varies_with_time(&self, _params: &bae_render::EffectParams<'_>) -> bool {
        true
    }

    fn def(&self) -> &EffectDef {
        &self.0
    }

    fn input_roi(&self, p: &EffectParams<'_>, roi: IRect) -> IRect {
        if roi.is_empty() {
            return roi;
        }
        layer(Params::new(&self.0, p), roi)
    }

    /// AE Lights: comp lights shade the stroke (and key the frame cache).
    fn uses_scene(&self, p: &EffectParams<'_>) -> bool {
        self.scene_lights(p)
    }

    fn scene_lights(&self, p: &EffectParams<'_>) -> bool {
        Params::new(&self.0, p).popup(28) == 2
    }

    /// Brush Position, at every frame so far.
    fn parameter_ids(&self) -> &'static [u32] {
        &[1]
    }

    fn parameter_times(&self, p: &EffectParams<'_>) -> Vec<Time> {
        glue::times(p, Params::new(&self.0, p).f(4))
    }

    fn render(
        &self,
        ctx: &mut EncodeContext<'_>,
        p: &EffectParams<'_>,
        input: &GpuImage,
        roi: IRect,
    ) -> Result<GpuImage, RenderError> {
        self.encode(ctx, p, input, roi)
    }
}

impl TargetEffect for GlueGun {
    fn encode(
        &self,
        target: &mut dyn EffectTarget,
        p: &EffectParams<'_>,
        input: &GpuImage,
        roi: IRect,
    ) -> Result<GpuImage, RenderError> {
        if roi.is_empty() {
            return Ok(input.clone());
        }
        glue::render(&self.0, target, p, input, roi)
    }
}
