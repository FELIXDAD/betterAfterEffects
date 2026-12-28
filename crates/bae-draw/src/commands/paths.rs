//! Object ▸ Path: paths are joined, turned round, get an anchor between each two of theirs or have
//! some in a row. As measured in Illustrator 30.4.

use super::art::{copies, delete};
use super::order::{self, To, in_order};
use super::points::write;
use super::*;
use crate::{place, query, shape};
use bae_model::outline::{Anchor, Contour, Outline};
use bae_vector::kurbo::{Affine, CubicBez, ParamCurve as _, Point, Shape as _};
use serde::Deserialize;

/// Two ends are one place that are not further apart, in points.
const MEET: f64 = 1e-3;

/// The paths in `objects`, of groups and layers all in them, topmost first, each once.
pub(super) fn paths_of(stage: &Stage, objects: &[PrimPath]) -> Result<Vec<PrimPath>, CommandError> {
    let mut out = Vec::new();
    let mut open = objects.to_vec();
    while let Some(art) = open.pop() {
        require_art(stage, &art)?;
        let view = stage.require_prim(&art)?;
        if view.is_a(&PrimType::ART_PATH) {
            out.push(art);
        } else if view.is_a(&PrimType::ART_GROUP) || view.is_a(&PrimType::ART_LAYER) {
            open.extend(query::artwork(stage, &art));
        }
    }
    out.sort_unstable();
    out.dedup();
    Ok(in_order(stage, out))
}

pub(super) fn contours(stage: &Stage, path: &PrimPath) -> Result<Vec<Contour>, CommandError> {
    let view = stage.require_prim(path)?;
    Ok(shape::outline(&view).unwrap_or_default().contours)
}

fn place_of(anchor: &Anchor) -> Point {
    Point::new(anchor.at[0], anchor.at[1])
}

/// The other way round.
fn turned(contour: &Contour) -> Contour {
    let turn = |a: &Anchor| Anchor {
        into: a.out,
        out: a.into,
        ..*a
    };
    let mut anchors: Vec<Anchor> = contour.anchors.iter().rev().map(turn).collect();
    // (A closed one still begins where it did.)
    if contour.closed && !anchors.is_empty() {
        anchors.rotate_right(1);
    }
    Contour {
        closed: contour.closed,
        anchors,
    }
}

/// `to` does it to all of it.
pub(super) fn moved(contour: &Contour, to: Affine) -> Contour {
    let [a, b, c, d, ..] = to.as_coeffs();
    let way = |[x, y]: [f64; 2]| [a * x + c * y, b * x + d * y];
    let one = |anchor: &Anchor| {
        let at = to * place_of(anchor);
        Anchor {
            at: [at.x, at.y],
            into: way(anchor.into),
            out: way(anchor.out),
            ..*anchor
        }
    };
    Contour {
        closed: contour.closed,
        anchors: contour.anchors.iter().map(one).collect(),
    }
}

/// The last anchor of `first` and the first one of `then` become one, if they are in one place;
/// else a straight piece goes from one to the other: what their handles there were is gone.
fn join(mut first: Vec<Anchor>, mut then: Vec<Anchor>) -> Vec<Anchor> {
    if let (Some(a), Some(b)) = (first.last_mut(), then.first_mut()) {
        if place_of(a).distance(place_of(b)) <= MEET {
            a.out = b.out;
            a.smooth = false;
            then.remove(0);
        } else {
            (a.out, a.smooth) = ([0.0; 2], false);
            (b.into, b.smooth) = ([0.0; 2], false);
        }
    }
    first.append(&mut then);
    first
}

/// An open path of one contour: which it is, and its anchors in the drawing.
struct Piece {
    path: PrimPath,
    contour: Contour,
}

impl Piece {
    fn end(&self, last: bool) -> Point {
        let anchors = &self.contour.anchors;
        let end = if last {
            anchors.last()
        } else {
            anchors.first()
        };
        end.map_or(Point::ZERO, place_of)
    }
}

pub struct JoinPaths;

#[derive(Deserialize, JsonSchema)]
pub struct JoinPathsParams {
    /// Paths; of groups and layers those in them. Closed ones stay as they are.
    pub objects: Vec<PrimPath>,
    /// Only these two ends, `true`: where the path ends, `false`: where it begins.
    #[serde(default)]
    pub ends: Vec<(PrimPath, bool)>,
}

