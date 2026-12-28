//! Object ▸ Expand Appearance: what effects make of paths, texts and groups are paths of their own
//! then, and each fill and stroke is one. As measured in Illustrator 30.4: a path that is painted
//! once stays one path, any other becomes a group with its name and opacity, the topmost paint on
//! top; what a group has done to it is done to the paths in it, which keep their paints.

use std::collections::BTreeMap;

use bae_vector::kurbo::{Affine, BezPath};
use serde::Deserialize;

use super::art::{NewArt, NewKind, delete};
use super::cut::{OutlineStroke, OutlineStrokeParams, STROKE_ONLY, covered_by, replace};
use super::effect::NewEffect;
use super::order::in_order;
use super::outlines::as_letters;
use super::pathfinder::{Look, look_of, new_outline, new_path};
use super::paths::paths_of;
use super::points::write;
use super::*;
use crate::effects::{self, Set, is_made, is_soft, reshaped};
use crate::made::Made;
use crate::scene::{NoSources, Painter, around};
use crate::{look, place, query, shape};

pub struct ExpandAppearance;

#[derive(Deserialize, JsonSchema)]
pub struct ExpandAppearanceParams {
    /// Artwork; of groups and layers all in them, too.
    pub objects: Vec<PrimPath>,
}

impl Command for ExpandAppearance {
    type Params = ExpandAppearanceParams;
    type Output = ArtOutput;
    const ID: &'static str = "art.expand_appearance";
    const TITLE: &'static str = "Expand Appearance";
    const DESCRIPTION: &'static str = "Make paths of what effects make of artwork of a drawing, one for each fill and stroke where there are several. What a scribble or a pathfinder makes is a group. Shadows, glows, feathers and blurs stay effects. Returns what is there now instead of what was another.";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<ArtOutput, CommandError> {
        let objects = outermost(&p.objects);
        objects
            .iter()
            .try_for_each(|o| require_art(tx.stage(), o))?;
        let mut paths = Vec::new();
        for object in in_order(tx.stage(), objects) {
            paths.extend(expand(tx, &object)?);
        }
        Ok(ArtOutput { paths })
    }
}

fn yes() -> bool {
    true
}

pub struct ExpandArt;

#[derive(Deserialize, JsonSchema)]
pub struct ExpandArtParams {
    /// Artwork; of groups and layers all in them, too.
    pub objects: Vec<PrimPath>,
    /// Blends, repeats, envelopes, instances of symbols and texts become what is seen of them.
    #[serde(default = "yes")]
    pub object: bool,
    /// Strokes become outlines.
    #[serde(default = "yes")]
    pub stroke: bool,
}

impl Command for ExpandArt {
    type Params = ExpandArtParams;
    type Output = ArtOutput;
    const ID: &'static str = "art.expand";
    const TITLE: &'static str = "Expand";
    const DESCRIPTION: &'static str = "Make plain paths of artwork of a drawing: of blends, repeats and envelopes all that is seen, of symbols what they show, of texts their letters, of strokes their outlines. Returns what is there now.";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<ArtOutput, CommandError> {
        let objects = outermost(&p.objects);
        objects
            .iter()
            .try_for_each(|o| require_art(tx.stage(), o))?;
        let mut paths = Vec::new();
        for object in in_order(tx.stage(), objects) {
            paths.extend(all(tx, &object, &p)?);
        }
        Ok(ArtOutput { paths })
    }
}

/// What is there instead of `art`, or itself.
fn all(
    tx: &mut Transaction<'_>,
    art: &PrimPath,
    p: &ExpandArtParams,
) -> Result<Vec<PrimPath>, CommandError> {
    let same = || Ok(vec![art.clone()]);
    let view = tx.stage().require_prim(art)?;
    let is = |t: &PrimType| view.is_a(t);
    if view.value("locked") == Some(&Value::Bool(true)) || query::is_only_shown(&view) {
        return same();
    }
    if is(&PrimType::ART_INSTANCE) && p.object {
        let shown = super::symbol::broken(tx, art)?;
        return all(tx, &shown, p);
    }
    if is(&PrimType::ART_TEXT) && p.object {
        let Some(group) = as_letters(tx.stage(), art)? else {
            return same();
        };
        let new = replace(tx, art, vec![group])?;
        return match (p.stroke, new.as_slice()) {
            (true, [group]) => all(tx, group, p),
            _ => Ok(new),
        };
    }
    if is(&PrimType::ART_GROUP) || is(&PrimType::ART_LAYER) {
        if Made::of(&view).is_some() {
            if !p.object {
                return same();
            }
            super::repeat::expand_made(tx, art)?;
        }
        for inside in query::artwork(tx.stage(), art) {
            all(tx, &inside, p)?;
        }
        return same();
    }
    if !is(&PrimType::ART_PATH) || !p.stroke {
        return same();
    }
    let stroked = paints(&view).iter().any(|item| item.starts_with("stroke"));
    if !stroked {
        return same();
    }
    let params = OutlineStrokeParams {
        objects: vec![art.clone()],
    };
    Ok(OutlineStroke.run(tx, params)?.paths)
}

