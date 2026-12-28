//! Effect commands (AE: the Effect menu, the Effects & Presets panel, the
//! Effect Controls panel and the layer's Effects group in the timeline).
//!
//! An effect instance is an `Effect` prim under the layer's `effects` folder,
//! in stack order (top = applied first, AE). Its identity is `match_name` (the
//! AE matchName for AE effects); `name` is the instance's display name (AE:
//! "Gaussian Blur", "Gaussian Blur 2" …); parameter values are `param:NNNN`
//! attributes (see `bae_model::effect`), written with their defaults when the
//! effect is applied, so they animate and show like any other property.
//! Parameter edits use the generic value / keyframe commands (`attr.set_at`,
//! `attr.set_animated` …).
//!
//! [`ApplyEffect`] and [`ResetEffects`] read parameter definitions from the
//! app's `Registry<EffectDef>` (built-in and plugin effects), so they are
//! constructed with it ([`effect_commands`]).

use std::sync::Arc;

use bae_app::Registry;
use bae_model::effect::{PointDefaultSpace, param_attr};
use bae_model::{
    AttrSpec, CommandError, CommandRegistry, DynCommand, EffectDef, Keyframe, Op, ParamKind, Place,
    PrimPath, PrimType, Stage, Time, Transaction, Value,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::query;
use crate::util::{child, composed_tree, create, ensure_unlocked, fail, insert, set, write_attr};

/// Name of a layer's effect folder.
pub const EFFECTS_FOLDER: &str = "effects";

/// The effect instances of `layer`, in stack order (top first).
/// The attribute holding an effect instance's own slider range for its
/// parameter `id` (AE: Edit Value… ▸ Slider Range), a `Vec2` of the slider's
/// ends; without it the definition's range applies.
pub fn slider_range_attr(id: u32) -> String {
    format!("slider_range:{id:04}")
}

pub fn effects_of(stage: &Stage, layer: &PrimPath) -> Vec<PrimPath> {
    let Ok(folder) = layer.child(EFFECTS_FOLDER) else {
        return Vec::new();
    };
    stage.children_of_type(&folder, &PrimType::EFFECT)
}

/// The layer an effect instance belongs to.
pub fn layer_of_effect(effect: &PrimPath) -> Option<PrimPath> {
    let folder = effect.parent()?;
    (folder.name() == EFFECTS_FOLDER).then(|| folder.parent())?
}

/// The definition of `match_name` in `defs`.
pub(crate) fn find_def(defs: &Registry<EffectDef>, match_name: &str) -> Option<Arc<EffectDef>> {
    let name = bae_model::effect::registered_name(match_name);
    defs.snapshot()
        .iter()
        .find(|e| e.item().match_name == name)
        .map(|e| e.item().clone())
}

fn require_effect(stage: &Stage, effect: &PrimPath) -> Result<PrimPath, CommandError> {
    stage.require_prim(effect)?;
    if !stage
        .prim(effect)
        .is_some_and(|v| v.is_a(&PrimType::EFFECT))
    {
        return Err(fail(format!("{effect} is not an effect")));
    }
    layer_of_effect(effect).ok_or_else(|| fail(format!("{effect} is not in a layer's effects")))
}

/// The display name for a new instance of `base` on `layer`: AE numbers
/// repeated effects ("Gaussian Blur", "Gaussian Blur 2" …).
fn instance_name(stage: &Stage, layer: &PrimPath, base: &str) -> String {
    let taken: Vec<String> = effects_of(stage, layer)
        .iter()
        .map(|e| query::display_name_of(stage, e))
        .collect();
    if !taken.iter().any(|n| n == base) {
        return base.to_owned();
    }
    (2..)
        .map(|i| format!("{base} {i}"))
        .find(|n| !taken.contains(n))
        .expect("unbounded")
}

/// Paths of new effect instances.
#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct EffectsOutput {
    pub effects: Vec<PrimPath>,
}

// ---------------------------------------------------------------------------

pub struct ApplyEffect {
    defs: Arc<Registry<EffectDef>>,
}

impl ApplyEffect {
    /// The command, reading definitions from `defs`.
    pub fn new(defs: Arc<Registry<EffectDef>>) -> Self {
        Self { defs }
    }
}

#[derive(Deserialize, JsonSchema)]
pub struct ApplyEffectParams {
    /// Layers to add the effect to (AE applies it to every selected layer), or clips of a
    /// sequence.
    pub layers: Vec<PrimPath>,
    /// Effect matchName, e.g. `ADBE Gaussian Blur 2` (built-in effects use AE's
    /// matchNames; plugin effects `<plugin-id>/<effect>`).
    pub match_name: String,
    /// Parameters that are not to have their defaults, by `param:NNNN`.
    #[serde(default)]
    pub values: std::collections::BTreeMap<String, Value>,
    /// Its parameters, for one that is not among the program's effects (those only Premiere
    /// has are a list of their own).
    #[serde(default)]
    pub definition: Option<EffectDef>,
    /// What it is called, where not as it always is.
    #[serde(default)]
    pub name: Option<String>,
    /// Position in each layer's effect stack, 0 = top (applied first); none =
    /// at the bottom (AE: Effect menu and double-click in Effects & Presets).
    #[serde(default)]
    pub index: Option<usize>,
}

impl bae_model::Command for ApplyEffect {
    type Params = ApplyEffectParams;
    type Output = EffectsOutput;
    const ID: &'static str = "effect.apply";
    const TITLE: &'static str = "Apply Effect";
    const DESCRIPTION: &'static str = "Add an effect to layers or to clips of a sequence (AE: Effect menu, Effects & Presets). Point parameters use full-resolution composition pixels on shape and text layers (including 3D), otherwise source pixels. The effect goes to the bottom of each layer's stack unless `index` is given.";

    fn run(
        &self,
        tx: &mut Transaction<'_>,
        p: Self::Params,
    ) -> Result<EffectsOutput, CommandError> {
        if p.layers.is_empty() {
            return Err(fail("no layers given"));
        }
        let def = find_def(&self.defs, &p.match_name)
            .or_else(|| p.definition.clone().map(Arc::new))
            .ok_or_else(|| fail(format!("unknown effect `{}`", p.match_name)))?;
        ensure_unlocked(tx.stage(), &p.layers)?;
        let mut out = Vec::new();
        for layer in &p.layers {
            if !query::is_layer(tx.stage(), layer) && !is_clip(tx.stage(), layer)? {
                return Err(fail(format!("{layer} is not a layer")));
            }
            let effect = add_instance(tx, layer, &def, p.index)?;
            if let Some(name) = &p.name {
                let display = instance_name(tx.stage(), layer, name);
                set(tx, &effect, "name", Value::String(display))?;
            }
            for (attr, value) in &p.values {
                set(tx, &effect, attr, value.clone())?;
            }
            out.push(effect);
        }
        Ok(EffectsOutput { effects: out })
    }
}