impl Command for JoinPaths {
    type Params = JoinPathsParams;
    type Output = ArtOutput;
    const ID: &'static str = "art.join";
    const TITLE: &'static str = "Join";
    const DESCRIPTION: &'static str = "Join open paths of a drawing where their ends are nearest, until they are one, which is what the topmost of them is; one path alone is closed. Ends in one place become one anchor, others get a straight piece between them. Returns the path.";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<ArtOutput, CommandError> {
        let chosen: Vec<PrimPath> = match p.ends.is_empty() {
            true => p.objects,
            false => p.ends.iter().map(|(path, _)| path.clone()).collect(),
        };
        if !p.ends.is_empty() && p.ends.len() != 2 {
            return Err(fail("two ends are joined"));
        }
        let mut pieces = Vec::new();
        for path in paths_of(tx.stage(), &chosen)? {
            let all = contours(tx.stage(), &path)?;
            if let [contour] = all.as_slice()
                && !contour.closed
                && contour.anchors.len() > 1
            {
                let contour = moved(contour, place::in_drawing(tx.stage(), &path));
                pieces.push(Piece { path, contour });
            }
        }
        if pieces.is_empty() {
            return Err(fail("there is no open path"));
        }
        let mut gone = Vec::new();
        while pieces.len() > 1 {
            // Those that are nearest, of the topmost ones if there are several.
            let mut nearest: Option<(f64, [(usize, bool); 2])> = None;
            for (i, a) in pieces.iter().enumerate() {
                for (j, b) in pieces.iter().enumerate().skip(i + 1) {
                    for (x, y) in [(true, false), (true, true), (false, false), (false, true)] {
                        let is = |piece: &Piece, last: bool| {
                            p.ends.is_empty() || p.ends.contains(&(piece.path.clone(), last))
                        };
                        let far = a.end(x).distance(b.end(y));
                        if is(a, x) && is(b, y) && nearest.is_none_or(|(near, _)| far < near) {
                            nearest = Some((far, [(i, x), (j, y)]));
                        }
                    }
                }
            }
            let Some((_, [(i, x), (j, y)])) = nearest else {
                return Err(fail("these are not two ends of open paths"));
            };
            let below = pieces.remove(j);
            // The upper one comes first, and ends where they meet.
            let first = &mut pieces[i];
            if !x {
                first.contour = turned(&first.contour);
            }
            let then = match y {
                true => turned(&below.contour),
                false => below.contour,
            };
            let anchors = std::mem::take(&mut first.contour.anchors);
            first.contour.anchors = join(anchors, then.anchors);
            gone.push(below.path);
        }
        let one = pieces.remove(0);
        let mut contour = one.contour;
        if gone.is_empty() {
            let mut anchors = std::mem::take(&mut contour.anchors);
            let meets = anchors.len() > 2
                && anchors
                    .first()
                    .zip(anchors.last())
                    .is_some_and(|(a, b)| place_of(a).distance(place_of(b)) <= MEET);
            if meets {
                let last = anchors.pop();
                if let (Some(first), Some(last)) = (anchors.first_mut(), last) {
                    first.into = last.into;
                }
            } else if let [first, .., last] = anchors.as_mut_slice() {
                (first.into, last.out) = ([0.0; 2], [0.0; 2]);
            }
            contour = Contour {
                closed: true,
                anchors,
            };
        }
        let back = place::in_drawing(tx.stage(), &one.path).inverse();
        write(tx, &one.path, vec![moved(&contour, back)])?;
        gone.iter().try_for_each(|path| remove(tx, path))?;
        Ok(ArtOutput {
            paths: vec![one.path],
        })
    }
}

pub struct AddAnchors;

#[derive(Deserialize, JsonSchema)]
pub struct PathsParams {
    /// Paths; of groups and layers those in them.
    pub objects: Vec<PrimPath>,
}

/// Writes other contours to each of the paths.
fn each(
    tx: &mut Transaction<'_>,
    objects: &[PrimPath],
    to: impl Fn(&Contour) -> Contour,
) -> Result<ArtOutput, CommandError> {
    let paths = paths_of(tx.stage(), objects)?;
    for path in &paths {
        let was = contours(tx.stage(), path)?;
        let now: Vec<Contour> = was.iter().map(&to).collect();
        if now != was {
            write(tx, path, now)?;
        }
    }
    Ok(ArtOutput { paths })
}

