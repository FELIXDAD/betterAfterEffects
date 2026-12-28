//! Pathfinder and Offset Path: new outlines out of those that are there.

use std::collections::BTreeMap;

use bae_model::outline::{Anchor, Contour, Outline};
use bae_model::{Command, CommandError, PrimPath, PrimType, Stage, Transaction, Value};
use bae_vector::kurbo::{Affine, BezPath, Join, Point, Shape as _};
use bae_vector::operators::{self, Offset};
use bae_vector::path::from_bez_path;
use bae_vector::{FillRule, content::MergeMode};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::art::{NewArt, NewKind, add_as, delete};
use super::order::{home, in_order};
use super::{fail, finite, new_name, outermost, require_art};
use crate::place::{self, Placed};
use crate::{look, query, shape};

/// The buttons of the Pathfinder panel.
#[derive(Clone, Copy, Debug, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum PathfinderHow {
    /// One outline around all.
    Unite,
    /// The lowest without all above it.
    MinusFront,
    /// Where all of them are.
    Intersect,
    /// Where an odd number of them is.
    Exclude,
    /// The topmost without all below it.
    MinusBack,
    /// Every piece that their outlines make is an object, painted as the topmost there.
    Divide,
    /// What is hidden by others is gone, and all strokes.
    Trim,
    /// Trim, and pieces of one color are one.
    Merge,
    /// What is within the topmost, trimmed.
    Crop,
}

/// Less than this (square points) is a rounding, not a piece.
pub(crate) const NOTHING: f64 = 1e-4;

/// How an object is painted, and where: its attributes, and from its coordinates to the drawing.
#[derive(Clone)]
pub(super) struct Look {
    pub set: BTreeMap<String, Value>,
    to: Affine,
}

/// A piece of the result, in the drawing.
pub(crate) struct Piece {
    pub path: BezPath,
    /// Which of the objects it is painted as.
    pub of: usize,
    /// Only its fill.
    pub plain: bool,
    /// Nothing at all.
    pub bare: bool,
}

pub(crate) fn merged(a: &BezPath, b: &BezPath, mode: MergeMode) -> BezPath {
    operators::merge(&[a.clone(), b.clone()], mode)
}

pub(crate) fn area(path: &BezPath) -> f64 {
    path.area().abs()
}

/// The parts of `path` that do not touch: each outline with the holes in it.
pub(crate) fn parts(path: &BezPath) -> Vec<BezPath> {
    let mut contours: Vec<BezPath> = Vec::new();
    for el in path.elements() {
        if matches!(el, bae_vector::kurbo::PathEl::MoveTo(_)) {
            contours.push(BezPath::new());
        }
        if let Some(now) = contours.last_mut() {
            now.push(*el);
        }
    }
    contours.retain(|c| area(c) > NOTHING);
    // How many others are around each: an odd number, and it is a hole of the smallest.
    let around = |i: usize| -> Vec<usize> {
        let Some(at) = inner_point(&contours[i]) else {
            return Vec::new();
        };
        let others = (0..contours.len()).filter(|j| *j != i);
        let bigger = others.filter(|j| area(&contours[*j]) > area(&contours[i]));
        bigger.filter(|j| contours[*j].winding(at) != 0).collect()
    };
    let mut out: Vec<(usize, BezPath)> = Vec::new();
    let mut holes = Vec::new();
    for (i, contour) in contours.iter().enumerate() {
        let around = around(i);
        match around.len() % 2 {
            0 => out.push((i, contour.clone())),
            _ => holes.push((i, around)),
        }
    }
    for (hole, around) in holes {
        let smallest = around
            .into_iter()
            .min_by(|a, b| area(&contours[*a]).total_cmp(&area(&contours[*b])));
        if let Some((_, outer)) = out.iter_mut().find(|(i, _)| Some(*i) == smallest) {
            outer.extend(contours[hole].iter());
        }
    }
    out.into_iter().map(|(_, path)| path).collect()
}

/// A point just within a contour.
fn inner_point(contour: &BezPath) -> Option<Point> {
    let segment = contour.segments().next()?;
    use bae_vector::kurbo::ParamCurve as _;
    let (a, b) = (segment.eval(0.499), segment.eval(0.501));
    let along = b - a;
    let side = bae_vector::kurbo::Vec2::new(-along.y, along.x);
    let far = contour.bounding_box().size().to_vec2().hypot() * 1e-6 / side.hypot().max(1e-12);
    let middle = a.midpoint(b);
    let sides = [middle + side * far, middle - side * far];
    sides.into_iter().find(|p| contour.winding(*p) != 0)
}