/// Whether `path` is a clip of a sequence; an error where its track is locked.
pub(crate) fn is_clip(stage: &Stage, path: &PrimPath) -> Result<bool, CommandError> {
    let is = |p: &PrimPath, t: PrimType| stage.prim(p).is_some_and(|v| v.is_a(&t));
    if !is(path, PrimType::CLIP) {
        return Ok(false);
    }
    let track = path.parent().and_then(|p| stage.prim(&p));
    let locked = track.and_then(|v| query::static_value(&v, "locked")?.as_bool());
    if locked == Some(true) {
        return Err(fail(format!("{path}: its track is locked")));
    }
    Ok(true)
}

/// One effect of an animation preset: its matchName, name and the values of
/// the parameters it stores (`param:<id>` attributes).
#[derive(Clone, Debug, Default, Serialize, Deserialize, JsonSchema)]
pub struct PresetEffect {
    pub match_name: String,
    /// The instance's name, when the preset renamed it (AE presets keep it).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// Whether it comes switched off.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub disabled: bool,
    /// A pseudo effect's definition (it travels with its presets).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub definition: Option<EffectDef>,
    /// `param:<id>` → value. A point is in pixels of the layer the effect
    /// goes on, from its top left corner; one listed in `fractions` is a
    /// fraction of that layer's size.
    #[serde(default)]
    pub values: std::collections::BTreeMap<String, Value>,
    /// Keys relative to the playhead, in composition time.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub keys: std::collections::BTreeMap<String, Vec<(Time, Keyframe)>>,
    /// `param:<id>` → expression.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub expressions: std::collections::BTreeMap<String, String>,
    /// The pixel aspect ratio of the layer the points are pixels of (AE
    /// presets): a layer with another gets them as wide on the screen.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pixel_aspect: Option<f64>,
    /// The points of `values` that are fractions of the layer's size (AE
    /// presets: those with an expression).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fractions: Vec<String>,
}

impl PresetEffect {
    /// What makes `attr`'s point one of `layer`: a factor for x and one for y.
    fn point_scale(&self, stage: &Stage, layer: &PrimPath, attr: &str) -> Option<[f64; 2]> {
        if self.fractions.iter().any(|f| f == attr) {
            return layer_size(stage, layer);
        }
        let own = layer_aspect(stage, layer);
        self.pixel_aspect.map(|from| [from / own, 1.0])
    }
}

/// A layer property an animation preset sets (AE presets: Transform, …).
#[derive(Clone, Debug, Default, Serialize, Deserialize, JsonSchema)]
pub struct PresetProperty {
    /// The layer attribute (`transform:position`, `opacity` …).
    pub attr: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<Value>,
    /// Keys relative to the playhead, in composition time.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub keys: Vec<(Time, Keyframe)>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expression: Option<String>,
    /// The pixel aspect ratio of the comp a position is in (AE presets): a
    /// comp with another gets it as wide on the screen.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pixel_aspect: Option<f64>,
}

/// A Photoshop layer style an animation preset turns on (AE presets: Layer
/// Styles ▸ Drop Shadow …), with the values it stores.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct PresetStyle {
    /// `dropShadow`, `outerGlow` … ([`bae_model::layer_styles::GROUPS`]).
    pub style: String,
    /// `param:<id>` → value.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub values: std::collections::BTreeMap<String, Value>,
}

/// Layer contents an animation preset adds (AE presets: masks, shape items,
/// text animators): a tree for the layer's `container` folder. Mask paths
/// are pixels from the middle of the layer (as AE keeps them).
#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
pub struct PresetLayerContent {
    /// `masks`, `contents` or `animators`.
    pub container: String,
    pub tree: bae_model::PrimTree,
}

/// How the keyframes of a preset that was saved from a clip lie on another one (Premiere's Save
/// Preset). They are as far from the clip's beginning as they were, or from its end.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Anchor {
    /// From the beginning, and farther apart as much as the clip is longer.
    #[default]
    Scale,
    In,
    Out,
}

/// What a preset saved from a clip knows of that.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Placed {
    pub anchor: Anchor,
    /// How much of its source the clip showed.
    pub length: Time,
}

impl Anchor {
    /// What its keyframes are counted from, on a clip that shows `from` to `to` of its source.
    pub fn zero(self, (from, to): (Time, Time)) -> Time {
        match self {
            Anchor::Out => to,
            Anchor::In | Anchor::Scale => from,
        }
    }
}

impl Placed {
    /// Where on the source of a clip that shows `from` to `to` of it a keyframe comes to be that
    /// is saved as `offset`.
    pub fn at(&self, offset: Time, span: (Time, Time)) -> Time {
        let offset = match self.anchor {
            Anchor::Scale => {
                let by = (span.1 - span.0).0 as f64 / self.length.0.max(1) as f64;
                Time((offset.0 as f64 * by).round() as i64)
            }
            Anchor::In | Anchor::Out => offset,
        };
        self.anchor.zero(span) + offset
    }
}

/// Animation ▸ Apply Animation Preset (and double-click in Effects & Presets):
/// the preset's effects with their values, added to each layer.
pub struct ApplyPreset {
    defs: Arc<Registry<EffectDef>>,
}

impl ApplyPreset {
    pub fn new(defs: Arc<Registry<EffectDef>>) -> Self {
        Self { defs }
    }
}

#[derive(Deserialize, JsonSchema)]
pub struct ApplyPresetParams {
    /// Layers, or clips of a sequence: those take the effects, and the properties clips have.
    pub layers: Vec<PrimPath>,
    #[serde(default)]
    pub effects: Vec<PresetEffect>,
    /// Layer properties the preset sets.
    #[serde(default)]
    pub properties: Vec<PresetProperty>,
    /// Layer styles the preset turns on.
    #[serde(default)]
    pub styles: Vec<PresetStyle>,
    /// Layer contents the preset adds.
    #[serde(default)]
    pub contents: Vec<PresetLayerContent>,
    #[serde(default)]
    pub time: Time,
    /// With no `layers`: a new layer in this comp, named after the preset,
    /// takes it (AE: a preset double-clicked with no layer selected).
    #[serde(default)]
    pub new_layer: Option<NewPresetLayer>,
}

