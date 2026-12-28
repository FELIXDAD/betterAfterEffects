//! The corners of an outline, sharp ones and those that a part of a circle rounds already: where
//! their sides meet, and how round they can be.

use bae_model::outline::{Anchor, Contour, Outline};
use bae_model::{PrimView, Value};
use bae_vector::kurbo::{CubicBez, ParamCurve as _, ParamCurveArclen as _, Point, Vec2};

/// What becomes of a corner.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Kind {
    #[default]
    Round,
    /// Around the corner itself.
    Inverted,
    /// Cut off.
    Chamfer,
}

impl Kind {
    pub const ALL: [Kind; 3] = [Kind::Round, Kind::Inverted, Kind::Chamfer];

    /// As `shape:corner_kind_1` has it.
    pub fn token(self) -> &'static str {
        match self {
            Kind::Round => "round",
            Kind::Inverted => "inverted_round",
            Kind::Chamfer => "chamfer",
        }
    }
}

/// The corners of a live rectangle, from the top left one on, clockwise. `None`: `path` is none.
pub fn of_rectangle(path: &PrimView<'_>) -> Option<[Corner; 4]> {
    let kind = path.value("shape:kind").and_then(Value::as_str);
    let Some(Value::Vec2(size)) = path
        .value("shape:size")
        .filter(|_| kind == Some("rectangle"))
    else {
        return None;
    };
    let [w, h] = size.map(|v| v.abs() / 2.0);
    let number = |n: usize| {
        path.value(&format!("shape:corner_{n}"))
            .and_then(Value::as_f64)
    };
    let new = |n: usize, at: [f64; 2], back: [f64; 2], on: [f64; 2]| Corner {
        contour: 0,
        anchor: n,
        round: true,
        at: point(at),
        sides: [way(back), way(on)],
        radius: number(n + 1).unwrap_or(0.0),
    };
    Some([
        new(0, [-w, -h], [0.0, 2.0 * h], [2.0 * w, 0.0]),
        new(1, [w, -h], [-2.0 * w, 0.0], [0.0, 2.0 * h]),
        new(2, [w, h], [0.0, -2.0 * h], [-2.0 * w, 0.0]),
        new(3, [-w, h], [2.0 * w, 0.0], [0.0, -2.0 * h]),
    ])
}

/// A corner, in the outline's own coordinates.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Corner {
    pub contour: usize,
    /// Its anchor; of a round one that at which the curve begins, which ends at the next one.
    pub anchor: usize,
    pub round: bool,
    /// Where its sides meet.
    pub at: Point,
    /// From there along the side before it and the one after it, as long as they are.
    pub sides: [Vec2; 2],
    pub radius: f64,
}

/// Smaller turns are none, in radians.
const STRAIGHT: f64 = 0.01;
/// Two lengths this near to each other, of the longer one, are the same.
const SAME: f64 = 0.01;

fn point(p: [f64; 2]) -> Point {
    Point::new(p[0], p[1])
}

fn pair(v: Vec2) -> [f64; 2] {
    [v.x, v.y]
}

fn way(v: [f64; 2]) -> Vec2 {
    Vec2::new(v[0], v[1])
}

/// The angle between the way in and the way on: nothing where it goes straight on.
fn turn(back: Vec2, on: Vec2) -> f64 {
    let (into, on) = (-back, on);
    into.cross(on).atan2(into.dot(on)).abs()
}

/// How far from where the sides meet a circle of `radius` touches them.
fn reach(radius: f64, turn: f64) -> f64 {
    radius * (turn / 2.0).tan()
}

impl Corner {
    /// The angle between its sides, as [`turn`].
    fn turn(&self) -> f64 {
        turn(self.sides[0], self.sides[1])
    }

    /// The way to the middle of the circle that rounds it, one long, and how far that is for a
    /// circle of one.
    pub fn inward(&self) -> (Vec2, f64) {
        let [back, on] = self.sides.map(|s| s.normalize());
        ((back + on).normalize(), 1.0 / (self.turn() / 2.0).cos())
    }

    /// The largest circle that fits: to the ends of its sides.
    pub fn largest(&self) -> f64 {
        let shorter = self.sides[0].hypot().min(self.sides[1].hypot());
        shorter / (self.turn() / 2.0).tan()
    }
}

