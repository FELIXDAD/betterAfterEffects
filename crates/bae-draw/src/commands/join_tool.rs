//! The join tool: two ends of open paths that a line is drawn over become one anchor: where the
//! paths cross each other what goes beyond that is cut off, where they do not reach each other they
//! go on until they do.

use bae_model::outline::{Anchor, Contour, Outline};
use bae_vector::kurbo::{
    Line, ParamCurve as _, ParamCurveNearest as _, PathSeg, Point, Rect, Shape as _, Vec2,
};
use serde::Deserialize;

use super::paths::{JoinPaths, JoinPathsParams, contours, moved, paths_of};
use super::points::{split, write};
use super::*;

pub struct JoinEnds;

#[derive(Deserialize, JsonSchema)]
pub struct JoinEndsParams {
    /// Paths; of groups and layers those in them.
    pub objects: Vec<PrimPath>,
    /// The line that was drawn over the ends, in the drawing.
    pub line: Vec<[f64; 2]>,
    /// How near to it an end is that it goes over, in points.
    pub reach: f64,
}

/// An end of an open path, in the drawing.
#[derive(Clone, Copy, Debug)]
struct End {
    path: usize,
    last: bool,
    at: Point,
    /// The way the path goes on there, one long.
    way: Vec2,
}

fn end(path: usize, contour: &Contour, last: bool) -> Option<End> {
    let all = pieces(contour);
    let (piece, at) = match last {
        true => (all.last()?, 1.0),
        false => (all.first()?, 0.0),
    };
    let near = if last { 0.99 } else { 0.01 };
    let way = piece.eval(at) - piece.eval(near);
    Some(End {
        path,
        last,
        at: piece.eval(at),
        way: (way.hypot() > 0.0).then(|| way.normalize())?,
    })
}

fn pieces(contour: &Contour) -> Vec<PathSeg> {
    let one = Outline::new(vec![contour.clone()]);
    place::bez_path(&one).segments().collect()
}

/// Where two contours cross that is nearest to `near`: in which piece of each, and where in that.
fn crossing(a: &[PathSeg], b: &[PathSeg], near: Point) -> Option<[(usize, f64); 2]> {
    let mut best: Option<(f64, [(usize, f64); 2])> = None;
    for (i, one) in a.iter().enumerate() {
        for (j, two) in b.iter().enumerate() {
            // (A piece meets itself all along, and the next one where they begin.)
            let same = a.as_ptr() == b.as_ptr() && i.abs_diff(j) < 2;
            if same || !touches(one.bounding_box(), two.bounding_box()) {
                continue;
            }
            const PARTS: usize = 64;
            let parts = if matches!(two, PathSeg::Line(_)) {
                1
            } else {
                PARTS
            };
            for k in 0..parts {
                let at = |k: usize| two.eval(k as f64 / parts as f64);
                for hit in one.intersect_line(Line::new(at(k), at(k + 1))) {
                    let t = hit.segment_t.clamp(0.0, 1.0);
                    let place = one.eval(t);
                    let other = two.nearest(place, 1e-6).t;
                    let far = place.distance(near);
                    if best.is_none_or(|(b, _)| far < b) {
                        best = Some((far, [(i, t), (j, other)]));
                    }
                }
            }
        }
    }
    best.map(|(_, at)| at)
}

fn touches(a: Rect, b: Rect) -> bool {
    a.x0 <= b.x1 && b.x0 <= a.x1 && a.y0 <= b.y1 && b.y0 <= a.y1
}

/// `contour` up to `at` (which piece, and where in it), or from there on.
fn cut(contour: &Contour, (piece, t): (usize, f64), keeps_first: bool) -> Option<Contour> {
    let mut all = split(contour, piece, t)?;
    match keeps_first {
        true => {
            all.anchors.truncate(piece + 2);
            all.anchors.last_mut()?.out = [0.0; 2];
        }
        false => {
            all.anchors.drain(..=piece);
            all.anchors.first_mut()?.into = [0.0; 2];
        }
    }
    (all.anchors.len() > 1).then_some(all)
}

/// Where both go on to until they meet. `None`: they go apart, or meet far away.
fn meeting(a: End, b: End) -> Option<Point> {
    let gap = b.at - a.at;
    let double = a.way.cross(b.way);
    if double.abs() < 1e-3 || gap.hypot() == 0.0 {
        return None;
    }
    let (s, t) = (gap.cross(b.way) / double, gap.cross(a.way) / double);
    let far = gap.hypot() * 4.0;
    (s >= 0.0 && t >= 0.0 && s <= far && t <= far).then(|| a.at + a.way * s)
}

/// Has the path end at `to`: a straight piece is longer then, after a curve there is one more.
fn go_on(contour: &mut Contour, last: bool, to: Point) {
    let count = contour.anchors.len();
    let (end, next) = match last {
        true => (count - 1, count.checked_sub(2)),
        false => (0, (count > 1).then_some(1)),
    };
    let Some(next) = next else { return };
    let (own, other) = (&contour.anchors[end], &contour.anchors[next]);
    let straight = match last {
        true => own.into == [0.0; 2] && other.out == [0.0; 2],
        false => own.out == [0.0; 2] && other.into == [0.0; 2],
    };
    let at = [to.x, to.y];
    if straight {
        contour.anchors[end].at = at;
    } else if place::point(own.at).distance(to) > 1e-6 {
        let index = if last { count } else { 0 };
        contour.anchors.insert(index, Anchor::corner(at));
    }
}

