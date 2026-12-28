//! A line drawn by hand as few smooth curves: Schneider's way (An Algorithm for Automatically
//! Fitting Digitized Curves), between the corners it has.

use bae_model::outline::{Anchor, Contour};
use bae_vector::kurbo::{CubicBez, ParamCurve as _, Point, Vec2};

/// Where the line turns by more than this, there is a corner. (Cosine.)
const CORNER: f64 = 0.3;

/// Curves along `points`, nowhere farther from them than `error`. `closed`: its ends are one place.
pub fn along(points: &[Point], error: f64, closed: bool) -> Contour {
    along_with(points, error, closed, CORNER)
}

/// [`along`] with corners where it goes on less straight than `corner`: 1 is straight on, -1 back
/// where it came from.
pub fn along_with(points: &[Point], error: f64, closed: bool, corner: f64) -> Contour {
    let mut line: Vec<Point> = Vec::with_capacity(points.len() + 1);
    for p in points.iter().filter(|p| p.is_finite()) {
        // (A pointer that rests says nothing of a direction.)
        if line
            .last()
            .is_none_or(|last| last.distance(*p) > error * 0.2)
        {
            line.push(*p);
        }
    }
    if closed && let (Some(first), true) = (line.first().copied(), line.len() > 2) {
        if line
            .last()
            .is_some_and(|last| last.distance(first) <= error)
        {
            line.pop();
        }
        line.push(first);
    }
    // (An open one ends where the last point is, however near that is to the one before it.)
    if let (false, Some(end), true) = (closed, points.last(), line.len() > 1)
        && let Some(last) = line.last_mut()
        && end.is_finite()
    {
        *last = *end;
    }
    let mut pieces: Vec<(CubicBez, bool)> = Vec::new();
    let corners = corners(&line, error * 3.0, corner);
    for ends in corners.windows(2) {
        let part = &line[ends[0]..=ends[1]];
        let from = pieces.len();
        let begin = tangent(part, error * 2.0);
        let back: Vec<Point> = part.iter().rev().copied().collect();
        fit(
            part,
            begin,
            tangent(&back, error * 2.0),
            error,
            0,
            &mut pieces,
        );
        // (What was cut there for the curve's sake goes on smoothly.)
        let last = pieces.len();
        for (i, piece) in pieces[from..last].iter_mut().enumerate() {
            piece.1 = i + from + 1 < last;
        }
    }
    anchors(&line, &pieces, closed)
}

/// Curves along `points`, which have no corner, nowhere farther from them than `error`. `begin`: the
/// way it begins; `end`: the way back from its end.
pub(crate) fn run(points: &[Point], begin: Vec2, end: Vec2, error: f64) -> Vec<CubicBez> {
    if points.len() < 2 {
        return Vec::new();
    }
    let mut out = Vec::new();
    fit(points, begin, end, error, 0, &mut out);
    out.into_iter().map(|(piece, _)| piece).collect()
}

/// The numbers of the points where it turns sharply, with both ends.
fn corners(line: &[Point], reach: f64, corner: f64) -> Vec<usize> {
    let count = line.len();
    if count == 0 {
        return Vec::new();
    }
    let way = |from: usize, step: isize| {
        let mut at = from;
        while let Some(next) = at.checked_add_signed(step).filter(|n| *n < count) {
            at = next;
            if line[at].distance(line[from]) >= reach {
                break;
            }
        }
        let by = line[at] - line[from];
        (at != from && by.hypot() > 0.0).then(|| by / by.hypot())
    };
    // How far it goes on straight: 1, and back where it came from: -1.
    let straight = |i: usize| match (way(i, -1), way(i, 1)) {
        (Some(back), Some(on)) => -back.dot(on),
        _ => 1.0,
    };
    let all: Vec<f64> = (0..count).map(straight).collect();
    let mut out = vec![0];
    for i in 1..count.saturating_sub(1) {
        if all[i] >= corner {
            continue;
        }
        // The sharpest of those beside it.
        let near = |k: usize| line[k].distance(line[i]) < reach;
        let before = (0..i).rev().take_while(|k| near(*k));
        let after = (i + 1..count).take_while(|k| near(*k));
        let sharpest =
            before.clone().all(|k| all[k] > all[i]) && after.clone().all(|k| all[k] >= all[i]);
        if sharpest {
            out.push(i);
        }
    }
    if count > 1 {
        out.push(count - 1);
    }
    out
}