impl ApplyPresetParams {
    /// Source Text, Animators, Path or More Options: AE puts such a preset
    /// applied with no layer on a new text layer.
    fn has_text(&self) -> bool {
        let unmapped = bae_interop_ae::names::encode_names(&["ADBE Text Properties"]);
        self.contents.iter().any(|c| c.container == "animators")
            || self.properties.iter().any(|p| {
                p.attr.starts_with(&unmapped)
                    || bae_model::schema::attr_def(&PrimType::LAYER, &p.attr)
                        .is_some_and(|d| d.kinds == ["text"])
            })
    }
}

/// The layer [`ApplyPreset`] makes for a preset applied with no layer: a
/// text layer for a preset with text properties, a shape layer for one with
/// shapes (AE), else a comp-size solid.
#[derive(Deserialize, JsonSchema)]
pub struct NewPresetLayer {
    pub comp: PrimPath,
    pub name: String,
    /// A text layer even for a preset without text properties.
    #[serde(default)]
    pub text: bool,
}

impl bae_model::Command for ApplyPreset {
    type Params = ApplyPresetParams;
    type Output = EffectsOutput;
    const ID: &'static str = "effect.apply_preset";
    const TITLE: &'static str = "Apply Animation Preset";
    const DESCRIPTION: &'static str = "Apply an animation preset (AE: Animation > Apply Animation Preset, Effects & Presets): add its effects with their stored parameter values, keys and expressions to each layer or clip of a sequence, at the bottom of the stack, and set the layer properties it stores. Keys start at `time`. One undo step.";