/// How far a point is from a line.
fn far(line: &[Point], at: Point) -> f64 {
    let pieces = line.windows(2).map(|w| Line::new(w[0], w[1]));
    let to_piece = pieces.map(|l| l.nearest(at, 1e-3).distance_sq.sqrt());
    let to_point = line.iter().map(|q| q.distance(at));
    to_piece.chain(to_point).fold(f64::INFINITY, f64::min)
}

/// The open paths among `objects`, each with its contour in the drawing, and the two ends the line
/// goes over. `None`: there are no two.
type Found = Option<(Vec<(PrimPath, Contour)>, [End; 2])>;

fn find(
    stage: &Stage,
    objects: &[PrimPath],
    line: &[Point],
    reach: f64,
) -> Result<Found, CommandError> {
    let mut open = Vec::new();
    for path in paths_of(stage, objects)? {
        if let [contour] = contours(stage, &path)?.as_slice()
            && !contour.closed
            && contour.anchors.len() > 1
        {
            let contour = moved(contour, place::in_drawing(stage, &path));
            open.push((path, contour));
        }
    }
    let all = open.iter().enumerate();
    let ends = all.flat_map(|(i, (_, c))| [end(i, c, false), end(i, c, true)]);
    let mut ends: Vec<(f64, End)> = ends.flatten().map(|e| (far(line, e.at), e)).collect();
    ends.retain(|(far, _)| *far <= reach);
    ends.sort_by(|a, b| a.0.total_cmp(&b.0));
    Ok(match ends.as_slice() {
        [(_, a), (_, b), ..] => Some((open, [*a, *b])),
        _ => None,
    })
}

/// Whether [`JoinEnds`] has something to join there.
pub fn joins(stage: &Stage, objects: &[PrimPath], line: &[[f64; 2]], reach: f64) -> bool {
    let line: Vec<Point> = line.iter().map(|at| place::point(*at)).collect();
    matches!(find(stage, objects, &line, reach), Ok(Some(_)))
}

impl Command for JoinEnds {
    type Params = JoinEndsParams;
    type Output = ArtOutput;
    const ID: &'static str = "art.join_ends";
    const TITLE: &'static str = "Join";
    const DESCRIPTION: &'static str = "Join two ends of open paths of a drawing that a line goes over: what goes beyond where the paths cross is cut off, ends that do not reach each other go on until they meet, or a straight piece is between them. Returns the path.";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<ArtOutput, CommandError> {
        finite("the line", p.line.as_flattened())?;
        finite("the reach", &[p.reach])?;
        let line: Vec<Point> = p.line.iter().map(|at| place::point(*at)).collect();
        let found = find(tx.stage(), &p.objects, &line, p.reach)?;
        let Some((mut open, [a, b])) = found else {
            return Err(fail("the line goes over no two ends of open paths"));
        };
        let middle = a.at.midpoint(b.at);
        let of = |end: End| pieces(&open[end.path].1);
        let (first, second) = (of(a), of(b));
        let crossed = match a.path == b.path {
            true => crossing(&first, &first, middle),
            false => crossing(&first, &second, middle),
        };
        // (Somewhere else they may cross as they like.)
        let near = |at: &[(usize, f64); 2]| {
            let (piece, t) = at[0];
            far(&line, first[piece].eval(t)) <= p.reach * 2.0
        };
        if let Some([x, y]) = crossed.filter(near) {
            if a.path == b.path {
                // (The part between the two places where it meets itself.)
                let (from, to) = if x.0 <= y.0 { (x, y) } else { (y, x) };
                let whole = cut(&open[a.path].1, to, true);
                let whole = whole.and_then(|c| cut(&c, from, false));
                open[a.path].1 = whole.ok_or_else(|| fail("nothing of it would be left"))?;
            } else {
                for (end, at) in [(a, x), (b, y)] {
                    let left = cut(&open[end.path].1, at, end.last);
                    open[end.path].1 = left.ok_or_else(|| fail("nothing of it would be left"))?;
                }
            }
        } else if let Some(at) = meeting(a, b) {
            go_on(&mut open[a.path].1, a.last, at);
            go_on(&mut open[b.path].1, b.last, at);
        }
        for i in [a.path, b.path] {
            let (path, contour) = &open[i];
            let back = place::in_drawing(tx.stage(), path).inverse();
            write(tx, path, vec![moved(contour, back)])?;
        }
        let path = |end: End| open[end.path].0.clone();
        let params = match a.path == b.path {
            true => JoinPathsParams {
                objects: vec![path(a)],
                ends: Vec::new(),
            },
            false => JoinPathsParams {
                objects: Vec::new(),
                ends: vec![(path(a), a.last), (path(b), b.last)],
            },
        };
        JoinPaths.run(tx, params)
    }
}
