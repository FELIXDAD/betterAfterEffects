//! Keyframe commands: the stopwatch (`attr.set_animated`), value edits at a time
//! (`attr.set_at`), AE's keyframe assistants (`key.ease`, `key.set_interpolation`,
//! `key.move`, `key.delete`, `key.reverse`, `key.paste`) and free keyframe edits
//! (`key.edit`: the Graph Editor, keyframe dialogs).
//!
//! Commands that change keyframe times or values recompute AE's automatic values
//! afterwards (temporal / spatial auto-Bezier, roving key times; see
//! [`bae_anim::edit`]), so the stored keyframes stay what AE would store.
//!
//! **Time base.** Keyframe times are the times stored in the model: layer time for
//! layer attributes and the prims below a layer, comp time for comp attributes
//! (`docs/spec/data-model.md` §10). Use [`crate::query::to_key_time`] to convert a
//! comp time.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};

use bae_model::effect::param_attr;
use bae_model::{
    AttrSpec, Command, CommandError, Ease, Interpolation, Keyframe, ModelError, PrimPath, Time,
    Transaction, Value,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::query;
use crate::util::{check_animatable, ensure_unlocked, fail, write_attr};

/// One keyframe, identified by its attribute and keyframe time.
#[derive(
    Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, JsonSchema,
)]
pub struct KeyRef {
    pub path: PrimPath,
    pub attr: String,
    /// Keyframe time in flicks (layer time for layer attributes).
    pub time: Time,
}

impl KeyRef {
    pub fn new(path: PrimPath, attr: impl Into<String>, time: Time) -> Self {
        KeyRef {
            path,
            attr: attr.into(),
            time,
        }
    }
}

/// Output of commands that move or create keyframes: where they are now.
#[derive(Clone, Debug, Default, Serialize, Deserialize, JsonSchema)]
pub struct KeysOutput {
    pub keys: Vec<KeyRef>,
}

type Group = ((PrimPath, String), Vec<Time>);

/// Group keyframe refs by attribute, in first-seen order.
fn group(keys: &[KeyRef]) -> Vec<Group> {
    let mut out: Vec<Group> = Vec::new();
    for k in keys {
        let id = (k.path.clone(), k.attr.clone());
        match out.iter_mut().find(|(g, _)| g == &id) {
            Some((_, times)) => {
                if !times.contains(&k.time) {
                    times.push(k.time);
                }
            }
            None => out.push((id, vec![k.time])),
        }
    }
    out
}

/// The composed opinion of an attribute, requiring every time in `times` to be a
/// keyframe.
fn animated_spec(
    tx: &Transaction<'_>,
    path: &PrimPath,
    attr: &str,
    times: &[Time],
) -> Result<AttrSpec, CommandError> {
    let spec = query::attr_spec(tx.stage(), path, attr)
        .cloned()
        .unwrap_or_default();
    for t in times {
        if !spec.keyframes.contains_key(t) {
            return Err(ModelError::KeyframeNotFound {
                path: path.clone(),
                attr: attr.to_owned(),
                time: *t,
            }
            .into());
        }
    }
    Ok(spec)
}

/// Recompute AE's automatic keyframe values of `attr` (auto-Bezier eases and
/// tangents, roving times) after its keyframes changed.
/// Preferences > Composition > Default Spatial Interpolation to Linear (on by
/// default). When off, new keyframes of spatial properties (Position, Anchor Point …)
/// get Auto Bezier spatial interpolation, as in AE. The UI sets it from the
/// preferences; the commands read it when they create keyframes.
static DEFAULT_SPATIAL_LINEAR: AtomicBool = AtomicBool::new(true);

/// Set the Default Spatial Interpolation to Linear preference (see above).
pub fn set_default_spatial_linear(on: bool) {
    DEFAULT_SPATIAL_LINEAR.store(on, Ordering::Relaxed);
}

/// A new keyframe of `attr` (keyframes `spec`): linear in time; spatially linear or
/// Auto Bezier as the preference says. A text, a switch or a choice has nothing
/// between two keys: Hold (AE 26.2.1).
pub(crate) fn new_key(attr: &str, spec: &AttrSpec, value: Value) -> Keyframe {
    if matches!(
        value,
        Value::TextDocument(_) | Value::Bool(_) | Value::Enum(_)
    ) {
        return Keyframe::hold(value);
    }
    let mut k = Keyframe::linear(value);
    if !DEFAULT_SPATIAL_LINEAR.load(Ordering::Relaxed)
        && bae_anim::schema::curve_kind(attr, spec) == bae_anim::CurveKind::Spatial
    {
        k.flags.spatial_auto_bezier = true;
        k.flags.spatial_continuous = true;
    }
    k
}

pub(crate) fn refresh_auto(attr: &str, spec: &mut AttrSpec) {
    if spec.keyframes.len() < 2 {
        return;
    }
    let auto = spec
        .keyframes
        .values()
        .any(|k| k.flags.temporal_auto_bezier || k.flags.spatial_auto_bezier || k.flags.roving);
    if auto {
        let kind = bae_anim::schema::curve_kind(attr, spec);
        spec.keyframes = bae_anim::edit::update_auto_values(&spec.keyframes, kind);
    }
}

fn check_value(
    tx: &Transaction<'_>,
    path: &PrimPath,
    attr: &str,
    v: &Value,
) -> Result<(), CommandError> {
    let ty = tx.stage().prim(path).and_then(|p| p.prim_type().cloned());
    bae_model::schema::check_value(path, ty.as_ref(), attr, v)?;
    Ok(())
}

// ---------------------------------------------------------------------------

pub struct SetAnimated;

#[derive(Deserialize, JsonSchema)]
pub struct SetAnimatedParams {
    pub path: PrimPath,
    pub attr: String,
    /// true: start animating (adds a keyframe with the current value at `time`);
    /// false: remove every keyframe, keeping the value at `time` as the static value.
    pub animated: bool,
    /// Keyframe time in flicks (layer time for layer attributes).
    pub time: Time,
}

