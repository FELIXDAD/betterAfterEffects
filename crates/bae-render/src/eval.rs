//! Comp evaluation: from the project to a [`RenderComp`].
//!
//! The real evaluator is workstream 03 (`bae-anim`: AE easing, spatial Beziers,
//! expressions, time remapping, motion blur samples). Until it lands,
//! [`MockEvaluator`] reads a [`Stage`] directly, following the prim schema v1
//! conventions (`docs/spec/data-model.md` §10):
//!
//! * layers are the children of `<comp>/layers`, first child on top (direct
//!   `Layer` children of the comp are accepted too);
//! * layer keyframes are in layer time: `layer time = (t − start_time) × 100 / stretch`;
//! * `source` points at an `Asset` (solid: `solid_color`, `width`, `height`;
//!   footage: `file:*`) or at a `Comp` (pre-comp, evaluated at layer time);
//! * `transform:*` in AE units (pixels, percent, degrees), `parent` chains;
//! * `in_point` ≤ t < `out_point` (none = comp duration), `enabled`, `solo`,
//!   `guide`, `blend_mode`, `track_matte` + `track_matte_layer` (none = layer above),
//!   `preserve_transparency` (not in schema v1 yet; read when present);
//! * effects are `Effect` children (or children of `<layer>/effects`) with
//!   `param:NNNN` attributes; masks are `Mask` children (or under `<layer>/masks`).
//!
//! Simplifications (03 does these properly): keyframes interpolate linearly
//! (Bezier easing is treated as linear, hold is honoured), expressions are
//! ignored (static value / keyframes are used), no time remapping or motion blur.

use std::path::PathBuf;
use std::sync::Arc;

use bae_model::{
    AttrSpec, FrameRate, Interpolation, PrimPath, PrimType, PrimView, SoloGroup, Stage, StageEvent,
    Time, Value, schema,
};
use glam::{DAffine2, DVec2};

use crate::assets::AssetFiles;
use crate::blend::{BlendMode, MaskMode, TrackMatteMode};
use crate::error::RenderError;
use crate::graph::MAX_DEPTH;
use crate::input::{
    FootageRef, LayerContent, RenderComp, RenderEffect, RenderLayer, RenderMask, TrackMatte,
};
use crate::request::RenderPurpose;

/// Other frames of a comp for effects that read them, from an evaluator and
/// the stage ([`crate::Renderer::render_frame_with`]).
pub struct EvaluatorFrames<'a> {
    /// The stage.
    pub stage: &'a Stage,
    /// The evaluator.
    pub evaluator: &'a mut dyn CompEvaluator,
}

impl crate::graph::CompFrames for EvaluatorFrames<'_> {
    fn parameter_keys(&self, effect: &PrimPath, ids: &[u32]) -> Vec<crate::effect::ParameterKeys> {
        let Some(fx) = self.stage.prim(effect) else {
            return Vec::new();
        };
        let mut keys: Vec<_> = fx
            .attr_names()
            .into_iter()
            .filter_map(|name| {
                let id = bae_model::effect::param_id(name)?;
                let spec = fx.attr(name)?;
                // As bae-anim evaluates it: disabled or empty expressions
                // do nothing.
                let expression = spec
                    .expression
                    .as_ref()
                    .filter(|e| e.enabled && !e.source.trim().is_empty());
                let animated = spec.is_animated() || expression.is_some();
                ((ids.is_empty() || ids.contains(&id)) && animated).then(|| {
                    crate::effect::ParameterKeys {
                        id,
                        keys: spec
                            .keyframes
                            .iter()
                            .map(|(time, k)| crate::effect::ParameterKey {
                                time: *time,
                                keyframe: k.clone(),
                            })
                            .collect(),
                        spatial: bae_anim::schema::curve_kind(name, spec)
                            == bae_anim::CurveKind::Spatial,
                        expression: expression.map(|e| e.source.clone()),
                    }
                })
            })
            .collect();
        keys.sort_by_key(|k| k.id);
        keys
    }

    fn document(&self) -> u64 {
        self.stage.revision()
    }

    fn comp_facts(&self, comp: &PrimPath) -> Option<crate::effect::CompFacts> {
        let mut facts = comp_facts(self.stage, comp)?;
        facts.project = self.evaluator.project_file();
        Some(facts)
    }

    fn layer_properties(&self, layer: &PrimPath, time: Time) -> Vec<crate::effect::LayerProperty> {
        layer_properties(self.stage, layer, time)
    }

    fn ae_id(&self, layer: &PrimPath) -> Option<u32> {
        u32::try_from(self.stage.persistent_id(layer)).ok()
    }

    fn layer_facts(&self, layer: &PrimPath) -> Option<crate::effect::LayerFacts> {
        let mut facts = layer_facts(self.stage, layer)?;
        if let Some(source) = &mut facts.source
            && let Some(sound) = &mut source.sound
            && let Some(item) = self.stage.prim(&source.path)
        {
            sound.file = self.evaluator.footage_file(&item);
        }
        Some(facts)
    }

    fn layer_curves(&self, layer: &PrimPath) -> Option<crate::effect::LayerCurves> {
        layer_curves(self.stage, layer)
    }

    #[cfg(feature = "media")]
    fn comp_sound(
        &self,
        layer: &PrimPath,
        known: Option<&std::sync::Arc<crate::effect::CompSound>>,
    ) -> Option<std::sync::Arc<crate::effect::CompSound>> {
        if let Some(known) = known
            && !bae_media::mix::may_differ(self.stage, known.revision)
        {
            return Some(known.clone());
        }
        let source = self.stage.prim(layer)?.value("source")?.as_prim_ref()?;
        let place = |item: &PrimView<'_>| self.evaluator.footage_file(item);
        let sound = crate::effect::CompSound::of(self.stage, source, &place);
        Some(std::sync::Arc::new(sound))
    }

    fn expressed(&mut self, layer: &PrimPath, attr: &str, time: Time) -> Option<Value> {
        self.evaluator.attribute(self.stage, layer, attr, time)
    }

    fn layer_tree(&self, layer: &PrimPath, time: Time) -> Option<crate::effect::TreeNode> {
        layer_tree(self.stage, layer, time)
    }

    fn animated_controls(&self, effect: &PrimPath, ids: &[u32]) -> bool {
        ids.is_empty()
            || self.stage.prim(effect).is_some_and(|fx| {
                ids.iter().any(|id| {
                    fx.attr(&bae_model::effect::param_attr(*id))
                        .is_some_and(|a| a.is_animated() || a.expression.is_some())
                })
            })
    }

    fn moves(&self, mask: &PrimPath) -> bool {
        self.stage.prim(mask).is_some_and(|m| {
            let mut attrs = m.attr_names().into_iter();
            attrs.any(|a| {
                m.attr(a)
                    .is_some_and(|a| a.is_animated() || a.expression.is_some())
            })
        })
    }

    fn parameters_at(
        &mut self,
        instance: &RenderEffect,
        ids: &[u32],
        frame: &crate::graph::EffectFrame,
        times: &[Time],
    ) -> Vec<crate::effect::ParameterSample> {
        if times.is_empty() {
            return Vec::new();
        }
        let Some(view) = self.stage.prim(&instance.path) else {
            return Vec::new();
        };
        let mut samples: Vec<_> = times
            .iter()
            .map(|&time| crate::effect::ParameterSample {
                time,
                values: Vec::new(),
            })
            .collect();
        for (id, current) in &instance.params {
            if !ids.is_empty() && !ids.contains(id) {
                continue;
            }
            let name = bae_model::effect::param_attr(*id);
            let Some(attr) = view.attr(&name) else {
                continue;
            };
            if !attr.is_animated() && attr.expression.is_none() {
                continue;
            }
            let curve = bae_anim::curve_of(&view, &name, attr);
            for sample in &mut samples {
                let value = if attr.expression.is_some() {
                    self.evaluator.attribute(
                        self.stage,
                        &instance.path,
                        &name,
                        frame.comp_at(sample.time),
                    )
                } else {
                    curve.as_ref().map(|curve| curve.sample(sample.time))
                };
                sample
                    .values
                    .push((*id, value.unwrap_or_else(|| current.clone())));
            }
        }
        samples
    }

    fn scalar_track(
        &mut self,
        effect: &PrimPath,
        id: u32,
        frame: &crate::graph::EffectFrame,
    ) -> Option<Arc<crate::effect::ScalarTrack>> {
        let name = bae_model::effect::param_attr(id);
        let attr = self.stage.prim(effect)?.attr(&name)?;
        if !attr.is_animated() && attr.expression.is_none() {
            return None;
        }
        self.evaluator
            .integral(self.stage, effect, &name, frame, attr)
    }

    fn comp_at(&mut self, comp: &PrimPath, time: Time) -> Result<Option<RenderComp>, RenderError> {
        self.evaluator.evaluate(self.stage, comp, time).map(Some)
    }

    fn comp_beyond(
        &mut self,
        comp: &PrimPath,
        time: Time,
        layer: &PrimPath,
    ) -> Result<Option<RenderComp>, RenderError> {
        self.evaluator
            .evaluate_beyond(self.stage, comp, time, layer)
            .map(Some)
    }
}

