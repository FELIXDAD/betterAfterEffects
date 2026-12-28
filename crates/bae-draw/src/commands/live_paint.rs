//! Object ▸ Live Paint: made of paths, painted, set, taken apart, made of paths of its own.

use std::collections::BTreeMap;

use bae_vector::kurbo::{Affine, BezPath, Point, Shape as _};
use serde::Deserialize;

use super::art::{NewArt, NewKind, add, delete};
use super::blend::end;
use super::order::{GroupArt, GroupArtParams, GroupOutput, ReorderArt, ReorderArtParams, To};
use super::pathfinder::{Look, look_of, new_path};
use super::paths::paths_of;
use super::*;
use crate::live_paint::{self, AT, FACES, LivePaint};
use crate::{look, query, shape};

/// Live paint groups of a drawing.
#[derive(Deserialize, JsonSchema)]
pub struct LivePaintsParams {
    pub objects: Vec<PrimPath>,
}

fn all(stage: &Stage, objects: &[PrimPath]) -> Result<Vec<PrimPath>, CommandError> {
    let mut all = outermost(objects);
    all.retain(|o| stage.prim(o).is_some_and(|v| LivePaint::of(&v).is_some()));
    if all.is_empty() {
        return Err(fail(
            "none of them is a live paint group that can be changed",
        ));
    }
    all.iter().try_for_each(|o| require_art(stage, o))?;
    Ok(all)
}

/// The fill of `path`, for something whose coordinates come to the drawing by `to`. `None`: it has
/// none.
fn fill_of(
    stage: &Stage,
    path: &PrimPath,
    to: Affine,
) -> Result<Option<BTreeMap<String, Value>>, CommandError> {
    let view = stage.require_prim(path)?;
    let painted = |item: &String| {
        let of = |what: &str| view.value(&look::attr(item, what));
        let kind = of("kind").and_then(Value::as_str);
        kind.is_some_and(|k| k != "none") && of("visible") != Some(&Value::Bool(false))
    };
    let mut fills = look::items(&view).into_iter();
    let Some(item) = fills.find(|item| item.starts_with("fill") && painted(item)) else {
        return Ok(None);
    };
    let own: Look = super::expand::named(&look_of(stage, path)?, &item);
    let mut set = own.at(to);
    set.remove("fill:fill_rule");
    Ok(Some(set))
}

/// Paints the area `at` lies in, a point of what is in `group`. Without a fill in `set` nothing.
fn paint(
    tx: &mut Transaction<'_>,
    group: &PrimPath,
    at: Point,
    set_to: BTreeMap<String, Value>,
) -> Result<(), CommandError> {
    let kind = set_to.get("fill:kind").and_then(Value::as_str);
    if kind.is_none_or(|kind| kind == "none") {
        return Ok(());
    }
    let folder = child(group, FACES)?;
    ensure_folder(tx, &folder)?;
    let path = child(&folder, &new_name("face"))?;
    create(tx, &path, PrimType::ART_PATH, None)?;
    set(tx, &path, AT, Value::Vec2([at.x, at.y]))?;
    for (attr, value) in set_to.into_iter().filter(|(a, _)| a.starts_with("fill:")) {
        set(tx, &path, &attr, value)?;
    }
    Ok(())
}

/// The outlines of the paths in `objects` that have a fill, topmost first, in the drawing; and that.
type Filled = Vec<(BezPath, BTreeMap<String, Value>)>;

fn filled(stage: &Stage, objects: &[PrimPath], to: Affine) -> Result<Filled, CommandError> {
    let mut out = Vec::new();
    for path in paths_of(stage, objects)? {
        let view = stage.require_prim(&path)?;
        let (Some(outline), Some(fill)) = (shape::outline(&view), fill_of(stage, &path, to)?)
        else {
            continue;
        };
        out.push((
            place::in_drawing(stage, &path) * place::bez_path(&outline),
            fill,
        ));
    }
    Ok(out)
}

/// The fills of these paths are those of the areas now.
fn unfill(tx: &mut Transaction<'_>, objects: &[PrimPath]) -> Result<(), CommandError> {
    for path in paths_of(tx.stage(), objects)? {
        let view = tx.stage().require_prim(&path)?;
        let items = look::items(&view).into_iter();
        let fills: Vec<String> = items.filter(|item| item.starts_with("fill")).collect();
        for item in fills {
            let none = Value::Enum("none".into());
            set(tx, &path, &look::attr(&item, "kind"), none)?;
        }
    }
    Ok(())
}

