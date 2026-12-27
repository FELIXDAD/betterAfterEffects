//! Swatches: colors, gradients and patterns that are kept with a drawing.

use std::collections::{BTreeMap, HashSet};

use super::art::delete;
use super::*;
use crate::look::attr;
use crate::swatches::{self, Entry};
use crate::{SWATCHES, query};
use bae_model::commands::move_everywhere;
use serde::Deserialize;

/// A swatch to be made.
#[derive(Clone, Debug, Default, PartialEq, Deserialize, JsonSchema)]
pub struct NewSwatch {
    /// Default: what its color is, as `R=255 G=0 B=0`.
    #[serde(default)]
    pub name: Option<String>,
    /// Its attributes: `swatch_kind` (process, spot, gradient, pattern), `global`, `color`, `ink`;
    /// of a gradient `gradient_type`, `colors`, `color_stops`, `opacity_stops`, `color_inks`; of a
    /// pattern `pattern`.
    #[serde(default)]
    pub set: BTreeMap<String, Value>,
}

/// Swatches of a new drawing.
#[derive(Clone, Debug, Default, Deserialize, JsonSchema)]
pub struct NewSwatches {
    /// The name of the color group they are in.
    #[serde(default)]
    pub group: Option<String>,
    pub swatches: Vec<NewSwatch>,
}

/// What Illustrator calls a color that nobody gave a name.
pub fn name_of(color: Option<&Value>, ink: Option<&Value>) -> String {
    match (color, ink) {
        (_, Some(Value::FloatList(ink))) if ink.len() == 4 => {
            let [c, m, y, k] = [0, 1, 2, 3].map(|i| (ink[i] * 100.0).round());
            format!("C={c} M={m} Y={y} K={k}")
        }
        (Some(Value::Color([r, g, b, _])), _) => {
            let [r, g, b] = [r, g, b].map(|v| (v * 255.0).round());
            format!("R={r} G={g} B={b}")
        }
        _ => "Swatch".to_owned(),
    }
}

/// Puts `new` into `within`, the folder or a group; `at`: before which of what is there.
pub fn add(
    tx: &mut Transaction<'_>,
    within: &PrimPath,
    new: NewSwatch,
    at: Option<usize>,
) -> Result<PrimPath, CommandError> {
    let path = child(within, &new_name("swatch"))?;
    create(tx, &path, PrimType::SWATCH, at)?;
    let name = new.name.filter(|n| !n.trim().is_empty());
    let name = name.unwrap_or_else(|| name_of(new.set.get("color"), new.set.get("ink")));
    set(tx, &path, "name", Value::String(name))?;
    for (attr, value) in new.set {
        set(tx, &path, &attr, value)?;
    }
    Ok(path)
}

/// Color groups are of colors only: Illustrator opens a file with another swatch in one without it.
fn is_color(kind: Option<&Value>) -> bool {
    let kind = kind.and_then(Value::as_str).unwrap_or("process");
    kind == "process" || kind == "spot"
}

fn folder(tx: &mut Transaction<'_>, drawing: &PrimPath) -> Result<PrimPath, CommandError> {
    if query::drawing_info(tx.stage(), drawing).is_none() {
        return Err(fail(format!("{drawing} is not a drawing")));
    }
    let folder = child(drawing, SWATCHES)?;
    ensure_folder(tx, &folder)?;
    Ok(folder)
}

fn require<'s>(
    stage: &'s Stage,
    path: &PrimPath,
    is: &[PrimType],
) -> Result<bae_model::PrimView<'s>, CommandError> {
    let view = stage.require_prim(path)?;
    match is.iter().any(|t| view.is_a(t)) {
        true => Ok(view),
        false => Err(fail(format!("{path} is not a swatch"))),
    }
}

/// New ones come before the groups.
fn before_groups(stage: &Stage, folder: &PrimPath) -> Option<usize> {
    let children = stage.children(folder);
    let is_group = |p: &PrimPath| {
        stage
            .prim(p)
            .is_some_and(|v| v.is_a(&PrimType::SWATCH_GROUP))
    };
    children.iter().position(is_group)
}

pub struct CreateSwatches;

