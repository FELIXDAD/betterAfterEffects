//! Brushes: what the strokes of a drawing can be drawn with (`stroke:brush`).

use std::collections::{BTreeMap, HashSet};

use bae_model::PrimTree;
use bae_model::commands::move_everywhere;
use bae_vector::kurbo::{Affine, Rect, Vec2};
use serde::Deserialize;

use super::art::{copies, delete, renamed};
use super::order::{in_order, relocate};
use super::symbol::numbered;
use super::*;
use crate::{BRUSHES, look, place, query};

/// Which way the artwork of a brush goes along a path.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Heading {
    #[default]
    Right,
    Left,
    Up,
    Down,
}

/// A brush that is made with something else, without artwork.
#[derive(Clone, Debug, Deserialize, JsonSchema)]
pub struct NewBrush {
    pub name: String,
    /// `brush_kind`, `diameter` …: as in `brush.create`.
    #[serde(default)]
    pub set: BTreeMap<String, Value>,
}

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct BrushOutput {
    pub brush: PrimPath,
}

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct BrushesOutput {
    pub brushes: Vec<PrimPath>,
}

fn require(stage: &Stage, brush: &PrimPath) -> Result<PrimPath, CommandError> {
    let is = stage.prim(brush).is_some_and(|v| v.is_a(&PrimType::BRUSH));
    let drawing = query::drawing_of(stage, brush).filter(|_| is);
    drawing.ok_or_else(|| fail(format!("{brush} is not a brush of a drawing")))
}

fn names(stage: &Stage, drawing: &PrimPath) -> HashSet<String> {
    let all = crate::brush::all(stage, drawing).into_iter();
    all.filter_map(|b| Some(stage.prim(&b)?.value("name")?.as_str()?.to_owned()))
        .collect()
}

/// A brush without artwork, after the others.
pub(super) fn add(
    tx: &mut Transaction<'_>,
    drawing: &PrimPath,
    prim: Option<String>,
    name: String,
    attrs: BTreeMap<String, Value>,
) -> Result<PrimPath, CommandError> {
    let folder = child(drawing, BRUSHES)?;
    ensure_folder(tx, &folder)?;
    let path = child(&folder, &prim.unwrap_or_else(|| new_name("brush")))?;
    create(tx, &path, PrimType::BRUSH, None)?;
    set(tx, &path, "name", Value::String(name))?;
    for (attr, value) in attrs {
        set(tx, &path, &attr, value)?;
    }
    Ok(path)
}

pub struct CreateBrush;

#[derive(Deserialize, JsonSchema)]
pub struct CreateBrushParams {
    pub drawing: PrimPath,
    /// With a number if another brush has it.
    #[serde(default)]
    pub name: Option<String>,
    /// `brush_kind`, and what one of that kind has: `diameter`, `roundness`, `angle`; `scale`,
    /// `tint` … (default a calligraphic one that is round).
    #[serde(default)]
    pub set: BTreeMap<String, Value>,
    /// The artwork of an art brush: objects of the drawing, which stay as they are. What is lowest
    /// is its box if that is a rectangle without a fill and a stroke.
    #[serde(default)]
    pub objects: Vec<PrimPath>,
    /// Which way that goes along a path.
    #[serde(default)]
    pub heading: Heading,
    /// The last segment of its path (default a random one).
    #[serde(default)]
    pub prim: Option<String>,
}

impl Command for CreateBrush {
    type Params = CreateBrushParams;
    type Output = BrushOutput;
    const ID: &'static str = "brush.create";
    const TITLE: &'static str = "New Brush";
    const DESCRIPTION: &'static str = "Make a brush of a drawing: an ellipse, or objects that go along a path. A stroke is drawn with it when its stroke:brush is that (art.set_look).";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<BrushOutput, CommandError> {
        if query::drawing_info(tx.stage(), &p.drawing).is_none() {
            return Err(fail(format!("{} is not a drawing", p.drawing)));
        }
        let kind = p.set.get("brush_kind").and_then(Value::as_str);
        let is_art = kind == Some("art");
        if is_art == p.objects.is_empty() {
            return Err(fail("an art brush is made of objects, and no other is"));
        }
        let name = p.name.filter(|n| !n.trim().is_empty());
        let usual = match is_art {
            true => "Art Brush",
            false => "Calligraphic Brush",
        };
        let name = numbered(
            &names(tx.stage(), &p.drawing),
            name.as_deref().unwrap_or(usual),
        );
        let brush = add(tx, &p.drawing, p.prim, name, p.set)?;
        if is_art {
            fill(tx, &brush, &p.objects, p.heading)?;
        }
        Ok(BrushOutput { brush })
    }
}

impl Heading {
    /// What turns artwork that goes that way to the right.
    fn turn(self) -> Affine {
        let turn = match self {
            Heading::Right => 0.0,
            Heading::Left => 180.0,
            Heading::Up => 90.0,
            Heading::Down => -90.0,
        };
        Affine::rotate(f64::to_radians(turn))
    }
}