impl Command for SetAnimated {
    type Params = SetAnimatedParams;
    type Output = ();
    const ID: &'static str = "attr.set_animated";
    const TITLE: &'static str = "Time-Vary Stopwatch";
    const DESCRIPTION: &'static str = "Turn an attribute's stopwatch on (first keyframe at the given time with the current value) or off (delete all keyframes, keep the value at that time).";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<(), CommandError> {
        ensure_unlocked(tx.stage(), [&p.path])?;
        tx.stage().require_prim(&p.path)?;
        check_animatable(tx.stage(), &p.path, &p.attr)?;
        let mut spec = query::attr_spec(tx.stage(), &p.path, &p.attr)
            .cloned()
            .unwrap_or_default();
        if spec.is_animated() == p.animated {
            return Ok(());
        }
        let value = query::sample_attr(tx.stage(), &p.path, &p.attr, p.time)
            .ok_or_else(|| fail(format!("{}.{} has no value", p.path, p.attr)))?;
        if p.animated {
            spec.keyframes
                .insert(p.time, new_key(&p.attr, &spec, value));
        } else {
            spec.keyframes.clear();
            spec.value = Some(value);
        }
        write_attr(tx, &p.path, &p.attr, spec)
    }
}

// ---------------------------------------------------------------------------

pub struct SetAt;

#[derive(Deserialize, JsonSchema)]
pub struct SetAtParams {
    /// Start a key track if this edit is animatable.
    #[serde(default)]
    pub auto_key: bool,
    pub path: PrimPath,
    pub attr: String,
    /// Keyframe time in flicks (layer time for layer attributes). Only used when the
    /// attribute is animated.
    pub time: Time,
    pub value: Value,
}

impl Command for SetAt {
    type Params = SetAtParams;
    type Output = ();
    const ID: &'static str = "attr.set_at";
    const TITLE: &'static str = "Change Value";
    const DESCRIPTION: &'static str = "Change an attribute the way editing it in the timeline does: animated attributes get a keyframe at the time (an existing one keeps its interpolation), others get a new static value.";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<(), CommandError> {
        ensure_unlocked(tx.stage(), [&p.path])?;
        tx.stage().require_prim(&p.path)?;
        check_value(tx, &p.path, &p.attr, &p.value)?;
        let along = set_along(tx.stage(), &p.path, &p.attr, &p.value);
        for (attr, value) in std::iter::once((p.attr, p.value)).chain(along) {
            if let Some(keys) = changed_keys(tx, &p.path, &attr, p.time, &value) {
                for (time, keyframe) in keys {
                    tx.apply(bae_model::Op::SetKeyframe {
                        path: p.path.clone(),
                        attr: attr.clone(),
                        time,
                        keyframe,
                    })?;
                }
                continue;
            }
            let spec = spec_with_value_at(tx.stage(), &p.path, &attr, p.time, value, p.auto_key);
            write_attr(tx, &p.path, &attr, spec)?;
        }
        Ok(())
    }
}

/// The keyframes that [`spec_with_value_at`] makes other than they are: the one at
/// `time` and, where their automatic Beziers follow it, those next to it. A script sets
/// thousands one after the other, and with the whole attribute copied and written for
/// each that took minutes. `None` where more than those can change, or what is written
/// is not the attribute as it is now (another sublayer decides it, or none yet).
fn changed_keys(
    tx: &Transaction<'_>,
    path: &PrimPath,
    attr: &str,
    time: Time,
    value: &Value,
) -> Option<Vec<(Time, Keyframe)>> {
    use std::ops::Bound::{Excluded, Unbounded};
    let stage = tx.stage();
    let spec = query::attr_spec(stage, path, attr)?;
    let own = stage.sublayer(tx.target())?.attr(path, attr)?;
    if !std::ptr::eq(own, spec) || !spec.is_animated() || is_liquify_mesh(stage, path, attr) {
        return None;
    }
    // An automatic Bezier goes by the keyframes on both sides of it, so those next to the
    // one that is set by the ones after them.
    let keys = &spec.keyframes;
    let before = keys.range(..time).rev().take(2);
    let after = keys.range((Excluded(time), Unbounded)).take(2);
    let mut near: std::collections::BTreeMap<Time, Keyframe> =
        before.chain(after).map(|(t, k)| (*t, k.clone())).collect();
    // Roving ones move, all between two that do not.
    if near.values().any(|k| k.flags.roving) {
        return None;
    }
    let key = match keys.get(&time) {
        Some(k) if k.flags.roving => return None,
        Some(k) => Keyframe {
            value: value.clone(),
            ..k.clone()
        },
        None => new_key(attr, spec, value.clone()),
    };
    near.insert(time, key);
    let auto = |k: &Keyframe| k.flags.temporal_auto_bezier || k.flags.spatial_auto_bezier;
    // (One alone has nothing to go by.)
    if near.len() > 1 && near.values().any(auto) {
        let kind = bae_anim::schema::curve_kind(attr, spec);
        near = bae_anim::edit::update_auto_values(&near, kind);
    }
    let next = |t: Option<(&Time, &Keyframe)>| t.map(|(t, _)| *t);
    let first = next(near.range(..time).next_back()).unwrap_or(time);
    let last = next(near.range((Excluded(time), Unbounded)).next()).unwrap_or(time);
    let changed = |t: &Time, k: &Keyframe| *t == time || keys.get(t) != Some(k);
    let near = near.into_iter().filter(|(t, _)| (first..=last).contains(t));
    Some(near.filter(|(t, k)| changed(t, k)).collect())
}

/// What AE sets along with `attr` of `path`: Keylight's Screen Balance goes with
/// the Screen Colour, to 95 for a blue one and to 50 for any other, whatever it
/// was before (AE 26.2.1; not for what an expression makes of the colour).
pub fn set_along(
    stage: &bae_model::Stage,
    path: &PrimPath,
    attr: &str,
    value: &Value,
) -> Option<(String, Value)> {
    const SCREEN_COLOUR: u32 = 4;
    const SCREEN_BALANCE: u32 = 6;
    let Value::Color([r, g, b, _]) = value else {
        return None;
    };
    let effect = stage.prim(path)?;
    let keylight = attr == param_attr(SCREEN_COLOUR)
        && effect.value("match_name").and_then(Value::as_str) == Some("Keylight 906");
    let balance = if b > r && b > g { 95. } else { 50. };
    keylight.then(|| (param_attr(SCREEN_BALANCE), Value::Float(balance)))
}