/// Produces evaluated comps. Implemented by [`MockEvaluator`] and by
/// [`crate::anim::AnimEvaluator`] (the adapter over 03's `bae-anim`).
///
/// The stage is passed per call so one evaluator (with its compiled caches) can
/// live across edits; forward every [`StageEvent`] to [`CompEvaluator::invalidate`].
pub trait CompEvaluator {
    /// An independent evaluator for a sequence worker. Implementations
    /// with caller-owned state keep evaluation on the submitting thread.
    fn worker(&self) -> Option<Box<dyn CompEvaluator + Send>> {
        None
    }

    /// The file of the project it evaluates, if that is known.
    fn project_file(&self) -> Option<PathBuf> {
        None
    }

    /// Evaluates `comp` of `stage` at comp time `time`.
    fn evaluate(
        &mut self,
        stage: &Stage,
        comp: &PrimPath,
        time: Time,
    ) -> Result<RenderComp, RenderError>;

    /// [`Self::evaluate`] with `layer` going on before its in point and after its out
    /// point ([`crate::graph::CompFrames::comp_beyond`]).
    fn evaluate_beyond(
        &mut self,
        stage: &Stage,
        comp: &PrimPath,
        time: Time,
        layer: &PrimPath,
    ) -> Result<RenderComp, RenderError> {
        let _ = layer;
        self.evaluate(stage, comp, time)
    }

    /// Evaluate a single effect attribute at composition time.
    fn attribute(
        &mut self,
        stage: &Stage,
        path: &PrimPath,
        name: &str,
        time: Time,
    ) -> Option<Value> {
        bae_anim::Evaluator::new()
            .evaluate_attribute(stage, path, name, time)
            .ok()
    }

    /// Cumulative scalar samples for effects that integrate a parameter over time.
    fn integral(
        &mut self,
        stage: &Stage,
        path: &PrimPath,
        name: &str,
        frame: &crate::graph::EffectFrame,
        attr: &AttrSpec,
    ) -> Option<Arc<crate::effect::ScalarTrack>> {
        let curve = || bae_anim::curve_of(&stage.prim(path)?, name, attr);
        crate::parameter_track::prepare(&mut Default::default(), attr, curve, frame, |t| {
            Some((self.attribute(stage, path, name, t)?.as_f64()?, Vec::new()))
        })
    }

    /// The file of the footage item `asset`, for its sound; `None`: where it
    /// was imported from.
    fn footage_file(&self, _asset: &bae_model::PrimView<'_>) -> Option<std::path::PathBuf> {
        None
    }

    /// Whether the layers' Solo switches count, for the sound (Render Settings ▸ Solo
    /// Switches).
    fn solo_counts(&self) -> bool {
        true
    }

    /// Whether the comp's own guide layers are heard (Render Settings ▸ Guide Layers).
    fn guides_count(&self) -> bool {
        false
    }

    /// Drops whatever `event` makes stale. Default: nothing is cached.
    fn invalidate(&mut self, _event: &StageEvent) {}

    /// Problems found while evaluating since the last call (unsupported features).
    fn take_warnings(&mut self) -> Vec<String> {
        Vec::new()
    }

    /// Serves `sampleImage` expressions from `samples` (filled by
    /// [`crate::Renderer::read_samples`]). Default: no expressions.
    fn set_image_samples(&mut self, _samples: Option<std::sync::Arc<bae_anim::ImageSamples>>) {}
}