/// Has the artwork of `brush` go along a path as it goes to `heading` now.
fn turn(tx: &mut Transaction<'_>, brush: &PrimPath, heading: Heading) -> Result<(), CommandError> {
    let view = tx.stage().require_prim(brush)?;
    let [w, h] = match view.value("size") {
        Some(Value::Vec2(size)) if heading != Heading::Right => *size,
        _ => return Ok(()),
    };
    let area = heading
        .turn()
        .transform_rect_bbox(Rect::new(0.0, 0.0, w, h));
    let to = Affine::translate(-Vec2::new(area.x0, area.y0)) * heading.turn();
    for art in query::artwork(tx.stage(), brush) {
        shift(tx, &art, to)?;
    }
    let size = Value::Vec2([area.width(), area.height()]);
    set(tx, brush, "size", size)
}

/// Copies of `objects` become the artwork of `brush`.
fn fill(
    tx: &mut Transaction<'_>,
    brush: &PrimPath,
    objects: &[PrimPath],
    heading: Heading,
) -> Result<(), CommandError> {
    let area = take(tx, brush, objects, heading.turn())?;
    let size = Value::Vec2([area.width(), area.height()]);
    set(tx, brush, "size", size)
}

/// Has copies of `objects`, turned, be all there is in `into`, a brush or a pattern, from the left
/// top corner of their box on: where that was. The box is what is lowest if that is a rectangle
/// that is not painted.
pub(super) fn take(
    tx: &mut Transaction<'_>,
    into: &PrimPath,
    objects: &[PrimPath],
    turn: Affine,
) -> Result<Rect, CommandError> {
    let objects = in_order(tx.stage(), outermost(objects));
    let mut all: Option<Rect> = None;
    for object in &objects {
        require_art(tx.stage(), object)?;
        if tx.stage().require_prim(object)?.is_a(&PrimType::ART_LAYER) {
            return Err(fail(format!("{object} is a layer")));
        }
        let to = turn * place::in_drawing(tx.stage(), object);
        let is = seen(tx.stage(), object, to);
        all = all.map_or(is, |all| Some(is.map_or(all, |is| all.union(is))));
    }
    let lowest = objects.last().filter(|o| is_box(tx.stage(), o));
    let frame = lowest.and_then(|o| {
        let to = turn * place::in_drawing(tx.stage(), o);
        place::bounds_with(tx.stage(), o, to)
    });
    let area = frame
        .or(all)
        .filter(|r| r.width() > 0.0 && r.height() > 0.0);
    let area = area.ok_or_else(|| fail("the artwork has no width or no height"))?;
    // (What is there already comes out.)
    for old in tx.stage().children(into) {
        delete(tx, &old)?;
    }
    let to = Affine::translate(-Vec2::new(area.x0, area.y0)) * turn;
    for (i, object) in copies(tx, &objects, Vec::new())?.iter().enumerate() {
        let now = relocate(tx, object, into, i)?;
        shift(tx, &now, to)?;
    }
    Ok(area)
}

/// What an object covers with its strokes.
fn seen(stage: &Stage, art: &PrimPath, to: Affine) -> Option<Rect> {
    let own = place::bounds_with(stage, art, to)?;
    let wide = |art: &PrimPath| {
        let view = stage.prim(art);
        view.map_or(0.0, |v| crate::scene::around(&v))
    };
    let mut most = wide(art);
    let mut open = query::artwork(stage, art);
    while let Some(inside) = open.pop() {
        most = most.max(wide(&inside));
        open.extend(query::artwork(stage, &inside));
    }
    Some(own.inflate(most, most))
}

/// A rectangle that is not painted: how large a brush is.
fn is_box(stage: &Stage, art: &PrimPath) -> bool {
    let Some(view) = stage.prim(art).filter(|v| v.is_a(&PrimType::ART_PATH)) else {
        return false;
    };
    let is_painted = |item: &String| {
        let kind = view.value(&look::attr(item, "kind"));
        kind.and_then(Value::as_str).is_some_and(|k| k != "none")
    };
    !look::items(&view).iter().any(is_painted)
}

pub struct UpdateBrush;

#[derive(Deserialize, JsonSchema)]
pub struct UpdateBrushParams {
    pub brush: PrimPath,
    /// No other brush of the drawing has it.
    #[serde(default)]
    pub name: Option<String>,
    /// What else of it changes: as in `brush.create`.
    #[serde(default)]
    pub set: BTreeMap<String, Value>,
    /// Other artwork for an art brush.
    #[serde(default)]
    pub objects: Vec<PrimPath>,
    /// Which way that, or the artwork it has, goes along a path.
    #[serde(default)]
    pub heading: Heading,
}