/// `attr` of `path` as [`SetAt`] leaves it: a keyframe at `time` (keyframe
/// time) holding `value` when animated (an existing one keeps its
/// interpolation), else the new static value. Panels preview a value drag
/// with it before committing (`bae_anim::Evaluator::set_overrides`).
pub fn spec_with_value_at(
    stage: &bae_model::Stage,
    path: &PrimPath,
    attr: &str,
    time: Time,
    value: Value,
    auto_key: bool,
) -> AttrSpec {
    let mut spec = query::attr_spec(stage, path, attr)
        .cloned()
        .unwrap_or_default();
    set_value_at(stage, path, attr, &mut spec, time, value, auto_key);
    spec
}

/// Every attribute `edits` change, as [`SetMany`] leaves it: what a drag shows
/// before it ends.
pub fn specs_with_edits(
    stage: &bae_model::Stage,
    edits: Vec<ValueEdit>,
    auto_key: bool,
) -> Vec<(PrimPath, String, AttrSpec)> {
    let mut specs: Vec<(PrimPath, String, AttrSpec)> = Vec::new();
    let edits = edits.into_iter().flat_map(|e| {
        let along = set_along(stage, &e.path, &e.attr, &e.value);
        let along = along.map(|(attr, value)| ValueEdit {
            path: e.path.clone(),
            attr,
            time: e.time,
            value,
        });
        std::iter::once(e).chain(along)
    });
    for e in edits {
        // Several keyframes of one: the masks that stay put under Pan Behind.
        let at = specs
            .iter()
            .position(|(path, attr, _)| (path, attr) == (&e.path, &e.attr))
            .unwrap_or_else(|| {
                let spec = query::attr_spec(stage, &e.path, &e.attr).cloned();
                specs.push((e.path, e.attr, spec.unwrap_or_default()));
                specs.len() - 1
            });
        let (path, attr, spec) = &mut specs[at];
        set_value_at(stage, path, attr, spec, e.time, e.value, auto_key);
    }
    specs
}

/// Whether `attr` of `path` is Liquify's Distortion Mesh.
fn is_liquify_mesh(stage: &bae_model::Stage, path: &PrimPath, attr: &str) -> bool {
    const MESH: u32 = 14;
    let effect = || stage.prim(path)?.value("match_name")?.as_str();
    attr == param_attr(MESH) && effect() == Some("ADBE LIQUIFY")
}

/// A mesh nobody has pushed is an empty list, which nothing can be mixed with: the
/// picture would stand still until the next keyframe. Among keyframes it is the grid
/// of the others with nothing moved (columns, rows, spacing, corner, then the moves).
fn fill_still_meshes(spec: &mut AttrSpec) {
    const HEAD: usize = 5;
    let empty = |v: &Value| matches!(v, Value::FloatList(v) if v.is_empty());
    if !spec.keyframes.values().any(|k| empty(&k.value)) {
        return;
    }
    let mut meshes = spec.keyframes.values().filter_map(|k| match &k.value {
        Value::FloatList(v) if v.len() > HEAD => Some(v),
        _ => None,
    });
    let Some(mut still) = meshes.next().cloned() else {
        return;
    };
    still[HEAD..].fill(0.);
    let keys = spec.keyframes.values_mut();
    for key in keys.filter(|k| empty(&k.value)) {
        key.value = Value::FloatList(still.clone());
    }
}

fn set_value_at(
    stage: &bae_model::Stage,
    path: &PrimPath,
    attr: &str,
    spec: &mut AttrSpec,
    time: Time,
    value: Value,
    auto_key: bool,
) {
    if spec.is_animated() || (auto_key && check_animatable(stage, path, attr).is_ok()) {
        match spec.keyframes.get_mut(&time) {
            Some(k) => k.value = value,
            None => {
                let k = new_key(attr, spec, value);
                spec.keyframes.insert(time, k);
            }
        }
    } else {
        spec.value = Some(value);
    }
    if is_liquify_mesh(stage, path, attr) {
        fill_still_meshes(spec);
    }
    refresh_auto(attr, spec);
}

// ---------------------------------------------------------------------------

pub struct SetMany;

/// One value edit of [`SetMany`].
#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema)]
pub struct ValueEdit {
    pub path: PrimPath,
    pub attr: String,
    /// Keyframe time in flicks (layer time for layer attributes).
    pub time: Time,
    pub value: Value,
}

#[derive(Deserialize, JsonSchema)]
pub struct SetManyParams {
    #[serde(default)]
    pub auto_key: bool,
    pub edits: Vec<ValueEdit>,
}

impl Command for SetMany {
    type Params = SetManyParams;
    type Output = ();
    const ID: &'static str = "attr.set_many";
    const TITLE: &'static str = "Change Values";
    const DESCRIPTION: &'static str =
        "Several attr.set_at edits as one undo step (e.g. moving several layers in the viewer).";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<(), CommandError> {
        for e in p.edits {
            SetAt.run(
                tx,
                SetAtParams {
                    auto_key: p.auto_key,
                    path: e.path,
                    attr: e.attr,
                    time: e.time,
                    value: e.value,
                },
            )?;
        }
        Ok(())
    }
}

// ---------------------------------------------------------------------------

pub struct ResetMany;

#[derive(Deserialize, JsonSchema)]
pub struct ResetManyParams {
    /// `value`: the usual one, for what has keyframes and for what somebody else says too.
    pub edits: Vec<ValueEdit>,
}