    fn run(
        &self,
        tx: &mut Transaction<'_>,
        mut p: Self::Params,
    ) -> Result<EffectsOutput, CommandError> {
        if p.effects.is_empty()
            && p.properties.is_empty()
            && p.styles.is_empty()
            && p.contents.is_empty()
        {
            return Err(fail("the preset has nothing to apply"));
        }
        if p.layers.is_empty() {
            let Some(new) = &p.new_layer else {
                return Err(fail("no layers given"));
            };
            let kind = if new.text || p.has_text() {
                "text"
            } else if p.contents.iter().any(|c| c.container == query::CONTENTS) {
                "shape"
            } else {
                "solid"
            };
            let params = serde_json::from_value(serde_json::json!({
                "comp": new.comp, "kind": kind, "name": new.name,
            }))
            .map_err(|e| fail(e.to_string()))?;
            p.layers = vec![crate::layer::CreateLayer.run(tx, params)?.path];
        }
        // A pseudo effect is defined by the preset when the app does not
        // know it (AE's own effects never are).
        // (Those only Premiere has are defined by theirs too; they go on clips alone.)
        let mut clips = Vec::new();
        for layer in &p.layers {
            if !query::is_layer(tx.stage(), layer) && is_clip(tx.stage(), layer)? {
                clips.push(layer.clone());
            }
        }
        let of_clips = !clips.is_empty() && clips.len() == p.layers.len();
        let defs: Vec<Arc<EffectDef>> = p
            .effects
            .iter()
            .map(|e| {
                find_def(&self.defs, &e.match_name)
                    .or_else(|| {
                        e.definition
                            .clone()
                            .filter(|d| {
                                (of_clips || bae_model::effect::is_pseudo(&e.match_name))
                                    && d.match_name == e.match_name
                            })
                            .map(Arc::new)
                    })
                    .ok_or_else(|| fail(format!("unknown effect `{}`", e.match_name)))
            })
            .collect::<Result<_, _>>()?;
        ensure_unlocked(tx.stage(), &p.layers)?;
        let mut out = Vec::new();
        for layer in &p.layers {
            let clip = clips.contains(layer);
            if !clip && !query::is_layer(tx.stage(), layer) {
                return Err(fail(format!("{layer} is not a layer")));
            }
            for (e, def) in p.effects.iter().zip(&defs) {
                // Named like any new instance (AE numbers repeats).
                let effect = add_instance(tx, layer, def, None)?;
                if let Some(name) = e.name.as_deref().filter(|n| *n != def.name) {
                    let display = instance_name(tx.stage(), layer, name);
                    set(tx, &effect, "name", Value::String(display))?;
                }
                if find_def(&self.defs, &e.match_name).is_none()
                    && let Ok(json) = serde_json::to_string(def.as_ref())
                {
                    set(
                        tx,
                        &effect,
                        bae_model::effect::DEFINITION_ATTR,
                        Value::String(json),
                    )?;
                }
                if e.disabled {
                    set(tx, &effect, "enabled", Value::Bool(false))?;
                }
                // Parameters, and the Compositing Options of AE presets.
                let settable = |attr: &str| {
                    bae_model::effect::param_id(attr).is_some()
                        || bae_interop_ae::aep::is_compositing_attr(attr)
                };
                let is_point = |attr: &str| {
                    bae_model::effect::param_id(attr)
                        .and_then(|id| def.param(id))
                        .is_some_and(|p| matches!(p.kind, ParamKind::Point | ParamKind::Point3d))
                };
                let scale = |tx: &Transaction<'_>, attr: &str| {
                    is_point(attr)
                        .then(|| e.point_scale(tx.stage(), layer, attr))
                        .flatten()
                };
                for (attr, value) in &e.values {
                    if attr.starts_with("param:")
                        || bae_interop_ae::aep::is_compositing_attr(attr)
                        || attr == bae_model::effect::STATE_ATTR
                    {
                        let mut value = value.clone();
                        if let Some(by) = scale(tx, attr) {
                            value.scale_points(by);
                        }
                        set(tx, &effect, attr, value)?;
                    }
                }
                for (attr, keys) in &e.keys {
                    if !settable(attr) {
                        return Err(fail("expected an effect parameter for the preset keys"));
                    }
                    let by = scale(tx, attr);
                    for (offset, keyframe) in keys {
                        let time =
                            query::to_key_time(tx.stage(), &effect, p.time.saturating_add(*offset));
                        let mut keyframe = keyframe.clone();
                        if let Some(by) = by {
                            keyframe.scale_points(by);
                        }
                        tx.apply(Op::SetKeyframe {
                            path: effect.clone(),
                            attr: attr.clone(),
                            time,
                            keyframe,
                        })?;
                    }
                }
                for (attr, source) in &e.expressions {
                    if !settable(attr) {
                        return Err(fail(
                            "expected an effect parameter for the preset expressions",
                        ));
                    }
                    tx.apply(Op::SetExpression {
                        path: effect.clone(),
                        attr: attr.clone(),
                        expression: Some(bae_model::Expression::new(source.clone())),
                    })?;
                }
                out.push(effect);
            }
            // Contents (masks, shape items, text animators), each into its
            // folder where the layer has one (text animators: text layers).
            let mut placed: Vec<(PrimPath, PrimPath)> = Vec::new();
            for item in &p.contents {
                let from = PrimPath::new(&format!(
                    "{}/{}/{}",
                    bae_interop_ae::aep::PRESET_LAYER,
                    item.container,
                    item.tree.name
                ))
                .map_err(|e| fail(e.to_string()))?;
                let Some(parent) = crate::content::content_container(tx.stage(), layer, &from)
                else {
                    continue;
                };
                let mut tree = item.tree.clone();
                let sourced = tx
                    .stage()
                    .prim(layer)
                    .is_some_and(|v| v.value("source").is_some());
                // AE 26.2.1: a text or shape layer's middle is that of one
                // pixel.
                if item.container == "masks" {
                    let size = layer_size(tx.stage(), layer).filter(|_| sourced);
                    move_paths(&mut tree, size.unwrap_or([1.0, 1.0]).map(|v| v / 2.0));
                }
                let out = crate::content::PasteContent.run(
                    tx,
                    crate::content::PasteContentParams {
                        parent,
                        items: vec![crate::content::CopiedContent {
                            path: from.clone(),
                            tree,
                        }],
                        at: None,
                    },
                )?;
                placed.extend(out.prims.into_iter().map(|to| (from.clone(), to)));
            }
            // A reference to a part of the preset (a text path's mask)
            // follows it; none when the layer did not take that part.
            let follow = |v: &Value| -> Option<Value> {
                match v {
                    Value::PrimRef(r)
                        if r.as_str().starts_with(bae_interop_ae::aep::PRESET_LAYER) =>
                    {
                        placed
                            .iter()
                            .find_map(|(f, t)| r.reparent(f, t))
                            .map(Value::PrimRef)
                    }
                    v => Some(v.clone()),
                }
            };
            // The masks effects are limited to are there now.
            let added = out.len() - p.effects.len();
            for (e, effect) in p.effects.iter().zip(&out[added..]) {
                let mask = e.values.get(bae_model::effect::MASK_ATTR);
                if let Some(mask) = mask.and_then(follow) {
                    set(tx, effect, bae_model::effect::MASK_ATTR, mask)?;
                }
            }
            // A layer takes only the properties it has (text options: text
            // layers), as in AE.
            let kind = query::layer_kind(tx.stage(), layer);
            let has = |attr: &str| {
                if clip {
                    return bae_model::schema::attr_def(&PrimType::CLIP, attr).is_some();
                }
                bae_model::schema::attr_def(&PrimType::LAYER, attr).is_none_or(|d| {
                    d.kinds.is_empty() || kind.as_deref().is_some_and(|k| d.kinds.contains(&k))
                })
            };
            let per_char = |p: &PresetProperty| p.attr == bae_interop_ae::aep::PER_CHAR_3D;
            if p.properties.iter().any(|p| per_char(p) && has(&p.attr)) {
                set(tx, layer, "three_d", Value::Bool(true))?;
            }
            // A 2D layer does not get what only a 3D one has (AE 26.2.1).
            let three_d = tx.stage().prim(layer).is_some_and(|v| {
                query::static_value(&v, "three_d").and_then(|v| v.as_bool()) == Some(true)
            });
            let has = |attr: &str| {
                has(attr)
                    && (three_d
                        || !matches!(
                            attr,
                            "transform:rotation_x"
                                | "transform:rotation_y"
                                | "transform:orientation"
                        ))
            };
            for property in p.properties.iter().filter(|p| has(&p.attr)) {
                let by = property
                    .pixel_aspect
                    .map(|from| [from / comp_aspect(tx.stage(), layer), 1.0]);
                if let Some(value) = &property.value {
                    let Some(mut value) = follow(value) else {
                        continue;
                    };
                    if let Some(by) = by {
                        value.scale_points(by);
                    }
                    set(tx, layer, &property.attr, value)?;
                }
                if !property.keys.is_empty() {
                    crate::util::check_animatable(tx.stage(), layer, &property.attr)?;
                }
                tx.ensure_spec(layer)?;
                for (offset, keyframe) in &property.keys {
                    let time =
                        query::to_key_time(tx.stage(), layer, p.time.saturating_add(*offset));
                    let mut keyframe = keyframe.clone();
                    if let Some(by) = by {
                        keyframe.scale_points(by);
                    }
                    tx.apply(Op::SetKeyframe {
                        path: layer.clone(),
                        attr: property.attr.clone(),
                        time,
                        keyframe,
                    })?;
                }
                if let Some(source) = &property.expression {
                    tx.apply(Op::SetExpression {
                        path: layer.clone(),
                        attr: property.attr.clone(),
                        expression: Some(bae_model::Expression::new(source.clone())),
                    })?;
                }
            }
            for style in p.styles.iter().filter(|_| !clip) {
                crate::layer_styles::EditStyles.run(
                    tx,
                    crate::layer_styles::Params {
                        layers: vec![layer.clone()],
                        operation: crate::layer_styles::Operation::Add {
                            style: style.style.clone(),
                        },
                    },
                )?;
                let prim = child(layer, bae_model::layer_styles::PRIM)?;
                for (attr, value) in &style.values {
                    set(tx, &prim, attr, value.clone())?;
                }
            }
        }
        Ok(EffectsOutput { effects: out })
    }
}

/// Moves the paths of `tree` and its children `by` pixels.
fn move_paths(tree: &mut bae_model::PrimTree, by: [f64; 2]) {
    let shift = |v: &mut Value| {
        if let Value::Bezier(b) = v {
            for p in &mut std::sync::Arc::make_mut(b).vertices {
                *p = [p[0] + by[0], p[1] + by[1]];
            }
        }
    };
    for spec in tree.spec.attrs.values_mut() {
        spec.value.iter_mut().for_each(shift);
        for k in spec.keyframes.values_mut() {
            shift(&mut k.value);
        }
    }
    tree.children.iter_mut().for_each(|c| move_paths(c, by));
}