/// The piece from anchor `at` of `contour` on. `None`: it ends there.
fn piece(contour: &Contour, at: usize) -> Option<(CubicBez, bool)> {
    let all = &contour.anchors;
    let next = match at + 1 < all.len() {
        true => at + 1,
        false if contour.closed => 0,
        false => return None,
    };
    let (a, b) = (all.get(at)?, all.get(next)?);
    let straight = a.out == [0.0; 2] && b.into == [0.0; 2];
    let (from, to) = (point(a.at), point(b.at));
    Some((
        CubicBez::new(from, from + way(a.out), to + way(b.into), to),
        straight,
    ))
}

fn before(contour: &Contour, at: usize) -> Option<usize> {
    match at.checked_sub(1) {
        Some(at) => Some(at),
        None => contour.closed.then(|| contour.anchors.len() - 1),
    }
}

fn after(contour: &Contour, at: usize) -> Option<usize> {
    match at + 1 < contour.anchors.len() {
        true => Some(at + 1),
        false => contour.closed.then_some(0),
    }
}

/// Where the curve goes at its beginning, or came from at its end; as long as it is.
fn leaves(curve: CubicBez, end: bool) -> Vec2 {
    let all = [curve.p0, curve.p1, curve.p2, curve.p3];
    let (from, others) = match end {
        false => (all[0], [all[1], all[2], all[3]]),
        true => (all[3], [all[2], all[1], all[0]]),
    };
    let way = others.iter().map(|p| *p - from).find(|w| w.hypot() > 1e-9);
    let long = curve.arclen(1e-3);
    way.map_or(Vec2::ZERO, |w| w.normalize() * long)
}

/// The corner at which `contour` is sharp.
fn sharp(contour: &Contour, at: usize) -> Option<[Vec2; 2]> {
    let into = piece(contour, before(contour, at)?)?.0;
    let on = piece(contour, at)?.0;
    let sides = [leaves(into, true), leaves(on, false)];
    let real = sides.iter().all(|s| s.hypot() > 1e-9);
    let turn = turn(sides[0], sides[1]);
    // (Where it goes back the way it came no circle fits.)
    (real && turn > STRAIGHT && turn < std::f64::consts::PI - STRAIGHT).then_some(sides)
}

/// The corner that the curve from `at` on rounds, between two straight sides.
fn rounded(contour: &Contour, at: usize) -> Option<(Point, [Vec2; 2], f64)> {
    let (curve, straight) = piece(contour, at)?;
    let next = after(contour, at)?;
    let (into, into_straight) = piece(contour, before(contour, at)?)?;
    let (on, on_straight) = piece(contour, next)?;
    if straight || !into_straight || !on_straight || contour.anchors.len() < 3 {
        return None;
    }
    let (a, b) = (curve.p1 - curve.p0, curve.p2 - curve.p3);
    let (back, forth) = (into.p0 - into.p3, on.p3 - on.p0);
    let along = |handle: Vec2, side: Vec2| {
        let long = handle.hypot() * side.hypot();
        long > 1e-12 && handle.dot(side) < 0.0 && handle.cross(side).abs() < SAME * long
    };
    if !along(a, back) || !along(b, forth) {
        return None;
    }
    // Where both sides, made longer, meet.
    let across = a.cross(b);
    if across.abs() < STRAIGHT * a.hypot() * b.hypot() {
        return None;
    }
    let far = (curve.p3 - curve.p0).cross(b) / across;
    let meet = curve.p0 + a * far;
    let (from_a, from_b) = ((meet - curve.p0).hypot(), (meet - curve.p3).hypot());
    if far <= 0.0 || (from_a - from_b).abs() > SAME * from_a.max(from_b) {
        return None;
    }
    let sides = [back.normalize(), forth.normalize()];
    let turn = turn(sides[0], sides[1]);
    let radius = from_a / (turn / 2.0).tan();
    // As a part of a circle has them.
    let handle = 4.0 / 3.0 * (turn / 4.0).tan() * radius;
    let near = |h: f64| (h - handle).abs() < 4.0 * SAME * handle;
    let is = near(a.hypot()) && near(b.hypot());
    is.then(|| {
        let sides = [
            sides[0] * (from_a + back.hypot()),
            sides[1] * (from_b + forth.hypot()),
        ];
        (meet, sides, radius)
    })
}