impl Command for ResetMany {
    type Params = ResetManyParams;
    type Output = ();
    const ID: &'static str = "attr.reset_many";
    const TITLE: &'static str = "Reset";
    const DESCRIPTION: &'static str = "Take values back: what was said of them is gone, so that they follow what they usually follow (a position: the middle of the frame, however large that is). One with keyframes gets the usual value at the time.";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<(), CommandError> {
        for e in p.edits {
            let said = |tx: &Transaction<'_>| tx.stage().prim(&e.path)?.attr(&e.attr).cloned();
            let animated = said(tx).is_some_and(|s| s.is_animated());
            if !animated {
                let (path, attr) = (e.path.clone(), e.attr.clone());
                let clear = bae_model::commands::ClearAttrParams { path, attr };
                bae_model::commands::ClearAttr.run(tx, clear)?;
            }
            // (A colleague's word is not taken back with one's own.)
            let still = said(tx).is_some_and(|s| s.value.as_ref() != Some(&e.value));
            if animated || still {
                let edit = SetAtParams {
                    auto_key: false,
                    path: e.path,
                    attr: e.attr,
                    time: e.time,
                    value: e.value,
                };
                SetAt.run(tx, edit)?;
            }
        }
        Ok(())
    }
}

// ---------------------------------------------------------------------------

pub struct Constrain;

#[derive(Deserialize, JsonSchema)]
pub struct ConstrainParams {
    pub paths: Vec<PrimPath>,
    /// `transform:scale`, `size`, `repeater:scale` or `animator:scale`.
    pub attr: String,
    /// Constrain Proportions on (AE's default) or off.
    pub on: bool,
    /// Turning it on with Alt/Opt held: every dimension takes the first one's
    /// value at `time`.
    #[serde(default)]
    pub match_dimensions: bool,
    /// Keyframe time (flicks, layer time for layer attributes) of the match.
    #[serde(default)]
    pub time: Time,
}

impl Command for Constrain {
    type Params = ConstrainParams;
    type Output = ();
    const ID: &'static str = "attr.constrain";
    const TITLE: &'static str = "Constrain Proportions";
    const DESCRIPTION: &'static str = "Turn the Constrain Proportions chain of Scale or Size on or off (AE: click the chain; Alt/Opt-click also sets every dimension to the first).";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<(), CommandError> {
        ensure_unlocked(tx.stage(), &p.paths)?;
        for path in &p.paths {
            let flag = query::chain_attr(tx.stage(), path, &p.attr).ok_or_else(|| {
                fail(format!("{path}: `{}` has no Constrain Proportions", p.attr))
            })?;
            crate::util::set(tx, path, &flag, Value::Bool(!p.on))?;
            if p.on
                && p.match_dimensions
                && let Some(v) = query::sample_attr(tx.stage(), path, &p.attr, p.time)
            {
                // A 2D layer's Z keeps its value (AE).
                let three_d = tx
                    .stage()
                    .prim(path)
                    .and_then(|v| query::static_value(&v, "three_d"))
                    .and_then(|v| v.as_bool())
                    == Some(true);
                let same = match v {
                    Value::Vec2([x, _]) => Value::Vec2([x; 2]),
                    Value::Vec3([x, _, z]) => Value::Vec3([x, x, if three_d { x } else { z }]),
                    v => v,
                };
                SetAt.run(
                    tx,
                    SetAtParams {
                        auto_key: false,
                        path: path.clone(),
                        attr: p.attr.clone(),
                        time: p.time,
                        value: same,
                    },
                )?;
            }
        }
        Ok(())
    }
}

// ---------------------------------------------------------------------------

/// Which side(s) of the keyframes an ease applies to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum EaseMode {
    /// F9: both sides.
    EasyEase,
    /// Shift+F9: the incoming side.
    EaseIn,
    /// Cmd/Ctrl+Shift+F9: the outgoing side.
    EaseOut,
}

pub struct EaseKeys;

#[derive(Deserialize, JsonSchema)]
pub struct EaseKeysParams {
    pub keys: Vec<KeyRef>,
    /// easy_ease (F9), ease_in (Shift+F9) or ease_out (Cmd/Ctrl+Shift+F9).
    #[serde(default = "easy")]
    pub mode: EaseMode,
    /// Influence in percent (default 33.33, AE's default).
    #[serde(default)]
    pub influence: Option<f64>,
}

fn easy() -> EaseMode {
    EaseMode::EasyEase
}

impl Command for EaseKeys {
    type Params = EaseKeysParams;
    type Output = ();
    const ID: &'static str = "key.ease";
    const TITLE: &'static str = "Easy Ease";
    const DESCRIPTION: &'static str = "Keyframe assistant: Easy Ease (both sides), Easy Ease In or Easy Ease Out — Bezier interpolation with speed 0 and 33.33% influence on the chosen side.";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<(), CommandError> {
        ensure_unlocked(tx.stage(), p.keys.iter().map(|k| &k.path))?;
        let influence = match (p.influence, p.keys.first()) {
            (Some(given), Some(key)) => tx.within(&key.path, "influence", given, [0.1, 100.0]),
            _ => Ease::DEFAULT_INFLUENCE,
        };
        for ((path, attr), times) in group(&p.keys) {
            let mut spec = animated_spec(tx, &path, &attr, &times)?;
            let probe = spec.clone();
            for t in &times {
                let k = spec.keyframes.get_mut(t).expect("checked");
                let dims = query::ease_dimensions(&attr, &probe, &k.value);
                let ease = vec![
                    Ease {
                        speed: 0.0,
                        influence,
                    };
                    dims
                ];
                if p.mode != EaseMode::EaseOut {
                    k.interp_in = Interpolation::Bezier;
                    k.ease_in = ease.clone();
                }
                if p.mode != EaseMode::EaseIn {
                    k.interp_out = Interpolation::Bezier;
                    k.ease_out = ease;
                }
                k.flags.temporal_auto_bezier = false;
                k.flags.temporal_continuous = p.mode == EaseMode::EasyEase;
            }
            write_attr(tx, &path, &attr, spec)?;
        }
        Ok(())
    }
}

// ---------------------------------------------------------------------------

pub struct SetInterpolation;

