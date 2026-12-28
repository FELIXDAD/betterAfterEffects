//! Object ▸ Envelope Distort: artwork bent into a shape, by one of the fifteen warps or into the
//! outline of another object.
//!
//! What is bent goes by the box around all that is seen of it. Strokes and letters are bent as the
//! areas they cover (Distort Appearance); gradients stay where they are.

use bae_model::{PrimPath, PrimView, Stage, Value};
use bae_vector::kurbo::{
    BezPath, ParamCurve as _, ParamCurveArclen as _, ParamCurveDeriv as _, PathEl, PathSeg, Point,
    Shape as _, Vec2,
};
use bae_vector::scene::DrawItem;

use crate::effects::{WARPS, Warp, bent, reshape, warped};
use crate::query;
use crate::scene::{bounds, filled};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Envelope {
    Warp(Warp),
    /// Into the outline of the object in it that says so (`envelope`).
    Shape,
}

/// What `envelope:style` calls the warps.
pub fn style_name(style: usize) -> String {
    let name = WARPS[style.clamp(1, WARPS.len()) - 1];
    name.to_lowercase().replace(' ', "_")
}

impl Envelope {
    /// `None`: it is not one, or it was in an .ai file and is there only as it looks.
    pub fn of(group: &PrimView<'_>) -> Option<Self> {
        let named = |attr: &str| group.value(attr).and_then(Value::as_str);
        if named("live:kind") != Some("envelope") {
            return None;
        }
        let part = |attr: &str, or: f64| {
            let value = group.value(attr).and_then(Value::as_f64);
            value.unwrap_or(or).clamp(-100.0, 100.0) / 100.0
        };
        match named("envelope:kind")? {
            "shape" => Some(Envelope::Shape),
            "warp" => {
                let style = named("envelope:style").unwrap_or("arc");
                let style = (1..=WARPS.len()).find(|i| style_name(*i) == style);
                Some(Envelope::Warp(Warp {
                    style: style.unwrap_or(1),
                    bend: part("envelope:bend", 50.0),
                    horizontal: part("envelope:horizontal", 0.0),
                    vertical: part("envelope:vertical", 0.0),
                    turned: named("envelope:axis") == Some("vertical"),
                }))
            }
            _ => None,
        }
    }
}

/// What is in the envelope `group`: the object the others are bent into, and these, topmost first.
pub fn parts(stage: &Stage, group: &PrimPath) -> (Option<PrimPath>, Vec<PrimPath>) {
    let is_shape = |object: &PrimPath| {
        let view = stage.prim(object);
        view.is_some_and(|v| v.value("envelope") == Some(&Value::Bool(true)))
    };
    let (shapes, others): (Vec<PrimPath>, Vec<PrimPath>) =
        query::artwork(stage, group).into_iter().partition(is_shape);
    (shapes.into_iter().next(), others)
}

/// `items` in the envelope; `shape`: the outline they are bent into.
pub fn distorted(
    envelope: &Envelope,
    items: Vec<DrawItem>,
    shape: Option<&BezPath>,
) -> Vec<DrawItem> {
    let mut items = filled(&items);
    let Some(area) = bounds(&items) else {
        return items;
    };
    match envelope {
        Envelope::Warp(warp) => {
            let change = |path: &BezPath| warped(path, warp, area);
            items.iter_mut().for_each(|item| reshape(item, &change));
        }
        Envelope::Shape => {
            if let Some(sides) = shape.and_then(Sides::of) {
                let change = |path: &BezPath| bent(path, area, &|u, v| sides.at(u, v));
                items.iter_mut().for_each(|item| reshape(item, &change));
            }
        }
    }
    items
}

/// One side of an outline, from 0 to 1.
struct Side {
    /// Where each piece of it begins.
    from: Vec<f64>,
    /// None: it is all in one place, the top of a triangle.
    pieces: Vec<PathSeg>,
    place: Point,
}

impl Side {
    fn new(pieces: Vec<PathSeg>, place: Point) -> Self {
        let long: Vec<f64> = pieces.iter().map(|p| p.arclen(1e-3)).collect();
        let all: f64 = long.iter().sum();
        let mut far = 0.0;
        let mut from = Vec::with_capacity(pieces.len());
        for one in &long {
            from.push(if all > 0.0 { far / all } else { 0.0 });
            far += one;
        }
        Side {
            from,
            pieces,
            place,
        }
    }