#[derive(Deserialize, JsonSchema)]
pub struct CreateSwatchesParams {
    pub drawing: PrimPath,
    #[serde(default)]
    pub swatches: Vec<NewSwatch>,
    /// They go into a new color group of this name.
    #[serde(default)]
    pub group: Option<String>,
    /// They go into this group.
    #[serde(default)]
    pub into: Option<PrimPath>,
    /// These go into the new group, too.
    #[serde(default)]
    pub with: Vec<PrimPath>,
}

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct SwatchesOutput {
    pub swatches: Vec<PrimPath>,
    pub group: Option<PrimPath>,
}

impl Command for CreateSwatches {
    type Params = CreateSwatchesParams;
    type Output = SwatchesOutput;
    const ID: &'static str = "swatch.create";
    const TITLE: &'static str = "New Swatch";
    const DESCRIPTION: &'static str = "Add colors, gradients or patterns to the swatches of a drawing, alone or in a new color group (gradients and patterns are never in one). A swatch with `global` changes everything painted with it when it is changed: paint with fill:kind swatch and fill:swatch.";

    fn run(
        &self,
        tx: &mut Transaction<'_>,
        p: Self::Params,
    ) -> Result<SwatchesOutput, CommandError> {
        let folder = folder(tx, &p.drawing)?;
        let group = match p.group {
            Some(name) => {
                let group = child(&folder, &new_name("group"))?;
                create(tx, &group, PrimType::SWATCH_GROUP, None)?;
                set(tx, &group, "name", Value::String(name))?;
                put(tx, &p.with, &group, None)?;
                Some(group)
            }
            None => p.into,
        };
        if let Some(group) = &group {
            require(tx.stage(), group, &[PrimType::SWATCH_GROUP])?;
        }
        let mut swatches = Vec::with_capacity(p.swatches.len());
        for new in p.swatches {
            let group = group.as_ref();
            let group = group.filter(|_| is_color(new.set.get("swatch_kind")));
            let at = match group {
                Some(_) => None,
                None => before_groups(tx.stage(), &folder),
            };
            swatches.push(add(tx, group.unwrap_or(&folder), new, at)?);
        }
        Ok(SwatchesOutput { swatches, group })
    }
}

/// Moves swatches into `within`, before what is at `at` there (`None`: after all); what is painted
/// with them stays so.
fn put(
    tx: &mut Transaction<'_>,
    swatches: &[PrimPath],
    within: &PrimPath,
    at: Option<usize>,
) -> Result<Vec<PrimPath>, CommandError> {
    let both = [PrimType::SWATCH, PrimType::SWATCH_GROUP];
    let mut moved = Vec::with_capacity(swatches.len());
    let before = at.and_then(|at| {
        let all = tx.stage().children(within).into_iter();
        all.skip(at).find(|p| !swatches.contains(p))
    });
    let is_group = tx.stage().require_prim(within)?;
    let is_group = is_group.is_a(&PrimType::SWATCH_GROUP);
    for swatch in swatches {
        let view = require(tx.stage(), swatch, &both)?;
        if is_group && !is_color(view.value("swatch_kind")) {
            // (It stays where it is.)
            moved.push((swatch.clone(), swatch.clone()));
            continue;
        }
        let to = child(within, swatch.name())?;
        if to != *swatch && tx.stage().has_prim(&to) {
            return Err(fail(format!("{to} is there already")));
        }
        // (Where among the others: it is counted without itself.)
        let mut others = tx.stage().children(within);
        others.retain(|p| p != swatch);
        let next = before.as_ref();
        let next = next.and_then(|b| others.iter().position(|p| p == b));
        move_everywhere(tx, swatch, &to, Some(next.unwrap_or(others.len())))?;
        moved.push((swatch.clone(), to));
    }
    let gone = moved.iter().filter(|(from, to)| from != to);
    let gone: HashSet<PrimPath> = gone.map(|(from, _)| from.clone()).collect();
    let drawing = query::drawing_of(tx.stage(), within).filter(|_| !gone.is_empty());
    let users = drawing.map(|d| swatches::users(tx.stage(), &d, &gone));
    for (art, items) in users.unwrap_or_default() {
        for name in items.iter().map(|item| attr(item, "swatch")) {
            let view = tx.stage().require_prim(&art)?;
            let was = view.value(&name).and_then(Value::as_prim_ref);
            let now = moved.iter().find(|(from, _)| was == Some(from));
            if let Some((_, to)) = now {
                set(tx, &art, &name, Value::PrimRef(to.clone()))?;
            }
        }
    }
    Ok(moved.into_iter().map(|(_, to)| to).collect())
}