/// Evaluates a [`Stage`] with static values and linear keyframes.
#[derive(Debug)]
pub struct MockEvaluator {
    assets: AssetFiles,
    purpose: RenderPurpose,
    warnings: Vec<String>,
}

impl MockEvaluator {
    /// An evaluator whose footage paths resolve against `base_dir` (the
    /// project's directory, [`bae_model::Project::base_dir`]).
    pub fn new(base_dir: Option<PathBuf>) -> Self {
        Self {
            assets: AssetFiles::new(base_dir),
            purpose: RenderPurpose::Final,
            warnings: Vec::new(),
        }
    }

    /// Preview or final (guide layers render only in a top-level preview).
    #[must_use]
    pub fn with_purpose(mut self, purpose: RenderPurpose) -> Self {
        self.purpose = purpose;
        self
    }
}

/// One evaluation over a stage.
struct MockPass<'a> {
    stage: &'a Stage,
    assets: &'a AssetFiles,
    purpose: RenderPurpose,
    warnings: &'a mut Vec<String>,
}

impl<'a> MockPass<'a> {
    fn warn(&mut self, message: String) {
        if !self.warnings.contains(&message) {
            self.warnings.push(message);
        }
    }

    fn comp(
        &mut self,
        path: &PrimPath,
        time: Time,
        depth: usize,
    ) -> Result<RenderComp, RenderError> {
        if depth > MAX_DEPTH {
            return Err(RenderError::Cycle {
                path: path.clone(),
                max: MAX_DEPTH,
            });
        }
        let stage = self.stage;
        let view = stage
            .prim(path)
            .filter(|v| v.is_a(&PrimType::COMP))
            .ok_or_else(|| RenderError::NotAComp(path.clone()))?;
        let width = int(&view, "width", time)
            .unwrap_or(1920)
            .clamp(0, i64::from(u32::MAX)) as u32;
        let height = int(&view, "height", time)
            .unwrap_or(1080)
            .clamp(0, i64::from(u32::MAX)) as u32;
        if width == 0 || height == 0 {
            return Err(RenderError::InvalidSize {
                path: path.clone(),
                width,
                height,
            });
        }
        let duration = sample(&view, "duration", time)
            .and_then(|v| v.as_time())
            .unwrap_or(Time::from_flicks(10 * Time::FLICKS_PER_SECOND));
        let frame_rate = match sample(&view, "frame_rate", time) {
            Some(Value::FrameRate(r)) => r,
            _ => FrameRate::FPS_30,
        };
        let mut comp = RenderComp {
            path: path.clone(),
            time,
            width,
            height,
            pixel_aspect: float(&view, "pixel_aspect", time).unwrap_or(1.0),
            frame_rate,
            background: color(&view, "bg_color", time).unwrap_or([0.0, 0.0, 0.0, 1.0]),
            shutter: [
                float(&view, "shutter_angle", time).unwrap_or(180.0),
                float(&view, "shutter_phase", time).unwrap_or(-90.0),
            ],
            layers: Vec::new(),
            // The mock evaluator draws every layer flat and unblurred.
            camera: None,
            default_camera: None,
            lights: Vec::new(),
            motion_blur: None,
            working_space: crate::input::project_working_space(stage),
            software: crate::input::project_software(stage),
            placed: false,
            merged: Vec::new(),
        };

        let layer_paths = layer_paths(stage, path);
        let views: Vec<PrimView<'a>> = layer_paths.iter().filter_map(|p| stage.prim(p)).collect();
        let group = |l: &PrimView<'_>| match string(l, "kind", time).as_deref() {
            Some("camera") => SoloGroup::Camera,
            Some("light") => SoloGroup::Light,
            Some("audio") => SoloGroup::Sound,
            _ => SoloGroup::Picture,
        };
        let soloed: Vec<SoloGroup> = views
            .iter()
            .filter(|l| boolean(l, "solo", time).unwrap_or(false))
            .map(group)
            .collect();
        for (index, layer) in views.iter().enumerate() {
            let start = sample(layer, "start_time", time)
                .and_then(|v| v.as_time())
                .unwrap_or(Time::ZERO);
            let stretch = float(layer, "stretch", time).unwrap_or(100.0);
            let local = layer_time(time, start, stretch);
            let in_point = sample(layer, "in_point", time)
                .and_then(|v| v.as_time())
                .unwrap_or(Time::ZERO);
            let out_point = sample(layer, "out_point", time)
                .and_then(|v| v.as_time())
                .unwrap_or(duration);
            let solo_ok =
                boolean(layer, "solo", time).unwrap_or(false) || !soloed.contains(&group(layer));
            let guide = boolean(layer, "guide", time).unwrap_or(false);
            let guide_ok = !guide || (depth == 0 && self.purpose == RenderPurpose::Preview);
            let kind = string(layer, "kind", local).unwrap_or_else(|| "solid".to_owned());

            let mut out = RenderLayer::new(layer.path().clone(), LayerContent::None);
            out.time = local;
            out.start_time = start;
            out.time_scale = if stretch == 0.0 { 1.0 } else { stretch / 100.0 };
            out.in_point = in_point;
            out.out_point = out_point;
            out.active = in_point <= time && time < out_point && solo_ok && guide_ok;
            out.visible = boolean(layer, "enabled", local).unwrap_or(true);
            out.adjustment =
                kind == "adjustment" || boolean(layer, "adjustment_layer", local).unwrap_or(false);
            out.transform = self.world_transform(&views, index, time, 0);
            out.opacity =
                (float(layer, "transform:opacity", local).unwrap_or(100.0) / 100.0) as f32;
            out.blend_mode = match string(layer, "blend_mode", local) {
                Some(token) => BlendMode::from_token(&token).unwrap_or_else(|| {
                    self.warn(format!("{}: unknown blend mode `{token}`", layer.path()));
                    BlendMode::Normal
                }),
                None => BlendMode::Normal,
            };
            out.quality =
                bae_anim::LayerQuality::from_token(string(layer, "quality", local).as_deref());
            out.preserve_transparency =
                boolean(layer, "preserve_transparency", local).unwrap_or(false);
            out.track_matte = string(layer, "track_matte", local)
                .and_then(|t| TrackMatteMode::from_token(&t))
                .and_then(|mode| {
                    // Without a matte layer the type does nothing (AE 2023+).
                    let matte_index = match sample(layer, "track_matte_layer", local) {
                        Some(Value::PrimRef(p)) => layer_paths.iter().position(|lp| *lp == p),
                        _ => None,
                    };
                    matte_index.map(|layer| TrackMatte { layer, mode })
                });
            if out.active {
                out.content = self.content(layer, &kind, local, depth)?;
                out.effects = self.effects(layer, local);
                if !boolean(layer, "effects_enabled", local).unwrap_or(true) {
                    out.effects_off = !out.effects.is_empty();
                    out.effects.clear();
                }
                out.layer_styles =
                    bae_model::layer_styles::effective_styles(self.stage, layer.path())
                        .and_then(|p| self.effect(p, local));
                out.masks = self.masks(layer, local);
                out.resolve_photoshop_mask(self.stage);
                out.resolve_photoshop_group(self.stage, self.assets);
            }
            if layer_has_expressions(layer) {
                self.warn(format!(
                    "{}: expressions are ignored by the mock evaluator (03 evaluates them)",
                    layer.path()
                ));
            }
            comp.layers.push(out);
        }
        comp.photoshop_clipping_visibility(self.stage);
        Ok(comp)
    }

    /// Layer space → comp space, including the parent chain.
    fn world_transform(
        &self,
        views: &[PrimView<'_>],
        index: usize,
        time: Time,
        depth: usize,
    ) -> DAffine2 {
        let layer = &views[index];
        let start = sample(layer, "start_time", time)
            .and_then(|v| v.as_time())
            .unwrap_or(Time::ZERO);
        let stretch = float(layer, "stretch", time).unwrap_or(100.0);
        let local = layer_time(time, start, stretch);
        let anchor = vec2(layer, "transform:anchor_point", local).unwrap_or(DVec2::ZERO);
        let position = if boolean(layer, "transform:separate_dimensions", local).unwrap_or(false) {
            DVec2::new(
                float(layer, "transform:position_x", local).unwrap_or(0.0),
                float(layer, "transform:position_y", local).unwrap_or(0.0),
            )
        } else {
            vec2(layer, "transform:position", local).unwrap_or(DVec2::ZERO)
        };
        let scale = vec2(layer, "transform:scale", local).unwrap_or(DVec2::splat(100.0)) / 100.0;
        let rotation = float(layer, "transform:rotation", local)
            .unwrap_or(0.0)
            .to_radians();
        let local_matrix = DAffine2::from_translation(position)
            * DAffine2::from_angle(rotation)
            * DAffine2::from_scale(scale)
            * DAffine2::from_translation(-anchor);
        let parent = match sample(layer, "parent", local) {
            Some(Value::PrimRef(p)) => views.iter().position(|v| *v.path() == p),
            _ => None,
        };
        match parent {
            Some(p) if p != index && depth < MAX_DEPTH => {
                self.world_transform(views, p, time, depth + 1) * local_matrix
            }
            _ => local_matrix,
        }
    }

    fn content(
        &mut self,
        layer: &PrimView<'_>,
        kind: &str,
        local: Time,
        depth: usize,
    ) -> Result<LayerContent, RenderError> {
        // Adjustment layers keep their source: its alpha is their coverage.
        if matches!(kind, "null" | "camera" | "light" | "audio") {
            return Ok(LayerContent::None);
        }
        let stage = self.stage;
        let source = match sample(layer, "source", local) {
            Some(Value::PrimRef(p) | Value::AssetRef(p)) => p,
            _ => {
                if matches!(kind, "shape" | "text") {
                    self.warn(format!(
                        "{}: {kind} layers are drawn by 05 (not yet)",
                        layer.path()
                    ));
                } else {
                    self.warn(format!("{}: layer has no source", layer.path()));
                }
                return Ok(LayerContent::None);
            }
        };
        let Some(src) = stage.prim(&source) else {
            self.warn(format!("{}: source {source} does not exist", layer.path()));
            return Ok(LayerContent::None);
        };
        if src.is_a(&PrimType::COMP) {
            let nested = self.comp(&source, local, depth + 1)?;
            return Ok(LayerContent::Comp(Arc::new(nested)));
        }
        if !src.is_a(&PrimType::ASSET) {
            self.warn(format!(
                "{}: source {source} is not a comp or asset",
                layer.path()
            ));
            return Ok(LayerContent::None);
        }
        let asset_kind = string(&src, "kind", Time::ZERO).unwrap_or_else(|| "footage".to_owned());
        let w = int(&src, "width", Time::ZERO)
            .unwrap_or(0)
            .clamp(0, i64::from(u32::MAX)) as u32;
        let h = int(&src, "height", Time::ZERO)
            .unwrap_or(0)
            .clamp(0, i64::from(u32::MAX)) as u32;
        match asset_kind.as_str() {
            "solid" => Ok(LayerContent::Solid {
                color: color(&src, "solid_color", Time::ZERO).unwrap_or([0.5, 0.5, 0.5, 1.0]),
                width: w,
                height: h,
            }),
            "footage" | "sequence" | "placeholder" => {
                let file = match self.assets.file(&src) {
                    Ok(file) => file,
                    Err(message) => {
                        self.warn(format!("{}: {message}", layer.path()));
                        None
                    }
                };
                Ok(LayerContent::Footage(FootageRef {
                    name: crate::input::item_name(&src),
                    color: crate::input::FootageColor::of(self.stage, &source),
                    asset: source,
                    file_revision: bae_model::asset::file_revision(&src),
                    psd_layer: bae_model::psd::LayerImage::from_asset(&src),
                    file,
                    size: (w > 0 && h > 0).then_some([w, h]),
                    source_time: bae_model::asset::picture_time(&src, local),
                    sequence: (asset_kind == "sequence").then(|| match src.value("frame_rate") {
                        Some(Value::FrameRate(rate)) => *rate,
                        _ => FrameRate::FPS_30,
                    }),
                    alphabetical: src
                        .value("sequence:pattern")
                        .and_then(|v| v.as_str())
                        .is_some_and(|s| s.starts_with("*.")),
                    range: bae_model::asset::sequence_range(&src),
                    blend: None,
                    pass: crate::input::InPass::of(&src, local),
                    proxy_of: None,
                }))
            }
            _ => Ok(LayerContent::None),
        }
    }

    fn effects(&self, layer: &PrimView<'_>, local: Time) -> Vec<RenderEffect> {
        let stage = self.stage;
        children_of_type(stage, layer.path(), "effects", &PrimType::EFFECT)
            .into_iter()
            .filter_map(|path| self.effect(path, local))
            .collect()
    }

    fn effect(&self, path: PrimPath, local: Time) -> Option<RenderEffect> {
        let fx = self.stage.prim(&path)?;
        let mut params: Vec<(u32, Value)> = fx
            .attr_names()
            .into_iter()
            .filter_map(|name| {
                let id = bae_model::effect::param_id(name)?;
                Some((id, sample(&fx, name, local)?))
            })
            .collect();
        let effect = string(&fx, "match_name", local).unwrap_or_default();
        params.sort_by_key(|(id, _)| *id);
        Some(RenderEffect {
            effect,
            enabled: boolean(&fx, "enabled", local).unwrap_or(true),
            params,
            path,
        })
    }

    fn masks(&self, layer: &PrimView<'_>, local: Time) -> Vec<RenderMask> {
        let stage = self.stage;
        children_of_type(stage, layer.path(), "masks", &PrimType::MASK)
            .into_iter()
            .filter_map(|path| {
                let m = stage.prim(&path)?;
                let Some(Value::Bezier(shape)) = sample(&m, "path", local) else {
                    return None;
                };
                let feather = vec2(&m, "feather", local).unwrap_or(DVec2::ZERO);
                Some(RenderMask {
                    shape: Arc::unwrap_or_clone(shape),
                    mode: string(&m, "mode", local)
                        .and_then(|t| MaskMode::from_token(&t))
                        .unwrap_or_default(),
                    inverted: boolean(&m, "inverted", local).unwrap_or(false),
                    opacity: (float(&m, "opacity", local).unwrap_or(100.0) / 100.0) as f32,
                    feather: [feather.x as f32, feather.y as f32],
                    expansion: float(&m, "expansion", local).unwrap_or(0.0) as f32,
                    linear_falloff: string(&m, "feather_falloff", local).as_deref()
                        == Some("linear"),
                    motion: Vec::new(),
                    path,
                })
            })
            .collect()
    }
}

