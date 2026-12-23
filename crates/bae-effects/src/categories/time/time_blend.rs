use crate::{
    Builtin, EffectTarget, Registry, TargetEffect, catalog::DefBuilder, effects::sampled::Shader,
    gpu, params::Params, rust_builtin,
};
use bae_gpu::wgpu;
use bae_model::EffectDef;
use bae_render::{Effect, EffectParams, EncodeContext, GpuImage, IRect, RenderError};
use std::sync::Arc;

static BLEND: Shader = Shader {
    label: "bae.effects.cc_time_blend",
    source: &[
        bae_gpu::wgsl!("../../effects/sampled.wgsl"),
        bae_gpu::wgsl!("time_blend.wgsl"),
    ],
};
pub(super) fn register(r: &mut Registry) {
    r.native(prewarm, [builtin(false), builtin(true)]);
}
fn prewarm(rt: &gpu::Runtime, f: wgpu::TextureFormat) -> Result<(), RenderError> {
    BLEND.kernel(rt, f)?;
    Ok(())
}
const TRANSFER: [&str; 18] = [
    "Blend",
    "Composite Over",
    "Composite Under",
    "Screen",
    "Add",
    "Soft Light",
    "Hard Light",
    "Lighten",
    "Darken",
    "Multiply",
    "Difference",
    "Color",
    "Overlay",
    "Luminosity",
    "(-",
    "Blend - Classic",
    "Composite Over - Classic",
    "Composite Under - Classic",
];

/// CC Time Blend. In AE 26.2.1 no frame has any of the ones before it, saved one by one
/// or through the render queue: each starts from what Clear To says. So only Blend on
/// nothing changes the layer.
struct TimeBlend {
    def: EffectDef,
    paired: bool,
}
fn builtin(paired: bool) -> Builtin {
    let (id, slug) = if paired {
        ("CC Time Blend FX", "cc-time-blend-fx")
    } else {
        ("CC Time Blend", "cc-time-blend")
    };
    let shift = u32::from(paired);
    let mut b = DefBuilder::new(id, id, "Obsolete");
    if paired {
        b = b.popup(1, "Instance", "Instance", 1, &["Copy", "Paste"]);
    }
    let (def, names) = b
        .popup(1 + shift, "Transfer", "Transfer", 1, &TRANSFER)
        .slider(
            2 + shift,
            "Accumulation",
            "Accumulation",
            0.75,
            [0., 1.],
            [0., 1.],
            3,
            "none",
        )
        .popup(
            3 + shift,
            "Clear To",
            "Clear To",
            1,
            &["Transparent", "Current Frame"],
        )
        .build();
    rust_builtin(
        (Arc::new(TimeBlend { def, paired }), names),
        slug,
        id,
        &["feedback", "echo", "时间混合", "残影"],
    )
}
impl Effect for TimeBlend {
    fn def(&self) -> &EffectDef {
        &self.def
    }
    fn render(
        &self,
        t: &mut EncodeContext<'_>,
        p: &EffectParams<'_>,
        input: &GpuImage,
        roi: IRect,
    ) -> Result<GpuImage, RenderError> {
        self.encode(t, p, input, roi)
    }
}
impl TargetEffect for TimeBlend {
    fn encode(
        &self,
        t: &mut dyn EffectTarget,
        p: &EffectParams<'_>,
        input: &GpuImage,
        roi: IRect,
    ) -> Result<GpuImage, RenderError> {
        let v = Params::new(&self.def, p);
        let shift = u32::from(self.paired);
        let copy = self.paired && v.popup(1) == 1;
        // Blend and Blend - Classic.
        let blends = matches!(v.popup(1 + shift), 1 | 16);
        if roi.is_empty() || copy || !blends || v.popup(3 + shift) == 2 {
            return Ok(input.clone());
        }
        BLEND.dispatch_last(t, v, roi, input, [], [shift, 0])
    }
}
