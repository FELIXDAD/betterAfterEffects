//! Live paint groups: every area that the lines in it enclose has a paint of its own, wherever the
//! lines go. The paths are in the group as in any other; what an area is painted with is a prim in
//! its folder [`FACES`], with a point that lies in it.

use bae_model::{PrimPath, PrimType, PrimView, Stage, Value};
use bae_vector::content::MergeMode;
use bae_vector::kurbo::{
    Affine, BezPath, Cap, Join, Line, ParamCurve as _, ParamCurveNearest as _, PathEl, PathSeg,
    Point, Rect, Shape as _, Stroke,
};
use bae_vector::{Offset, operators};

use crate::commands::{NOTHING, area, merged, parts};
use crate::{place, query, shape};

/// The folder of what the areas are painted with, the last one counts where two are in one area.
pub const FACES: &str = "faces";
/// A point in the area, in the coordinates of what is in the group.
pub const AT: &str = "face:at";
const GAP: &str = "live_paint:gap";

/// How wide the lines are that cut the plane into areas, in points: each area is made larger by half
/// of that again.
const HAIR: f64 = 0.01;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LivePaint {
    /// Ends of lines that are no farther from another line than this close an area, too; 0: none.
    pub gap: f64,
}

impl LivePaint {
    /// `None`: it is another group, or one of an .ai file that is only shown.
    pub fn of(group: &PrimView<'_>) -> Option<Self> {
        let kind = group.value("live:kind").and_then(Value::as_str);
        let gap = group.value(GAP).and_then(Value::as_f64)?;
        (kind == Some("live_paint")).then_some(LivePaint { gap })
    }
}

/// The outlines of the paths in `group`, in the coordinates of what is in it.
fn lines(stage: &Stage, group: &PrimPath) -> Vec<BezPath> {
    let mut out = Vec::new();
    let to = place::in_drawing(stage, group).inverse();
    let mut open = query::artwork(stage, group);
    while let Some(art) = open.pop() {
        open.extend(query::artwork(stage, &art));
        let view = stage.prim(&art).filter(|v| v.is_a(&PrimType::ART_PATH));
        let outline = view.as_ref().and_then(shape::outline);
        if let Some(outline) = outline {
            out.push(to * place::in_drawing(stage, &art) * place::bez_path(&outline));
        }
    }
    out
}

/// The ends of the open ones among `lines`: of which contour, and where.
fn ends(contours: &[Vec<PathSeg>]) -> Vec<(usize, Point)> {
    let mut out = Vec::new();
    for (i, contour) in contours.iter().enumerate() {
        let (Some(first), Some(last)) = (contour.first(), contour.last()) else {
            continue;
        };
        let (from, to) = (first.eval(0.0), last.eval(1.0));
        if from.distance(to) > 1e-6 {
            out.extend([(i, from), (i, to)]);
        }
    }
    out
}

fn contours(lines: &[BezPath]) -> Vec<Vec<PathSeg>> {
    let mut out: Vec<BezPath> = Vec::new();
    for el in lines.iter().flat_map(|line| line.elements()) {
        if matches!(el, PathEl::MoveTo(_)) {
            out.push(BezPath::new());
        }
        if let Some(last) = out.last_mut() {
            last.push(*el);
        }
    }
    out.iter().map(|c| c.segments().collect()).collect()
}

/// What closes the gaps between `lines` that are no wider than `gap`: from each end of a line to
/// the nearest place of another one, or to its own other end.
fn bridges(lines: &[BezPath], gap: f64) -> Vec<Line> {
    if gap <= 0.0 {
        return Vec::new();
    }
    let contours = contours(lines);
    let ends = ends(&contours);
    let mut out = Vec::new();
    for (own, end) in &ends {
        let mut best: Option<(f64, Point)> = None;
        let mut take = |at: Point| {
            let far = at.distance(*end);
            if far <= gap && best.is_none_or(|(b, _)| far < b) {
                best = Some((far, at));
            }
        };
        let others = ends.iter().filter(|(_, at)| at != end);
        others.for_each(|(_, at)| take(*at));
        let others = contours.iter().enumerate().filter(|(i, _)| i != own);
        for segment in others.flat_map(|(_, contour)| contour) {
            take(segment.eval(segment.nearest(*end, 1e-3).t));
        }
        // (An end that lies on another line has none.)
        let gap = best.filter(|(far, _)| *far > HAIR / 2.0);
        out.extend(gap.map(|(_, at)| Line::new(*end, at)));
    }
    out
}