impl CompEvaluator for MockEvaluator {
    fn evaluate(
        &mut self,
        stage: &Stage,
        comp: &PrimPath,
        time: Time,
    ) -> Result<RenderComp, RenderError> {
        MockPass {
            stage,
            assets: &self.assets,
            purpose: self.purpose,
            warnings: &mut self.warnings,
        }
        .comp(comp, time, 0)
    }

    fn take_warnings(&mut self) -> Vec<String> {
        std::mem::take(&mut self.warnings)
    }
}

/// `(t − start) × 100 / stretch`, rounded to whole flicks.
pub fn layer_time(comp_time: Time, start: Time, stretch_percent: f64) -> Time {
    let offset = comp_time.saturating_sub(start);
    if stretch_percent == 100.0 || stretch_percent == 0.0 {
        return offset;
    }
    Time::from_flicks((offset.flicks() as f64 * 100.0 / stretch_percent).round() as i64)
}

/// Layer prims of a comp, top first.
pub fn layer_paths(stage: &Stage, comp: &PrimPath) -> Vec<PrimPath> {
    let mut out = Vec::new();
    for child in stage.children(comp) {
        if child.name() == "layers" {
            out.extend(
                stage
                    .children(&child)
                    .into_iter()
                    .filter(|p| stage.prim(p).is_some_and(|v| v.is_a(&PrimType::LAYER))),
            );
        } else if stage.prim(&child).is_some_and(|v| v.is_a(&PrimType::LAYER)) {
            out.push(child);
        }
    }
    out
}

