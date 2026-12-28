//! BAE animation evaluation (workstream 03, ARCHITECTURE §5).
//!
//! Given a [`Stage`] and a time, compute the final state of every layer of a comp,
//! matching After Effects' numbers:
//!
//! - [`evaluate_comp`] → [`EvaluatedComp`]: one comp at one comp time, flattened —
//!   world matrices, opacity, visibility, source times, masks, effect parameters,
//!   shape contents, cameras and lights. The renderer (04) only reads this.
//! - [`evaluate_attribute`] → [`Value`]: one attribute of any prim (UI, agents).
//! - [`Evaluator`]: the same with compiled comps cached between frames; feed it every
//!   [`StageEvent`](bae_model::StageEvent) through [`Evaluator::invalidate`].
//! - [`Curve`]: keyframe interpolation on its own (linear, Bezier speed/influence,
//!   hold, spatial Bezier with arc-length timing, roving keyframes).
//!
//! **Time bases.** `evaluate_comp` takes comp time. Keyframes of a layer and of the
//! prims below it are in layer time (`docs/spec/data-model.md` §10); the conversion
//! (start time, stretch) is done here, see [`time`].
//!
//! Spec references (`AE-ANI-nnn`) point to `docs/spec/ae/transform-keyframes-expressions.md`.
//! This crate has no GPU, window or platform dependencies.

mod bezier;
mod bounds;
pub mod camera_points;
mod curve;
pub mod edit;
mod effect_params;
mod error;
mod eval;
mod evaluated;
mod expr;
mod kept_camera;
pub mod puppet;
mod reads;
mod rename;
mod samples;
pub mod schema;
pub mod text_select;
pub mod time;
mod transform;
pub mod wiggle;

pub use bae_model::{Stage, Time, Value};
pub use bounds::{SourceBounds, SourceRect, SourceText, layer_source_rect, set_source_bounds};
pub use curve::{Curve, CurveKind, progress};
pub use effect_params::{
    EffectParams, curve_of, keyed_value, meet_effect, set_effect_params, value_range,
};
pub use error::EvalError;
pub use eval::{
    AttrOverride, Evaluator, MAX_NESTING, OnlySeen, assumed_end, layer_timing, shown_end,
};
pub use evaluated::{
    AssetInfo, AttrError, Attrs, CameraState, DataRef, EvaluatedComp, EvaluatedEffect,
    EvaluatedLayer, EvaluatedMask, EvaluatedPrim, FrameBlending, GeometryState, Iris, LayerQuality,
    LayerSource, LayerSwitches, LightFalloff, LightState, LightType, MaskMotionBlur, MaterialState,
    MeshState, OuterLayer, Pace, ReadPrecomp, TextAnchor, TextPathOptions, TrackMatte, Transition,
};
pub use expr::prewarm as prewarm_expressions;
pub use expr::rewrite::{ExpressionToken, expression_tokens};
#[doc(hidden)]
pub use expr::{
    count_expressions, expression_compiles, expression_counts, expression_refusal,
    set_compiled_expressions,
};
pub use kept_camera::kept_camera;
pub use reads::{ExprRead, FrameReads, ReadKind, reads_touched};
pub use rename::{fix_expressions, follow_renames};
pub use samples::{
    ImageSamples, LayerPixels, SAMPLE_ROUNDS, SampleKey, SampleRequests, SampleSource,
};
pub use time::{LayerTiming, MotionBlur};
pub use transform::{AutoOrientRotation, Transform, default_camera, look_along, turn_angle};

/// Re-exported so consumers use the same `glam` as the matrices in [`EvaluatedLayer`].
pub use glam;

use bae_model::PrimPath;

/// Parse an editor draft using the expression compiler, without executing it.
pub fn expression_syntax_error(source: &str) -> Option<String> {
    expr::rewrite::rewrite(source).err().map(|e| e.to_string())
}

/// Evaluate `comp` at comp time `time`.
///
/// Compiles the comp from scratch; use an [`Evaluator`] to reuse the compiled form
/// across frames.
pub fn evaluate_comp(
    stage: &Stage,
    comp: &PrimPath,
    time: Time,
) -> Result<EvaluatedComp, EvalError> {
    Evaluator::new().evaluate_comp(stage, comp, time)
}

/// Evaluate one attribute of `prim` at `time` (the time of the comp containing the
/// prim; converted to layer time for layers and the prims below them).
pub fn evaluate_attribute(
    stage: &Stage,
    prim: &PrimPath,
    attr: &str,
    time: Time,
) -> Result<Value, EvalError> {
    Evaluator::new().evaluate_attribute(stage, prim, attr, time)
}

/// AE's camera zoom for a comp `comp_width` pixels of `pixel_aspect` wide
/// (the default camera, a new camera layer): a 50 mm lens on 36 mm film
/// across the width in square pixels, `width · aspect · 50 / 36` (AE-CMP-403).
pub fn default_camera_zoom(comp_width: u32, pixel_aspect: f64) -> f64 {
    f64::from(comp_width) * pixel_aspect * 50.0 / 36.0
}
