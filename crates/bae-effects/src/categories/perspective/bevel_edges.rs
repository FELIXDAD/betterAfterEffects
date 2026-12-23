//! AE's Bevel Edges (`ADBE Bevel Edges`), measured from AE 26.2.1: a border
//! along the rectangle that the layer's pixels fill (transparent ones around
//! them do not count), Edge Thickness of its shorter side wide. Each side is
//! as much lighter or darker as it faces the light, evenly to its inner end,
//! then tinted with the light's colour.
use crate::{
    Builtin, EffectTarget, TargetEffect, catalog::DefBuilder, effects::sampled::Shader, gpu,
    params::Params, rust_builtin,
};
use bae_gpu::wgpu;
use bae_model::{EffectDef, ParamKind, Value};
use bae_render::{Effect, EffectParams, EncodeContext, GpuImage, IRect, RenderError};
use std::sync::Arc;

static SHADER: Shader = Shader {
    label: "bae.effects.perspective.bevel_edges",
    source: &[
        bae_gpu::wgsl!("../../effects/sampled.wgsl"),
        bae_gpu::wgsl!("bevel_edges.wgsl"),
    ],
};

pub(super) fn prewarm(rt: &gpu::Runtime, format: wgpu::TextureFormat) -> Result<(), RenderError> {
    for entry in ["tiles", "rectangle", "main"] {
        SHADER.kernel_at(rt, format, entry)?;
    }
    Ok(())
}

struct BevelEdges(EffectDef);

impl Effect for BevelEdges {
    fn def(&self) -> &EffectDef {
        &self.0
    }
    /// Where the layer's pixels end decides where the border is.
    fn input_roi(&self, _: &EffectParams<'_>, roi: IRect) -> IRect {
        if roi.is_empty() {
            roi
        } else {
            IRect::new(i32::MIN / 2, i32::MIN / 2, i32::MAX / 2, i32::MAX / 2)
        }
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

impl TargetEffect for BevelEdges {
    fn encode(
        &self,
        target: &mut dyn EffectTarget,
        p: &EffectParams<'_>,
        input: &GpuImage,
        roi: IRect,
    ) -> Result<GpuImage, RenderError> {
        let v = Params::new(&self.0, p);
        if roi.is_empty() || v.f(1) <= 0. {
            return Ok(input.clone());
        }
        let mut pass = |entry, aux: Option<&GpuImage>, roi| {
            SHADER.dispatch_at(entry, target, v, roi, input, [aux], [0, 0], |_, _| {})
        };
        let tiles = pass("tiles", None, IRect::from_size(128, 128))?;
        let rectangle = pass("rectangle", Some(&tiles), IRect::from_size(8, 8))?;
        SHADER.dispatch_last(target, v, roi, input, [Some(&rectangle)], [0, 0])
    }
}

pub(super) fn builtin() -> Builtin {
    let mut b = DefBuilder::new("ADBE Bevel Edges", "Bevel Edges", "Perspective").slider(
        1,
        "Edge Thickness",
        "边缘厚度",
        0.099991,
        [0.0, 0.5],
        [0.0, 0.5],
        2,
        "none",
    );
    b.push(
        2,
        "Light Angle",
        "灯光角度",
        ParamKind::Angle,
        Some(Value::Float(-60.0)),
    );
    b.push(
        3,
        "Light Color",
        "灯光颜色",
        ParamKind::Color,
        Some(Value::Color([1.0; 4])),
    );
    let (def, labels) = b
        .slider(
            4,
            "Light Intensity",
            "灯光强度",
            0.399994,
            [0.0, 1.0],
            [0.0, 1.0],
            2,
            "none",
        )
        .build();
    rust_builtin(
        (Arc::new(BevelEdges(def)), labels),
        "bevel-edges",
        "边缘斜面",
        &["斜面", "倒角"],
    )
}