fn children_of_type(
    stage: &Stage,
    parent: &PrimPath,
    folder: &str,
    ty: &PrimType,
) -> Vec<PrimPath> {
    let mut out = Vec::new();
    for child in stage.children(parent) {
        let Some(view) = stage.prim(&child) else {
            continue;
        };
        if view.is_a(ty) {
            out.push(child);
        } else if child.name() == folder {
            out.extend(
                stage
                    .children(&child)
                    .into_iter()
                    .filter(|p| stage.prim(p).is_some_and(|v| v.is_a(ty))),
            );
        }
    }
    out
}

fn layer_has_expressions(layer: &PrimView<'_>) -> bool {
    layer
        .attr_names()
        .into_iter()
        .filter_map(|n| layer.attr(n))
        .any(|a| a.expression.as_ref().is_some_and(|e| e.enabled))
}

/// The value of `attr` at `t`: keyframes (linear; hold honoured), else the static
/// value, else the schema default.
pub fn sample(view: &PrimView<'_>, attr: &str, t: Time) -> Option<Value> {
    match view.attr(attr) {
        Some(spec) if !spec.keyframes.is_empty() => interpolate(spec, t),
        Some(spec) if spec.value.is_some() => spec.value.clone(),
        _ => view
            .prim_type()
            .and_then(|ty| schema::attr_def(ty, attr))
            .and_then(|def| def.default.to_value()),
    }
}

/// The value of `attr` at `t` as `bae-anim` draws it before expressions: with eases,
/// motion paths and orientations' shortest turns, which [`sample`] does without.
fn animated(view: &PrimView<'_>, attr: &str, t: Time) -> Option<Value> {
    match view.attr(attr) {
        Some(spec) if spec.keyframes.len() > 1 => bae_anim::keyed_value(view, attr, spec, t),
        _ => sample(view, attr, t),
    }
}

fn interpolate(spec: &AttrSpec, t: Time) -> Option<Value> {
    let before = spec.keyframes.range(..=t).next_back();
    let after = spec
        .keyframes
        .range((std::ops::Bound::Excluded(t), std::ops::Bound::Unbounded))
        .next();
    match (before, after) {
        (Some((_, k)), None) => Some(k.value.clone()),
        (None, Some((_, k))) => Some(k.value.clone()),
        (None, None) => None,
        (Some((t0, k0)), Some((t1, k1))) => {
            if k0.interp_out == Interpolation::Hold {
                return Some(k0.value.clone());
            }
            let f = (t - *t0).flicks() as f64 / (*t1 - *t0).flicks() as f64;
            Some(lerp_value(&k0.value, &k1.value, f))
        }
    }
}

