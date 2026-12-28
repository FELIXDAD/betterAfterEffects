//! Fills, strokes, opacity and blending.

use std::collections::BTreeMap;

use super::*;
use crate::effects;
use crate::look::{attr, items};
use bae_model::schema::draw::item;
use serde::Deserialize;

/// A fill or stroke to be added to an appearance.
#[derive(Clone, Debug, Deserialize, JsonSchema)]
pub struct NewItem {
    pub item: ItemKind,
    /// Its attributes without the prefix: `kind`, `color`, `width` …
    #[serde(default)]
    pub set: BTreeMap<String, Value>,
    /// Directly above this item (default on top).
    #[serde(default)]
    pub above: Option<String>,
    /// What is done to it alone.
    #[serde(default)]
    pub effects: Vec<NewEffect>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ItemKind {
    Fill,
    Stroke,
}

pub struct SetLook;

#[derive(Deserialize, JsonSchema)]
pub struct SetLookParams {
    /// Objects, groups, layers; the same is done to each.
    pub objects: Vec<PrimPath>,
    /// Attributes and their values: `fill:kind`, `fill:color`, `stroke:width`, `fill_k3:opacity`,
    /// `transform:opacity`, `blend_mode`, `isolated`, `knockout`.
    #[serde(default)]
    pub set: BTreeMap<String, Value>,
    /// Attributes that go back to their default.
    #[serde(default)]
    pub clear: Vec<String>,
    /// More fills and strokes.
    #[serde(default)]
    pub add: Vec<NewItem>,
    /// Items that go: `stroke`, `fill_k3`.
    #[serde(default)]
    pub remove: Vec<String>,
    /// All items from the top down.
    #[serde(default)]
    pub order: Option<Vec<String>>,
}

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct LookOutput {
    /// The items that `add` made, in its order; the same names on every object.
    pub added: Vec<String>,
}

impl Command for SetLook {
    type Params = SetLookParams;
    type Output = LookOutput;
    const ID: &'static str = "art.set_look";
    const TITLE: &'static str = "Change Appearance";
    const DESCRIPTION: &'static str = "Change what objects of a drawing are painted with: color, gradient, stroke width, opacity, blending; add, remove and reorder fills and strokes. An object without a fill has fill:kind none: to color it, set fill:kind to color and fill:color.";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<LookOutput, CommandError> {
        let added: Vec<String> = (p.add.iter())
            .map(|new| match new.item {
                ItemKind::Fill => new_name("fill"),
                ItemKind::Stroke => new_name("stroke"),
            })
            .collect();
        for art in &p.objects {
            require_art(tx.stage(), art)?;
            change(tx, art, &p, &added)?;
        }
        Ok(LookOutput { added })
    }
}

fn change(
    tx: &mut Transaction<'_>,
    art: &PrimPath,
    p: &SetLookParams,
    added: &[String],
) -> Result<(), CommandError> {
    super::style::leave(tx, art)?;
    let was = items(&tx.stage().require_prim(art)?);
    let mut now = was.clone();
    // Any object can have the first fill and stroke; more only where they were added.
    let own = |name: &str, now: &[String]| match name.split_once(':') {
        None => ["blend_mode", "isolated", "knockout"].contains(&name),
        Some(("transform", what)) => what == "opacity",
        Some((it, _)) => item(it) == Some(it) || now.iter().any(|n| n == it),
    };
    for name in p.set.keys().chain(&p.clear) {
        if !own(name, &now) {
            return Err(fail(format!("{name} is not of the appearance of {art}")));
        }
    }
    for name in &p.clear {
        tx.clear_attr(art, name)?;
    }
    for (name, value) in &p.set {
        set(tx, art, name, value.clone())?;
        // The color would go by the ink that is there.
        if let Some((it, "color")) = name.split_once(':') {
            let ink = attr(it, "ink");
            let old = tx.stage().require_prim(art)?.value(&ink).is_some();
            if old && !p.set.contains_key(&ink) {
                tx.clear_attr(art, &ink)?;
            }
        }
    }
    for gone in &p.remove {
        let Some(at) = now.iter().position(|n| n == gone && item(n).is_some()) else {
            return Err(fail(format!("{art} has no {gone}")));
        };
        now.remove(at);
        let view = tx.stage().require_prim(art)?;
        let attrs = view.attr_names().into_iter();
        let of = |a: &&str| a.split_once(':').is_some_and(|(it, _)| it == gone);
        let attrs: Vec<String> = attrs.filter(of).map(str::to_owned).collect();
        for name in attrs {
            tx.clear_attr(art, &name)?;
        }
        for effect in effects::of(tx.stage(), art) {
            if effects::item(tx.stage(), &effect).as_ref() == Some(gone) {
                super::art::delete(tx, &effect)?;
            }
        }
    }
    for (new, name) in p.add.iter().zip(added) {
        let at = match &new.above {
            Some(above) => now.iter().position(|n| n == above),
            None => Some(0),
        };
        let at = at.ok_or_else(|| fail(format!("{art} has no such item to put it above")))?;
        now.insert(at, name.clone());
        let mut values = new.set.clone();
        values
            .entry("kind".to_owned())
            .or_insert(Value::Enum("color".into()));
        for (what, value) in values {
            set(tx, art, &attr(name, &what), value)?;
        }
    }
    if let Some(order) = &p.order {
        let sorted = |all: &[String]| {
            let mut all = all.to_vec();
            all.sort_unstable();
            all
        };
        if sorted(order) != sorted(&now) {
            let all = now.join(" ");
            return Err(fail(format!("the order names each of these once: {all}")));
        }
        now.clone_from(order);
    }
    if now != was {
        set(tx, art, "look", Value::String(now.join(" ")))?;
    }
    for (new, name) in p.add.iter().zip(added) {
        for effect in &new.effects {
            let effect = NewEffect {
                on: Some(name.clone()),
                ..effect.clone()
            };
            super::effect::add(tx, art, &effect)?;
        }
    }
    Ok(())
}

/// Whether an attribute says how something looks: its fills and strokes, and how it is seen as a
/// whole.
pub(super) fn is_look(attr: &str) -> bool {
    let whole = [
        "look",
        "transform:opacity",
        "blend_mode",
        "isolated",
        "knockout",
    ];
    whole.contains(&attr)
        || attr
            .split_once(':')
            .is_some_and(|(it, _)| item(it).is_some())
}

/// Nothing is painted with it any more, and it is opaque.
pub(super) fn clear(tx: &mut Transaction<'_>, art: &PrimPath) -> Result<(), CommandError> {
    let view = tx.stage().require_prim(art)?;
    let attrs: Vec<String> = view
        .attr_names()
        .into_iter()
        .filter(|a| is_look(a))
        .map(str::to_owned)
        .collect();
    attrs.iter().try_for_each(|a| Ok(tx.clear_attr(art, a)?))
}