/// All corners of `outline`.
pub fn all(outline: &Outline) -> Vec<Corner> {
    let mut out = Vec::new();
    for (c, contour) in outline.contours.iter().enumerate() {
        for anchor in 0..contour.anchors.len() {
            let new = |round: bool, at: Point, sides: [Vec2; 2], radius: f64| Corner {
                contour: c,
                anchor,
                round,
                at,
                sides,
                radius,
            };
            if let Some((at, sides, radius)) = rounded(contour, anchor) {
                out.push(new(true, at, sides, radius));
            } else if let Some(sides) = sharp(contour, anchor) {
                out.push(new(false, point(contour.anchors[anchor].at), sides, 0.0));
            }
        }
    }
    out
}

/// `outline` with `corners`, some of [`all`] of it, as round as each of them says; and the anchors
/// that are there for them then.
pub fn made(outline: &Outline, corners: &[Corner], kind: Kind) -> (Outline, Vec<(usize, usize)>) {
    let mut new = outline.clone();
    let mut anchors = Vec::new();
    for (c, contour) in outline.contours.iter().enumerate() {
        let own: Vec<&Corner> = corners.iter().filter(|k| k.contour == c).collect();
        if own.is_empty() {
            continue;
        }
        let (contour, there) = contour_with(contour, &own, kind);
        new.contours[c] = contour;
        anchors.extend(there.into_iter().map(|a| (c, a)));
    }
    (new, anchors)
}

/// A corner that is made anew, at one anchor of a contour in which all of them are sharp.
struct Cut {
    /// How much of the pieces before and after it goes.
    lengths: [f64; 2],
}