/// Says what every area of `group` is painted with: `was`, in the drawing, the topmost first.
fn settle(tx: &mut Transaction<'_>, group: &PrimPath, was: &Filled) -> Result<(), CommandError> {
    for (old, _) in live_paint::paints(tx.stage(), group) {
        delete(tx, &old)?;
    }
    let to = place::in_drawing(tx.stage(), group);
    for face in live_paint::faces(tx.stage(), group) {
        let Some(at) = live_paint::within(&face) else {
            continue;
        };
        let seen = to * at;
        if let Some((_, fill)) = was.iter().find(|(path, _)| path.winding(seen) != 0) {
            paint(tx, group, at, fill.clone())?;
        }
    }
    Ok(())
}

pub struct MakeLivePaint;

#[derive(Deserialize, JsonSchema)]
pub struct MakeLivePaintParams {
    /// Paths, and groups of them; not layers.
    pub objects: Vec<PrimPath>,
    /// Lines that end no farther than this from another one close an area, too, in points.
    #[serde(default)]
    pub gap: f64,
    /// Last segment of its path (default a random one).
    #[serde(default)]
    pub prim: Option<String>,
}

impl Command for MakeLivePaint {
    type Params = MakeLivePaintParams;
    type Output = GroupOutput;
    const ID: &'static str = "live_paint.make";
    const TITLE: &'static str = "Make Live Paint";
    const DESCRIPTION: &'static str = "Make a live paint group of paths of a drawing: every area their lines enclose has a fill of its own, at first that of the topmost path there, and keeps it while the lines are changed. Strokes stay those of the paths; their paths change.";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<GroupOutput, CommandError> {
        gap_is_right(p.gap)?;
        if paths_of(tx.stage(), &p.objects)?.is_empty() {
            return Err(fail("there is no path in it"));
        }
        let params = GroupArtParams {
            objects: p.objects,
            name: None,
            clip: false,
            prim: p.prim,
        };
        let made = GroupArt.run(tx, params)?;
        set(
            tx,
            &made.path,
            "live:kind",
            Value::Enum("live_paint".into()),
        )?;
        set(tx, &made.path, "live_paint:gap", Value::Float(p.gap))?;
        let to = place::in_drawing(tx.stage(), &made.path);
        let was = filled(tx.stage(), std::slice::from_ref(&made.path), to)?;
        unfill(tx, std::slice::from_ref(&made.path))?;
        settle(tx, &made.path, &was)?;
        Ok(made)
    }
}

fn gap_is_right(gap: f64) -> Result<(), CommandError> {
    match (0.0..=1000.0).contains(&gap) {
        true => Ok(()),
        false => Err(fail("a gap is 0 to 1000 points wide")),
    }
}

pub struct PaintFaces;

#[derive(Deserialize, JsonSchema)]
pub struct PaintFacesParams {
    /// A live paint group.
    pub group: PrimPath,
    /// Points of the drawing: the areas they are in.
    pub points: Vec<[f64; 2]>,
    /// The fill: `fill:kind`, `fill:color` … With `fill:kind` none they are not painted any more.
    pub set: BTreeMap<String, Value>,
}

impl Command for PaintFaces {
    type Params = PaintFacesParams;
    type Output = ();
    const ID: &'static str = "live_paint.paint";
    const TITLE: &'static str = "Live Paint Bucket";
    const DESCRIPTION: &'static str =
        "Paint areas of a live paint group of a drawing; each is said by a point in it.";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<(), CommandError> {
        finite("a point", p.points.as_flattened())?;
        let group = all(tx.stage(), std::slice::from_ref(&p.group))?.remove(0);
        let back = place::in_drawing(tx.stage(), &group).inverse();
        let points: Vec<Point> = p.points.iter().map(|at| back * place::point(*at)).collect();
        let mut faces = live_paint::faces(tx.stage(), &group);
        faces.retain(|face| points.iter().any(|at| face.winding(*at) != 0));
        if faces.is_empty() {
            return Err(fail("no area of the group is there"));
        }
        for face in faces {
            for (old, at) in live_paint::paints(tx.stage(), &group) {
                if face.winding(at) != 0 {
                    delete(tx, &old)?;
                }
            }
            // (Where the pointer was can be next to a line: that moves sooner than the middle.)
            let at = live_paint::within(&face);
            let own = points.iter().find(|at| face.winding(**at) != 0).copied();
            if let Some(at) = at.or(own) {
                paint(tx, &group, at, p.set.clone())?;
            }
        }
        Ok(())
    }
}