/// The value a new (or reset) instance of `param` starts with on `layer`.
/// Relative point defaults ([`bae_model::ParamFlags::relative_default`]) are
/// scaled by the effect input size (the comp for shapes and text). AE point
/// defaults measured on a 640 × 360 reference layer are scaled the same way.
/// A path parameter starts on one of the layer's masks where AE starts it on
/// one (Stroke's Path: the first), a layer parameter unset
/// ([`bae_model::ParamFlags::default_ref`]).
pub fn instance_default(
    stage: &Stage,
    layer: &PrimPath,
    param: &bae_model::EffectParamDef,
) -> Option<Value> {
    if matches!(param.kind, bae_model::ParamKind::Path) {
        let n = usize::try_from(param.flags.default_ref).ok()?;
        let masks = stage.children(&layer.child("masks").ok()?);
        return masks.get(n.checked_sub(1)?).cloned().map(Value::PrimRef);
    }
    let space = param.flags.point_default_space();
    if space == PointDefaultSpace::Pixels {
        return param.default.clone();
    }
    match (&param.default, layer_size(stage, layer)) {
        (Some(Value::Vec2(xy)), Some(s)) => Some(Value::Vec2(space.layer_pixels(*xy, s))),
        (Some(Value::Vec3([x, y, z])), Some(s)) if space == PointDefaultSpace::LayerFraction => {
            // (AE: z of the height.)
            let [x, y] = space.layer_pixels([*x, *y], s);
            Some(Value::Vec3([x, y, z * s[1]]))
        }
        _ => param.default.clone(),
    }
}

/// A layer's effect input is comp-sized for shapes, text, collapsed pre-comps
/// and continuously rasterized vector footage, even when an imported layer
/// also carries a source reference.
pub fn effects_in_comp_space(stage: &Stage, layer: &PrimPath) -> bool {
    stage
        .prim(layer)
        .is_some_and(|v| bae_model::effect::layer_effects_in_comp_space(stage, &v))
}

/// Dimensions used to resolve relative effect point defaults.
fn layer_size(stage: &Stage, layer: &PrimPath) -> Option<[f64; 2]> {
    let source_size = stage
        .prim(layer)
        .filter(|_| !effects_in_comp_space(stage, layer))
        .and_then(|v| {
            crate::layer::source_size_and_duration(stage, v.value("source")?.as_prim_ref()?)
        })
        .map(|(size, _)| size)
        .filter(|[w, h]| *w > 0. && *h > 0.);
    source_size.or_else(|| {
        let comp = query::comp_info(stage, &query::owning_comp(stage, layer)?)?;
        Some([f64::from(comp.width), f64::from(comp.height)])
    })
}

/// The pixel aspect ratio of `layer`'s comp.
fn comp_aspect(stage: &Stage, layer: &PrimPath) -> f64 {
    query::owning_comp(stage, layer)
        .and_then(|c| query::comp_info(stage, &c))
        .map_or(1.0, |c| c.pixel_aspect)
}

/// The pixel aspect ratio of the pixels `layer`'s effects work on, as AE
/// counts it for a preset's points: a text or shape layer's is 1 in any comp
/// (AE 26.2.1).
fn layer_aspect(stage: &Stage, layer: &PrimPath) -> f64 {
    let source = stage
        .prim(layer)
        .filter(|_| !effects_in_comp_space(stage, layer))
        .and_then(|v| v.value("source")?.as_prim_ref().cloned());
    let Some(source) = source else {
        return 1.0;
    };
    match query::comp_info(stage, &source) {
        Some(comp) => comp.pixel_aspect,
        None => stage
            .prim(&source)
            .and_then(|v| query::static_value(&v, "pixel_aspect")?.as_f64())
            .filter(|a| *a > 0.0)
            .unwrap_or(1.0),
    }
}

pub(crate) fn add_instance(
    tx: &mut Transaction<'_>,
    layer: &PrimPath,
    def: &EffectDef,
    index: Option<usize>,
) -> Result<PrimPath, CommandError> {
    let folder = child(layer, EFFECTS_FOLDER)?;
    if !tx.stage().has_prim(&folder) {
        create(tx, &folder, PrimType::FOLDER, None)?;
    }
    let display = instance_name(tx.stage(), layer, &def.name);
    let name = query::unique_child_name(tx.stage(), &folder, &def.name);
    let path = child(&folder, &name)?;
    let count = effects_of(tx.stage(), layer).len();
    create(tx, &path, PrimType::EFFECT, index.map(|i| i.min(count)))?;
    set(
        tx,
        &path,
        "match_name",
        Value::String(def.match_name.clone()),
    )?;
    set(tx, &path, "name", Value::String(display))?;
    if let Some(plugin) = &def.plugin {
        set(tx, &path, "plugin:id", Value::String(plugin.id.clone()))?;
        set(
            tx,
            &path,
            "plugin:version",
            Value::String(plugin.version.clone()),
        )?;
    }
    for param in &def.params {
        if param.kind.value_type().is_none() {
            continue;
        }
        if let Some(value) = instance_default(tx.stage(), layer, param) {
            set(tx, &path, &param_attr(param.id), value)?;
        }
    }
    Ok(path)
}

// ---------------------------------------------------------------------------

pub struct RemoveEffects;

#[derive(Deserialize, JsonSchema)]
pub struct RemoveEffectsParams {
    /// Effect instances to delete (AE: select effects, Delete).
    pub effects: Vec<PrimPath>,
}

impl bae_model::Command for RemoveEffects {
    type Params = RemoveEffectsParams;
    type Output = ();
    const ID: &'static str = "effect.remove";
    const TITLE: &'static str = "Remove Effect";
    const DESCRIPTION: &'static str =
        "Delete effect instances (with their keyframes and expressions).";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<(), CommandError> {
        for e in &p.effects {
            let layer = require_effect(tx.stage(), e)?;
            ensure_unlocked(tx.stage(), [&layer])?;
        }
        delete_all(tx, &p.effects)
    }
}