pub struct UpdateSwatch;

#[derive(Deserialize, JsonSchema)]
pub struct UpdateSwatchParams {
    /// A swatch or a color group.
    pub swatch: PrimPath,
    #[serde(default)]
    pub name: Option<String>,
    /// As in `swatch.create`.
    #[serde(default)]
    pub set: BTreeMap<String, Value>,
}

impl Command for UpdateSwatch {
    type Params = UpdateSwatchParams;
    type Output = ();
    const ID: &'static str = "swatch.update";
    const TITLE: &'static str = "Swatch Options";
    const DESCRIPTION: &'static str = "Change a swatch or rename a color group. Everything painted with a global or spot color changes with it. What is left out stays.";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<(), CommandError> {
        let is = [PrimType::SWATCH, PrimType::SWATCH_GROUP];
        let view = require(tx.stage(), &p.swatch, &is)?;
        let was_global = view.is_a(&PrimType::SWATCH) && swatches::is_global(&view);
        if let Some(name) = p.name {
            set(tx, &p.swatch, "name", Value::String(name))?;
        }
        for (attr, value) in &p.set {
            set(tx, &p.swatch, attr, value.clone())?;
        }
        // Its color would go by the ink that is there.
        let view = tx.stage().require_prim(&p.swatch)?;
        let ink = view.value("ink").is_some();
        if ink && p.set.contains_key("color") && !p.set.contains_key("ink") {
            tx.clear_attr(&p.swatch, "ink")?;
        }
        let view = tx.stage().require_prim(&p.swatch)?;
        if was_global && !swatches::is_global(&view) {
            loosen(tx, std::slice::from_ref(&p.swatch))?;
        }
        Ok(())
    }
}

/// What is painted with `swatches` has their colors itself from now on.
fn loosen(tx: &mut Transaction<'_>, swatches: &[PrimPath]) -> Result<(), CommandError> {
    let Some(first) = swatches.first() else {
        return Ok(());
    };
    let Some(drawing) = query::drawing_of(tx.stage(), first) else {
        return Ok(());
    };
    let all: HashSet<PrimPath> = swatches.iter().cloned().collect();
    for (art, items) in swatches::users(tx.stage(), &drawing, &all) {
        for item in items {
            let view = tx.stage().require_prim(&art)?;
            let (color, ink) = swatches::color(tx.stage(), &view, &item);
            let of = |what: &str| view.value(&attr(&item, what));
            let is = of("kind").and_then(Value::as_str) == Some("swatch");
            let tint = of("tint").and_then(Value::as_f64).unwrap_or(100.0) / 100.0;
            let has_ink = of("ink").is_some();
            if is {
                if let Some(Value::Color([r, g, b, a])) = color {
                    let [r, g, b] = [r, g, b].map(|v| 1.0 - (1.0 - v) * tint);
                    set(tx, &art, &attr(&item, "color"), Value::Color([r, g, b, a]))?;
                }
                match ink {
                    Some(Value::FloatList(ink)) => {
                        let ink = ink.into_iter().map(|v| v * tint).collect();
                        set(tx, &art, &attr(&item, "ink"), Value::FloatList(ink))?;
                    }
                    _ if has_ink => tx.clear_attr(&art, &attr(&item, "ink"))?,
                    _ => {}
                }
                let color = Value::Enum("color".into());
                set(tx, &art, &attr(&item, "kind"), color)?;
            }
            for what in ["swatch", "tint"] {
                tx.clear_attr(&art, &attr(&item, what))?;
            }
        }
    }
    Ok(())
}

pub struct DeleteSwatches;

#[derive(Deserialize, JsonSchema)]
pub struct DeleteSwatchesParams {
    /// Swatches, or color groups with all that is in them.
    pub swatches: Vec<PrimPath>,
}