/// The direction in which `line` begins.
fn tangent(line: &[Point], reach: f64) -> Vec2 {
    let far = line.iter().find(|p| p.distance(line[0]) >= reach);
    let to = far.or(line.last()).copied().unwrap_or_default();
    let by = to - line[0];
    match by.hypot() {
        0.0 => Vec2::new(1.0, 0.0),
        long => by / long,
    }
}

fn fit(
    line: &[Point],
    begin: Vec2,
    end: Vec2,
    error: f64,
    deep: usize,
    out: &mut Vec<(CubicBez, bool)>,
) {
    let (first, last) = (line[0], line[line.len() - 1]);
    if line.len() <= 2 {
        let third = first.distance(last) / 3.0;
        let piece = CubicBez::new(first, first + begin * third, last + end * third, last);
        out.push((piece, false));
        return;
    }
    let mut at = lengths(line);
    let mut worst = (0.0, line.len() / 2);
    for _ in 0..8 {
        let piece = curve(line, &at, begin, end);
        worst = farthest(line, &at, &piece);
        if worst.0 <= error * error {
            out.push((piece, false));
            return;
        }
        // (Far off: no other places on it make it right.)
        if worst.0 > error * error * 30.0 {
            break;
        }
        for (t, p) in at.iter_mut().zip(line) {
            *t = nearer(&piece, *p, *t);
        }
    }
    if deep > 32 {
        out.push((curve(line, &at, begin, end), false));
        return;
    }
    let cut = worst.1.clamp(1, line.len() - 2);
    let by = line[cut - 1] - line[cut + 1];
    let middle = match by.hypot() {
        0.0 => Vec2::new(-begin.y, begin.x),
        long => by / long,
    };
    fit(&line[..=cut], begin, middle, error, deep + 1, out);
    fit(&line[cut..], -middle, end, error, deep + 1, out);
}

/// How far along each point is, 0 to 1.
fn lengths(line: &[Point]) -> Vec<f64> {
    let mut sum = 0.0;
    let mut out = vec![0.0];
    for ends in line.windows(2) {
        sum += ends[0].distance(ends[1]);
        out.push(sum);
    }
    out.iter_mut().for_each(|v| *v /= sum.max(1e-12));
    out
}

/// The curve with these directions at its ends that is nearest to all points in the middle.
fn curve(line: &[Point], at: &[f64], begin: Vec2, end: Vec2) -> CubicBez {
    let (first, last) = (line[0], line[line.len() - 1]);
    let (mut c00, mut c01, mut c11, mut x0, mut x1) = (0.0, 0.0, 0.0, 0.0, 0.0);
    for (p, t) in line.iter().zip(at) {
        let s = 1.0 - t;
        let (b0, b1, b2, b3) = (s * s * s, 3.0 * s * s * t, 3.0 * s * t * t, t * t * t);
        let (a0, a1) = (begin * b1, end * b2);
        c00 += a0.dot(a0);
        c01 += a0.dot(a1);
        c11 += a1.dot(a1);
        let rest = p.to_vec2() - first.to_vec2() * (b0 + b1) - last.to_vec2() * (b2 + b3);
        x0 += a0.dot(rest);
        x1 += a1.dot(rest);
    }
    let whole = c00 * c11 - c01 * c01;
    let long = first.distance(last);
    let (mut a, mut b) = match whole.abs() > 1e-12 {
        true => ((x0 * c11 - x1 * c01) / whole, (c00 * x1 - c01 * x0) / whole),
        false => (0.0, 0.0),
    };
    // (A handle never goes back: then a third of the way.)
    if a < long * 1e-3 || b < long * 1e-3 {
        (a, b) = (long / 3.0, long / 3.0);
    }
    CubicBez::new(first, first + begin * a, last + end * b, last)
}

/// The largest distance, squared, and which point it is.
fn farthest(line: &[Point], at: &[f64], piece: &CubicBez) -> (f64, usize) {
    let each = line.iter().zip(at).enumerate();
    each.map(|(i, (p, t))| (piece.eval(*t).distance_squared(*p), i))
        .fold((0.0, line.len() / 2), |a, b| if b.0 > a.0 { b } else { a })
}