#[derive(Deserialize, JsonSchema)]
pub struct SetInterpolationParams {
    pub keys: Vec<KeyRef>,
    /// Incoming temporal interpolation (linear, bezier, hold); omitted keeps it.
    #[serde(default)]
    pub interp_in: Option<Interpolation>,
    /// Outgoing temporal interpolation; omitted keeps it.
    #[serde(default)]
    pub interp_out: Option<Interpolation>,
    /// A side made Bezier without an ease of its own gets speed 0 and
    /// influence 0, so the curve keeps its shape (scripts: AE 26.2.1's
    /// `setInterpolationTypeAtKey` leaves a linear segment straight and its
    /// ease reads 0 and 0 %). Otherwise it gets AE's default ease (0, 33.33 %).
    #[serde(default)]
    pub keep_curve: bool,
}

impl Command for SetInterpolation {
    type Params = SetInterpolationParams;
    type Output = ();
    const ID: &'static str = "key.set_interpolation";
    const TITLE: &'static str = "Keyframe Interpolation";
    const DESCRIPTION: &'static str = "Set the temporal interpolation of keyframes (AE Keyframe Interpolation dialog; Toggle Hold Keyframe sets the outgoing side to hold).";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<(), CommandError> {
        ensure_unlocked(tx.stage(), p.keys.iter().map(|k| &k.path))?;
        let fill = if p.keep_curve {
            Ease {
                speed: 0.0,
                influence: 0.0,
            }
        } else {
            Ease::default()
        };
        for ((path, attr), times) in group(&p.keys) {
            let mut spec = animated_spec(tx, &path, &attr, &times)?;
            let probe = spec.clone();
            for t in &times {
                let k = spec.keyframes.get_mut(t).expect("checked");
                let dims = query::ease_dimensions(&attr, &probe, &k.value);
                if let Some(i) = p.interp_in {
                    k.interp_in = i;
                    if i == Interpolation::Bezier && k.ease_in.is_empty() {
                        k.ease_in = vec![fill; dims];
                    }
                }
                if let Some(o) = p.interp_out {
                    k.interp_out = o;
                    if o == Interpolation::Bezier && k.ease_out.is_empty() {
                        k.ease_out = vec![fill; dims];
                    }
                }
                k.flags.temporal_auto_bezier = false;
            }
            write_attr(tx, &path, &attr, spec)?;
        }
        Ok(())
    }
}

// ---------------------------------------------------------------------------

pub struct MoveKeys;

#[derive(Deserialize, JsonSchema)]
pub struct MoveKeysParams {
    pub keys: Vec<KeyRef>,
    /// Offset in flicks added to every keyframe time (may be negative).
    pub delta: Time,
}

impl Command for MoveKeys {
    type Params = MoveKeysParams;
    type Output = KeysOutput;
    const ID: &'static str = "key.move";
    const TITLE: &'static str = "Move Keyframes";
    const DESCRIPTION: &'static str = "Move keyframes in time by an offset (dragging keyframes in the timeline). Keyframes they land on are replaced.";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<KeysOutput, CommandError> {
        ensure_unlocked(tx.stage(), p.keys.iter().map(|k| &k.path))?;
        let mut out = KeysOutput::default();
        if p.delta == Time::ZERO {
            out.keys = p.keys;
            return Ok(out);
        }
        for ((path, attr), times) in group(&p.keys) {
            let mut spec = animated_spec(tx, &path, &attr, &times)?;
            let moved: Vec<(Time, Keyframe)> = times
                .iter()
                .map(|t| (*t, spec.keyframes.remove(t).expect("checked")))
                .collect();
            for (t, k) in moved {
                let nt = t.saturating_add(p.delta);
                spec.keyframes.insert(nt, k);
                out.keys.push(KeyRef::new(path.clone(), attr.clone(), nt));
            }
            refresh_auto(&attr, &mut spec);
            write_attr(tx, &path, &attr, spec)?;
        }
        Ok(out)
    }
}

// ---------------------------------------------------------------------------

pub struct DeleteKeys;

#[derive(Deserialize, JsonSchema)]
pub struct DeleteKeysParams {
    pub keys: Vec<KeyRef>,
}

impl Command for DeleteKeys {
    type Params = DeleteKeysParams;
    type Output = ();
    const ID: &'static str = "key.delete";
    const TITLE: &'static str = "Delete Keyframes";
    const DESCRIPTION: &'static str = "Delete keyframes. Deleting every keyframe of an attribute turns its stopwatch off and keeps the value of the last deleted keyframe.";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<(), CommandError> {
        ensure_unlocked(tx.stage(), p.keys.iter().map(|k| &k.path))?;
        for ((path, attr), times) in group(&p.keys) {
            let mut spec = animated_spec(tx, &path, &attr, &times)?;
            let mut last = None;
            for t in &times {
                last = spec.keyframes.remove(t).map(|k| k.value);
            }
            if spec.keyframes.is_empty() && spec.value.is_none() {
                spec.value = last;
            }
            refresh_auto(&attr, &mut spec);
            write_attr(tx, &path, &attr, spec)?;
        }
        Ok(())
    }
}

// ---------------------------------------------------------------------------

pub struct ReverseKeys;

#[derive(Deserialize, JsonSchema)]
pub struct ReverseKeysParams {
    pub keys: Vec<KeyRef>,
}

fn swap_sides(k: &mut Keyframe) {
    std::mem::swap(&mut k.interp_in, &mut k.interp_out);
    std::mem::swap(&mut k.ease_in, &mut k.ease_out);
    std::mem::swap(&mut k.spatial_in, &mut k.spatial_out);
}

impl Command for ReverseKeys {
    type Params = ReverseKeysParams;
    type Output = KeysOutput;
    const ID: &'static str = "key.reverse";
    const TITLE: &'static str = "Time-Reverse Keyframes";
    const DESCRIPTION: &'static str = "Keyframe assistant: reverse the order of keyframes in time within the span they cover, per attribute.";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<KeysOutput, CommandError> {
        ensure_unlocked(tx.stage(), p.keys.iter().map(|k| &k.path))?;
        let mut out = KeysOutput::default();
        for ((path, attr), times) in group(&p.keys) {
            let mut spec = animated_spec(tx, &path, &attr, &times)?;
            let (lo, hi) = (
                *times.iter().min().expect("non-empty"),
                *times.iter().max().expect("non-empty"),
            );
            let taken: Vec<(Time, Keyframe)> = times
                .iter()
                .map(|t| (*t, spec.keyframes.remove(t).expect("checked")))
                .collect();
            for (t, mut k) in taken {
                let nt = Time(lo.0 + hi.0 - t.0);
                swap_sides(&mut k);
                spec.keyframes.insert(nt, k);
                out.keys.push(KeyRef::new(path.clone(), attr.clone(), nt));
            }
            refresh_auto(&attr, &mut spec);
            write_attr(tx, &path, &attr, spec)?;
        }
        Ok(out)
    }
}