/// The gaps of `group` that are closed, in the drawing.
pub fn gaps(stage: &Stage, group: &PrimPath) -> Vec<[Point; 2]> {
    let live = stage.prim(group).and_then(|v| LivePaint::of(&v));
    let Some(live) = live else { return Vec::new() };
    let to = place::in_drawing(stage, group);
    let all = bridges(&lines(stage, group), live.gap).into_iter();
    all.map(|l| [to * l.p0, to * l.p1]).collect()
}

/// The areas that the lines in `group` enclose, in the coordinates of what is in it.
pub fn faces(stage: &Stage, group: &PrimPath) -> Vec<BezPath> {
    let live = stage.prim(group).and_then(|v| LivePaint::of(&v));
    enclosed(&lines(stage, group), live.map_or(0.0, |l| l.gap))
}

/// The areas that `lines` enclose.
pub fn enclosed(lines: &[BezPath], gap: f64) -> Vec<BezPath> {
    let boxes = lines.iter().map(|l| l.bounding_box());
    let Some(around) = boxes.reduce(|a, b| a.union(b)) else {
        return Vec::new();
    };
    let pen = Stroke::new(HAIR)
        .with_join(Join::Miter)
        .with_caps(Cap::Square);
    let cut = |path: &BezPath| {
        let pen = bae_vector::kurbo::stroke(path.iter(), &pen, &Default::default(), HAIR / 10.0);
        operators::uncrossed(&pen, false).unwrap_or(pen)
    };
    let mut cuts: Vec<BezPath> = lines.iter().map(&cut).collect();
    let bridge = |line: &Line| {
        let mut path = BezPath::new();
        path.move_to(line.p0);
        path.line_to(line.p1);
        cut(&path)
    };
    cuts.extend(bridges(lines, gap).iter().map(bridge));
    let sheet = around.inflate(10.0, 10.0).to_path(0.1);
    let left = merged(
        &sheet,
        &operators::merge(&cuts, MergeMode::Add),
        MergeMode::Subtract,
    );
    let outside = |face: &BezPath| face.bounding_box().width() > around.width() + 10.0;
    let mut all = parts(&left);
    all.retain(|face| !outside(face) && area(face) > NOTHING.max(HAIR));
    // As large as they are without the hair.
    let larger = Offset {
        amount: HAIR / 2.0,
        join: Join::Miter,
        miter_limit: 4.0,
        copies: 1.0,
        copy_offset: 1.0,
    };
    all.iter().map(|face| larger.apply(face)).collect()
}

/// A point well within an area: the middle of the widest place on a few lines across it.
pub fn within(face: &BezPath) -> Option<Point> {
    const ACROSS: usize = 9;
    let around: Rect = face.bounding_box();
    let mut best: Option<(f64, Point)> = None;
    for i in 0..ACROSS {
        let y = around.y0 + around.height() * (i as f64 + 0.5) / ACROSS as f64;
        let line = Line::new((around.x0 - 1.0, y), (around.x1 + 1.0, y));
        let hits = face.segments().flat_map(|s| s.intersect_line(line));
        let mut at: Vec<f64> = hits.map(|hit| line.eval(hit.line_t).x).collect();
        at.sort_by(f64::total_cmp);
        for pair in at.windows(2) {
            let middle = Point::new((pair[0] + pair[1]) / 2.0, y);
            let wide = pair[1] - pair[0];
            if best.is_none_or(|(b, _)| wide > b) && face.winding(middle) != 0 {
                best = Some((wide, middle));
            }
        }
    }
    best.map(|(_, at)| at)
}

/// What the areas of `group` are painted with, and where each is.
pub fn paints(stage: &Stage, group: &PrimPath) -> Vec<(PrimPath, Point)> {
    let Ok(folder) = group.child(FACES) else {
        return Vec::new();
    };
    let one = |path: PrimPath| match stage.prim(&path)?.value(AT)? {
        Value::Vec2(at) => Some((path, place::point(*at))),
        _ => None,
    };
    stage
        .children(&folder)
        .into_iter()
        .filter_map(one)
        .collect()
}