fn lerp_value(a: &Value, b: &Value, f: f64) -> Value {
    let l = |x: f64, y: f64| x + (y - x) * f;
    match (a, b) {
        (Value::Float(x), Value::Float(y)) => Value::Float(l(*x, *y)),
        (Value::Int(x), Value::Int(y)) => Value::Float(l(*x as f64, *y as f64)),
        (Value::Vec2(x), Value::Vec2(y)) => Value::Vec2([l(x[0], y[0]), l(x[1], y[1])]),
        (Value::Vec3(x), Value::Vec3(y)) => {
            Value::Vec3([l(x[0], y[0]), l(x[1], y[1]), l(x[2], y[2])])
        }
        (Value::Color(x), Value::Color(y)) => {
            Value::Color([l(x[0], y[0]), l(x[1], y[1]), l(x[2], y[2]), l(x[3], y[3])])
        }
        _ => a.clone(),
    }
}

/// The properties AE's layer streams read, by the layer's kind (with the anchor point or
/// what AE has in its place, [`own_properties`]).
const TRANSFORM_PROPERTIES: &[&str] = &[
    "transform:position",
    "transform:scale",
    "transform:rotation",
    "transform:rotation_x",
    "transform:rotation_y",
    "transform:orientation",
    "transform:opacity",
    "time_remap",
];
const CAMERA_PROPERTIES: &[&str] = &[
    "camera:zoom",
    "camera:depth_of_field",
    "camera:focus_distance",
    "camera:aperture",
    "camera:blur_level",
    "camera:iris_shape",
    "camera:iris_rotation",
    "camera:iris_roundness",
    "camera:iris_aspect_ratio",
    "camera:iris_diffraction_fringe",
    "camera:highlight_gain",
    "camera:highlight_threshold",
    "camera:highlight_saturation",
];
const LIGHT_PROPERTIES: &[&str] = &[
    "light:intensity",
    "light:color",
    "light:cone_angle",
    "light:cone_feather",
    "light:shadow_darkness",
    "light:shadow_diffusion",
    "light:casts_shadows",
    "light:falloff",
    "light:falloff_distance",
    "light:radius",
    "light:background_visible",
    "light:background_opacity",
    "light:background_blur",
];
const MATERIAL_PROPERTIES: &[&str] = &[
    "audio:levels",
    "material:accepts_shadows",
    "material:accepts_lights",
    "material:ambient",
    "material:diffuse",
    "material:specular_intensity",
    "material:specular_shininess",
    "material:casts_shadows",
    "material:light_transmission",
    "material:metal",
    "material:reflection_intensity",
    "material:reflection_sharpness",
    "material:reflection_rolloff",
    "material:transparency",
    "material:transparency_rolloff",
    "material:index_of_refraction",
    "material:shadow_color",
];

/// The properties a layer of `kind` has that AE's layer streams read.
fn own_properties(kind: &str) -> impl Iterator<Item = &'static str> {
    let (first, by_kind) = match kind {
        "camera" => (&"transform:point_of_interest", CAMERA_PROPERTIES),
        "light" => (&"transform:point_of_interest", LIGHT_PROPERTIES),
        _ => (&"transform:anchor_point", MATERIAL_PROPERTIES),
    };
    let first = std::iter::once(first);
    first.chain(TRANSFORM_PROPERTIES).chain(by_kind).copied()
}

/// The properties of `layer` at comp time `time` that AE's layer streams
/// read, before expressions.
pub fn layer_properties(
    stage: &Stage,
    layer: &PrimPath,
    time: Time,
) -> Vec<crate::effect::LayerProperty> {
    let Some(view) = stage.prim(layer) else {
        return Vec::new();
    };
    let start = sample(&view, "start_time", time)
        .and_then(|v| v.as_time())
        .unwrap_or(Time::ZERO);
    let stretch = float(&view, "stretch", time).unwrap_or(100.0);
    let local = layer_time(time, start, stretch);
    let kind = string(&view, "kind", time).unwrap_or_default();
    let separate = boolean(&view, "transform:separate_dimensions", local).unwrap_or(false);
    own_properties(&kind)
        .filter_map(|attr| {
            if separate && attr == "transform:position" {
                let each = ["_x", "_y", "_z"].map(|d| format!("{attr}{d}"));
                let moves = |d: &String| {
                    let spec = view.attr(d);
                    spec.is_some_and(|a| a.is_animated() || a.expression.is_some())
                };
                let at = |d: &String| animated(&view, d, local).and_then(|v| v.as_f64());
                let at = |d: &String| at(d).unwrap_or(0.0);
                return Some(crate::effect::LayerProperty {
                    attr,
                    value: Value::Vec3([at(&each[0]), at(&each[1]), at(&each[2])]),
                    animated: each.iter().any(moves),
                    expression: None,
                });
            }
            let value = animated(&view, attr, local)?;
            let spec = view.attr(attr);
            let expression = (spec.and_then(|a| a.expression.as_ref()))
                .filter(|e| e.enabled && !e.source.trim().is_empty())
                .map(|e| crate::effect::LayerExpression {
                    source: e.source.as_str().into(),
                    value: None,
                });
            Some(crate::effect::LayerProperty {
                attr,
                value,
                animated: spec.is_some_and(|a| a.is_animated()) || expression.is_some(),
                expression,
            })
        })
        .collect()
}

/// The keyframes of the same properties of `layer`, and its markers.
pub fn layer_curves(stage: &Stage, layer: &PrimPath) -> Option<crate::effect::LayerCurves> {
    use std::hash::{Hash as _, Hasher as _};
    let view = stage.prim(layer)?;
    let kind = string(&view, "kind", Time::ZERO).unwrap_or_default();
    let curves: Vec<_> = own_properties(&kind)
        .filter_map(|attr| {
            let spec = view.attr(attr)?;
            let kind = bae_anim::schema::curve_kind(attr, spec);
            spec.is_animated().then(|| crate::effect::LayerCurve {
                attr,
                keys: (spec.keyframes.iter())
                    .map(|(t, k)| (*t, k.clone()))
                    .collect(),
                spatial: kind == bae_anim::CurveKind::Spatial,
            })
        })
        .collect();
    let markers = markers(stage, layer);
    let mut h = std::hash::DefaultHasher::new();
    format!("{curves:?} {markers:?}").hash(&mut h);
    Some(crate::effect::LayerCurves {
        curves,
        markers,
        hash: h.finish(),
        made: Default::default(),
    })
}