// ---------------------------------------------------------------------------

pub struct ExponentialScale;

#[derive(Deserialize, JsonSchema)]
pub struct ExponentialScaleParams {
    /// Two keyframes of one Scale property (either order).
    pub keys: Vec<KeyRef>,
}

/// Scale `t` (0 … 1) of the way from `a` to `b` at a constant zoom rate: each
/// component `a·(b/a)^t`, or linearly where the two have no common sign.
fn exponential(a: f64, b: f64, t: f64) -> f64 {
    if a * b > 0.0 {
        a * (b / a).powf(t)
    } else {
        a + (b - a) * t
    }
}

fn scale_parts(v: &Value) -> Option<Vec<f64>> {
    match v {
        Value::Vec2(v) => Some(v.to_vec()),
        Value::Vec3(v) => Some(v.to_vec()),
        Value::Float(f) => Some(vec![*f]),
        _ => None,
    }
}

impl Command for ExponentialScale {
    type Params = ExponentialScaleParams;
    type Output = KeysOutput;
    const ID: &'static str = "key.exponential_scale";
    const TITLE: &'static str = "Exponential Scale";
    const DESCRIPTION: &'static str = "Keyframe assistant: replace the change between two Scale keyframes with a keyframe on every comp frame so the scale grows at a constant zoom rate (AE: Animation > Keyframe Assistant > Exponential Scale). Returns the new keyframes.";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<KeysOutput, CommandError> {
        ensure_unlocked(tx.stage(), p.keys.iter().map(|k| &k.path))?;
        let groups = group(&p.keys);
        let [((path, attr), times)] = groups.as_slice() else {
            return Err(fail(
                "Exponential Scale needs two keyframes of one property",
            ));
        };
        if attr != "transform:scale" || times.len() != 2 {
            return Err(fail("Exponential Scale needs two Scale keyframes"));
        }
        let mut spec = animated_spec(tx, path, attr, times)?;
        let (t0, t1) = (times[0].min(times[1]), times[0].max(times[1]));
        let (a, b) = (
            spec.keyframes[&t0].value.clone(),
            spec.keyframes[&t1].value.clone(),
        );
        let (Some(pa), Some(pb)) = (scale_parts(&a), scale_parts(&b)) else {
            return Err(fail("Exponential Scale: unexpected Scale values"));
        };
        let value_at = |u: f64| -> Value {
            let parts: Vec<f64> = pa
                .iter()
                .zip(&pb)
                .map(|(x, y)| exponential(*x, *y, u))
                .collect();
            match &a {
                Value::Vec2(_) => Value::Vec2([parts[0], parts[1]]),
                Value::Vec3(_) => Value::Vec3([parts[0], parts[1], parts[2]]),
                _ => Value::Float(parts[0]),
            }
        };
        // One key per comp frame between the two (keys live in layer time).
        let timing = query::key_timing(tx.stage(), path);
        let frame = query::owning_comp(tx.stage(), path)
            .and_then(|c| query::comp_info(tx.stage(), &c))
            .map_or(bae_model::FrameRate::FPS_30, |c| c.frame_rate);
        let (c0, c1) = (timing.comp_time(t0), timing.comp_time(t1));
        let (first, last) = (
            frame.time_to_frame(c0.min(c1)),
            frame.time_to_frame(c0.max(c1)),
        );
        let mut out = KeysOutput::default();
        if let Some(k) = spec.keyframes.get_mut(&t0) {
            k.interp_out = Interpolation::Linear;
        }
        if let Some(k) = spec.keyframes.get_mut(&t1) {
            k.interp_in = Interpolation::Linear;
        }
        out.keys.push(KeyRef::new(path.clone(), attr.clone(), t0));
        for f in first + 1..last {
            let t = timing.layer_time(frame.frame_to_time(f));
            if t <= t0 || t >= t1 {
                continue;
            }
            let u = (t - t0).0 as f64 / (t1 - t0).0 as f64;
            spec.keyframes.insert(t, Keyframe::linear(value_at(u)));
            out.keys.push(KeyRef::new(path.clone(), attr.clone(), t));
        }
        out.keys.push(KeyRef::new(path.clone(), attr.clone(), t1));
        refresh_auto(attr, &mut spec);
        write_attr(tx, path, attr, spec)?;
        Ok(out)
    }
}

// ---------------------------------------------------------------------------

pub struct PasteKeys;

/// A copied keyframe, relative to the first copied keyframe.
#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
pub struct CopiedKey {
    /// Offset from the paste time, in flicks.
    pub offset: Time,
    pub keyframe: Keyframe,
}

#[derive(Deserialize, JsonSchema)]
pub struct PasteKeysParams {
    pub path: PrimPath,
    pub attr: String,
    /// Keyframe time (flicks) of the first pasted keyframe.
    pub time: Time,
    pub keys: Vec<CopiedKey>,
    /// Edit > Paste Reversed Keyframes: the last copied keyframe first, each
    /// keyframe's incoming and outgoing sides swapped.
    #[serde(default)]
    pub reversed: bool,
}

impl Command for PasteKeys {
    type Params = PasteKeysParams;
    type Output = KeysOutput;
    const ID: &'static str = "key.paste";
    const TITLE: &'static str = "Paste Keyframes";
    const DESCRIPTION: &'static str =
        "Paste copied keyframes onto an attribute starting at a time (turns the stopwatch on).";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<KeysOutput, CommandError> {
        let span = p.reversed.then(|| span_of(&p.keys));
        let keys = paste_into(tx, &p.path, &p.attr, p.time, p.keys, span, false, None)?;
        Ok(KeysOutput { keys })
    }
}

