use crate::{
    Builtin, EffectTarget, Registry, TargetEffect, blur,
    catalog::DefBuilder,
    common,
    effects::sampled::{Sampled, Shader, unchanged},
    gpu, rust_builtin,
    target::InFormat,
};
use crate::{
    effects::{image_grid, layer_input},
    params::Params,
};
use bae_gpu::wgpu;
use bae_model::{EffectDef, ParamKind, Value};
use bae_render::{
    Effect, EffectParams, EncodeContext, GpuImage, IRect, RenderError, effect::LayerDependency,
};
use std::sync::Arc;

fn layer(p: Params<'_>, roi: IRect) -> IRect {
    roi.union(&image_grid::layer_rect(p.p))
}

static GLASS_WIPE: Shader = Shader {
    label: "bae.effects.transition.glass_wipe",
    source: &[
        bae_gpu::wgsl!("../../effects/sampled.wgsl"),
        bae_gpu::wgsl!("sampling.wgsl"),
        bae_gpu::wgsl!("glass_wipe.wgsl"),
    ],
};

static TWISTER: Shader = Shader {
    label: "bae.effects.transition.twister",
    source: &[
        bae_gpu::wgsl!("../../effects/sampled.wgsl"),
        bae_gpu::wgsl!("sampling.wgsl"),
        bae_gpu::wgsl!("twister.wgsl"),
    ],
};

static WARPOMATIC: Shader = Shader {
    label: "bae.effects.transition.warpomatic",
    source: &[
        bae_gpu::wgsl!("../../effects/sampled.wgsl"),
        bae_gpu::wgsl!("sampling.wgsl"),
        bae_gpu::wgsl!("warpomatic.wgsl"),
    ],
};

pub(super) fn register(registry: &mut Registry) {
    registry.native(prewarm, [cc_glass_wipe(), cc_twister(), cc_warpomatic()]);
}

/// Of CC Glass Wipe's border: it is seen by its slopes, and half floats have too few
/// steps for those.
const HEIGHT: wgpu::TextureFormat = wgpu::TextureFormat::R32Float;

fn prewarm(rt: &gpu::Runtime, format: wgpu::TextureFormat) -> Result<(), RenderError> {
    for shader in [&GLASS_WIPE, &TWISTER, &WARPOMATIC] {
        shader.kernel(rt, format)?;
    }
    GLASS_WIPE.kernel(rt, HEIGHT)?;
    blur::prewarm(rt, HEIGHT)
}

fn cc_glass_wipe() -> Builtin {
    let mut b = DefBuilder::new("CC Glass Wipe", "CC Glass Wipe", "Transition");
    b = b.slider(
        1,
        "Completion",
        "Completion",
        0.0,
        [0.0, 100.0],
        [0.0, 100.0],
        2,
        "percent",
    );
    b = b
        .layer(2, "Layer to Reveal", "Layer to Reveal")
        .layer_stage(2);
    b = b
        .layer(3, "Gradient Layer", "Gradient Layer")
        .layer_stage(3);
    b = b.slider(
        4,
        "Softness",
        "Softness",
        10.0,
        [5.0, 100.0],
        [5.0, 100.0],
        2,
        "percent",
    );
    b = b.slider(
        5,
        "Displacement Amount",
        "Displacement Amount",
        25.0,
        [0.0, 500.0],
        [0.0, 500.0],
        2,
        "none",
    );
    let (def, labels) = b.reference_points().build();
    rust_builtin(
        (
            Arc::new(Staged(
                glass,
                Sampled {
                    lights: None,
                    def,
                    shader: &GLASS_WIPE,
                    mode: 0,
                    inputs: &[(2, true), (3, true)],
                    read: layer,
                    bounds: unchanged,
                },
            )),
            labels,
        ),
        "cc-glass-wipe",
        "CC Glass Wipe",
        &["CC Glass Wipe", "过渡"],
    )
}

fn cc_twister() -> Builtin {
    let mut b = DefBuilder::new("CC Twister", "CC Twister", "Transition");
    b = b.slider(
        2,
        "Completion",
        "Completion",
        0.0,
        [0.0, 1.0],
        [0.0, 1.0],
        2,
        "percent",
    );
    b = b.layer(1, "Backside", "Backside").layer_stage(1);
    b = b.checkbox(3, "Shading", "Shading", true);
    b.push(
        4,
        "Center",
        "Center",
        ParamKind::Point,
        Some(Value::Vec2([320.0, 180.0])),
    );
    b.push(
        5,
        "Axis",
        "Axis",
        ParamKind::Angle,
        Some(Value::Float(-120.0)),
    );
    let (def, labels) = b.reference_points().build();
    rust_builtin(
        (
            Arc::new(Sampled {
                lights: None,
                def,
                shader: &TWISTER,
                mode: 1,
                inputs: &[(1, true)],
                read: layer,
                bounds: unchanged,
            }),
            labels,
        ),
        "cc-twister",
        "CC Twister",
        &["CC Twister", "过渡"],
    )
}