/// The markers of `owner`, a comp or a layer, in the order of their times.
fn markers(stage: &Stage, owner: &PrimPath) -> Vec<crate::effect::MarkerFacts> {
    let Ok(folder) = owner.child("markers") else {
        return Vec::new();
    };
    let marker = |path: PrimPath| {
        let v = stage.prim(&path)?;
        if v.prim_type() != Some(&bae_model::PrimType::MARKER) {
            return None;
        }
        let time = |a| v.value(a).and_then(Value::as_time).unwrap_or(Time::ZERO);
        let on = |a| v.value(a).and_then(Value::as_bool).unwrap_or(false);
        let text = |a| v.value(a).and_then(Value::as_str).unwrap_or_default();
        // (`bae_motion::markers::PARAMETER`, `EVENT_CUE_POINT`.)
        let parameters = v.attr_names().into_iter().filter_map(|a| {
            let name = a.strip_prefix("ae:param:")?;
            Some((name.to_owned(), v.value(a)?.as_str()?.to_owned()))
        });
        Some(crate::effect::MarkerFacts {
            time: time("time"),
            duration: time("duration"),
            comment: text("comment").to_owned(),
            chapter: text("chapter").to_owned(),
            url: text("url").to_owned(),
            frame_target: text("frame_target").to_owned(),
            cue_point_name: text("cue_point_name").to_owned(),
            parameters: parameters.collect(),
            label: int(&v, "label", Time::ZERO).unwrap_or(0),
            event: on("ae:eventCuePoint"),
            protected: on("protected_region"),
        })
    };
    let mut all: Vec<_> = (stage.children(&folder).into_iter())
        .filter_map(marker)
        .collect();
    all.sort_by_key(|m| m.time);
    all
}

/// The project's working space, where an ICC profile can say it, and AE's name of it. `None`:
/// Rec. 709 with a gamma of 2.4, which AE says a new project works in that has none.
fn named_working_space(stage: &Stage) -> Option<(String, bae_color::ColorSpace)> {
    let working = crate::input::project_working_space(stage);
    if working.ocio.is_some() {
        return None;
    }
    if working.space.is_none() {
        let older = working.effects_at_gamma_22();
        let srgb = bae_color::builtin::SRGB;
        return older.then(|| ("sRGB IEC61966-2.1".to_owned(), srgb));
    }
    let space = working.buffer_space()?;
    if !matches!(space.kind, bae_color::ColorSpaceKind::Rgb { .. }) {
        return None;
    }
    let project = stage.prim(&PrimPath::new("/project").ok()?)?;
    let mut name = string(&project, "working_space", Time::ZERO)?;
    if working.linearize {
        name.push_str(" (Linear)");
    }
    Some((name, space))
}

/// What AE's comp queries say of comp `path` (its settings, not animated).
pub fn comp_facts(stage: &Stage, path: &PrimPath) -> Option<crate::effect::CompFacts> {
    let view = stage.prim(path)?;
    let t = Time::ZERO;
    let time = |attr| sample(&view, attr, t).and_then(|v| v.as_time());
    let duration = time("duration").unwrap_or(Time::from_flicks(10 * Time::FLICKS_PER_SECOND));
    let work_start = time("work_area_start").unwrap_or(Time::ZERO);
    let [r, g, b, _] = color(&view, "bg_color", t).unwrap_or([0.0, 0.0, 0.0, 1.0]);
    let count = |attr, default: u32| {
        int(&view, attr, t).map_or(default, |v| v.clamp(0, i64::from(u32::MAX)) as u32)
    };
    Some(crate::effect::CompFacts {
        path: path.clone(),
        ae_id: u32::try_from(stage.persistent_id(path)).unwrap_or(0),
        name: string(&view, "name", t).unwrap_or_default(),
        size: [count("width", 1920), count("height", 1080)],
        pixel_aspect: float(&view, "pixel_aspect", t).unwrap_or(1.0),
        frame_rate: match sample(&view, "frame_rate", t) {
            Some(Value::FrameRate(r)) => r,
            _ => FrameRate::FPS_30,
        },
        duration,
        background: [r, g, b],
        // No duration: to the end.
        work_area: [
            work_start,
            time("work_area_duration").unwrap_or(duration - work_start),
        ],
        display_start: time("display_start_time").unwrap_or(Time::ZERO),
        shutter: [
            float(&view, "shutter_angle", t).unwrap_or(180.0),
            float(&view, "shutter_phase", t).unwrap_or(-90.0),
        ],
        motion_blur: boolean(&view, "motion_blur", t).unwrap_or(false),
        motion_blur_samples: count("motion_blur_samples", 16),
        motion_blur_adaptive_limit: count("motion_blur_adaptive_limit", 128),
        frame_blending: boolean(&view, "frame_blending", t).unwrap_or(false),
        draft_3d: boolean(&view, "draft_3d", t).unwrap_or(false),
        hide_shy_layers: boolean(&view, "hide_shy_layers", t).unwrap_or(false),
        preserve_resolution: boolean(&view, "preserve_resolution", t).unwrap_or(false),
        preserve_frame_rate: boolean(&view, "preserve_frame_rate", t).unwrap_or(false),
        label: int(&view, "label", t).unwrap_or(15),
        comment: string(&view, "comment", t).unwrap_or_default(),
        default_camera: bae_anim::kept_camera(&view),
        project: None,
        drop_frame: boolean(&view, "drop_frame", t).unwrap_or(false),
        in_frames: (PrimPath::new("/project").ok())
            .and_then(|p| string(&stage.prim(&p)?, "time_display", t))
            .is_some_and(|shown| shown == "frames"),
        markers: markers(stage, path),
        working_space: named_working_space(stage),
    })
}