fn contour_with(contour: &Contour, corners: &[&Corner], kind: Kind) -> (Contour, Vec<usize>) {
    // First each is sharp.
    let mut plain = Contour {
        closed: contour.closed,
        anchors: Vec::new(),
    };
    let mut radii: Vec<Option<f64>> = Vec::new();
    let of = |a: usize| corners.iter().find(|k| k.anchor == a);
    let count = contour.anchors.len();
    let mut skipped = vec![false; count];
    for corner in corners.iter().filter(|k| k.round) {
        skipped[(corner.anchor + 1) % count] = true;
    }
    for (a, anchor) in contour.anchors.iter().enumerate() {
        if skipped[a] {
            continue;
        }
        match of(a) {
            Some(corner) if corner.round => {
                plain.anchors.push(Anchor {
                    id: anchor.id,
                    ..Anchor::corner([corner.at.x, corner.at.y])
                });
            }
            _ => plain.anchors.push(*anchor),
        }
        radii.push(of(a).map(|k| k.radius.max(0.0)));
    }
    // How much of the pieces beside it each takes: of a piece with two corners each what it asks
    // for, or its share.
    let count = plain.anchors.len();
    let mut cuts: Vec<Option<Cut>> = Vec::with_capacity(count);
    for (a, radius) in radii.iter().enumerate() {
        let sides = sharp(&plain, a);
        cuts.push(match (radius, sides) {
            (Some(radius), Some(sides)) => {
                let far = reach(*radius, turn(sides[0], sides[1]));
                let far = far.min(sides[0].hypot()).min(sides[1].hypot());
                Some(Cut { lengths: [far; 2] })
            }
            _ => None,
        });
    }
    // (A circle that does not fit is smaller, on both sides.)
    let mut fits = vec![1.0f64; count];
    for a in 0..count {
        let Some(next) = after(&plain, a) else {
            continue;
        };
        let long = piece(&plain, a).map_or(0.0, |(curve, _)| curve.arclen(1e-3));
        let asks = |at: usize, side: usize| cuts[at].as_ref().map_or(0.0, |c| c.lengths[side]);
        let both = asks(a, 1) + asks(next, 0);
        if both > long && both > 0.0 {
            for at in [a, next] {
                fits[at] = fits[at].min(long / both);
            }
        }
    }
    let mut out = Contour {
        closed: contour.closed,
        anchors: Vec::with_capacity(count * 2),
    };
    let mut there = Vec::new();
    // Each anchor with what is left of the piece before it, then of the one after it.
    for a in 0..count {
        let own = plain.anchors[a];
        let left = |at: usize| -> Option<CubicBez> {
            let (curve, straight) = piece(&plain, at)?;
            let far = |at: usize, side: usize| {
                let cut = cuts[at].as_ref().map_or(0.0, |c| c.lengths[side]);
                cut * fits[at]
            };
            let end = after(&plain, at)?;
            Some(shorter(curve, straight, [far(at, 1), far(end, 0)]))
        };
        let into = before(&plain, a).and_then(left);
        let on = left(a);
        let taken = cuts[a].as_ref().map_or(0.0, |c| c.lengths[0] * fits[a]);
        let handle = |curve: Option<CubicBez>, end: bool, or: [f64; 2]| match curve {
            Some(c) if end => pair(c.p2 - c.p3),
            Some(c) => pair(c.p1 - c.p0),
            None => or,
        };
        let clean = |v: [f64; 2]| v.map(|v| if v.abs() < 1e-9 { 0.0 } else { v });
        let (before, behind) = match (into, on) {
            (Some(into), Some(on)) if taken > 1e-9 => (into, on),
            _ => {
                // (A curve can end right here.)
                let ends = |l: &Anchor| point(l.at).distance(point(own.at)) < 1e-6;
                if a > 0 && cuts[a - 1].is_some() && out.anchors.last().is_some_and(ends) {
                    let last = out.anchors.last_mut().expect("just looked at");
                    (last.out, last.smooth) = (clean(handle(on, false, own.out)), false);
                    continue;
                }
                if radii[a].is_some() {
                    there.push(out.anchors.len());
                }
                out.anchors.push(Anchor {
                    into: clean(handle(into, true, own.into)),
                    out: clean(handle(on, false, own.out)),
                    ..own
                });
                continue;
            }
        };
        let (corner, from, to) = (point(own.at), before.p3, behind.p0);
        let mut first = Anchor {
            into: clean(handle(into, true, own.into)),
            id: own.id,
            ..Anchor::corner([from.x, from.y])
        };
        let mut second = Anchor {
            out: clean(handle(on, false, own.out)),
            ..Anchor::corner([to.x, to.y])
        };
        if kind != Kind::Chamfer {
            let (a, b) = match kind {
                Kind::Inverted => inverted(corner, from, to),
                _ => {
                    // From one side to the other, the way these go where it begins and ends.
                    let ways = [
                        way_or(leaves(before, true), from - corner),
                        way_or(leaves(behind, false), to - corner),
                    ];
                    let turn = turn(ways[0], ways[1]);
                    let far = (to - from).hypot();
                    let long = match turn > STRAIGHT {
                        true => {
                            let radius = far / (2.0 * (turn / 2.0).sin());
                            4.0 / 3.0 * (turn / 4.0).tan() * radius
                        }
                        false => far / 3.0,
                    };
                    (ways[0] * -long, ways[1] * -long)
                }
            };
            (first.out, second.into) = (pair(a), pair(b));
            first.smooth = kind == Kind::Round;
            second.smooth = first.smooth;
        }
        // Where the curve before it ends here they are one anchor.
        there.push(out.anchors.len());
        let last = out.anchors.last_mut();
        match last.filter(|l| point(l.at).distance(from) < 1e-6 && radii[a].is_some()) {
            Some(last) => {
                last.out = first.out;
                there.pop();
            }
            None => out.anchors.push(first),
        }
        there.push(out.anchors.len());
        out.anchors.push(second);
    }
    // And the last one, where it closes.
    if out.closed
        && let [first, .., last] = out.anchors.as_mut_slice()
        && point(first.at).distance(point(last.at)) < 1e-6
        && last.out == [0.0; 2]
    {
        first.into = last.into;
        out.anchors.pop();
        there.retain(|a| *a < out.anchors.len());
    }
    (out, there)
}

/// `way`, one long; `or` where it is nowhere.
fn way_or(way: Vec2, or: Vec2) -> Vec2 {
    match way.hypot() > 1e-9 {
        true => way.normalize(),
        false => or.normalize(),
    }
}

/// The handles of a part of a circle about `corner` from `from` to `to`.
fn inverted(corner: Point, from: Point, to: Point) -> (Vec2, Vec2) {
    let (a, b) = (from - corner, to - corner);
    let angle = a.cross(b).atan2(a.dot(b));
    let long = 4.0 / 3.0 * (angle / 4.0).tan();
    let across = |v: Vec2| Vec2::new(-v.y, v.x);
    (across(a) * long, across(b) * -long)
}