    /// Where it is there, and how fast it goes.
    fn at(&self, t: f64) -> (Point, Vec2) {
        if self.pieces.is_empty() {
            return (self.place, Vec2::ZERO);
        }
        let i = self.from.partition_point(|from| *from <= t).max(1) - 1;
        let from = self.from[i];
        let to = self.from.get(i + 1).copied().unwrap_or(1.0);
        let part = if to > from {
            (t - from) / (to - from)
        } else {
            0.0
        };
        let piece = self.pieces[i];
        let way = piece.to_cubic();
        // (Straight ones go evenly.)
        let (at, way) = match piece {
            PathSeg::Line(l) => (l.eval(part), l.p1 - l.p0),
            _ => (way.eval(part), way.deriv().eval(part).to_vec2()),
        };
        (at, way / (to - from).max(1e-9))
    }
}

/// The four sides of an outline: along the top and the bottom from the left, along the left and the
/// right from the top.
struct Sides {
    top: Side,
    bottom: Side,
    left: Side,
    right: Side,
}

impl Sides {
    /// `None`: it covers nothing.
    fn of(path: &BezPath) -> Option<Self> {
        // The largest of its contours, from the left top corner on, clockwise.
        let contours = path
            .subpaths()
            .map(|c| c.iter().copied().collect::<BezPath>());
        let mut contour = contours.max_by(|a, b| a.area().abs().total_cmp(&b.area().abs()))?;
        let area = contour.bounding_box();
        if area.width() < 1e-6 || area.height() < 1e-6 {
            return None;
        }
        if !matches!(contour.elements().last(), Some(PathEl::ClosePath)) {
            contour.close_path();
        }
        if contour.area() < 0.0 {
            contour = contour.reverse_subpaths();
        }
        let mut pieces: Vec<PathSeg> = contour.segments().collect();
        // A corner is where it goes farthest that way, as it would in a square; a piece that has it
        // in its middle is parted there.
        let wide = Vec2::new(1.0 / area.width(), 1.0 / area.height());
        for (x, y) in [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)] {
            let far = |p: Point| p.x * wide.x * x + p.y * wide.y * y;
            let (i, t) = farthest(&pieces, &far)?;
            if t > 1e-6 && t < 1.0 - 1e-6 {
                let piece = pieces[i];
                let halves = [piece.subsegment(0.0..t), piece.subsegment(t..1.0)];
                pieces.splice(i..=i, halves);
            }
            // (It begins with the first of them.)
            if (x, y) == (-1.0, -1.0) {
                let first = i + usize::from(t > 1e-6);
                let count = pieces.len();
                pieces.rotate_left(first % count);
            }
        }
        // Where the others are now.
        let mut cuts = Vec::new();
        for (x, y) in [(1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)] {
            let far = |p: Point| p.x * wide.x * x + p.y * wide.y * y;
            let (i, t) = farthest(&pieces, &far)?;
            cuts.push(i + usize::from(t > 0.5));
        }
        let [a, b, c] = <[usize; 3]>::try_from(cuts).ok()?;
        if !(a <= b && b <= c && c <= pieces.len()) {
            return None;
        }
        // Where the piece with this number begins.
        let place = |i: usize| match pieces.get(i) {
            Some(piece) => piece.start(),
            None => pieces.last().map_or(Point::ZERO, |p| p.end()),
        };
        let back = |pieces: &[PathSeg]| {
            let turned = pieces.iter().rev().map(PathSeg::reverse);
            turned.collect::<Vec<_>>()
        };
        Some(Sides {
            top: Side::new(pieces[..a].to_vec(), place(0)),
            right: Side::new(pieces[a..b].to_vec(), place(a)),
            bottom: Side::new(back(&pieces[b..c]), place(b)),
            left: Side::new(back(&pieces[c..]), place(c)),
        })
    }

    /// Between all four of them (a Coons patch).
    fn at(&self, u: f64, v: f64) -> (Point, Vec2, Vec2) {
        // (What is a hair beside the box is as on its edge.)
        let (u, v) = (u.clamp(0.0, 1.0), v.clamp(0.0, 1.0));
        let [(top, on_top), (bottom, on_bottom)] = [self.top.at(u), self.bottom.at(u)];
        let [(left, on_left), (right, on_right)] = [self.left.at(v), self.right.at(v)];
        let corners = [
            self.top.at(0.0).0,
            self.top.at(1.0).0,
            self.bottom.at(0.0).0,
            self.bottom.at(1.0).0,
        ];
        let [a, b, c, d] = corners.map(Point::to_vec2);
        let (t, l) = (1.0 - v, 1.0 - u);
        let at =
            top.to_vec2() * t + bottom.to_vec2() * v + left.to_vec2() * l + right.to_vec2() * u
                - (a * l * t + b * u * t + c * l * v + d * u * v);
        let across = on_top * t + on_bottom * v + (right - left) - ((b - a) * t + (d - c) * v);
        let down = on_left * l + on_right * u + (bottom - top) - ((c - a) * l + (d - b) * u);
        (at.to_point(), across, down)
    }
}