fn span_of(keys: &[CopiedKey]) -> Time {
    keys.iter().map(|c| c.offset).max().unwrap_or(Time::ZERO)
}

/// Pastes `keys` onto `path.attr` from `time`; `reversed`: Paste Reversed
/// over that span. `value_only`: a copied value (one key at offset 0) that
/// becomes the static value when the attribute has no keyframes.
/// `expression`: the copied property's expression, pasted with it.
#[allow(clippy::too_many_arguments)]
fn paste_into(
    tx: &mut Transaction<'_>,
    path: &PrimPath,
    attr: &str,
    time: Time,
    keys: Vec<CopiedKey>,
    reversed: Option<Time>,
    value_only: bool,
    expression: Option<bae_model::Expression>,
) -> Result<Vec<KeyRef>, CommandError> {
    ensure_unlocked(tx.stage(), [path])?;
    tx.stage().require_prim(path)?;
    check_animatable(tx.stage(), path, attr)?;
    let mut spec = query::attr_spec(tx.stage(), path, attr)
        .cloned()
        .unwrap_or_default();
    if expression.is_some() {
        spec.expression = expression;
    }
    if value_only && spec.keyframes.is_empty() {
        if let Some(c) = keys.into_iter().next() {
            check_value(tx, path, attr, &c.keyframe.value)?;
            spec.value = Some(c.keyframe.value);
        }
        write_attr(tx, path, attr, spec)?;
        return Ok(Vec::new());
    }
    let mut out = Vec::new();
    let mut added: BTreeMap<Time, Keyframe> = BTreeMap::new();
    for mut c in keys {
        check_value(tx, path, attr, &c.keyframe.value)?;
        if value_only {
            c.keyframe = new_key(attr, &spec, c.keyframe.value);
        }
        if let Some(span) = reversed {
            c.offset = span - c.offset;
            swap_sides(&mut c.keyframe);
        }
        let t = time.saturating_add(c.offset);
        added.insert(t, c.keyframe);
        out.push(KeyRef::new(path.clone(), attr, t));
    }
    spec.keyframes.extend(added);
    refresh_auto(attr, &mut spec);
    write_attr(tx, path, attr, spec)?;
    Ok(out)
}

// ---------------------------------------------------------------------------

pub struct PasteKeysMany;

/// One property's paste of `key.paste_many`.
#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
pub struct PasteKeysItem {
    pub path: PrimPath,
    pub attr: String,
    /// Keyframe time (flicks) that offset 0 lands on.
    pub time: Time,
    pub keys: Vec<CopiedKey>,
    /// The copied property's expression, pasted with its keys (AE: Copy on
    /// a selected property takes everything it has).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expression: Option<bae_model::Expression>,
}

#[derive(Deserialize, JsonSchema)]
pub struct PasteKeysManyParams {
    pub items: Vec<PasteKeysItem>,
    /// Edit > Paste Reversed Keyframes, over the span of all the items.
    #[serde(default)]
    pub reversed: bool,
    /// The clipboard holds values, not keyframes (Copy on properties without
    /// keyframes): each sets the static value, or adds a keyframe at `time`
    /// when the property has keyframes (AE).
    #[serde(default)]
    pub values: bool,
}

impl Command for PasteKeysMany {
    type Params = PasteKeysManyParams;
    type Output = KeysOutput;
    const ID: &'static str = "key.paste_many";
    const TITLE: &'static str = "Paste Keyframes";
    const DESCRIPTION: &'static str = "Paste copied keyframes (or values) onto several attributes at once, each from its own time; one undo step.";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<KeysOutput, CommandError> {
        let span = p.reversed.then(|| {
            p.items
                .iter()
                .map(|i| span_of(&i.keys))
                .max()
                .unwrap_or(Time::ZERO)
        });
        let mut out = KeysOutput::default();
        for i in p.items {
            out.keys.extend(paste_into(
                tx,
                &i.path,
                &i.attr,
                i.time,
                i.keys,
                span,
                p.values,
                i.expression,
            )?);
        }
        Ok(out)
    }
}

// ---------------------------------------------------------------------------

pub struct EditKeys;

/// One keyframe change of `key.edit`. Omitted fields keep their current value.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize, JsonSchema)]
pub struct KeyEdit {
    /// The keyframe: its attribute and current time.
    pub key: KeyRef,
    /// New keyframe time in flicks (layer time for layer attributes).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub time: Option<Time>,
    /// New value.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<Value>,
    /// Incoming temporal interpolation.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub interp_in: Option<Interpolation>,
    /// Outgoing temporal interpolation.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub interp_out: Option<Interpolation>,
    /// Incoming temporal ease (speed in units per second, influence in percent), one
    /// entry per dimension (one entry for spatial properties such as Position).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ease_in: Option<Vec<Ease>>,
    /// Outgoing temporal ease.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ease_out: Option<Vec<Ease>>,
    /// Temporal continuous: the incoming and outgoing handles stay joined.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub continuous: Option<bool>,
    /// Temporal auto-Bezier: AE computes the eases from the neighbouring keyframes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auto_bezier: Option<bool>,
    /// Spatial tangents (Position-like properties), relative to the value.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spatial_in: Option<[f64; 3]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spatial_out: Option<[f64; 3]>,
    /// Spatial continuous: the motion path's incoming and outgoing tangents stay
    /// joined (Continuous Bezier).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spatial_continuous: Option<bool>,
    /// Spatial auto-Bezier: AE computes the tangents from the neighbouring keyframes
    /// (implies continuous).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spatial_auto_bezier: Option<bool>,
    /// Rove across time (spatial properties; not the first or last keyframe).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub roving: Option<bool>,
    /// Keyframe label colour (0 = none, 1–16).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<u8>,
}

impl KeyEdit {
    /// An edit of `key` that changes nothing yet.
    pub fn new(key: KeyRef) -> Self {
        KeyEdit {
            key,
            time: None,
            value: None,
            interp_in: None,
            interp_out: None,
            ease_in: None,
            ease_out: None,
            continuous: None,
            auto_bezier: None,
            spatial_in: None,
            spatial_out: None,
            spatial_continuous: None,
            spatial_auto_bezier: None,
            roving: None,
            label: None,
        }
    }