/// Deletes `paths` in every sublayer that has a spec for them, with what a
/// comp's Essential Graphics list publishes of them.
pub(crate) fn delete_all(tx: &mut Transaction<'_>, paths: &[PrimPath]) -> Result<(), CommandError> {
    let comps = crate::essential::comps_around(tx.stage(), paths);
    delete_everywhere(tx, paths)?;
    crate::essential::forget_deleted(tx, &comps)
}

/// Deletes `paths` in every sublayer that has a spec for them.
pub(crate) fn delete_everywhere(
    tx: &mut Transaction<'_>,
    paths: &[PrimPath],
) -> Result<(), CommandError> {
    for path in paths {
        let stack: Vec<_> = tx.stage().layer_stack().to_vec();
        for id in stack {
            if tx.stage().sublayer(&id).is_some_and(|s| s.has_spec(path)) {
                tx.apply_to(&id, Op::DeletePrim { path: path.clone() })?;
            }
        }
    }
    Ok(())
}

pub struct RemoveAllEffects;

#[derive(Deserialize, JsonSchema)]
pub struct RemoveAllEffectsParams {
    /// Layers whose effects are all deleted.
    pub layers: Vec<PrimPath>,
}

impl bae_model::Command for RemoveAllEffects {
    type Params = RemoveAllEffectsParams;
    type Output = ();
    const ID: &'static str = "effect.remove_all";
    const TITLE: &'static str = "Remove All Effects";
    const DESCRIPTION: &'static str =
        "Delete every effect of the layers (AE: Effect > Remove All).";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<(), CommandError> {
        ensure_unlocked(tx.stage(), &p.layers)?;
        let mut all = Vec::new();
        for layer in &p.layers {
            all.extend(effects_of(tx.stage(), layer));
        }
        delete_all(tx, &all)
    }
}

// ---------------------------------------------------------------------------

pub struct ReorderEffects;

#[derive(Deserialize, JsonSchema)]
pub struct ReorderEffectsParams {
    /// Effects of one layer to move; they keep their relative order.
    pub effects: Vec<PrimPath>,
    /// Where the first moved effect ends up, 0 = top of the stack.
    pub index: usize,
}

impl bae_model::Command for ReorderEffects {
    type Params = ReorderEffectsParams;
    type Output = ();
    const ID: &'static str = "effect.reorder";
    const TITLE: &'static str = "Reorder Effects";
    const DESCRIPTION: &'static str = "Move effects within their layer's stack (AE: drag effects in Effect Controls or the timeline). Effects render top to bottom.";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<(), CommandError> {
        let mut layer: Option<PrimPath> = None;
        for e in &p.effects {
            let l = require_effect(tx.stage(), e)?;
            match &layer {
                Some(prev) if prev != &l => {
                    return Err(fail("effects must belong to the same layer"));
                }
                _ => layer = Some(l),
            }
        }
        let layer = layer.ok_or_else(|| fail("no effects given"))?;
        ensure_unlocked(tx.stage(), [&layer])?;
        let mut order: Vec<PrimPath> = effects_of(tx.stage(), &layer)
            .into_iter()
            .filter(|e| !p.effects.contains(e))
            .collect();
        let moved: Vec<PrimPath> = effects_of(tx.stage(), &layer)
            .into_iter()
            .filter(|e| p.effects.contains(e))
            .collect();
        let at = p.index.min(order.len());
        order.splice(at..at, moved);
        crate::layer::apply_order(tx, &child(&layer, EFFECTS_FOLDER)?, &order)
    }
}

// ---------------------------------------------------------------------------

pub struct SetEffectsEnabled;

#[derive(Deserialize, JsonSchema)]
pub struct SetEffectsEnabledParams {
    /// Effect instances.
    pub effects: Vec<PrimPath>,
    /// On (the effect renders) or off (AE: the fx switch next to the effect's
    /// name in Effect Controls or the timeline).
    pub enabled: bool,
}

impl bae_model::Command for SetEffectsEnabled {
    type Params = SetEffectsEnabledParams;
    type Output = ();
    const ID: &'static str = "effect.set_enabled";
    const TITLE: &'static str = "Effect On/Off";
    const DESCRIPTION: &'static str =
        "Turn effect instances on or off (AE: the fx switch of an effect).";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<(), CommandError> {
        for e in &p.effects {
            let layer = require_effect(tx.stage(), e)?;
            ensure_unlocked(tx.stage(), [&layer])?;
            set(tx, e, "enabled", Value::Bool(p.enabled))?;
        }
        Ok(())
    }
}

// ---------------------------------------------------------------------------

pub struct ResetEffects {
    defs: Arc<Registry<EffectDef>>,
}

impl ResetEffects {
    /// The command, reading defaults from `defs`.
    pub fn new(defs: Arc<Registry<EffectDef>>) -> Self {
        Self { defs }
    }
}

#[derive(Deserialize, JsonSchema)]
pub struct ResetEffectsParams {
    /// Effect instances.
    pub effects: Vec<PrimPath>,
    /// Layer time (flicks) for parameters that have keyframes: they get a
    /// keyframe with the default value there (AE); others become static.
    #[serde(default)]
    pub time: Time,
    /// The parameters of one that is not among the program's effects (as `effect.apply` has it).
    #[serde(default)]
    pub definition: Option<EffectDef>,
}

impl bae_model::Command for ResetEffects {
    type Params = ResetEffectsParams;
    type Output = ();
    const ID: &'static str = "effect.reset";
    const TITLE: &'static str = "Reset";
    const DESCRIPTION: &'static str = "Set every parameter of effect instances back to its default (AE: Reset in Effect Controls). Keyframed parameters get a default keyframe at `time`.";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<(), CommandError> {
        for e in &p.effects {
            let layer = require_effect(tx.stage(), e)?;
            ensure_unlocked(tx.stage(), [&layer])?;
            let match_name = tx
                .stage()
                .prim(e)
                .and_then(|v| v.attr("match_name").and_then(|a| a.value.clone()))
                .and_then(|v| v.as_str().map(str::to_owned))
                .unwrap_or_default();
            let given = p.definition.as_ref();
            let given = given.filter(|def| def.match_name == match_name);
            let def = find_def(&self.defs, &match_name)
                .or_else(|| Some(Arc::new(given?.clone())))
                .ok_or_else(|| fail(format!("unknown effect `{match_name}`")))?;
            let controls = bae_model::effect::AEX_CONTROLS_ATTR;
            if tx
                .stage()
                .prim(e)
                .is_some_and(|p| p.attr(controls).is_some())
            {
                write_attr(
                    tx,
                    e,
                    controls,
                    AttrSpec::with_value(Value::String("{}".into())),
                )?;
            }
            for param in &def.params {
                let Some(default) = instance_default(tx.stage(), &layer, param) else {
                    continue;
                };
                let attr = param_attr(param.id);
                let animated = tx
                    .stage()
                    .prim(e)
                    .and_then(|v| v.attr(&attr).cloned())
                    .is_some_and(|a| a.is_animated());
                if animated {
                    tx.ensure_spec(e)?;
                    tx.apply(Op::SetKeyframe {
                        path: e.clone(),
                        attr,
                        time: p.time,
                        keyframe: Keyframe::linear(default),
                    })?;
                } else {
                    write_attr(tx, e, &attr, AttrSpec::with_value(default))?;
                }
            }
        }
        Ok(())
    }
}