/// `all`: from the lowest to the topmost.
pub(crate) fn pieces(all: &[BezPath], colors: &[Option<Value>], how: PathfinderHow) -> Vec<Piece> {
    use PathfinderHow::*;
    let (last, top) = (all.len() - 1, &all[all.len() - 1]);
    let union = |some: &[BezPath]| operators::merge(some, MergeMode::Add);
    let minus = |a: &BezPath, b: &BezPath| merged(a, b, MergeMode::Subtract);
    let both = |a: &BezPath, b: &BezPath| merged(a, b, MergeMode::Intersect);
    let whole = |path: BezPath, of: usize| Piece {
        path,
        of,
        plain: false,
        bare: false,
    };
    let plain = |path: BezPath, of: usize| Piece {
        plain: true,
        ..whole(path, of)
    };
    // What of each is seen: without what lies on it.
    let seen = |all: &[BezPath]| -> Vec<BezPath> {
        let above = |i: usize| &all[i + 1..];
        let one = |i: usize| match above(i) {
            [] => all[i].clone(),
            above => minus(&all[i], &union(above)),
        };
        (0..all.len()).map(one).collect()
    };
    // (In the order they lie: the topmost first.)
    match how {
        Unite => vec![whole(union(all), last)],
        MinusFront => vec![whole(minus(&all[0], &union(&all[1..])), 0)],
        MinusBack => vec![whole(minus(top, &union(&all[..last])), last)],
        Intersect => vec![whole(operators::merge(all, MergeMode::Intersect), last)],
        Exclude => vec![whole(operators::merge(all, MergeMode::Exclude), last)],
        Divide => {
            let mut out: Vec<(BezPath, usize)> = Vec::new();
            for (i, new) in all.iter().enumerate() {
                let mut next = Vec::new();
                let mut rest = new.clone();
                for (piece, of) in out {
                    next.push((minus(&piece, new), of));
                    next.push((both(&piece, new), i));
                    rest = minus(&rest, &piece);
                }
                next.push((rest, i));
                next.retain(|(path, _)| area(path) > NOTHING);
                out = next;
            }
            out.sort_by_key(|(_, of)| std::cmp::Reverse(*of));
            out.into_iter().map(|(path, of)| whole(path, of)).collect()
        }
        Trim => {
            let seen = seen(all).into_iter().enumerate().rev();
            seen.map(|(i, path)| plain(path, i)).collect()
        }
        Merge => {
            let mut out: Vec<Piece> = Vec::new();
            for (i, path) in seen(all).into_iter().enumerate().rev() {
                let same = |p: &&mut Piece| colors[i].is_some() && colors[p.of] == colors[i];
                match out.iter_mut().find(same) {
                    Some(same) => same.path = merged(&same.path, &path, MergeMode::Add),
                    None => out.push(plain(path, i)),
                }
            }
            out
        }
        Crop => {
            let below = &all[..last];
            let mut out: Vec<Piece> = seen(below)
                .into_iter()
                .enumerate()
                .rev()
                .map(|(i, path)| plain(both(&path, top), i))
                .collect();
            out.push(Piece {
                bare: true,
                ..plain(minus(top, &union(below)), last)
            });
            out
        }
    }
}

/// The outline of an object, or of all that is in a group, in the drawing; and which paints it.
pub(super) fn outline_of(
    stage: &Stage,
    object: &PrimPath,
) -> Result<(BezPath, PrimPath), CommandError> {
    let mut leaves = Vec::new();
    let mut open = vec![object.clone()];
    while let Some(art) = open.pop() {
        let view = stage.require_prim(&art)?;
        if view.is_a(&PrimType::ART_GROUP) {
            open.extend(query::artwork(stage, &art).into_iter().rev());
        } else if view.is_a(&PrimType::ART_PATH) {
            leaves.push(art);
        } else {
            return Err(fail(format!(
                "{art} is not a path: only outlines can be joined and cut"
            )));
        }
    }
    let first = leaves.first().cloned();
    let first = first.ok_or_else(|| fail(format!("there is no path in {object}")))?;
    let mut outlines = Vec::with_capacity(leaves.len());
    for leaf in &leaves {
        let view = stage.require_prim(leaf)?;
        let Some(outline) = shape::outline(&view) else {
            continue;
        };
        let path = place::in_drawing(stage, leaf) * place::bez_path(&outline);
        let rule = view.value("fill:fill_rule").and_then(Value::as_str);
        let even_odd = rule.map(FillRule::from_token) == Some(FillRule::EvenOdd);
        // (An open one is as if it was closed.)
        let closed = operators::merge(&[path], MergeMode::Add);
        outlines.push(operators::uncrossed(&closed, even_odd).unwrap_or(closed));
    }
    Ok((operators::merge(&outlines, MergeMode::Add), first))
}