/// One step towards where `piece` is nearest to `p`.
fn nearer(piece: &CubicBez, p: Point, t: f64) -> f64 {
    let s = 1.0 - t;
    let first = (piece.p1 - piece.p0) * (3.0 * s * s)
        + (piece.p2 - piece.p1) * (6.0 * s * t)
        + (piece.p3 - piece.p2) * (3.0 * t * t);
    let second = ((piece.p2 - piece.p1) - (piece.p1 - piece.p0)) * (6.0 * s)
        + ((piece.p3 - piece.p2) - (piece.p2 - piece.p1)) * (6.0 * t);
    let by = piece.eval(t) - p;
    let below = first.dot(first) + by.dot(second);
    match below.abs() > 1e-12 {
        true => (t - by.dot(first) / below).clamp(0.0, 1.0),
        false => t,
    }
}

fn anchors(line: &[Point], pieces: &[(CubicBez, bool)], closed: bool) -> Contour {
    let own = |by: Vec2| [by.x, by.y];
    let mut all: Vec<Anchor> = Vec::with_capacity(pieces.len() + 1);
    for (i, (piece, smooth)) in pieces.iter().enumerate() {
        if i == 0 {
            all.push(Anchor::corner([piece.p0.x, piece.p0.y]));
        }
        if let Some(last) = all.last_mut() {
            last.out = own(piece.p1 - piece.p0);
        }
        all.push(Anchor {
            at: [piece.p3.x, piece.p3.y],
            into: own(piece.p2 - piece.p3),
            smooth: *smooth,
            ..Anchor::default()
        });
    }
    if all.is_empty() {
        all.extend(line.first().map(|p| Anchor::corner([p.x, p.y])));
    }
    if closed && all.len() > 2 {
        // (Its end is its beginning.)
        if let Some(last) = all.pop() {
            all[0].into = last.into;
        }
    }
    Contour {
        closed: closed && all.len() > 1,
        anchors: all,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::place::bez_path;
    use bae_model::outline::Outline;
    use bae_vector::kurbo::ParamCurveNearest as _;

    /// How far any of `points` is from it.
    fn off(points: &[Point], contour: &Contour) -> f64 {
        let path = bez_path(&Outline::new(vec![contour.clone()]));
        let far = |p: &Point| {
            let each = path.segments().map(|s| s.nearest(*p, 1e-4).distance_sq);
            each.fold(f64::MAX, f64::min).sqrt()
        };
        points.iter().map(far).fold(0.0, f64::max)
    }

    #[test]
    fn a_wave_is_a_few_smooth_curves() {
        let wave = |i: i32| {
            let x = f64::from(i);
            // (With the trembling of a hand.)
            let y = (x / 40.0).sin() * 50.0 + (x * 1.7).sin() * 0.4;
            Point::new(x, y)
        };
        let points: Vec<Point> = (0..=250).map(wave).collect();
        let is = along(&points, 2.0, false);
        assert!((3..=8).contains(&is.anchors.len()), "{}", is.anchors.len());
        assert!(!is.closed);
        assert!(off(&points, &is) < 2.5, "{}", off(&points, &is));
        let inner = &is.anchors[1..is.anchors.len() - 1];
        assert!(inner.iter().all(|a| a.smooth));
        assert_eq!(is.anchors[0].at, [0.0, 0.0]);
    }

    #[test]
    fn a_corner_stays_one_and_ends_meet() {
        // Around a square, back to where it began.
        let ends = [
            [0.0, 0.0],
            [100.0, 0.0],
            [100.0, 100.0],
            [0.0, 100.0],
            [0.0, 0.0],
        ];
        let mut points = Vec::new();
        for pair in ends.windows(2) {
            for i in 0..25 {
                let t = f64::from(i) / 25.0;
                let mix = |k: usize| pair[0][k] + (pair[1][k] - pair[0][k]) * t;
                points.push(Point::new(mix(0), mix(1)));
            }
        }
        let is = along(&points, 2.0, true);
        assert!(is.closed);
        let at: Vec<[f64; 2]> = is.anchors.iter().map(|a| a.at).collect();
        assert_eq!(at, ends[..4]);
        assert!(is.anchors.iter().all(|a| !a.smooth));
        // A circle has no corner.
        let circle = |i: i32| {
            let a = f64::from(i) / 120.0 * std::f64::consts::TAU;
            Point::new(a.cos() * 50.0, a.sin() * 50.0)
        };
        let points: Vec<Point> = (0..120).map(circle).collect();
        let is = along(&points, 1.0, true);
        assert!(is.closed && is.anchors.len() <= 9, "{}", is.anchors.len());
        assert!(off(&points, &is) < 1.5);
        // Next to nothing is a point.
        assert_eq!(along(&points[..1], 1.0, false).anchors.len(), 1);
        assert_eq!(along(&[], 1.0, false).anchors.len(), 0);
    }
}
