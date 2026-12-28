//! The Effect menu.

use std::collections::BTreeMap;

use bae_model::effect::param_attr;
use serde::Deserialize;

use super::*;
use crate::effects::{self, Def, FOLDER, Kind};

/// Numbers of an effect, by Illustrator's names for them (`radius`); a switch is 0 or 1.
pub type Params = BTreeMap<String, f64>;

/// Adds what a dialog says in another way: Zig Zag has its size in points and says it in percent of
/// the object, Roughen and Tweak the other way round. `object`: what it is of.
fn settled(stage: &Stage, object: &PrimPath, def: &Def, params: &Params) -> Params {
    let mut out = params.clone();
    let both: &[(&str, &str)] = match def.name {
        effects::ZIG_ZAG => &[("amount", "relAmount")],
        effects::ROUGHEN => &[("asiz", "size")],
        effects::TWEAK => &[("ahor", "horz"), ("aver", "vert")],
        _ => return out,
    };
    let area = crate::place::bounds(stage, object, bae_vector::kurbo::Affine::IDENTITY);
    let longest = area.map_or(0.0, |a| a.width().max(a.height()));
    let near = |v: f64| (v * 1e4).round() / 1e4;
    for (points, percent) in both.iter().filter(|_| longest > 0.0) {
        match (params.get(*points), params.get(*percent)) {
            (Some(v), None) => out.insert((*percent).into(), near(v / longest * 100.0)),
            (None, Some(v)) => out.insert((*points).into(), near(v / 100.0 * longest)),
            _ => None,
        };
    }
    out
}

/// Writes `params` of the effect at `path`; what is the default is not written. `object`: what it
/// is of.
fn write(
    tx: &mut Transaction<'_>,
    (path, object): (&PrimPath, &PrimPath),
    def: &Def,
    params: &Params,
) -> Result<(), CommandError> {
    for (key, value) in &settled(tx.stage(), object, def, params) {
        let param = def.params.iter().find(|p| p.key == *key);
        let param = param.ok_or_else(|| fail(format!("{} has no {key}", def.name)))?;
        finite(key, &[*value])?;
        let attr = param_attr(param.id);
        let value = match param.kind {
            Kind::Real | Kind::Shade => Value::Float(*value),
            Kind::Int => Value::Int(value.round() as i64),
            Kind::Flag => Value::Bool(*value != 0.0),
        };
        set(tx, path, &attr, value)?;
    }
    Ok(())
}

/// An effect that artwork gets.
#[derive(Clone, Debug, Default, PartialEq, Deserialize, JsonSchema)]
pub struct NewEffect {
    /// Illustrator's name of it: `Adobe Round Corners`.
    pub effect: String,
    #[serde(default)]
    pub params: Params,
    /// Nothing is seen of it.
    #[serde(default)]
    pub off: bool,
    /// The fill or stroke it is done to alone: `fill`, `stroke_k3`. Without it, all of the object.
    #[serde(default)]
    pub on: Option<String>,
}

/// After those `object` has.
pub(super) fn add(
    tx: &mut Transaction<'_>,
    object: &PrimPath,
    new: &NewEffect,
) -> Result<PrimPath, CommandError> {
    let def = effects::def(&new.effect);
    let def = def.ok_or_else(|| fail(format!("there is no effect {}", new.effect)))?;
    if let Some(on) = &new.on {
        has_item(tx.stage(), object, on)?;
    }
    let folder = child(object, FOLDER)?;
    ensure_folder(tx, &folder)?;
    let path = child(&folder, &new_name("effect"))?;
    create(tx, &path, PrimType::EFFECT, None)?;
    set(tx, &path, "match_name", Value::String(def.name.to_owned()))?;
    write(tx, (&path, object), def, &new.params)?;
    if new.off {
        set(tx, &path, "enabled", Value::Bool(false))?;
    }
    if let Some(on) = &new.on {
        set(tx, &path, "on", Value::String(on.clone()))?;
    }
    Ok(path)
}

/// Whether `on` is a fill or stroke of `object`.
fn has_item(stage: &Stage, object: &PrimPath, on: &str) -> Result<(), CommandError> {
    let items = crate::look::items(&stage.require_prim(object)?);
    let is = on != crate::look::CONTENTS && items.iter().any(|i| i == on);
    is.then_some(())
        .ok_or_else(|| fail(format!("{object} has no {on} to do it to")))
}

pub struct AddEffect;

#[derive(Deserialize, JsonSchema)]
pub struct AddEffectParams {
    /// Objects, groups, layers: each gets one of its own.
    pub objects: Vec<PrimPath>,
    #[serde(flatten)]
    pub effect: NewEffect,
}

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct EffectOutput {
    pub paths: Vec<PrimPath>,
}