/// Layer `layer`'s prims and their attributes at comp time `time` (in the
/// layer's time, as its keyframes are), and whether each attribute varies.
pub fn layer_tree(stage: &Stage, layer: &PrimPath, time: Time) -> Option<crate::effect::TreeNode> {
    let view = stage.prim(layer)?;
    let start = sample(&view, "start_time", time)
        .and_then(|v| v.as_time())
        .unwrap_or(Time::ZERO);
    let stretch = float(&view, "stretch", time).unwrap_or(100.0);
    let local = layer_time(time, start, stretch);
    fn node(stage: &Stage, path: &PrimPath, t: Time) -> Option<crate::effect::TreeNode> {
        let view = stage.prim(path)?;
        // AE's properties exist whether set or not: the schema's animatable
        // attributes (of the layer's kind) in the schema's order, at their
        // defaults when not set, then the other attributes that are set.
        let kind = sample(&view, "kind", t).and_then(|v| v.as_str().map(str::to_owned));
        let mut names: Vec<String> = view
            .prim_type()
            .map(schema::attr_defs)
            .unwrap_or_default()
            .into_iter()
            .filter(|def| {
                def.animatable
                    && (def.kinds.is_empty()
                        || kind.as_deref().is_some_and(|k| def.kinds.contains(&k)))
            })
            .map(|def| def.name.to_owned())
            .collect();
        for attr in view.attr_names() {
            if !names.iter().any(|n| n == attr) {
                names.push(attr.to_owned());
            }
        }
        let attrs = names
            .iter()
            .map(String::as_str)
            .filter_map(|attr| {
                let value = animated(&view, attr, t)?;
                let animated = view
                    .attr(attr)
                    .is_some_and(|a| a.is_animated() || a.expression.is_some());
                Some(crate::effect::TreeAttr {
                    attr: attr.to_owned(),
                    value,
                    animated,
                })
            })
            .collect();
        Some(crate::effect::TreeNode {
            prim_type: view
                .prim_type()
                .map_or_else(String::new, |t| t.as_str().to_owned()),
            attrs,
            children: stage
                .children(path)
                .iter()
                .filter_map(|c| node(stage, c, t))
                .collect(),
        })
    }
    node(stage, layer, local)
}

/// Layer `layer`'s name, switches and source as AE's Layer and Item suites
/// report them (their static values).
pub fn layer_facts(stage: &Stage, layer: &PrimPath) -> Option<crate::effect::LayerFacts> {
    let view = stage.prim(layer)?;
    let t = Time::ZERO;
    let on = |attr: &str, default: bool| boolean(&view, attr, t).unwrap_or(default);
    let token =
        |attr: &str, default: &str| string(&view, attr, t).unwrap_or_else(|| default.to_owned());
    let prim_ref = |attr: &str| sample(&view, attr, t)?.as_prim_ref().cloned();
    let kind = token("kind", "solid");
    let source = prim_ref("source").and_then(|path| {
        let item = stage.prim(&path)?;
        let count =
            |attr: &str| int(&item, attr, t).map_or(0, |v| v.clamp(0, i64::from(u32::MAX)) as u32);
        Some(crate::effect::SourceFacts {
            ae_id: u32::try_from(stage.persistent_id(&path)).unwrap_or(0),
            kind: match kind.as_str() {
                "pre_comp" => "comp",
                "solid" => "solid",
                _ => "footage",
            },
            name: string(&item, "name", t).unwrap_or_else(|| path.name().to_owned()),
            size: [count("width"), count("height")],
            duration: bae_model::asset::item_duration(&item).unwrap_or(Time::ZERO),
            frame_rate: match sample(&item, "frame_rate", t) {
                Some(Value::FrameRate(r)) => r,
                _ => FrameRate::FPS_30,
            },
            pixel_aspect: float(&item, "pixel_aspect", t).unwrap_or(1.0),
            has_video: boolean(&item, "has_video", t).unwrap_or(true),
            has_audio: boolean(&item, "has_audio", t).unwrap_or(false),
            sound: (kind != "pre_comp" && boolean(&item, "has_audio", t) == Some(true))
                .then(|| crate::effect::SourceSound::of(&item)),
            label: int(&item, "label", t).unwrap_or(1),
            comment: string(&item, "comment", t).unwrap_or_default(),
            path,
        })
    });
    Some(crate::effect::LayerFacts {
        name: string(&view, "name", t).unwrap_or_else(|| layer.name().to_owned()),
        light: (kind == "light").then(|| (token("light:type", "spot"), prim_ref("light:source"))),
        kind: kind.clone(),
        parent: prim_ref("parent"),
        label: int(&view, "label", t).unwrap_or(0),
        enabled: on("enabled", true),
        audio: on("audio_enabled", true),
        effects: on("effects_enabled", true),
        solo: on("solo", false),
        shy: on("shy", false),
        locked: on("locked", false),
        motion_blur: on("motion_blur", false),
        collapse: on("collapse_transformation", false),
        guide: on("guide", false),
        environment: on("environment_layer", false),
        markers_locked: on("markers_locked", false),
        hide_locked_masks: on("hide_locked_masks", false),
        time_remap: on("time_remap_enabled", false),
        null: kind == "null",
        frame_blending: token("frame_blending", "off"),
        auto_orient: bae_model::schema::auto_orient(|a| view.value(a)?.as_str()).to_owned(),
        quality: token("quality", "best"),
        bicubic: token("sampling", "bilinear") == "bicubic",
        source,
    })
}

fn float(view: &PrimView<'_>, attr: &str, t: Time) -> Option<f64> {
    sample(view, attr, t)?.as_f64()
}

fn int(view: &PrimView<'_>, attr: &str, t: Time) -> Option<i64> {
    match sample(view, attr, t)? {
        Value::Int(i) => Some(i),
        Value::Float(f) => Some(f.round() as i64),
        _ => None,
    }
}

fn boolean(view: &PrimView<'_>, attr: &str, t: Time) -> Option<bool> {
    sample(view, attr, t)?.as_bool()
}

fn string(view: &PrimView<'_>, attr: &str, t: Time) -> Option<String> {
    sample(view, attr, t)?.as_str().map(str::to_owned)
}

fn vec2(view: &PrimView<'_>, attr: &str, t: Time) -> Option<DVec2> {
    match sample(view, attr, t)? {
        Value::Vec2([x, y]) | Value::Vec3([x, y, _]) => Some(DVec2::new(x, y)),
        Value::Float(v) => Some(DVec2::splat(v)),
        _ => None,
    }
}

fn color(view: &PrimView<'_>, attr: &str, t: Time) -> Option<[f32; 4]> {
    match sample(view, attr, t)? {
        Value::Color(c) => Some(c.map(|v| v as f32)),
        _ => None,
    }
}