fn cc_warpomatic() -> Builtin {
    let mut b = DefBuilder::new("CC WarpoMatic", "CC WarpoMatic", "Transition");
    b = b.slider(
        1,
        "Completion",
        "Completion",
        0.0,
        [0.0, 100.0],
        [0.0, 100.0],
        2,
        "none",
    );
    b = b
        .layer(2, "Layer to Reveal", "Layer to Reveal")
        .layer_stage(2);
    b = b.popup(
        3,
        "Reactor",
        "Reactor",
        1,
        &[
            "Brightness",
            "Contrast Differences",
            "Brightness Differences",
            "Local Differences",
        ],
    );
    b = b.slider(
        4,
        "Smoothness",
        "Smoothness",
        50.0,
        [5.0, 250.0],
        [5.0, 250.0],
        2,
        "percent",
    );
    b = b.slider(
        5,
        "Warp Amount",
        "Warp Amount",
        25.0,
        [-1000.0, 1000.0],
        [-1000.0, 1000.0],
        2,
        "none",
    );
    b = b.popup(
        6,
        "Warp Direction",
        "Warp Direction",
        1,
        &["Joint", "Opposing", "Twisting"],
    );
    b = b.slider(
        7,
        "Blend Span",
        "Blend Span",
        75.0,
        [1.0, 100.0],
        [1.0, 100.0],
        2,
        "percent",
    );
    let (def, labels) = b.reference_points().build();
    rust_builtin(
        (
            Arc::new(Staged(
                warp,
                Sampled {
                    lights: None,
                    def,
                    shader: &WARPOMATIC,
                    mode: 2,
                    inputs: &[(2, true)],
                    read: layer,
                    bounds: unchanged,
                },
            )),
            labels,
        ),
        "cc-warpomatic",
        "CC WarpoMatic",
        &["CC WarpoMatic", "过渡"],
    )
}

type Draw = fn(
    &Sampled,
    &mut dyn EffectTarget,
    &EffectParams<'_>,
    &GpuImage,
    IRect,
) -> Result<GpuImage, RenderError>;

/// A wipe that first prepares images for its shader.
struct Staged(Draw, Sampled);

impl Effect for Staged {
    fn def(&self) -> &EffectDef {
        self.1.def()
    }
    fn input_roi(&self, p: &EffectParams<'_>, roi: IRect) -> IRect {
        self.1.input_roi(p, roi)
    }
    fn layer_dependencies(&self, p: &EffectParams<'_>) -> Vec<LayerDependency> {
        self.1.layer_dependencies(p)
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

impl TargetEffect for Staged {
    fn encode(
        &self,
        target: &mut dyn EffectTarget,
        p: &EffectParams<'_>,
        input: &GpuImage,
        roi: IRect,
    ) -> Result<GpuImage, RenderError> {
        match roi.is_empty() {
            true => Ok(input.clone()),
            false => (self.0)(&self.1, target, p, input, roi),
        }
    }
}

/// The layer in parameter `id`, or the effect's own.
fn other(
    target: &dyn EffectTarget,
    p: &EffectParams<'_>,
    input: &GpuImage,
    id: u32,
) -> Option<GpuImage> {
    layer_input::dependency(p, id, true)
        .and_then(|dep| target.effect_layer(&dep).cloned())
        .or_else(|| (p.layer_bounds.is_empty() && p.value(id).is_none()).then(|| input.clone()))
}

/// CC WarpoMatic also gets both layers blurred by Smoothness, for the slopes of
/// their brightness to be found in one pass.
fn warp(
    s: &Sampled,
    target: &mut dyn EffectTarget,
    p: &EffectParams<'_>,
    input: &GpuImage,
    roi: IRect,
) -> Result<GpuImage, RenderError> {
    let v = Params::new(&s.def, p);
    let second = other(target, p, input, 2);
    // A Gaussian of 3/8 of it, as CC's surfaces have; the shader finds slopes over
    // a part of that, which softens them by the rest.
    let sigma = v.f(4) * p.scale * 0.375;
    let far = (0.5 * sigma).round().max(1.0);
    // (In pixels of the layer.)
    let radius = 2.0 * (sigma * sigma - far * far / 3.0).max(0.0).sqrt() / p.scale;
    let own = common::blurred(target, input, radius)?;
    let soft = second
        .as_ref()
        .map(|image| common::blurred(target, image, radius))
        .transpose()?;
    let aux = [second.as_ref(), Some(&own), soft.as_ref()];
    s.shader
        .dispatch_last(target, v, roi, input, aux, [s.mode, far as u32])
}

/// CC Glass Wipe's border is cut first, then softened.
fn glass(
    s: &Sampled,
    target: &mut dyn EffectTarget,
    p: &EffectParams<'_>,
    input: &GpuImage,
    roi: IRect,
) -> Result<GpuImage, RenderError> {
    let v = Params::new(&s.def, p);
    let second = other(target, p, input, 2);
    if !(v.f(1) > 0.0 && v.f(1) < 100.0) {
        return s
            .shader
            .dispatch_last(target, v, roi, input, [second.as_ref()], [s.mode, 0]);
    }
    let gradient = other(target, p, input, 3);
    let softness = v.f(4) * p.scale;
    // The edge pixels go on outside the layer, for both boxes.
    let all = layer(v, roi).inflate((0.75 * softness).ceil() as i32 + 1);
    let soft = {
        let target = &mut InFormat(target, HEIGHT);
        let hard = s
            .shader
            .dispatch(target, v, all, input, [gradient.as_ref()], [s.mode, 1])?;
        let mut soft = hard.clone();
        let [width, height] = hard.texel_size();
        let rect = IRect::from_size(width, height);
        (soft.rect, soft.pixel_scale) = (rect, 1.);
        for share in [1.0, 0.75] {
            let plan = blur::plan_box(rect, [share * softness; 2], 1, blur::Edge::Repeat, rect);
            soft = plan.encode(target, &soft)?;
        }
        (soft.rect, soft.pixel_scale) = (hard.rect, hard.pixel_scale);
        soft
    };
    let aux = [second.as_ref(), Some(&soft)];
    s.shader
        .dispatch_last(target, v, roi, input, aux, [s.mode, 2])
}