pub(super) fn as_new(set: &Set, off: bool) -> NewEffect {
    NewEffect {
        effect: set.name.to_owned(),
        params: set.params().map(|(key, v)| (key.to_owned(), v)).collect(),
        off,
        on: None,
    }
}

/// The effects of `art` that change its outlines, up to the first that does not, and their prims;
/// and the others.
fn split(stage: &Stage, art: &PrimPath) -> (Vec<Set>, Vec<PrimPath>, Vec<NewEffect>) {
    let (mut sets, mut prims, mut rest) = (Vec::new(), Vec::new(), Vec::new());
    for prim in effects::of(stage, art) {
        if effects::item(stage, &prim).is_some() {
            continue;
        }
        let any = Set::read_any(stage, &prim);
        let stays = |set: &&Set| is_soft(set) || is_made(set) || !rest.is_empty();
        if let Some(set) = any.as_ref().filter(stays) {
            rest.push(as_new(set, Set::read(stage, &prim).is_none()));
            continue;
        }
        // (One that is off is gone then, as it is not seen.)
        sets.extend(Set::read(stage, &prim));
        prims.push(prim);
    }
    (sets, prims, rest)
}

/// What is there instead of `art`; nothing where it is as it was.
fn expand(tx: &mut Transaction<'_>, art: &PrimPath) -> Result<Vec<PrimPath>, CommandError> {
    let view = tx.stage().require_prim(art)?;
    let is = |t: &PrimType| view.is_a(t);
    let live = view.value("live:kind").is_some();
    if view.value("locked") == Some(&Value::Bool(true)) || live {
        return Ok(Vec::new());
    }
    let is_text = is(&PrimType::ART_TEXT);
    let is_group = is(&PrimType::ART_GROUP) || is(&PrimType::ART_LAYER);
    // (A layer stays one.)
    let whole = is(&PrimType::ART_PATH) || is(&PrimType::ART_GROUP);
    if whole && expand_made::has(tx.stage(), art) {
        if is_group {
            texts(tx, art)?;
        }
        return match expand_made::artwork(tx.stage(), art)? {
            Some(new) => replace(tx, art, vec![new]),
            None => Ok(Vec::new()),
        };
    }
    if is(&PrimType::ART_PATH) {
        return path(tx, art);
    }
    if is_text {
        return text(tx, art);
    }
    if !is_group {
        return Ok(Vec::new());
    }
    let mut changed = false;
    for inside in query::artwork(tx.stage(), art) {
        changed |= !expand(tx, &inside)?.is_empty();
    }
    let (sets, prims, _) = split(tx.stage(), art);
    if !sets.is_empty() {
        changed |= group(tx, art, &sets, &prims)?;
    }
    Ok(if changed {
        vec![art.clone()]
    } else {
        Vec::new()
    })
}

/// The paints of a path that are seen, the topmost first.
fn paints(view: &PrimView<'_>) -> Vec<String> {
    let seen = |item: &String| {
        let of = |what: &str| view.value(&look::attr(item, what));
        let kind = of("kind").and_then(Value::as_str);
        kind.is_some_and(|kind| kind != "none") && of("visible") != Some(&Value::Bool(false))
    };
    look::items(view).into_iter().filter(seen).collect()
}

/// What of a look is said of all of it, once.
const WHOLE: [&str; 4] = ["transform:opacity", "blend_mode", "isolated", "knockout"];

pub(super) fn whole(view: &PrimView<'_>) -> BTreeMap<String, Value> {
    let all = WHOLE.into_iter();
    all.filter_map(|a| Some((a.to_owned(), view.value(a)?.clone())))
        .collect()
}