pub(super) fn look_of(stage: &Stage, art: &PrimPath) -> Result<Look, CommandError> {
    let view = stage.require_prim(art)?;
    let items = look::items(&view);
    let of_look = |attr: &str| match attr.split_once(':') {
        Some((item, what)) => what != "fill_rule" && items.iter().any(|i| i == item),
        None => ["look", "blend_mode"].contains(&attr),
    };
    let names = view.attr_names().into_iter();
    let names = names.filter(|n| of_look(n) || *n == "transform:opacity");
    let set = names.filter_map(|n| Some((n.to_owned(), view.value(n)?.clone())));
    Ok(Look {
        set: set.collect(),
        to: place::in_drawing(stage, art),
    })
}

impl Look {
    /// `to`: from the coordinates of what is painted so to the drawing.
    pub(super) fn new(set: BTreeMap<String, Value>, to: Affine) -> Self {
        Look { set, to }
    }

    /// What it paints is elsewhere in the drawing now.
    pub(super) fn moved(&self, by: Affine) -> Self {
        Look {
            set: self.set.clone(),
            to: by * self.to,
        }
    }

    /// For an object with these attributes whose coordinates come to the drawing by `to`: its
    /// gradients stay where they were.
    pub(super) fn at(&self, to: Affine) -> BTreeMap<String, Value> {
        let by = to.inverse() * self.to;
        let point = |attr: &str| {
            ["start_point", "end_point"]
                .iter()
                .any(|p| attr.ends_with(p))
        };
        let mut set = self.set.clone();
        for (_, value) in set.iter_mut().filter(|(attr, _)| point(attr)) {
            if let Value::Vec2(at) = value {
                let now = by * place::point(*at);
                *at = [now.x, now.y];
            }
        }
        set
    }
}

/// `path` as artwork has outlines.
pub fn new_outline(path: &BezPath) -> Outline {
    let contours = from_bez_path(path).into_iter().map(|p| Contour {
        closed: p.closed,
        anchors: p
            .vertices
            .iter()
            .zip(p.in_tangents.iter().zip(&p.out_tangents))
            .map(|(at, (into, out))| {
                let (a, b) = (place::point(*into).to_vec2(), place::point(*out).to_vec2());
                let long = a.hypot() * b.hypot();
                Anchor {
                    into: *into,
                    out: *out,
                    // (Its handles are in one line.)
                    smooth: long > 0.0 && a.dot(b) < -0.999_999 * long,
                    ..Anchor::corner(*at)
                }
            })
            .collect(),
    });
    Outline::new(contours.collect())
}

/// `path` of the drawing as an object in what comes to the drawing by `within`.
pub(super) fn new_path(path: &BezPath, within: Affine, look: Option<&Look>, plain: bool) -> NewArt {
    let own = within.inverse() * path.clone();
    let middle = own.bounding_box().center();
    let to = within * Affine::translate(middle.to_vec2());
    let mut set = look.map(|l| l.at(to)).unwrap_or_default();
    if plain {
        set.retain(|attr, _| !attr.starts_with("stroke") && attr != "look");
    }
    NewArt {
        kind: NewKind::Path {
            outline: new_outline(&own),
        },
        name: None,
        set,
        mask: None,
        effects: Vec::new(),
    }
}

pub struct Pathfinder;

#[derive(Deserialize, JsonSchema)]
pub struct PathfinderParams {
    /// Paths and groups of them, two at least.
    pub objects: Vec<PrimPath>,
    pub how: PathfinderHow,
    /// Last segment of the path of the result (default a random one).
    #[serde(default)]
    pub prim: Option<String>,
}

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct PathfinderOutput {
    /// A path, or a group of the pieces.
    pub path: PrimPath,
}

impl Command for Pathfinder {
    type Params = PathfinderParams;
    type Output = PathfinderOutput;
    const ID: &'static str = "art.pathfinder";
    const TITLE: &'static str = "Pathfinder";
    const DESCRIPTION: &'static str = "Join, cut or divide paths of a drawing by each other. The result is where the topmost of them was, painted as the topmost (minus_front: as the lowest); these are gone.";