// ---------------------------------------------------------------------------

pub struct DuplicateEffects;

#[derive(Deserialize, JsonSchema)]
pub struct DuplicateEffectsParams {
    /// Effect instances; each copy goes directly below its original.
    pub effects: Vec<PrimPath>,
}

impl bae_model::Command for DuplicateEffects {
    type Params = DuplicateEffectsParams;
    type Output = EffectsOutput;
    const ID: &'static str = "effect.duplicate";
    const TITLE: &'static str = "Duplicate";
    const DESCRIPTION: &'static str = "Duplicate effect instances with their values, keyframes and expressions (AE: Edit > Duplicate with effects selected).";

    fn run(
        &self,
        tx: &mut Transaction<'_>,
        p: Self::Params,
    ) -> Result<EffectsOutput, CommandError> {
        let mut out = Vec::new();
        for e in &p.effects {
            let layer = require_effect(tx.stage(), e)?;
            ensure_unlocked(tx.stage(), [&layer])?;
            let folder = child(&layer, EFFECTS_FOLDER)?;
            let base = query::display_name_of(tx.stage(), e);
            let base = base_name(&base);
            let display = instance_name(tx.stage(), &layer, base);
            let name = query::unique_child_name(tx.stage(), &folder, base);
            let path = child(&folder, &name)?;
            // Right below the original among the folder's children.
            let index = tx
                .stage()
                .children(&folder)
                .iter()
                .position(|x| x == e)
                .map(|i| i + 1);
            let tree = composed_tree(tx.stage(), e);
            insert(tx, &path, tree, index, Place::Below(e))?;
            set(tx, &path, "name", Value::String(display))?;
            out.push(path);
        }
        Ok(EffectsOutput { effects: out })
    }
}

// ---------------------------------------------------------------------------

pub struct PasteEffects;

#[derive(Deserialize, JsonSchema)]
pub struct PasteEffectsParams {
    /// Layers to paste onto (each gets the effects), or clips of a sequence.
    pub layers: Vec<PrimPath>,
    /// Copied effect instances (their trees), in stack order.
    pub effects: Vec<bae_model::PrimTree>,
    /// Effects selected on the target layers: a selected effect of the same
    /// kind as a pasted one is replaced in place (AE).
    #[serde(default)]
    pub selected: Vec<PrimPath>,
}

impl bae_model::Command for PasteEffects {
    type Params = PasteEffectsParams;
    type Output = EffectsOutput;
    const ID: &'static str = "effect.paste";
    const TITLE: &'static str = "Paste";
    const DESCRIPTION: &'static str = "Paste copied effects onto layers as AE does: at the bottom of each layer's stack, with their values, keyframes and expressions; a selected effect of the same kind is replaced in place, and a single pasted effect replaces the layer's only effect of its kind.";

    fn run(
        &self,
        tx: &mut Transaction<'_>,
        p: Self::Params,
    ) -> Result<EffectsOutput, CommandError> {
        ensure_unlocked(tx.stage(), p.layers.iter())?;
        for layer in &p.layers {
            is_clip(tx.stage(), layer)?;
        }
        let kind = |tree: &bae_model::PrimTree| match tree.spec.attrs.get("match_name") {
            Some(AttrSpec {
                value: Some(Value::String(m)),
                ..
            }) => m.clone(),
            _ => String::new(),
        };
        let mut out = Vec::new();
        for layer in &p.layers {
            let present = effects_of(tx.stage(), layer);
            let match_of = |stage: &Stage, e: &PrimPath| {
                stage
                    .prim(e)
                    .and_then(|v| v.value("match_name").cloned())
                    .and_then(|v| match v {
                        Value::String(s) => Some(s),
                        _ => None,
                    })
                    .unwrap_or_default()
            };
            // What each pasted effect replaces (AE 26.2, docs/reference/ae/
            // interaction/effects-selection-clipboard.md).
            let mut free: Vec<PrimPath> = p
                .selected
                .iter()
                .filter(|e| present.contains(e))
                .cloned()
                .collect();
            if free.is_empty() && p.effects.len() == 1 {
                let same: Vec<&PrimPath> = present
                    .iter()
                    .filter(|e| match_of(tx.stage(), e) == kind(&p.effects[0]))
                    .collect();
                if let [only] = same[..] {
                    free.push(only.clone());
                }
            }
            for tree in &p.effects {
                let replaced = free
                    .iter()
                    .position(|e| match_of(tx.stage(), e) == kind(tree))
                    .map(|i| free.remove(i));
                out.push(paste_one(tx, layer, tree, replaced.as_ref())?);
            }
        }
        Ok(EffectsOutput { effects: out })
    }
}