fn path(tx: &mut Transaction<'_>, art: &PrimPath) -> Result<Vec<PrimPath>, CommandError> {
    let view = tx.stage().require_prim(art)?;
    let (sets, prims, rest) = split(tx.stage(), art);
    let paints = paints(&view);
    let kinds = |kind: &str| paints.iter().filter(|p| p.starts_with(kind)).count();
    let drawing = query::drawing_of(tx.stage(), art).unwrap_or_else(PrimPath::root);
    let painter = Painter::new(tx.stage(), &drawing, &NoSources);
    let none = BezPath::new();
    let brushed: Vec<bool> = paints
        .iter()
        .map(|item| painter.brush_outlines(&view, item, &none).is_some())
        .collect();
    let has_arrow = |item: &String| painter.arrow_items(&view, item, &none).is_some();
    // (What is done to one of them alone is done to an object of its own then.)
    let on = effects::Done::of(tx.stage(), art);
    let has_own = |item: &String| on.items.iter().any(|(of, _)| of == item);
    let has_brush =
        brushed.contains(&true) || paints.iter().any(has_arrow) || paints.iter().any(has_own);
    // (A fill and a stroke alone are what every path has.)
    if sets.is_empty() && kinds("fill") < 2 && kinds("stroke") < 2 && !has_brush {
        return Ok(Vec::new());
    }
    let Some(outline) = shape::outline(&view) else {
        return Ok(Vec::new());
    };
    let own = place::in_drawing(tx.stage(), art);
    let was = own * place::bez_path(&outline);
    let shown = reshaped(&[was], &sets, around(&view));
    if let ([(now, by)], true) = (shown.as_slice(), paints.len() < 2 && !has_brush)
        && *by == Affine::IDENTITY
    {
        let now = new_outline(&(own.inverse() * now.clone()));
        write(tx, art, now.contours)?;
        prims.iter().try_for_each(|prim| delete(tx, prim))?;
        return Ok(vec![art.clone()]);
    }
    let within = art.parent().map(|p| place::in_drawing(tx.stage(), &p));
    let within = within.unwrap_or_default();
    let look = look_of(tx.stage(), art)?;
    let rule = view.value("fill:fill_rule").cloned();
    let mut objects = Vec::new();
    for (now, by) in shown.iter().rev() {
        for (item, brushed) in paints.iter().zip(&brushed) {
            let outlines = brushed.then(|| painter.brush_outlines(&view, item, now));
            let look = look.moved(*by);
            let piece = |path: &BezPath| piece(path, within, &look, item, rule.as_ref());
            let mut new = match outlines.flatten() {
                Some(all) => strokes(all, within, &view, item),
                None => match painter.arrow_items(&view, item, now) {
                    // (The line, and each arrowhead above it.)
                    Some((line, heads)) => {
                        let heads = covered_by(&heads);
                        let heads = heads.iter().map(|h| as_fill(piece(h)));
                        let mut line = piece(&line);
                        line.set.retain(|attr, _| !attr.starts_with("stroke:arrow"));
                        grouped(heads.chain([line]).collect(), BTreeMap::new())
                    }
                    None => piece(now),
                },
            };
            new.effects = on.on(item).iter().map(|set| as_new(set, false)).collect();
            objects.push(new);
        }
    }
    let name = view.value("name").and_then(Value::as_str);
    let new = NewArt {
        kind: NewKind::Group { objects },
        name: name.map(str::to_owned),
        set: whole(&view),
        mask: None,
        effects: rest,
    };
    let new = replace(tx, art, vec![new])?;
    for group in new.iter().filter(|_| !on.items.is_empty()) {
        for piece in query::artwork(tx.stage(), group) {
            expand(tx, &piece)?;
        }
    }
    Ok(new)
}

pub(super) fn grouped(objects: Vec<NewArt>, set: BTreeMap<String, Value>) -> NewArt {
    NewArt {
        kind: NewKind::Group { objects },
        name: None,
        set,
        mask: None,
        effects: Vec::new(),
    }
}

/// Filled with what its stroke was painted with.
pub(super) fn as_fill(mut new: NewArt) -> NewArt {
    let set = std::mem::take(&mut new.set).into_iter();
    let set = set.filter_map(|(attr, value)| {
        let what = attr.strip_prefix("stroke:")?;
        let is_paint = !STROKE_ONLY.iter().any(|n| what.starts_with(n));
        is_paint.then(|| (format!("fill:{what}"), value))
    });
    new.set = set.collect();
    new
}

/// The outlines of a stroke with a brush, each with its color, as a group.
pub(super) fn strokes(
    all: Vec<(BezPath, [f32; 4])>,
    within: Affine,
    view: &PrimView<'_>,
    item: &str,
) -> NewArt {
    let one = |(path, color): (BezPath, [f32; 4])| {
        let mut new = new_path(&path, within, None, false);
        let color = Value::Color(color.map(f64::from));
        new.set
            .insert("fill:kind".into(), Value::Enum("color".into()));
        new.set.insert("fill:color".into(), color);
        new
    };
    let of = |what: &str| view.value(&look::attr(item, what)).cloned();
    let mut set = BTreeMap::new();
    for (what, attr) in [("opacity", WHOLE[0]), ("blend_mode", WHOLE[1])] {
        set.extend(of(what).map(|v| (attr.to_owned(), v)));
    }
    grouped(all.into_iter().rev().map(one).collect(), set)
}