/// Another anchor in the middle of each piece (where its parameter is a half), which keeps its
/// shape.
fn with_more(contour: &Contour) -> Contour {
    let all = &contour.anchors;
    let count = all.len();
    let pieces = if contour.closed {
        count
    } else {
        count.saturating_sub(1)
    };
    let mut anchors = all.clone();
    let mut out = Vec::with_capacity(2 * count);
    let mut new = Vec::with_capacity(pieces);
    for a in 0..pieces {
        let b = (a + 1) % count;
        let (from, to) = (&all[a], &all[b]);
        let by = |p: [f64; 2], v: [f64; 2]| Point::new(p[0] + v[0], p[1] + v[1]);
        let piece = CubicBez::new(
            by(from.at, [0.0; 2]),
            by(from.at, from.out),
            by(to.at, to.into),
            by(to.at, [0.0; 2]),
        );
        let middle = if from.out == [0.0; 2] && to.into == [0.0; 2] {
            // (A straight one has no handles, and gets none.)
            let at = piece.p0.midpoint(piece.p3);
            Anchor {
                smooth: true,
                ..Anchor::corner([at.x, at.y])
            }
        } else {
            let [one, two] = [piece.subsegment(0.0..0.5), piece.subsegment(0.5..1.0)];
            let way = |to: Point, from: Point| [to.x - from.x, to.y - from.y];
            anchors[a].out = way(one.p1, one.p0);
            anchors[b].into = way(two.p2, two.p3);
            Anchor {
                into: way(one.p2, one.p3),
                out: way(two.p1, two.p0),
                smooth: true,
                ..Anchor::corner([one.p3.x, one.p3.y])
            }
        };
        new.push(middle);
    }
    let mut new = new.into_iter();
    for anchor in anchors {
        out.push(anchor);
        out.extend(new.next());
    }
    Contour {
        closed: contour.closed,
        anchors: out,
    }
}

impl Command for AddAnchors {
    type Params = PathsParams;
    type Output = ArtOutput;
    const ID: &'static str = "art.add_anchors";
    const TITLE: &'static str = "Add Anchor Points";
    const DESCRIPTION: &'static str = "Give paths of a drawing one more anchor in the middle of each of their pieces; they look the same.";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<ArtOutput, CommandError> {
        each(tx, &p.objects, with_more)
    }
}

pub struct ReversePaths;

impl Command for ReversePaths {
    type Params = PathsParams;
    type Output = ArtOutput;
    const ID: &'static str = "art.reverse";
    const TITLE: &'static str = "Reverse Path Direction";
    const DESCRIPTION: &'static str = "Have paths of a drawing go the other way round; a closed one still begins at the same anchor.";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<ArtOutput, CommandError> {
        each(tx, &p.objects, turned)
    }
}

/// The axis anchors come together on.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum AverageAxis {
    /// Equally high.
    Horizontal,
    /// One below the other.
    Vertical,
    #[default]
    Both,
}

pub struct AveragePoints;

#[derive(Deserialize, JsonSchema)]
pub struct AveragePointsParams {
    /// All anchors of these paths; of groups and layers those in them.
    #[serde(default)]
    pub objects: Vec<PrimPath>,
    /// Or some: `[contour, anchor]` each (`pieces` do not count).
    #[serde(default)]
    pub points: Vec<PointsOf>,
    #[serde(default)]
    pub axis: AverageAxis,
}

impl Command for AveragePoints {
    type Params = AveragePointsParams;
    type Output = ArtOutput;
    const ID: &'static str = "art.average";
    const TITLE: &'static str = "Average";
    const DESCRIPTION: &'static str = "Move anchors of a drawing to the middle of all of them, or only across or down, so that they are in a row. Their handles go with them.";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<ArtOutput, CommandError> {
        let mut all: Vec<(PrimPath, Vec<Contour>, Vec<[usize; 2]>)> = Vec::new();
        for path in paths_of(tx.stage(), &p.objects)? {
            let contours = contours(tx.stage(), &path)?;
            let of = contours.iter().enumerate();
            let anchors = of.flat_map(|(c, one)| (0..one.anchors.len()).map(move |a| [c, a]));
            let anchors = anchors.collect();
            all.push((path, contours, anchors));
        }
        for of in p.points {
            require_art(tx.stage(), &of.path)?;
            let contours = contours(tx.stage(), &of.path)?;
            super::points::check(&contours, &of)?;
            all.push((of.path, contours, of.anchors));
        }
        let mut sum = Point::ZERO.to_vec2();
        let mut count = 0;
        for (path, contours, anchors) in &all {
            let to = place::in_drawing(tx.stage(), path);
            for [c, a] in anchors {
                sum += (to * place_of(&contours[*c].anchors[*a])).to_vec2();
                count += 1;
            }
        }
        if count < 2 {
            return Err(fail("there are not two anchors"));
        }
        let middle = sum / f64::from(count);
        let mut paths = Vec::new();
        for (path, mut contours, anchors) in all {
            let to = place::in_drawing(tx.stage(), &path);
            for [c, a] in anchors {
                let anchor = &mut contours[c].anchors[a];
                let mut at = to * place_of(anchor);
                if p.axis != AverageAxis::Horizontal {
                    at.x = middle.x;
                }
                if p.axis != AverageAxis::Vertical {
                    at.y = middle.y;
                }
                let at = to.inverse() * at;
                anchor.at = [at.x, at.y];
            }
            write(tx, &path, contours)?;
            paths.push(path);
        }
        Ok(ArtOutput { paths })
    }
}

pub struct RemoveAnchors;

#[derive(Deserialize, JsonSchema)]
pub struct RemoveAnchorsParams {
    /// `[contour, anchor]` each (`pieces` do not count).
    pub points: Vec<PointsOf>,
}