/// `curve` without so much of its beginning and of its end.
fn shorter(curve: CubicBez, straight: bool, [first, last]: [f64; 2]) -> CubicBez {
    if first <= 0.0 && last <= 0.0 {
        return curve;
    }
    let long = curve.arclen(1e-3);
    if straight {
        let way = (curve.p3 - curve.p0) / long.max(1e-12);
        let (a, b) = (curve.p0 + way * first, curve.p3 - way * last);
        return CubicBez::new(a, a, b, b);
    }
    let from = curve.inv_arclen(first.min(long), 1e-4);
    let to = curve.inv_arclen((long - last).max(0.0), 1e-4).max(from);
    curve.subsegment(from..to)
}

#[cfg(test)]
mod tests {
    use bae_vector::kurbo::Shape as _;

    use super::*;
    use crate::place::bez_path;

    fn outline(points: &[[f64; 2]], closed: bool) -> Outline {
        let anchors = points.iter().map(|p| Anchor::corner(*p)).collect();
        Outline::new(vec![Contour { closed, anchors }])
    }

    fn square() -> Outline {
        outline(
            &[[0.0, 0.0], [100.0, 0.0], [100.0, 60.0], [0.0, 60.0]],
            true,
        )
    }

    fn area(outline: &Outline) -> f64 {
        bez_path(outline).area().abs()
    }

    fn with(outline: &Outline, which: &[usize], radius: f64, kind: Kind) -> Outline {
        let all = all(outline);
        let some = which.iter().map(|i| Corner { radius, ..all[*i] });
        made(outline, &some.collect::<Vec<_>>(), kind).0
    }

    fn near(a: f64, b: f64) {
        assert!((a - b).abs() < 0.02, "{a} {b}");
    }

    #[test]
    fn a_square_is_rounded_and_sharp_again() {
        let square = square();
        assert_eq!(all(&square).len(), 4);
        let round = with(&square, &[0, 1, 2, 3], 10.0, Kind::Round);
        // Four quarters of a circle are missing beside it.
        let missing = (4.0 - std::f64::consts::PI) * 100.0;
        near(area(&round), 6000.0 - missing);
        let corners = all(&round);
        let radii: Vec<f64> = corners.iter().map(|c| c.radius).collect();
        assert_eq!((radii.len(), corners.iter().all(|c| c.round)), (4, true));
        radii.into_iter().for_each(|r| near(r, 10.0));
        near(corners[0].largest(), 50.0);
        // One more round, one sharp.
        let other = with(&round, &[1], 20.0, Kind::Round);
        near(area(&other), 6000.0 - missing / 4.0 * 3.0 - missing);
        let sharp = with(&round, &[0, 1, 2, 3], 0.0, Kind::Round);
        assert_eq!(sharp.contours[0].anchors.len(), 4);
        near(area(&sharp), 6000.0);
    }

    #[test]
    fn a_circle_that_does_not_fit_is_smaller() {
        // The short sides are gone, both ends are half a circle.
        let round = with(&square(), &[0, 1, 2, 3], 500.0, Kind::Round);
        near(area(&round), 40.0 * 60.0 + std::f64::consts::PI * 900.0);
        assert_eq!(round.contours[0].anchors.len(), 6);
    }

    #[test]
    fn cut_off_and_turned_in() {
        let cut = with(&square(), &[0], 10.0, Kind::Chamfer);
        near(area(&cut), 6000.0 - 50.0);
        let turned = with(&square(), &[0], 10.0, Kind::Inverted);
        near(area(&turned), 6000.0 - std::f64::consts::PI * 25.0);
    }

    #[test]
    fn sides_may_bend_and_ends_are_no_corners() {
        let mut open = outline(&[[0.0, 0.0], [50.0, 0.0], [50.0, 50.0]], false);
        assert_eq!(all(&open).len(), 1);
        open.contours[0].anchors[0].out = [20.0, -20.0];
        let corner = all(&open)[0];
        assert!(!corner.round);
        let (round, there) = made(
            &open,
            &[Corner {
                radius: 5.0,
                ..corner
            }],
            Kind::Round,
        );
        assert_eq!(
            (round.contours[0].anchors.len(), there),
            (4, vec![(0, 1), (0, 2)])
        );
        let anchors = &round.contours[0].anchors;
        assert_eq!((anchors[0].at, anchors[3].at), ([0.0, 0.0], [50.0, 50.0]));
        // It goes on as it came: no new corner beside it.
        assert!(all(&round).is_empty());
        // Straight on is no corner.
        let line = outline(&[[0.0, 0.0], [50.0, 0.0], [90.0, 0.0]], false);
        assert!(all(&line).is_empty());
    }
}
