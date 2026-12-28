//! Object ▸ Path: Divide Objects Below and Outline Stroke. As measured in Illustrator 30.4.

use std::collections::BTreeMap;

use bae_vector::content::MergeMode;
use bae_vector::kurbo::{self, BezPath, Shape as _};
use bae_vector::scene::DrawItem;
use bae_vector::{LineCap, LineJoin, StrokeStyle, operators};
use serde::Deserialize;

use super::art::{NewArt, NewKind, add_as, delete};
use super::order::{home, in_order};
use super::pathfinder::{look_of, new_path, outline_of, parts};
use super::*;
use crate::scene::{NoSources, Painter};
use crate::widths::Widths;
use crate::{look, place, query, shape};

pub struct DivideBelow;

#[derive(Deserialize, JsonSchema)]
pub struct DivideBelowParams {
    /// A path, which cuts and is gone then.
    pub path: PrimPath,
}

/// The paths of a drawing below `path` that are seen and not locked, topmost first.
fn below(stage: &Stage, path: &PrimPath) -> Vec<PrimPath> {
    let drawing = query::drawing_of(stage, path);
    let mut out = drawing.map_or(Vec::new(), |d| super::by_hand::loose(stage, &d));
    let at = out.iter().position(|p| p == path);
    at.map_or(Vec::new(), |at| out.split_off(at + 1))
}

/// Puts `new` where `old` is, the first topmost, and takes `old` away.
pub(super) fn replace(
    tx: &mut Transaction<'_>,
    old: &PrimPath,
    new: Vec<NewArt>,
) -> Result<Vec<PrimPath>, CommandError> {
    let (within, above) = home(tx.stage(), old);
    let all = tx.stage().children(&within);
    let index = all.iter().position(|c| *c == above).unwrap_or(0);
    let mut paths = Vec::with_capacity(new.len());
    for (i, new) in new.into_iter().enumerate() {
        paths.push(add_as(tx, &within, index + i, new, None)?);
    }
    delete(tx, old)?;
    Ok(paths)
}

impl Command for DivideBelow {
    type Params = DivideBelowParams;
    type Output = ArtOutput;
    const ID: &'static str = "art.divide_below";
    const TITLE: &'static str = "Divide Objects Below";
    const DESCRIPTION: &'static str = "Cut the paths of a drawing that are below one along its outline, and take that away: of each that it crosses there is what is within it, and under that what is not, painted as it was. Returns the pieces.";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<ArtOutput, CommandError> {
        require_art(tx.stage(), &p.path)?;
        if !tx.stage().require_prim(&p.path)?.is_a(&PrimType::ART_PATH) {
            return Err(fail(format!("{} is not a path", p.path)));
        }
        let (knife, _) = outline_of(tx.stage(), &p.path)?;
        let area = knife.bounding_box();
        let mut paths = Vec::new();
        for path in below(tx.stage(), &p.path) {
            let (outline, _) = outline_of(tx.stage(), &path)?;
            if !outline.bounding_box().overlaps(area) {
                continue;
            }
            let of = |how| parts(&operators::merge(&[outline.clone(), knife.clone()], how));
            let (inside, outside) = (of(MergeMode::Intersect), of(MergeMode::Subtract));
            if inside.is_empty() || outside.is_empty() {
                continue;
            }
            let look = look_of(tx.stage(), &path)?;
            let (within, _) = home(tx.stage(), &path);
            let to = place::in_drawing(tx.stage(), &within);
            let pieces = inside.iter().chain(&outside);
            let new = pieces.map(|piece| new_path(piece, to, Some(&look), false));
            paths.extend(replace(tx, &path, new.collect())?);
        }
        delete(tx, &p.path)?;
        Ok(ArtOutput { paths })
    }
}

pub struct OutlineStroke;

#[derive(Deserialize, JsonSchema)]
pub struct OutlineStrokeParams {
    /// Paths; of groups and layers those in them.
    pub objects: Vec<PrimPath>,
}

/// What a stroke has and a fill does not: names, or how they begin.
pub(super) const STROKE_ONLY: [&str; 9] = [
    "width",
    "line_",
    "miter",
    "dash",
    "align",
    "profile",
    "arrow",
    "brush",
    "gradient_along",
];

/// What `heads`, the arrowheads of a stroke, cover.
pub(super) fn covered_by(heads: &[DrawItem]) -> Vec<BezPath> {
    let options = kurbo::StrokeOpts::default();
    let one = |item: &DrawItem| match item {
        DrawItem::Fill(fill) => Some(fill.transform * fill.path.clone()),
        DrawItem::Stroke(line) => {
            let style = line.style.to_kurbo();
            let path = kurbo::stroke(line.path.iter(), &style, &options, 0.01);
            let path = operators::uncrossed(&path, false).unwrap_or(path);
            Some(line.transform * path)
        }
        _ => None,
    };
    heads.iter().filter_map(one).collect()
}