fn kind_of(item: &str) -> &'static str {
    match item.starts_with("stroke") {
        true => "stroke",
        false => "fill",
    }
}

/// Nothing but `item` of `look`, as if it was the only one of its kind.
pub(super) fn named(look: &Look, item: &str) -> Look {
    let kind = kind_of(item);
    let mut only = look.clone();
    let prefix = format!("{item}:");
    let own = look.set.iter().filter_map(|(attr, value)| {
        let what = attr.strip_prefix(&prefix)?;
        Some((format!("{kind}:{what}"), value.clone()))
    });
    only.set = own.collect();
    only
}

/// `path` of the drawing, painted with nothing but `item` of `look`.
fn piece(path: &BezPath, within: Affine, look: &Look, item: &str, rule: Option<&Value>) -> NewArt {
    let mut only = named(look, item);
    if let (Some(rule), "fill") = (rule, kind_of(item)) {
        only.set.insert("fill:fill_rule".into(), rule.clone());
    }
    new_path(path, within, Some(&only), false)
}

/// A text with effects is a group of its letters.
fn text(tx: &mut Transaction<'_>, art: &PrimPath) -> Result<Vec<PrimPath>, CommandError> {
    let made = expand_made::has(tx.stage(), art);
    let (sets, _, mut rest) = split(tx.stage(), art);
    if made {
        // (All of them are done to the letters then.)
        let own = effects::sets(tx.stage(), art).into_iter();
        rest = own.map(|set| as_new(&set, false)).collect();
    }
    if sets.is_empty() {
        return Ok(Vec::new());
    }
    let name = tx.stage().require_prim(art)?.value("name").cloned();
    let Some(mut letters) = as_letters(tx.stage(), art)? else {
        return Ok(Vec::new());
    };
    letters.name = name.as_ref().and_then(Value::as_str).map(str::to_owned);
    letters.effects.extend(rest);
    let new = replace(tx, art, vec![letters])?;
    if made && let [group] = new.as_slice() {
        let all = expand(tx, group)?;
        return Ok(if all.is_empty() { new } else { all });
    }
    for group in &new {
        reshape(tx, group, &sets)?;
    }
    Ok(new)
}

/// The texts in a group become groups of their letters.
fn texts(tx: &mut Transaction<'_>, group: &PrimPath) -> Result<(), CommandError> {
    let mut open = query::artwork(tx.stage(), group);
    while let Some(inside) = open.pop() {
        if tx.stage().require_prim(&inside)?.is_a(&PrimType::ART_TEXT) {
            if let Some(letters) = as_letters(tx.stage(), &inside)? {
                replace(tx, &inside, vec![letters])?;
            }
        } else {
            open.extend(query::artwork(tx.stage(), &inside));
        }
    }
    Ok(())
}

/// What a group has done to it is done to all paths in it. `false`: it cannot be.
fn group(
    tx: &mut Transaction<'_>,
    art: &PrimPath,
    sets: &[Set],
    prims: &[PrimPath],
) -> Result<bool, CommandError> {
    texts(tx, art)?;
    let done = reshape(tx, art, sets)?;
    if done {
        prims.iter().try_for_each(|prim| delete(tx, prim))?;
    }
    Ok(done)
}

/// `false`: there is not one outline for each path then (copies), and nothing is done.
fn reshape(tx: &mut Transaction<'_>, group: &PrimPath, sets: &[Set]) -> Result<bool, CommandError> {
    let leaves = paths_of(tx.stage(), std::slice::from_ref(group))?;
    let (mut was, mut wide) = (Vec::with_capacity(leaves.len()), 0.0_f64);
    for leaf in &leaves {
        let view = tx.stage().require_prim(leaf)?;
        let outline = shape::outline(&view).unwrap_or_default();
        was.push(place::in_drawing(tx.stage(), leaf) * place::bez_path(&outline));
        wide = wide.max(around(&view));
    }
    let now = reshaped(&was, sets, wide);
    if now.len() != leaves.len() {
        return Ok(false);
    }
    for (leaf, (now, _)) in leaves.iter().zip(now) {
        let own = place::in_drawing(tx.stage(), leaf).inverse();
        write(tx, leaf, new_outline(&(own * now)).contours)?;
    }
    Ok(true)
}