    fn run(
        &self,
        tx: &mut Transaction<'_>,
        p: Self::Params,
    ) -> Result<PathfinderOutput, CommandError> {
        let objects = outermost(&p.objects);
        objects
            .iter()
            .try_for_each(|o| require_art(tx.stage(), o))?;
        let mut objects = in_order(tx.stage(), objects);
        let Some(first) = objects.first().filter(|_| objects.len() > 1).cloned() else {
            return Err(fail("it needs two paths at least"));
        };
        let (within, above) = home(tx.stage(), &first);
        let to = place::in_drawing(tx.stage(), &within);
        objects.reverse();
        let mut paths = Vec::with_capacity(objects.len());
        let mut looks = Vec::with_capacity(objects.len());
        for object in &objects {
            let (path, painted) = outline_of(tx.stage(), object)?;
            paths.push(path);
            looks.push(look_of(tx.stage(), &painted)?);
        }
        let color = |l: &Look| {
            let kind = l.set.get("fill:kind").and_then(Value::as_str);
            let color = l.set.get("fill:color").filter(|_| kind == Some("color"));
            color.cloned()
        };
        let colors: Vec<_> = looks.iter().map(color).collect();
        let mut new = Vec::new();
        for piece in pieces(&paths, &colors, p.how) {
            for part in parts(&piece.path) {
                let look = (!piece.bare).then(|| &looks[piece.of]);
                new.push(new_path(&part, to, look, piece.plain));
            }
        }
        let of_pieces = matches!(
            p.how,
            PathfinderHow::Divide
                | PathfinderHow::Trim
                | PathfinderHow::Merge
                | PathfinderHow::Crop
        );
        let one = match new.len() {
            0 => return Err(fail("nothing would be left of them")),
            1 if !of_pieces => new.remove(0),
            _ => NewArt {
                kind: NewKind::Group { objects: new },
                name: None,
                set: BTreeMap::new(),
                mask: None,
                effects: Vec::new(),
            },
        };
        let index = tx
            .stage()
            .children(&within)
            .iter()
            .position(|c| *c == above);
        let prim = p.prim.unwrap_or_else(|| new_name("path"));
        let path = add_as(tx, &within, index.unwrap_or(0), one, Some(prim))?;
        objects.iter().try_for_each(|o| delete(tx, o))?;
        Ok(PathfinderOutput { path })
    }
}

// ----------------------------------------------------------------

pub struct OffsetPath;

#[derive(Clone, Copy, Debug, Default, Deserialize, JsonSchema, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum OffsetJoins {
    #[default]
    Miter,
    Round,
    Bevel,
}

#[derive(Deserialize, JsonSchema)]
pub struct OffsetPathParams {
    /// Paths, and groups of them.
    pub objects: Vec<PrimPath>,
    /// Points; less than 0: inwards.
    pub offset: f64,
    #[serde(default)]
    pub joins: OffsetJoins,
    /// (Default 4.)
    #[serde(default)]
    pub miter_limit: Option<f64>,
    /// Last segments of the paths of the new ones, in the order of all paths (default random).
    #[serde(default)]
    pub prims: Vec<String>,
}

#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct OffsetPathOutput {
    pub paths: Vec<PrimPath>,
}

impl Command for OffsetPath {
    type Params = OffsetPathParams;
    type Output = OffsetPathOutput;
    const ID: &'static str = "art.offset_path";
    const TITLE: &'static str = "Offset Path";
    const DESCRIPTION: &'static str = "Add a copy of each path of a drawing that is larger all around by some points, right below it, painted the same (Object > Path > Offset Path).";

    fn run(
        &self,
        tx: &mut Transaction<'_>,
        p: Self::Params,
    ) -> Result<OffsetPathOutput, CommandError> {
        let limit = p.miter_limit.unwrap_or(4.0);
        finite("the offset", &[p.offset, limit])?;
        let mut open = outermost(&p.objects);
        open.reverse();
        let mut leaves = Vec::new();
        while let Some(art) = open.pop() {
            require_art(tx.stage(), &art)?;
            let view = tx.stage().require_prim(&art)?;
            if view.is_a(&PrimType::ART_PATH) {
                leaves.push(art);
            } else {
                open.extend(query::artwork(tx.stage(), &art).into_iter().rev());
            }
        }
        let offset = Offset {
            amount: p.offset,
            join: match p.joins {
                OffsetJoins::Miter => Join::Miter,
                OffsetJoins::Round => Join::Round,
                OffsetJoins::Bevel => Join::Bevel,
            },
            miter_limit: limit.max(1.0),
            copies: 1.0,
            copy_offset: 1.0,
        };
        let mut prims = p.prims.into_iter();
        let mut paths = Vec::new();
        for leaf in leaves {
            let view = tx.stage().require_prim(&leaf)?;
            let Some(outline) = shape::outline(&view) else {
                continue;
            };
            let own = Placed::of(&view).matrix();
            let (within, above) = home(tx.stage(), &leaf);
            let to = place::in_drawing(tx.stage(), &within);
            // (As far in the drawing, whatever scales it.)
            let wider = offset.apply(&(to * own * place::bez_path(&outline)));
            if area(&wider) <= NOTHING {
                continue;
            }
            let look = look_of(tx.stage(), &leaf)?;
            let new = new_path(&wider, to, Some(&look), false);
            let index = tx
                .stage()
                .children(&within)
                .iter()
                .position(|c| *c == above);
            let prim = prims.next();
            let index = index.map_or(0, |i| i + 1);
            paths.push(add_as(tx, &within, index, new, prim)?);
        }
        if paths.is_empty() {
            return Err(fail("nothing would be left of them"));
        }
        Ok(OffsetPathOutput { paths })
    }
}