impl Command for DeleteSwatches {
    type Params = DeleteSwatchesParams;
    type Output = ();
    const ID: &'static str = "swatch.delete";
    const TITLE: &'static str = "Delete Swatch";
    const DESCRIPTION: &'static str = "Delete swatches or color groups of a drawing. What is painted with them stays as it looks.";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<(), CommandError> {
        let is = [PrimType::SWATCH, PrimType::SWATCH_GROUP];
        let gone = outermost(&p.swatches);
        let mut all = Vec::new();
        for path in &gone {
            require(tx.stage(), path, &is)?;
            all.push(path.clone());
            all.extend(tx.stage().children(path));
        }
        loosen(tx, &all)?;
        for path in gone {
            delete(tx, &path)?;
        }
        Ok(())
    }
}

pub struct MoveSwatches;

#[derive(Deserialize, JsonSchema)]
pub struct MoveSwatchesParams {
    /// In the order they are to have.
    pub swatches: Vec<PrimPath>,
    /// Into this color group (default: into none).
    #[serde(default)]
    pub into: Option<PrimPath>,
    /// Before this one there (default: after all).
    #[serde(default)]
    pub before: Option<PrimPath>,
}

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct MovedSwatches {
    /// Where they are now.
    pub swatches: Vec<PrimPath>,
}

impl Command for MoveSwatches {
    type Params = MoveSwatchesParams;
    type Output = MovedSwatches;
    const ID: &'static str = "swatch.move";
    const TITLE: &'static str = "Move Swatches";
    const DESCRIPTION: &'static str = "Put swatches or color groups of a drawing into another order, into a color group or out of one.";

    fn run(
        &self,
        tx: &mut Transaction<'_>,
        p: Self::Params,
    ) -> Result<MovedSwatches, CommandError> {
        let Some(first) = p.swatches.first() else {
            return Ok(MovedSwatches {
                swatches: Vec::new(),
            });
        };
        let drawing = query::drawing_of(tx.stage(), first);
        let drawing = drawing.ok_or_else(|| fail(format!("{first} is not a swatch")))?;
        let within = match p.into {
            Some(group) => {
                require(tx.stage(), &group, &[PrimType::SWATCH_GROUP])?;
                // (No group in a group.)
                for swatch in &p.swatches {
                    require(tx.stage(), swatch, &[PrimType::SWATCH])?;
                }
                group
            }
            None => folder(tx, &drawing)?,
        };
        let children = tx.stage().children(&within);
        let at = match &p.before {
            Some(before) => {
                let at = children.iter().position(|p| p == before);
                Some(at.ok_or_else(|| fail(format!("{before} is not there")))?)
            }
            // (Single ones stay before the groups.)
            None => {
                let first = tx.stage().prim(first);
                let single = first.is_some_and(|v| v.is_a(&PrimType::SWATCH));
                let is_folder = within.name() == SWATCHES;
                (single && is_folder)
                    .then(|| before_groups(tx.stage(), &within))
                    .flatten()
            }
        };
        let swatches = put(tx, &p.swatches, &within, at)?;
        // A group that nothing is in any more is gone.
        for entry in swatches::entries(tx.stage(), &drawing) {
            if let Entry::Group(path, inside) = entry
                && inside.is_empty()
                && p.swatches.iter().any(|s| path.is_prefix_of(s))
            {
                delete(tx, &path)?;
            }
        }
        Ok(MovedSwatches { swatches })
    }
}

pub struct UngroupSwatches;

#[derive(Deserialize, JsonSchema)]
pub struct UngroupSwatchesParams {
    pub group: PrimPath,
}

impl Command for UngroupSwatches {
    type Params = UngroupSwatchesParams;
    type Output = MovedSwatches;
    const ID: &'static str = "swatch.ungroup";
    const TITLE: &'static str = "Ungroup Color Group";
    const DESCRIPTION: &'static str =
        "Take a color group apart: its swatches come after those that are in no group.";

    fn run(
        &self,
        tx: &mut Transaction<'_>,
        p: Self::Params,
    ) -> Result<MovedSwatches, CommandError> {
        require(tx.stage(), &p.group, &[PrimType::SWATCH_GROUP])?;
        let folder = p.group.parent().ok_or(ModelError::RootNotEditable)?;
        let inside = tx.stage().children(&p.group);
        let at = before_groups(tx.stage(), &folder);
        let swatches = put(tx, &inside, &folder, at)?;
        delete(tx, &p.group)?;
        Ok(MovedSwatches { swatches })
    }
}