impl Command for RemoveAnchors {
    type Params = RemoveAnchorsParams;
    type Output = ArtOutput;
    const ID: &'static str = "art.remove_anchors";
    const TITLE: &'static str = "Remove Anchor Points";
    const DESCRIPTION: &'static str = "Take anchors out of paths of a drawing without cutting these: the ones beside them are joined, with the handles they have. Of a closed path of which two are left comes an open one. Returns the paths that are left.";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<ArtOutput, CommandError> {
        let mut paths = Vec::new();
        for of in p.points {
            require_art(tx.stage(), &of.path)?;
            let mut contours = contours(tx.stage(), &of.path)?;
            super::points::check(&contours, &of)?;
            for (c, contour) in contours.iter_mut().enumerate() {
                let mut a = 0;
                contour.anchors.retain(|_| {
                    a += 1;
                    !of.anchors.contains(&[c, a - 1])
                });
                contour.closed &= contour.anchors.len() > 2;
            }
            contours.retain(|c| !c.anchors.is_empty());
            if contours.is_empty() {
                delete(tx, &of.path)?;
                continue;
            }
            write(tx, &of.path, contours)?;
            paths.push(of.path);
        }
        Ok(ArtOutput { paths })
    }
}

pub struct MakeCompound;

/// The area in it: more than nothing one way round, less the other.
fn turns(contour: &Contour) -> f64 {
    place::bez_path(&Outline::new(vec![contour.clone()])).area()
}

impl Command for MakeCompound {
    type Params = PathsParams;
    type Output = ArtOutput;
    const ID: &'static str = "art.make_compound";
    const TITLE: &'static str = "Make Compound Path";
    const DESCRIPTION: &'static str = "Make one compound path of several paths of a drawing: it is painted as the lowest, is where the topmost was, and where the others are over the lowest there are holes. Returns the path.";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<ArtOutput, CommandError> {
        let paths = paths_of(tx.stage(), &p.objects)?;
        let [top, .., low] = paths.as_slice() else {
            return Err(fail("it needs two paths at least"));
        };
        let (top, low) = (top.clone(), low.clone());
        let back = place::in_drawing(tx.stage(), &low).inverse();
        let mut all: Vec<Contour> = Vec::new();
        for path in paths.iter().rev() {
            let to = back * place::in_drawing(tx.stage(), path);
            for contour in contours(tx.stage(), path)? {
                let mut contour = moved(&contour, to);
                // (Everything over the lowest goes the other way round.)
                let first = all.first().map_or(0.0, turns);
                if *path != low && first * turns(&contour) > 0.0 {
                    contour.anchors = turned(&Contour {
                        closed: false,
                        ..contour
                    })
                    .anchors;
                }
                all.push(contour);
            }
        }
        write(tx, &low, all)?;
        let out = order::ReorderArt.run(
            tx,
            order::ReorderArtParams {
                objects: vec![low.clone()],
                to: To::Above(top),
                copy: false,
                prims: Vec::new(),
            },
        )?;
        let one = out.paths.first().cloned().unwrap_or(low);
        for path in paths.iter().filter(|path| path.name() != one.name()) {
            remove(tx, path)?;
        }
        Ok(ArtOutput { paths: vec![one] })
    }
}

/// Deletes a path, and the group around it if there is nothing else in it.
fn remove(tx: &mut Transaction<'_>, path: &PrimPath) -> Result<(), CommandError> {
    let parent = path.parent();
    delete(tx, path)?;
    if let Some(group) = parent
        && tx.stage().require_prim(&group)?.is_a(&PrimType::ART_GROUP)
        && query::artwork(tx.stage(), &group).is_empty()
    {
        delete(tx, &group)?;
    }
    Ok(())
}

pub struct ReleaseCompound;

impl Command for ReleaseCompound {
    type Params = PathsParams;
    type Output = ArtOutput;
    const ID: &'static str = "art.release_compound";
    const TITLE: &'static str = "Release Compound Path";
    const DESCRIPTION: &'static str = "Make a path of its own of each part of compound paths of a drawing, all painted as these were. Returns all of them, topmost first.";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<ArtOutput, CommandError> {
        let mut paths = Vec::new();
        for path in paths_of(tx.stage(), &p.objects)? {
            let mut parts = contours(tx.stage(), &path)?;
            if parts.len() < 2 {
                continue;
            }
            let first = parts.remove(0);
            // (Each goes right above the path: the topmost before the others.)
            for part in parts.into_iter().rev() {
                let names = vec![new_name("path")];
                let new = copies(tx, std::slice::from_ref(&path), names)?.remove(0);
                write(tx, &new, vec![part])?;
                paths.push(new);
            }
            write(tx, &path, vec![first])?;
            paths.push(path);
        }
        Ok(ArtOutput { paths })
    }
}