pub struct SetGaps;

#[derive(Deserialize, JsonSchema)]
pub struct SetGapsParams {
    pub objects: Vec<PrimPath>,
    /// Lines that end no farther than this from another one close an area, too, in points; 0: only
    /// those that meet.
    pub gap: f64,
}

impl Command for SetGaps {
    type Params = SetGapsParams;
    type Output = ();
    const ID: &'static str = "live_paint.gaps";
    const TITLE: &'static str = "Gap Options";
    const DESCRIPTION: &'static str = "Say how wide gaps between the lines of live paint groups of a drawing can be that count as closed.";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<(), CommandError> {
        gap_is_right(p.gap)?;
        for group in all(tx.stage(), &p.objects)? {
            set(tx, &group, "live_paint:gap", Value::Float(p.gap))?;
        }
        Ok(())
    }
}

pub struct MergeLivePaint;

#[derive(Deserialize, JsonSchema)]
pub struct MergeLivePaintParams {
    /// The live paint group.
    pub group: PrimPath,
    /// Paths that go into it, above what is there; other live paint groups are part of it then.
    pub objects: Vec<PrimPath>,
}

impl Command for MergeLivePaint {
    type Params = MergeLivePaintParams;
    type Output = ();
    const ID: &'static str = "live_paint.merge";
    const TITLE: &'static str = "Merge Live Paint";
    const DESCRIPTION: &'static str = "Put more paths into a live paint group of a drawing: their lines cut its areas, which keep their fills on both sides; new areas have those of the paths.";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<(), CommandError> {
        let group = all(tx.stage(), std::slice::from_ref(&p.group))?.remove(0);
        let to = place::in_drawing(tx.stage(), &group);
        let mut was = Filled::new();
        let mut objects = Vec::new();
        let others = outermost(&p.objects).into_iter().filter(|o| *o != group);
        for other in others {
            // What is painted already keeps that; the group's own comes first.
            let view = tx.stage().require_prim(&other)?;
            if LivePaint::of(&view).is_some() {
                was.extend(faces_of(tx.stage(), &other, to)?);
                objects.extend(query::artwork(tx.stage(), &other));
            } else {
                was.extend(filled(tx.stage(), std::slice::from_ref(&other), to)?);
                objects.push(other);
            }
        }
        if paths_of(tx.stage(), &objects)?.is_empty() {
            return Err(fail("there is no path that could go into it"));
        }
        let mut now = faces_of(tx.stage(), &group, to)?;
        now.append(&mut was);
        unfill(tx, &objects)?;
        let params = ReorderArtParams {
            objects: objects.clone(),
            to: To::Into(group.clone()),
            copy: false,
            prims: Vec::new(),
        };
        ReorderArt.run(tx, params)?;
        let left: Vec<PrimPath> = outermost(&p.objects);
        for other in left.into_iter().filter(|o| *o != group) {
            let view = tx.stage().prim(&other);
            if view.is_some_and(|v| LivePaint::of(&v).is_some()) {
                delete(tx, &other)?;
            }
        }
        settle(tx, &group, &now)
    }
}

/// The painted areas of `group` in the drawing, with fills for something that comes to it by `to`.
fn faces_of(stage: &Stage, group: &PrimPath, to: Affine) -> Result<Filled, CommandError> {
    let own = place::in_drawing(stage, group);
    let mut out = Filled::new();
    for (face, paint) in live_paint::painted(stage, group) {
        out.push((own * face, fill_in(stage, group, &paint, to)?));
    }
    Ok(out)
}

