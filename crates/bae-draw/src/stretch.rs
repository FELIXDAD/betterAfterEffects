//! Parts of a contour that are said by where they begin and end.
//!
//! A place on a contour is a number: which anchor is before it, and how far it is to the next,
//! `0.0` to `1.0`. Closed ones go on after the last anchor.

use bae_model::outline::{Anchor, Contour};
use bae_vector::kurbo::{CubicBez, Line, ParamCurve as _, PathSeg, Point, Vec2};

/// How many pieces it has.
fn count(contour: &Contour) -> usize {
    match contour.closed {
        true => contour.anchors.len(),
        false => contour.anchors.len().saturating_sub(1),
    }
}

fn point(at: [f64; 2]) -> Point {
    Point::new(at[0], at[1])
}

/// The piece after an anchor.
fn segment(contour: &Contour, i: usize) -> PathSeg {
    let all = &contour.anchors;
    let (a, b) = (&all[i % all.len()], &all[(i + 1) % all.len()]);
    let (from, to) = (point(a.at), point(b.at));
    if a.out == [0.0; 2] && b.into == [0.0; 2] {
        return Line::new(from, to).into();
    }
    let handle = |at: Point, h: [f64; 2]| at + Vec2::new(h[0], h[1]);
    CubicBez::new(from, handle(from, a.out), handle(to, b.into), to).into()
}

pub fn eval(contour: &Contour, at: f64) -> Point {
    let last = count(contour).saturating_sub(1) as f64;
    let i = match contour.closed {
        true => at.floor(),
        false => at.floor().clamp(0.0, last),
    };
    segment(contour, i as usize).eval(at - i)
}

/// Places along it from one end to the other, not farther apart than `step`.
fn places(contour: &Contour, step: f64) -> Vec<f64> {
    let mut out = Vec::new();
    for i in 0..count(contour) {
        let long: f64 = match segment(contour, i) {
            PathSeg::Line(l) => l.p0.distance(l.p1),
            PathSeg::Cubic(c) => c.p0.distance(c.p1) + c.p1.distance(c.p2) + c.p2.distance(c.p3),
            PathSeg::Quad(_) => 0.0,
        };
        let steps = ((long / step).ceil()).clamp(4.0, 4000.0) as usize;
        out.extend((0..steps).map(|k| i as f64 + k as f64 / steps as f64));
    }
    out.push(count(contour) as f64);
    out
}

/// Where `is` holds along a contour: from and to of each stretch. That of a closed one that goes
/// over its beginning ends behind its last anchor. `step`: nothing shorter matters.
pub fn stretches(contour: &Contour, step: f64, is: impl Fn(Point) -> bool) -> Vec<(f64, f64)> {
    if count(contour) == 0 {
        return Vec::new();
    }
    let whole = count(contour) as f64;
    let mut out: Vec<(f64, f64)> = Vec::new();
    let mut before: Option<(f64, bool)> = None;
    for at in places(contour, step.max(1e-6)) {
        let now = is(eval(contour, at));
        match before {
            Some((from, was)) if was != now => {
                let (mut a, mut b) = (from, at);
                for _ in 0..40 {
                    let middle = (a + b) / 2.0;
                    match is(eval(contour, middle)) == was {
                        true => a = middle,
                        false => b = middle,
                    }
                }
                match now {
                    true => out.push((b, whole)),
                    false => _ = out.last_mut().map(|last| last.1 = a),
                }
            }
            None if now => out.push((0.0, whole)),
            _ => {}
        }
        before = Some((at, now));
    }
    if contour.closed && out.len() > 1 && out[0].0 == 0.0 && out[out.len() - 1].1 == whole {
        let first = out.remove(0);
        if let Some(last) = out.last_mut() {
            last.1 = whole + first.1;
        }
    }
    out
}

/// What is between two places, open. The anchors within it are what they were.
pub fn piece(contour: &Contour, from: f64, to: f64) -> Contour {
    let all = &contour.anchors;
    let (first, last) = (from.floor() as usize, (to.ceil() as usize).max(1) - 1);
    let handle = |a: Point, b: Point| [b.x - a.x, b.y - a.y];
    let of = |i: usize, from: f64, to: f64| segment(contour, i).subsegment(from..to);
    // Handles at both ends of a part of a piece.
    let ends = |part: PathSeg| match part {
        PathSeg::Cubic(c) => (handle(c.p0, c.p1), handle(c.p3, c.p2)),
        _ => ([0.0; 2], [0.0; 2]),
    };
    let place = |part: PathSeg, t: f64| {
        let at = part.eval(t);
        Anchor::corner([at.x, at.y])
    };
    // (An anchor that is right there is that one, with its name.)
    let known = |at: f64| (at.fract() == 0.0).then(|| all[at as usize % all.len()]);
    let mut anchors: Vec<Anchor> = Vec::new();
    for i in first..=last.max(first) {
        let begins = if i == first { from - i as f64 } else { 0.0 };
        let ends_at = if i == last { to - i as f64 } else { 1.0 };
        let part = of(i, begins, ends_at);
        let (out, into) = ends(part);
        match anchors.last_mut() {
            Some(before) => before.out = out,
            None => anchors.push(Anchor {
                into: [0.0; 2],
                out,
                smooth: false,
                ..known(from).unwrap_or_else(|| place(part, 0.0))
            }),
        }
        let end = i == last;
        let next = match end {
            true => known(to).unwrap_or_else(|| place(part, 1.0)),
            false => all[(i + 1) % all.len()],
        };
        anchors.push(Anchor {
            into,
            out: [0.0; 2],
            smooth: next.smooth && !end,
            ..next
        });
    }
    // (The first and the last of a whole one were the same.)
    if contour.closed
        && to - from >= count(contour) as f64
        && let Some(last) = anchors.last_mut()
    {
        last.id = Default::default();
    }
    Contour {
        anchors,
        closed: false,
    }
}