impl Command for UpdateBrush {
    type Params = UpdateBrushParams;
    type Output = ();
    const ID: &'static str = "brush.update";
    const TITLE: &'static str = "Brush Options";
    const DESCRIPTION: &'static str = "Change a brush of a drawing: every stroke that is drawn with it changes. What is left out stays.";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<(), CommandError> {
        let drawing = require(tx.stage(), &p.brush)?;
        let kind = tx.stage().require_prim(&p.brush)?;
        let kind = kind.value("brush_kind").and_then(Value::as_str);
        let is_art = kind == Some("art");
        if p.set.contains_key("brush_kind") {
            return Err(fail("a brush stays of its kind"));
        }
        if let Some(name) = p.name {
            let name = name.trim().to_owned();
            let view = tx.stage().require_prim(&p.brush)?;
            let same = view.value("name").and_then(Value::as_str) == Some(name.as_str());
            if name.is_empty() {
                return Err(fail("a brush has a name"));
            }
            if !same && names(tx.stage(), &drawing).contains(&name) {
                return Err(fail(format!("there is a brush called {name}")));
            }
            set(tx, &p.brush, "name", Value::String(name))?;
        }
        for (attr, value) in p.set {
            set(tx, &p.brush, &attr, value)?;
        }
        match (p.objects.is_empty(), is_art) {
            (true, true) => turn(tx, &p.brush, p.heading),
            (true, _) => Ok(()),
            (_, true) => fill(tx, &p.brush, &p.objects, p.heading),
            (_, false) => Err(fail(format!("{} has no artwork", p.brush))),
        }
    }
}

pub struct DuplicateBrushes;

#[derive(Deserialize, JsonSchema)]
pub struct BrushesParams {
    pub brushes: Vec<PrimPath>,
}

impl Command for DuplicateBrushes {
    type Params = BrushesParams;
    type Output = BrushesOutput;
    const ID: &'static str = "brush.duplicate";
    const TITLE: &'static str = "Duplicate Brush";
    const DESCRIPTION: &'static str =
        "Make copies of brushes of a drawing, after the others. Returns them.";

    fn run(
        &self,
        tx: &mut Transaction<'_>,
        p: Self::Params,
    ) -> Result<BrushesOutput, CommandError> {
        let mut brushes = Vec::with_capacity(p.brushes.len());
        for brush in &p.brushes {
            let drawing = require(tx.stage(), brush)?;
            let folder = child(&drawing, BRUSHES)?;
            let view = tx.stage().require_prim(brush)?;
            let name = view.value("name").and_then(Value::as_str).unwrap_or("");
            let name = numbered(&names(tx.stage(), &drawing), name);
            let tree = renamed(PrimTree::of(tx.stage(), brush), Some(new_name("brush")));
            let path = child(&folder, &tree.name)?;
            tx.ensure_spec(&folder)?;
            tx.apply(Op::RestorePrim {
                path: path.clone(),
                tree,
                index: None,
            })?;
            tx.place_child(&path, Place::Last);
            set(tx, &path, "name", Value::String(name))?;
            // (It is another one than that of the file.)
            tx.clear_attr(&path, "ai:brush")?;
            brushes.push(path);
        }
        Ok(BrushesOutput { brushes })
    }
}

pub struct MoveBrushes;

#[derive(Deserialize, JsonSchema)]
pub struct MoveBrushesParams {
    /// In the order they are to have.
    pub brushes: Vec<PrimPath>,
    /// Before this one (default: after all).
    #[serde(default)]
    pub before: Option<PrimPath>,
}

impl Command for MoveBrushes {
    type Params = MoveBrushesParams;
    type Output = ();
    const ID: &'static str = "brush.move";
    const TITLE: &'static str = "Move Brushes";
    const DESCRIPTION: &'static str = "Put brushes of a drawing into another order.";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<(), CommandError> {
        for brush in &p.brushes {
            let drawing = require(tx.stage(), brush)?;
            let mut all = tx.stage().children(&child(&drawing, BRUSHES)?);
            all.retain(|b| b != brush);
            let index = match &p.before {
                Some(before) if before == brush => continue,
                Some(before) => {
                    let at = all.iter().position(|b| b == before);
                    at.ok_or_else(|| fail(format!("{before} is not there")))?
                }
                None => all.len(),
            };
            move_everywhere(tx, brush, brush, Some(index))?;
        }
        Ok(())
    }
}

pub struct DeleteBrushes;

impl Command for DeleteBrushes {
    type Params = BrushesParams;
    type Output = ();
    const ID: &'static str = "brush.delete";
    const TITLE: &'static str = "Delete Brush";
    const DESCRIPTION: &'static str = "Delete brushes of a drawing. Strokes that are drawn with one are plain then (art.expand_appearance before makes paths of them).";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<(), CommandError> {
        for brush in &p.brushes {
            let drawing = require(tx.stage(), brush)?;
            for (art, attr) in crate::brush::users(tx.stage(), &drawing, brush) {
                tx.clear_attr(&art, &attr)?;
            }
            delete(tx, brush)?;
        }
        Ok(())
    }
}