    fn apply(&self, k: &mut Keyframe, dims: usize) {
        if let Some(v) = &self.value {
            k.value = v.clone();
        }
        if let Some(i) = self.interp_in {
            k.interp_in = i;
        }
        if let Some(o) = self.interp_out {
            k.interp_out = o;
        }
        let clamp = |e: &[Ease]| -> Vec<Ease> {
            e.iter()
                .map(|e| Ease {
                    speed: if e.speed.is_finite() { e.speed } else { 0.0 },
                    influence: e.influence,
                })
                .collect()
        };
        let eased = self.ease_in.is_some() || self.ease_out.is_some();
        if let Some(e) = &self.ease_in {
            k.ease_in = clamp(e);
        }
        if let Some(e) = &self.ease_out {
            k.ease_out = clamp(e);
        }
        // Editing an automatic ease by hand makes it a plain (continuous) Bezier, as
        // dragging an auto-Bezier handle does in AE.
        if eased && self.auto_bezier.is_none() && k.flags.temporal_auto_bezier {
            k.flags.temporal_auto_bezier = false;
            k.flags.temporal_continuous = true;
        }
        if let Some(c) = self.continuous {
            k.flags.temporal_continuous = c;
        }
        match self.auto_bezier {
            Some(true) => {
                k.interp_in = Interpolation::Bezier;
                k.interp_out = Interpolation::Bezier;
                k.flags.temporal_auto_bezier = true;
                k.flags.temporal_continuous = true;
            }
            Some(false) => k.flags.temporal_auto_bezier = false,
            None => {}
        }
        if k.interp_in == Interpolation::Bezier && k.ease_in.is_empty() {
            k.ease_in = vec![Ease::default(); dims];
        }
        if k.interp_out == Interpolation::Bezier && k.ease_out.is_empty() {
            k.ease_out = vec![Ease::default(); dims];
        }
        if let Some(t) = self.spatial_in {
            k.spatial_in = Some(t);
            k.flags.spatial_auto_bezier = false;
        }
        if let Some(t) = self.spatial_out {
            k.spatial_out = Some(t);
            k.flags.spatial_auto_bezier = false;
        }
        if let Some(c) = self.spatial_continuous {
            k.flags.spatial_continuous = c;
        }
        match self.spatial_auto_bezier {
            Some(true) => {
                k.flags.spatial_auto_bezier = true;
                k.flags.spatial_continuous = true;
            }
            Some(false) => k.flags.spatial_auto_bezier = false,
            None => {}
        }
        if let Some(r) = self.roving {
            k.flags.roving = r;
        }
        if let Some(l) = self.label {
            k.label = l;
        }
    }
}

#[derive(Deserialize, JsonSchema)]
pub struct EditKeysParams {
    pub edits: Vec<KeyEdit>,
}

impl Command for EditKeys {
    type Params = EditKeysParams;
    type Output = KeysOutput;
    const ID: &'static str = "key.edit";
    const TITLE: &'static str = "Edit Keyframes";
    const DESCRIPTION: &'static str = "Change keyframes' times, values, temporal interpolation, ease (speed and influence per dimension), continuity, auto-Bezier, spatial tangents, spatial continuity / auto-Bezier, roving or label in one undo step (Graph Editor drags, keyframe dialogs). Keyframes moved onto other keyframes replace them. Returns the keyframes' new references, in input order.";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<KeysOutput, CommandError> {
        ensure_unlocked(tx.stage(), p.edits.iter().map(|e| &e.key.path))?;
        let refs: Vec<KeyRef> = p.edits.iter().map(|e| e.key.clone()).collect();
        let mut out = KeysOutput { keys: refs.clone() };
        for ((path, attr), times) in group(&refs) {
            let spec = animated_spec(tx, &path, &attr, &times)?;
            let mine: Vec<(usize, &KeyEdit)> = p
                .edits
                .iter()
                .enumerate()
                .filter(|(_, e)| e.key.path == path && e.key.attr == attr)
                .collect();
            for (_, e) in &mine {
                if let Some(v) = &e.value {
                    check_value(tx, &path, &attr, v)?;
                }
            }
            let edits: Vec<&KeyEdit> = mine.iter().map(|(_, e)| *e).collect();
            let (spec, times) = apply_key_edits(&attr, &spec, &edits);
            for ((i, _), t) in mine.iter().zip(times) {
                out.keys[*i].time = t;
            }
            write_attr(tx, &path, &attr, spec)?;
        }
        Ok(out)
    }
}

/// Apply `edits` to `spec`, the keyframes of `attr`, as `key.edit` does (without
/// checking values), and recompute AE's automatic values. The Graph Editor previews
/// drags with it, so the preview is exactly what the command will store. Edits whose
/// keyframe does not exist are ignored. Returns the new keyframes and each edit's new
/// keyframe time.
pub fn apply_key_edits(attr: &str, spec: &AttrSpec, edits: &[&KeyEdit]) -> (AttrSpec, Vec<Time>) {
    let mut out = spec.clone();
    let mut times: Vec<Time> = edits.iter().map(|e| e.key.time).collect();
    // Take every edited keyframe out first, so keyframes can swap places.
    let mut taken: Vec<(Time, Keyframe, Vec<usize>)> = Vec::new();
    for (i, e) in edits.iter().enumerate() {
        match taken.iter_mut().find(|(t, _, _)| *t == e.key.time) {
            Some(entry) => entry.2.push(i),
            None => {
                if let Some(k) = out.keyframes.remove(&e.key.time) {
                    taken.push((e.key.time, k, vec![i]));
                }
            }
        }
    }
    for (t, mut k, indices) in taken {
        let mut nt = t;
        for i in &indices {
            let e = edits[*i];
            let dims = query::ease_dimensions(attr, spec, &k.value);
            e.apply(&mut k, dims);
            nt = e.time.unwrap_or(nt);
        }
        for i in indices {
            times[i] = nt;
        }
        out.keyframes.insert(nt, k);
    }
    refresh_auto(attr, &mut out);
    (out, times)
}