/// What `paint` of `group` says, for something whose coordinates come to the drawing by `to`.
fn fill_in(
    stage: &Stage,
    group: &PrimPath,
    paint: &PrimPath,
    to: Affine,
) -> Result<BTreeMap<String, Value>, CommandError> {
    let view = stage.require_prim(paint)?;
    let names = view.attr_names().into_iter();
    let names = names.filter(|n| n.starts_with("fill:"));
    let set = names.filter_map(|n| Some((n.to_owned(), view.value(n)?.clone())));
    // (Its gradient is in the coordinates of what is in the group.)
    Ok(Look::new(set.collect(), place::in_drawing(stage, group)).at(to))
}

pub struct ReleaseLivePaint;

impl Command for ReleaseLivePaint {
    type Params = LivePaintsParams;
    type Output = ArtOutput;
    const ID: &'static str = "live_paint.release";
    const TITLE: &'static str = "Release Live Paint";
    const DESCRIPTION: &'static str = "Take the fills off live paint groups of a drawing: they are groups of their paths then, and those without a stroke have a thin black one. Returns the groups.";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<ArtOutput, CommandError> {
        let paths = all(tx.stage(), &p.objects)?;
        for group in &paths {
            let folder = child(group, FACES)?;
            if tx.stage().has_prim(&folder) {
                delete(tx, &folder)?;
            }
            end(tx, group)?;
            for path in paths_of(tx.stage(), std::slice::from_ref(group))? {
                let view = tx.stage().require_prim(&path)?;
                let painted = |item: String| {
                    let kind = view.value(&look::attr(&item, "kind"));
                    kind.and_then(Value::as_str).is_some_and(|k| k != "none")
                };
                if look::items(&view).into_iter().any(painted) {
                    continue;
                }
                let color = Value::Enum("color".into());
                set(tx, &path, "stroke:kind", color)?;
                let black = Value::Color([0.0, 0.0, 0.0, 1.0]);
                set(tx, &path, "stroke:color", black)?;
                set(tx, &path, "stroke:width", Value::Float(0.5))?;
            }
        }
        Ok(ArtOutput { paths })
    }
}

pub struct ExpandLivePaint;

impl Command for ExpandLivePaint {
    type Params = LivePaintsParams;
    type Output = ArtOutput;
    const ID: &'static str = "live_paint.expand";
    const TITLE: &'static str = "Expand Live Paint";
    const DESCRIPTION: &'static str = "Make paths of the areas of live paint groups of a drawing: each is a group with these in a group below its lines. Returns the groups.";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<ArtOutput, CommandError> {
        let paths = all(tx.stage(), &p.objects)?;
        paths
            .iter()
            .try_for_each(|group| expand_live_paint(tx, group))?;
        Ok(ArtOutput { paths })
    }
}

/// Makes paths of the areas of the live paint group `art`, which is an ordinary one then.
pub(super) fn expand_live_paint(
    tx: &mut Transaction<'_>,
    art: &PrimPath,
) -> Result<(), CommandError> {
    let to = place::in_drawing(tx.stage(), art);
    let mut objects = Vec::new();
    for (face, fill) in faces_of(tx.stage(), art, to)? {
        let mut new = new_path(&face, to, None, false);
        // (Its own coordinates begin in its middle.)
        let middle = Affine::translate((to.inverse() * face).bounding_box().center().to_vec2());
        new.set = Look::new(fill, to).at(to * middle);
        objects.push(new);
    }
    let folder = child(art, FACES)?;
    if tx.stage().has_prim(&folder) {
        delete(tx, &folder)?;
    }
    if !objects.is_empty() {
        let count = tx.stage().children(art).len();
        let faces = NewArt {
            kind: NewKind::Group { objects },
            name: None,
            set: BTreeMap::new(),
            mask: None,
            effects: Vec::new(),
        };
        add(tx, art, count, faces)?;
    }
    // (Lines that are not painted are not seen: they would only be in the way.)
    for path in paths_of(tx.stage(), &query::artwork(tx.stage(), art))? {
        let view = tx.stage().require_prim(&path)?;
        let painted = |item: String| {
            let kind = view.value(&look::attr(&item, "kind"));
            kind.and_then(Value::as_str).is_some_and(|k| k != "none")
        };
        if !look::items(&view).into_iter().any(painted) {
            delete(tx, &path)?;
        }
    }
    end(tx, art)
}