/// What a stroke `item` of a path covers, in the path's own coordinates.
fn covered(view: &bae_model::PrimView<'_>, item: &str, path: &BezPath) -> BezPath {
    let of = |what: &str| view.value(&look::attr(item, what));
    let number = |what: &str, or: f64| of(what).and_then(Value::as_f64).unwrap_or(or);
    let word = |what: &str| of(what).and_then(Value::as_str);
    let align = word("align").unwrap_or("center").to_owned();
    let wide = number("width", 1.0);
    let style = StrokeStyle {
        width: if align == "center" { wide } else { wide * 2.0 },
        cap: word("line_cap").map_or(LineCap::Butt, LineCap::from_token),
        join: word("line_join").map_or(LineJoin::Miter, LineJoin::from_token),
        miter_limit: number("miter_limit", 10.0),
        dashes: match of("dashes") {
            Some(Value::FloatList(dashes)) => dashes.clone(),
            _ => Vec::new(),
        },
        dash_offset: number("dash_offset", 0.0),
        ..StrokeStyle::default()
    };
    let options = kurbo::StrokeOpts::default();
    let stroke = match Widths::of(of("profile")) {
        Some(widths) => widths.outline(path, &style, 0.01),
        None => kurbo::stroke(path.iter(), &style.to_kurbo(), &options, 0.01),
    };
    let stroke = operators::uncrossed(&stroke, false).unwrap_or(stroke);
    match align.as_str() {
        "inside" => operators::merge(&[stroke, path.clone()], MergeMode::Intersect),
        "outside" => operators::merge(&[stroke, path.clone()], MergeMode::Subtract),
        _ => stroke,
    }
}

impl Command for OutlineStroke {
    type Params = OutlineStrokeParams;
    type Output = ArtOutput;
    const ID: &'static str = "art.outline_stroke";
    const TITLE: &'static str = "Outline Stroke";
    const DESCRIPTION: &'static str = "Make outlines of the strokes of paths of a drawing: each is a path filled with what the stroke was painted with. One that has a fill, too, or several strokes, becomes a group of all of them. Returns what is there now.";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<ArtOutput, CommandError> {
        let mut leaves = Vec::new();
        let mut open = p.objects;
        while let Some(art) = open.pop() {
            require_art(tx.stage(), &art)?;
            match tx.stage().require_prim(&art)?.is_a(&PrimType::ART_PATH) {
                true => leaves.push(art),
                false => open.extend(query::artwork(tx.stage(), &art)),
            }
        }
        leaves.sort_unstable();
        leaves.dedup();
        let mut paths = Vec::new();
        for path in in_order(tx.stage(), leaves) {
            let view = tx.stage().require_prim(&path)?;
            let Some(outline) = shape::outline(&view) else {
                continue;
            };
            let own = place::bez_path(&outline);
            let to = place::in_drawing(tx.stage(), &path);
            let look = look_of(tx.stage(), &path)?;
            let (within, _) = home(tx.stage(), &path);
            let around = place::in_drawing(tx.stage(), &within);
            let painted = |item: &String| {
                let of = |what: &str| view.value(&look::attr(item, what));
                let kind = of("kind").and_then(Value::as_str);
                kind.is_some_and(|k| k != "none") && of("visible") != Some(&Value::Bool(false))
            };
            let items: Vec<String> = look::items(&view).into_iter().filter(painted).collect();
            if !items.iter().any(|item| item.starts_with("stroke")) {
                continue;
            }
            let count = items.len();
            let mut new = Vec::with_capacity(count);
            let drawing = query::drawing_of(tx.stage(), &path).unwrap_or_else(PrimPath::root);
            let painter = Painter::new(tx.stage(), &drawing, &NoSources);
            for item in items {
                // (What a brush draws has colors of its own.)
                if let Some(all) = painter.brush_outlines(&view, &item, &(to * own.clone())) {
                    new.push(super::expand::strokes(all, around, &view, &item));
                    continue;
                }
                let arrows = painter.arrow_items(&view, &item, &own);
                let outline = match (item.starts_with("stroke"), arrows) {
                    (true, Some((line, heads))) => {
                        let mut all = covered_by(&heads);
                        all.push(covered(&view, &item, &line));
                        operators::merge(&all, MergeMode::Add)
                    }
                    (true, None) => covered(&view, &item, &own),
                    (false, _) => own.clone(),
                };
                // (Only what a fill can have, and what is said of all of it once.)
                let mut look = look.clone();
                let prefix = format!("{item}:");
                let mut set: BTreeMap<String, Value> = BTreeMap::new();
                for (attr, value) in &look.set {
                    if let Some(what) = attr.strip_prefix(&prefix)
                        && !STROKE_ONLY.iter().any(|n| what.starts_with(n))
                    {
                        set.insert(format!("fill:{what}"), value.clone());
                    } else if count == 1 && (!attr.contains(':') || attr == "transform:opacity") {
                        set.insert(attr.clone(), value.clone());
                    }
                }
                set.remove("look");
                look.set = set;
                new.push(new_path(&(to * outline), around, Some(&look), false));
            }
            let mut one = match new.len() {
                1 => new.remove(0),
                _ => {
                    let whole = ["transform:opacity", "blend_mode"].into_iter();
                    let whole =
                        whole.filter_map(|a| Some((a.to_owned(), look.set.get(a)?.clone())));
                    NewArt {
                        set: whole.collect(),
                        kind: NewKind::Group { objects: new },
                        name: None,
                        mask: None,
                        effects: Vec::new(),
                    }
                }
            };
            one.name = view
                .value("name")
                .and_then(Value::as_str)
                .map(str::to_owned);
            paths.extend(replace(tx, &path, vec![one])?);
        }
        Ok(ArtOutput { paths })
    }
}