/// One copied effect onto `layer`: in place of `replaced`, else at the bottom.
/// Named as copied unless another effect has the name (then the next free
/// number); the prim is new even when it replaces one, so the caller sees it.
fn paste_one(
    tx: &mut Transaction<'_>,
    layer: &PrimPath,
    tree: &bae_model::PrimTree,
    replaced: Option<&PrimPath>,
) -> Result<PrimPath, CommandError> {
    let folder = child(layer, EFFECTS_FOLDER)?;
    if !tx.stage().has_prim(&folder) {
        create(tx, &folder, PrimType::FOLDER, None)?;
    }
    let copied = match tree.spec.attrs.get("name") {
        Some(AttrSpec {
            value: Some(Value::String(n)),
            ..
        }) => n.clone(),
        _ => tree.name.clone(),
    };
    let taken = effects_of(tx.stage(), layer)
        .iter()
        .filter(|e| Some(*e) != replaced)
        .any(|e| query::display_name_of(tx.stage(), e) == copied);
    let display = if taken {
        instance_name(tx.stage(), layer, base_name(&copied))
    } else {
        copied
    };
    let name = query::unique_child_name(tx.stage(), &folder, base_name(&display));
    let path = child(&folder, &name)?;
    let index = match replaced {
        Some(e) => {
            let at = tx.stage().children(&folder).iter().position(|x| x == e);
            delete_all(tx, std::slice::from_ref(e))?;
            at
        }
        None => None,
    };
    let place = index.map_or(Place::Last, Place::At);
    insert(tx, &path, tree.clone(), index, place)?;
    set(tx, &path, "name", Value::String(display))?;
    Ok(path)
}

/// "Gaussian Blur 2" → "Gaussian Blur" (AE numbers copies from the base name).
fn base_name(name: &str) -> &str {
    match name.rsplit_once(' ') {
        Some((base, n)) if !base.is_empty() && n.parse::<u32>().is_ok() => base,
        _ => name,
    }
}

// ---------------------------------------------------------------------------

/// Writes one undoable null layer and its three AE Slider Control effects.
pub struct AudioAmplitude {
    defs: Arc<Registry<EffectDef>>,
}

#[derive(Deserialize, JsonSchema)]
pub struct AudioAmplitudeParams {
    pub comp: PrimPath,
    pub first: i64,
    pub amplitudes: Vec<[f64; 2]>,
    pub layer_name: String,
    pub channel_names: [String; 3],
}

impl bae_model::Command for AudioAmplitude {
    type Params = AudioAmplitudeParams;
    type Output = crate::LayerOutput;
    const ID: &'static str = "audio.create_amplitude_layer";
    const TITLE: &'static str = "Convert Audio to Keyframes";
    const DESCRIPTION: &'static str = "Create an Audio Amplitude null with frame-sampled left, right and combined Slider Control keyframes.";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<Self::Output, CommandError> {
        let info =
            query::comp_info(tx.stage(), &p.comp).ok_or_else(|| fail("composition missing"))?;
        if p.first < 0
            || p.first.saturating_add(p.amplitudes.len() as i64) > info.frame_count()
            || p.amplitudes.is_empty()
            || p.amplitudes
                .iter()
                .flatten()
                .any(|v| !v.is_finite() || *v < 0.0)
        {
            return Err(fail("invalid audio amplitudes"));
        }
        let def = find_def(&self.defs, "ADBE Slider Control")
            .ok_or_else(|| fail("Slider Control missing"))?;
        let params = crate::layer::CreateLayerParams {
            comp: p.comp,
            kind: bae_model::LayerKind::Null,
            name: Some(p.layer_name),
            source: None,
            index: None,
            color: None,
            solids_folder_name: None,
            solids_folder_label: None,
            size: None,
            pixel_aspect: None,
            text: None,
            font_size: None,
            shape: None,
            position: None,
            defaults: crate::layer::NewLayerDefaults::default(),
            camera: None,
            light: None,
            position_3d: None,
            point_of_interest: None,
        };
        let layer = crate::CreateLayer.run(tx, params)?;
        for (ch, name) in p.channel_names.into_iter().enumerate() {
            let effect = add_instance(tx, &layer.path, &def, None)?;
            set(tx, &effect, "name", Value::String(name))?;
            let mut spec = AttrSpec::default();
            for (i, &[left, right]) in p.amplitudes.iter().enumerate() {
                let value = match ch {
                    0 => left,
                    1 => right,
                    _ => (left + right) * 0.5,
                };
                let t = info.frame_rate.frame_to_time(p.first + i as i64);
                spec.keyframes
                    .insert(t, Keyframe::linear(Value::Float(value)));
            }
            write_attr(tx, &effect, &param_attr(1), spec)?;
        }
        Ok(layer)
    }
}

/// The effect commands, reading definitions from `defs` (the app's
/// `Registry<EffectDef>`).
pub fn effect_commands(defs: Arc<Registry<EffectDef>>) -> Vec<Arc<dyn DynCommand>> {
    let mut r = CommandRegistry::new();
    register_effect_commands(&mut r, defs);
    let ids: Vec<String> = r.infos().map(|i| i.id.clone()).collect();
    ids.iter().filter_map(|id| r.get(id).cloned()).collect()
}

/// Registers the effect commands into `r`.
pub fn register_effect_commands(r: &mut CommandRegistry, defs: Arc<Registry<EffectDef>>) {
    let found = defs.clone();
    let lookup: bae_interop_ae::Effects =
        Arc::new(move |m: &str| find_def(&found, m).map(|d| (*d).clone()));
    let results = [
        r.register(ApplyEffect::new(defs.clone())),
        r.register(crate::roto::Stroke(defs.clone())),
        r.register(ApplyPreset::new(defs.clone())),
        r.register(crate::graphics::CaptionsToGraphics::new(defs.clone())),
        r.register(crate::sound_parts::SoundPart::new(defs.clone())),
        r.register(crate::tracker::ApplyTrack(defs.clone())),
        r.register(RemoveEffects),
        r.register(RemoveAllEffects),
        r.register(ReorderEffects),
        r.register(SetEffectsEnabled),
        r.register(AudioAmplitude { defs: defs.clone() }),
        r.register(crate::point_nulls::NullControllers { defs: defs.clone() }),
        r.register(ResetEffects::new(defs.clone())),
        r.register(crate::stereo_rig::CreateStereoRig { defs: defs.clone() }),
        r.register(crate::light_background::CreateEnvironmentBackground { defs: defs.clone() }),
        r.register(crate::layer_instance::Create3dInstance { defs: defs.clone() }),
        r.register(DuplicateEffects),
        r.register(crate::renumber::RenumberParams(defs.clone())),
        r.register(PasteEffects),
        // File ▸ Import ▸ AE Project: effects BAE has get their parameter
        // types; the others import as placeholders.
        r.register(bae_interop_ae::ImportAe::new(lookup.clone())),
        // Import Adobe Premiere Project, Final Cut Pro XML, OpenTimelineIO.
        r.register(bae_interop_edit::ImportTimeline { effects: lookup }),
    ];
    for res in results {
        res.expect("effect command IDs are unique");
    }
}