/// The piece, and where in it, that `far` says most of.
fn farthest(pieces: &[PathSeg], far: &dyn Fn(Point) -> f64) -> Option<(usize, f64)> {
    const LOOK: usize = 32;
    let mut best: Option<(usize, f64, f64)> = None;
    for (i, piece) in pieces.iter().enumerate() {
        for k in 0..=LOOK {
            let t = k as f64 / LOOK as f64;
            let is = far(piece.eval(t));
            if best.is_none_or(|(.., most)| is > most + 1e-9) {
                best = Some((i, t, is));
            }
        }
    }
    let (i, t, _) = best?;
    if t == 0.0 || t == 1.0 {
        return Some((i, t));
    }
    // Between the two beside it, as near as it matters.
    let step = 1.0 / LOOK as f64;
    let (mut a, mut b) = ((t - step).max(0.0), (t + step).min(1.0));
    for _ in 0..40 {
        let (x, y) = (a + (b - a) / 3.0, b - (b - a) / 3.0);
        match far(pieces[i].eval(x)) < far(pieces[i].eval(y)) {
            true => a = x,
            false => b = y,
        }
    }
    Some((i, (a + b) / 2.0))
}

#[cfg(test)]
mod tests {
    use bae_vector::kurbo::{Affine, Ellipse, Rect};
    use bae_vector::scene::FillDraw;
    use bae_vector::{Brush, FillRule};

    use super::*;

    fn square(area: Rect) -> DrawItem {
        DrawItem::Fill(FillDraw {
            path: area.to_path(0.1),
            transform: Affine::IDENTITY,
            rule: FillRule::NonZero,
            brush: Brush::Solid([0.0, 0.0, 0.0, 1.0]),
            opacity: 1.0,
        })
    }

    fn into(shape: &BezPath, items: Vec<DrawItem>) -> Vec<BezPath> {
        let all = distorted(&Envelope::Shape, items, Some(shape)).into_iter();
        all.map(|item| match item {
            DrawItem::Fill(f) => f.transform * f.path,
            other => panic!("{other:?}"),
        })
        .collect()
    }

    /// The box around the artwork goes onto the outline, corner on corner.
    #[test]
    fn a_square_becomes_the_shape_it_is_bent_into() {
        let area = Rect::new(0.0, 0.0, 10.0, 10.0);
        let mut roof = BezPath::new();
        for (i, at) in [(100.0, 0.0), (140.0, 0.0), (160.0, 40.0), (80.0, 40.0)]
            .into_iter()
            .enumerate()
        {
            match i {
                0 => roof.move_to(at),
                _ => roof.line_to(at),
            }
        }
        roof.close_path();
        for shape in [roof.clone(), roof.reverse_subpaths()] {
            let is = into(&shape, vec![square(area)]);
            assert!((is[0].area().abs() - roof.area()).abs() < 1e-6, "{is:?}");
        }
        // What is in the middle of it is in the middle of the shape.
        let dot = square(Rect::new(4.9, 4.9, 5.1, 5.1));
        let is = into(&roof, vec![square(area), dot]);
        let at = is[1].bounding_box().center();
        assert!(at.distance(Point::new(120.0, 20.0)) < 1e-6, "{at:?}");
        // The top of a triangle is all of its upper side.
        let mut peak = BezPath::new();
        peak.move_to((50.0, 0.0));
        peak.line_to((100.0, 60.0));
        peak.line_to((0.0, 60.0));
        peak.close_path();
        let is = into(&peak, vec![square(area)]);
        assert!((is[0].area().abs() - 3000.0).abs() < 1e-3, "{is:?}");
        // A round one has its corners between its anchors.
        let round = Ellipse::new((50.0, 50.0), (20.0, 20.0), 0.0).to_path(1e-3);
        let is = into(&round, vec![square(area)]);
        assert!(
            (is[0].area().abs() - round.area().abs()).abs() < 0.5,
            "{is:?}"
        );
    }

    #[test]
    fn the_names_are_those_of_the_dialog() {
        assert_eq!(style_name(2), "arc_lower");
        assert_eq!(style_name(15), "twist");
    }
}