/// What is left of it without those stretches, which are as [`stretches`] gives them.
pub fn without(contour: &Contour, gone: &[(f64, f64)]) -> Vec<Contour> {
    let whole = count(contour) as f64;
    let Some(((first, _), (_, last))) = gone.first().zip(gone.last()) else {
        return vec![contour.clone()];
    };
    let mut kept: Vec<(f64, f64)> = gone.windows(2).map(|g| (g[0].1, g[1].0)).collect();
    match contour.closed {
        true => kept.push((*last, *first + whole)),
        false => {
            kept.insert(0, (0.0, *first));
            kept.push((*last, whole));
        }
    }
    kept.retain(|(from, to)| to - from > 1e-6);
    let one = |(from, to): (f64, f64)| match from >= whole && contour.closed {
        true => piece(contour, from - whole, to - whole),
        false => piece(contour, from, to),
    };
    kept.into_iter().map(one).collect()
}

/// How far `at` is from a line of straight pieces.
pub fn beside(line: &[Point], at: Point) -> f64 {
    let to = |[a, b]: &[Point; 2]| {
        let along = *b - *a;
        let t = (at - *a).dot(along) / along.hypot2().max(1e-300);
        at.distance(*a + along * t.clamp(0.0, 1.0))
    };
    let pairs = line.windows(2).map(|p| to(&[p[0], p[1]]));
    let first = line.first().map(|p| p.distance(at));
    pairs.chain(first).fold(f64::INFINITY, f64::min)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn square() -> Contour {
        let corners = [[0.0, 0.0], [10.0, 0.0], [10.0, 10.0], [0.0, 10.0]];
        Contour {
            anchors: corners.map(Anchor::corner).to_vec(),
            closed: true,
        }
    }

    fn at(contour: &Contour) -> Vec<[f64; 2]> {
        let near = |v: f64| (v * 1e4).round() / 1e4;
        contour.anchors.iter().map(|a| a.at.map(near)).collect()
    }

    #[test]
    fn a_stretch_goes_over_the_beginning_of_a_closed_one() {
        let square = square();
        let near = |p: Point| p.x + p.y < 4.0;
        let found = stretches(&square, 0.5, near);
        assert_eq!(found.len(), 1);
        assert!((found[0].0 - 3.6).abs() < 1e-6 && (found[0].1 - 4.4).abs() < 1e-6);
        let left = without(&square, &found);
        assert_eq!(left.len(), 1);
        let rest = [
            [4.0, 0.0],
            [10.0, 0.0],
            [10.0, 10.0],
            [0.0, 10.0],
            [0.0, 4.0],
        ];
        assert_eq!(at(&left[0]), rest);
        assert!(!left[0].closed);
        // Two of them leave two.
        let across = stretches(&square, 0.5, |p| (4.0..6.0).contains(&p.x));
        assert_eq!(across.len(), 2);
        let left: Vec<_> = without(&square, &across).iter().map(at).collect();
        assert_eq!(
            left[0],
            [[6.0, 0.0], [10.0, 0.0], [10.0, 10.0], [6.0, 10.0]]
        );
        assert_eq!(left[1], [[4.0, 10.0], [0.0, 10.0], [0.0, 0.0], [4.0, 0.0]]);
        assert_eq!(stretches(&square, 0.5, |_| true), [(0.0, 4.0)]);
        assert!(without(&square, &[(0.0, 4.0)]).is_empty());
    }

    /// What is cut out of a curve lies on it.
    #[test]
    fn a_piece_of_a_curve_is_as_it_was() {
        let mut arch = Contour {
            anchors: vec![Anchor::corner([0.0, 0.0]), Anchor::corner([30.0, 0.0])],
            closed: false,
        };
        arch.anchors[0].out = [0.0, 20.0];
        arch.anchors[1].into = [-10.0, 20.0];
        let part = piece(&arch, 0.25, 0.75);
        for (t, of) in [(0.0, 0.25), (0.5, 0.5), (1.0, 0.75)] {
            assert!(eval(&part, t).distance(eval(&arch, of)) < 1e-9);
        }
        let ends = without(&arch, &[(0.25, 0.75)]);
        assert_eq!(ends.len(), 2);
        assert!(eval(&ends[1], 0.0).distance(eval(&arch, 0.75)) < 1e-9);
        assert_eq!(ends[1].anchors[1].at, [30.0, 0.0]);
    }

    #[test]
    fn a_line_is_as_far_as_its_nearest_piece() {
        let line = [
            Point::new(0.0, 0.0),
            Point::new(10.0, 0.0),
            Point::new(10.0, 10.0),
        ];
        assert_eq!(beside(&line, Point::new(5.0, 2.0)), 2.0);
        assert_eq!(beside(&line, Point::new(13.0, 5.0)), 3.0);
        assert_eq!(beside(&line[..1], Point::new(0.0, 4.0)), 4.0);
        assert_eq!(beside(&[], Point::ZERO), f64::INFINITY);
    }
}