impl Command for AddEffect {
    type Params = AddEffectParams;
    type Output = EffectOutput;
    const ID: &'static str = "art.add_effect";
    const TITLE: &'static str = "Apply Effect";
    const DESCRIPTION: &'static str = "Give objects of a drawing an effect that changes how they are seen and not what they are: round corners, pucker and bloat, zig zag, roughen, tweak, twist, free distort, offset path, transform with copies, warp; a scribble, the areas of strokes, a pathfinder over a group, a rectangle or ellipse around it. It is done after those they have. Returns the effects.";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<EffectOutput, CommandError> {
        let mut paths = Vec::with_capacity(p.objects.len());
        for object in &p.objects {
            require_art(tx.stage(), object)?;
            super::style::leave(tx, object)?;
            paths.push(add(tx, object, &p.effect)?);
        }
        Ok(EffectOutput { paths })
    }
}

pub struct PlaceEffects;

#[derive(Deserialize, JsonSchema)]
pub struct PlaceEffectsParams {
    /// Effects of one object, the first of them is done first then.
    pub effects: Vec<PrimPath>,
    /// The fill or stroke they are done to from now on; without it, all of the object.
    #[serde(default)]
    pub on: Option<String>,
    /// The effect they are done before; without it, they are the last.
    #[serde(default)]
    pub before: Option<PrimPath>,
}

impl Command for PlaceEffects {
    type Params = PlaceEffectsParams;
    type Output = ();
    const ID: &'static str = "art.place_effects";
    const TITLE: &'static str = "Move Effects";
    const DESCRIPTION: &'static str = "Change the order in which effects of an object of a drawing are done, and to which of its fills and strokes, or to all of it.";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<(), CommandError> {
        let mut last = None;
        for path in &p.effects {
            let object = object_of(tx.stage(), path)?;
            if last.is_none() {
                super::style::leave(tx, &object)?;
                if let Some(on) = &p.on {
                    has_item(tx.stage(), &object, on)?;
                }
            }
            if *last.get_or_insert_with(|| object.clone()) != object {
                return Err(fail("they are effects of several objects"));
            }
            match &p.on {
                Some(on) => set(tx, path, "on", Value::String(on.clone()))?,
                None => tx.clear_attr(path, "on")?,
            }
            let all = effects::of(tx.stage(), &object);
            let place = match &p.before {
                Some(before) if p.effects.contains(before) => continue,
                Some(before) => {
                    if !all.contains(before) {
                        return Err(fail(format!("{before} is no effect of {object}")));
                    }
                    Place::Above(before)
                }
                None => Place::Last,
            };
            tx.place_child(path, place);
        }
        Ok(())
    }
}

/// The object an effect is of.
fn object_of(stage: &Stage, effect: &PrimPath) -> Result<PrimPath, CommandError> {
    let is = stage
        .prim(effect)
        .is_some_and(|v| v.is_a(&PrimType::EFFECT));
    let folder = effect.parent().filter(|f| is && f.name() == FOLDER);
    let object = folder.and_then(|f| f.parent());
    let object = object.ok_or_else(|| fail(format!("{effect} is no effect of a drawing")))?;
    require_art(stage, &object)?;
    Ok(object)
}

pub struct SetEffect;

#[derive(Deserialize, JsonSchema)]
pub struct SetEffectParams {
    /// Effects of one kind.
    pub effects: Vec<PrimPath>,
    /// What is left out stays.
    #[serde(default)]
    pub params: Params,
    /// `false`: nothing is seen of it.
    #[serde(default)]
    pub enabled: Option<bool>,
}

impl Command for SetEffect {
    type Params = SetEffectParams;
    type Output = ();
    const ID: &'static str = "art.set_effect";
    const TITLE: &'static str = "Edit Effect";
    const DESCRIPTION: &'static str =
        "Change the numbers of effects of artwork, or switch them off and on.";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<(), CommandError> {
        for path in &p.effects {
            let object = object_of(tx.stage(), path)?;
            super::style::leave(tx, &object)?;
            let name = tx.stage().require_prim(path)?.value("match_name").cloned();
            let def = name.as_ref().and_then(Value::as_str).and_then(effects::def);
            if !p.params.is_empty() {
                let def = def.ok_or_else(|| fail(format!("nobody knows the numbers of {path}")))?;
                write(tx, (path, &object), def, &p.params)?;
            }
            if let Some(enabled) = p.enabled {
                set(tx, path, "enabled", Value::Bool(enabled))?;
            }
        }
        Ok(())
    }
}

pub struct RemoveEffects;

#[derive(Deserialize, JsonSchema)]
pub struct RemoveEffectsParams {
    pub effects: Vec<PrimPath>,
}

impl Command for RemoveEffects {
    type Params = RemoveEffectsParams;
    type Output = ();
    const ID: &'static str = "art.remove_effects";
    const TITLE: &'static str = "Remove Effects";
    const DESCRIPTION: &'static str = "Take effects off artwork.";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<(), CommandError> {
        for path in &p.effects {
            let object = object_of(tx.stage(), path)?;
            super::style::leave(tx, &object)?;
            art::delete(tx, path)?;
        }
        Ok(())
    }
}