/// The areas of `group` that are painted, each with what it is painted with.
pub fn painted(stage: &Stage, group: &PrimPath) -> Vec<(BezPath, PrimPath)> {
    let paints = paints(stage, group);
    if paints.is_empty() {
        return Vec::new();
    }
    let own = |face: BezPath| {
        let mut last = paints.iter().rev();
        let paint = last.find(|(_, at)| face.winding(*at) != 0)?;
        Some((face, paint.0.clone()))
    };
    faces(stage, group).into_iter().filter_map(own).collect()
}

/// The area of `group` at `at` of the drawing, in the drawing.
pub fn face_at(stage: &Stage, group: &PrimPath, at: Point) -> Option<BezPath> {
    let to: Affine = place::in_drawing(stage, group);
    let own = to.inverse() * at;
    let mut all = faces(stage, group).into_iter();
    all.find(|face| face.winding(own) != 0)
        .map(|face| to * face)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(points: &[(f64, f64)]) -> BezPath {
        let mut path = BezPath::new();
        path.move_to(points[0]);
        points[1..].iter().for_each(|p| path.line_to(*p));
        path
    }

    fn areas(lines: &[BezPath], gap: f64) -> Vec<f64> {
        let mut all: Vec<f64> = enclosed(lines, gap).iter().map(area).collect();
        all.sort_by(f64::total_cmp);
        all.iter().map(|a| (a * 10.0).round() / 10.0).collect()
    }

    #[test]
    fn lines_enclose_areas() {
        let square = Rect::new(0.0, 0.0, 100.0, 100.0).to_path(0.1);
        assert_eq!(areas(std::slice::from_ref(&square), 0.0), [10_000.0]);
        // A line across it, and one that ends in it.
        let across = line(&[(30.0, -20.0), (30.0, 120.0)]);
        let short = line(&[(60.0, -20.0), (60.0, 50.0)]);
        let all = [square, across, short];
        assert_eq!(areas(&all, 0.0), [3000.0, 7000.0]);
        // Four lines around a cell; none of them encloses anything itself.
        let four = [
            line(&[(0.0, 20.0), (100.0, 20.0)]),
            line(&[(0.0, 60.0), (100.0, 60.0)]),
            line(&[(20.0, 0.0), (20.0, 100.0)]),
            line(&[(70.0, 0.0), (70.0, 100.0)]),
        ];
        assert_eq!(areas(&four, 0.0), [2000.0]);
        // One that lies in another: the other one has a hole.
        let rings = [
            Rect::new(0.0, 0.0, 100.0, 100.0).to_path(0.1),
            Rect::new(40.0, 40.0, 60.0, 60.0).to_path(0.1),
        ];
        assert_eq!(areas(&rings, 0.0), [400.0, 9600.0]);
    }

    #[test]
    fn gaps_are_closed_that_are_no_wider_than_is_said() {
        let open = [line(&[
            (0.0, 0.0),
            (100.0, 0.0),
            (100.0, 100.0),
            (0.0, 100.0),
            (0.0, 4.0),
        ])];
        assert!(areas(&open, 0.0).is_empty() && areas(&open, 3.0).is_empty());
        assert_eq!(areas(&open, 5.0), [10_000.0]);
        // To the middle of another line.
        let square = Rect::new(0.0, 0.0, 100.0, 100.0).to_path(0.1);
        let both = [square, line(&[(50.0, 2.0), (50.0, 98.0)])];
        assert_eq!(areas(&both, 1.0), [10_000.0]);
        assert_eq!(areas(&both, 3.0), [5000.0, 5000.0]);
    }

    #[test]
    fn a_point_is_well_within() {
        let mut ring = Rect::new(0.0, 0.0, 100.0, 100.0).to_path(0.1);
        ring.extend(
            Rect::new(10.0, 10.0, 90.0, 90.0)
                .to_path(0.1)
                .reverse_subpaths(),
        );
        let at = within(&ring).unwrap();
        assert!(ring.winding(at) != 0 && at.x > 1.0 && at.y > 1.0, "{at:?}");
    }
}
