//! Object ▸ Path ▸ Simplify and Smooth: fewer anchors, curves that go on smoothly. Between two
//! corners the path is one line, which is fitted with as few curves as may be.

use bae_model::outline::{Anchor, Contour};
use bae_vector::kurbo::{CubicBez, ParamCurve as _, Point, Rect, Shape as _, Vec2};
use serde::Deserialize;

use super::paths::{contours, paths_of};
use super::points::write;
use super::*;
use crate::fit;

/// How many places of a curve and of a straight piece are looked at.
const CURVE: usize = 8;
const STRAIGHT: usize = 4;

/// What is between two corners.
struct Run {
    /// As it is.
    own: Vec<CubicBez>,
    points: Vec<Point>,
    /// The way it begins, and the way back from its end.
    begin: Vec2,
    end: Vec2,
}

struct Line {
    runs: Vec<Run>,
    closed: bool,
    /// It has no corner: its end goes on into its beginning.
    round: bool,
}

fn is_straight(c: &CubicBez) -> bool {
    c.p1 == c.p0 && c.p2 == c.p3
}

/// The way `c` begins, and with `back` the way back from its end.
fn way(c: &CubicBez, back: bool) -> Vec2 {
    let [a, b, d, e] = match back {
        false => [c.p0, c.p1, c.p2, c.p3],
        true => [c.p3, c.p2, c.p1, c.p0],
    };
    let all = [b - a, d - a, e - a];
    let way = all.into_iter().find(|v| v.hypot() > 1e-9);
    way.map_or(Vec2::new(1.0, 0.0), Vec2::normalize)
}

/// The curves of a contour.
fn curves(contour: &Contour) -> Vec<CubicBez> {
    let all = &contour.anchors;
    let next = all.iter().skip(1).chain(contour.closed.then(|| &all[0]));
    let point = |p: [f64; 2], by: [f64; 2]| Point::new(p[0] + by[0], p[1] + by[1]);
    all.iter()
        .zip(next)
        .map(|(a, b)| {
            CubicBez::new(
                point(a.at, [0.0; 2]),
                point(a.at, a.out),
                point(b.at, b.into),
                point(b.at, [0.0; 2]),
            )
        })
        .collect()
}

impl Line {
    /// `corner`: a corner whose angle is less than this many degrees stays one.
    fn of(contour: &Contour, corner: f64) -> Option<Self> {
        if contour.anchors.len() < 2 {
            return None;
        }
        let mut all = curves(contour);
        // The angle at the end of this one: 180, it goes straight on.
        let angle = |a: &CubicBez, b: &CubicBez| {
            let (back, on) = (way(a, true), way(b, false));
            back.dot(on).clamp(-1.0, 1.0).acos().to_degrees()
        };
        let count = all.len();
        let is_corner = |i: usize| angle(&all[i], &all[(i + 1) % count]) < corner;
        // Which curves end in a corner. (The end of an open one is one anyhow.)
        let mut ends: Vec<usize> = (0..count).filter(|i| is_corner(*i)).collect();
        let round = contour.closed && ends.is_empty();
        if let (true, Some(first)) = (contour.closed, ends.first().copied()) {
            // It begins behind its first corner, and ends there.
            all.rotate_left((first + 1) % count);
            ends = ends[1..].iter().map(|i| i - first - 1).collect();
        }
        ends.retain(|i| *i + 1 < count);
        let mut runs = Vec::new();
        let mut from = 0;
        for end in ends.into_iter().chain([count - 1]) {
            let own = all[from..=end].to_vec();
            from = end + 1;
            let mut points = vec![own[0].p0];
            for c in &own {
                let steps = if is_straight(c) { STRAIGHT } else { CURVE };
                points.extend((1..=steps).map(|i| c.eval(i as f64 / steps as f64)));
            }
            let (mut begin, mut end) = (way(&own[0], false), way(&own[own.len() - 1], true));
            if round {
                // (One way through the place where it begins.)
                let through = begin - end;
                if through.hypot() > 1e-9 {
                    begin = through.normalize();
                    end = -begin;
                }
            }
            runs.push(Run {
                own,
                points,
                begin,
                end,
            });
        }
        Some(Line {
            runs,
            closed: contour.closed,
            round,
        })
    }

    /// With curves that are not farther from it than `error`; `fewer`: only where these are fewer.
    fn fitted(&self, error: f64, fewer: bool) -> Vec<Vec<CubicBez>> {
        let one = |run: &Run| {
            if let [only] = run.own.as_slice()
                && is_straight(only)
            {
                return run.own.clone();
            }
            // (What lies on a straight line is one.)
            if let [first, last] = without_near(&run.points, 1e-6 * error.max(1.0)).as_slice()
                && first != last
            {
                return vec![CubicBez::new(*first, *first, *last, *last)];
            }
            let new = fit::run(&run.points, run.begin, run.end, error);
            match fewer && new.len() >= run.own.len() {
                true => run.own.clone(),
                false => new,
            }
        };
        self.runs.iter().map(one).collect()
    }

    /// Straight from anchor to anchor, without those that are not farther than `error` beside that.
    fn straight(&self, error: f64) -> Vec<Vec<CubicBez>> {
        let one = |run: &Run| {
            let mut points: Vec<Point> = run.own.iter().map(|c| c.p0).collect();
            points.extend(run.own.last().map(|c| c.p3));
            let kept = without_near(&points, error);
            let pairs = kept.windows(2);
            pairs
                .map(|p| CubicBez::new(p[0], p[0], p[1], p[1]))
                .collect()
        };
        self.runs.iter().map(one).collect()
    }

    fn contour(&self, runs: &[Vec<CubicBez>]) -> Contour {
        let mut anchors: Vec<Anchor> = Vec::new();
        let own = |by: Vec2| [by.x, by.y];
        for run in runs {
            for (i, c) in run.iter().enumerate() {
                let smooth = i > 0 && !(is_straight(c) && is_straight(&run[i - 1]));
                match anchors.last_mut() {
                    Some(last) => {
                        last.out = own(c.p1 - c.p0);
                        last.smooth = smooth;
                    }
                    None => anchors.push(Anchor {
                        out: own(c.p1 - c.p0),
                        smooth: self.round,
                        ..Anchor::corner([c.p0.x, c.p0.y])
                    }),
                }
                anchors.push(Anchor {
                    into: own(c.p2 - c.p3),
                    ..Anchor::corner([c.p3.x, c.p3.y])
                });
            }
        }
        if self.closed && anchors.len() > 1 {
            // (Its end is its beginning.)
            if let Some(last) = anchors.pop() {
                anchors[0].into = last.into;
            }
        }
        Contour {
            closed: self.closed,
            anchors,
        }
    }
}

/// `points` without those that are not farther than `error` beside the line between the others.
fn without_near(points: &[Point], error: f64) -> Vec<Point> {
    let mut keep = vec![false; points.len()];
    let Some(last) = points.len().checked_sub(1) else {
        return Vec::new();
    };
    (keep[0], keep[last]) = (true, true);
    let mut open = vec![(0, last)];
    while let Some((a, b)) = open.pop() {
        let along = points[b] - points[a];
        let far = |p: Point| {
            let by = p - points[a];
            match along.hypot() > 1e-12 {
                true => by.cross(along).abs() / along.hypot(),
                false => by.hypot(),
            }
        };
        let between = (a + 1..b).map(|i| (far(points[i]), i));
        let worst = between.max_by(|x, y| x.0.total_cmp(&y.0));
        if let Some((_, i)) = worst.filter(|(far, _)| *far > error) {
            keep[i] = true;
            open.extend([(a, i), (i, b)]);
        }
    }
    let kept = points.iter().zip(keep).filter(|(_, keep)| *keep);
    kept.map(|(p, _)| *p).collect()
}

fn count(contours: &[Contour]) -> usize {
    contours.iter().map(|c| c.anchors.len()).sum()
}

fn size(contours: &[Contour]) -> f64 {
    let outline = bae_model::outline::Outline::new(contours.to_vec());
    let is: Rect = crate::place::bez_path(&outline).bounding_box();
    is.width().hypot(is.height())
}

/// `contours` with about as many anchors as `curve` (0 to 1) leaves. Illustrator 30.1 left 11 of 21
/// at 75 percent and 20 at 100 of a line of 21 anchors.
fn simplified(contours: &[Contour], curve: f64, corner: f64, straight: bool) -> Vec<Contour> {
    let lines: Vec<Option<Line>> = contours.iter().map(|c| Line::of(c, corner)).collect();
    let ends = |line: &Option<Line>| match line {
        Some(line) => line.runs.len() + usize::from(!line.closed),
        None => 1,
    };
    let least: usize = lines.iter().map(ends).sum();
    let more = count(contours).saturating_sub(least) as f64;
    let wanted = least + (more * 0.95 * curve.clamp(0.0, 1.0).powf(2.4)).round() as usize;
    let with = |error: f64| -> Vec<Contour> {
        let one = |(line, was): (&Option<Line>, &Contour)| match line {
            Some(line) => {
                let runs = match straight {
                    true => line.straight(error),
                    false => line.fitted(error, true),
                };
                line.contour(&runs)
            }
            None => was.clone(),
        };
        lines.iter().zip(contours).map(one).collect()
    };
    let size = size(contours).max(1e-6);
    // The least error that leaves so many, between nothing and a fifth of its size.
    let (mut low, mut high) = ((size * 1e-6).ln(), (size * 0.2).ln());
    let mut best = with(high.exp());
    for _ in 0..24 {
        let middle = (low + high) / 2.0;
        let now = with(middle.exp());
        match count(&now) <= wanted {
            true => (high, best) = (middle, now),
            false => low = middle,
        }
    }
    best
}

/// `contours` with smooth curves instead of all but the sharpest corners; `much`: 0 to 1.
fn smoothed(contours: &[Contour], much: f64) -> Vec<Contour> {
    // (At all of it a line of 21 anchors has four of them in Illustrator 30.1, and is nowhere
    // farther than a point beside where it was.)
    let error = size(contours) * 0.005 * much;
    let one = |was: &Contour| match Line::of(was, 180.0 * (1.0 - much)) {
        Some(line) if much > 0.0 => line.contour(&line.fitted(error, false)),
        _ => was.clone(),
    };
    contours.iter().map(one).collect()
}

/// What was done to paths, and how many anchors they had and have.
#[derive(Clone, Debug, Serialize, JsonSchema)]
pub struct FewerOutput {
    pub paths: Vec<PrimPath>,
    pub before: usize,
    pub after: usize,
}

fn each(
    tx: &mut Transaction<'_>,
    objects: &[PrimPath],
    to: impl Fn(&[Contour]) -> Vec<Contour>,
) -> Result<FewerOutput, CommandError> {
    let paths = paths_of(tx.stage(), objects)?;
    let (mut before, mut after) = (0, 0);
    for path in &paths {
        let was = contours(tx.stage(), path)?;
        let now = to(&was);
        before += count(&was);
        after += count(&now);
        if now != was {
            write(tx, path, now)?;
        }
    }
    Ok(FewerOutput {
        paths,
        before,
        after,
    })
}

pub struct SimplifyPaths;

#[derive(Deserialize, JsonSchema)]
pub struct SimplifyPathsParams {
    /// Paths; of groups and layers those in them.
    pub objects: Vec<PrimPath>,
    /// Percent: 0 leaves the fewest anchors, 100 all but a few of them.
    pub curve: f64,
    /// Degrees: a corner sharper than this stays one.
    pub corner: f64,
    /// Straight lines from anchor to anchor.
    #[serde(default)]
    pub straight: bool,
}

impl Command for SimplifyPaths {
    type Params = SimplifyPathsParams;
    type Output = FewerOutput;
    const ID: &'static str = "art.simplify";
    const TITLE: &'static str = "Simplify";
    const DESCRIPTION: &'static str = "Take anchors away from paths of a drawing that they do not need to look nearly the same. Returns how many they had and have.";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<FewerOutput, CommandError> {
        finite("how much it is simplified", &[p.curve, p.corner])?;
        each(tx, &p.objects, |was| {
            simplified(was, p.curve / 100.0, p.corner, p.straight)
        })
    }
}

pub struct SmoothPaths;

#[derive(Deserialize, JsonSchema)]
pub struct SmoothPathsParams {
    /// Paths; of groups and layers those in them.
    pub objects: Vec<PrimPath>,
    /// Percent; 0 changes nothing.
    pub amount: f64,
}

impl Command for SmoothPaths {
    type Params = SmoothPathsParams;
    type Output = FewerOutput;
    const ID: &'static str = "art.smooth_paths";
    const TITLE: &'static str = "Smooth";
    const DESCRIPTION: &'static str = "Have paths of a drawing go on smoothly at their corners, the more the sharper ones, too. Returns how many anchors they had and have.";

    fn run(&self, tx: &mut Transaction<'_>, p: Self::Params) -> Result<FewerOutput, CommandError> {
        finite("how smooth it gets", &[p.amount])?;
        let much = (p.amount / 100.0).clamp(0.0, 1.0);
        each(tx, &p.objects, |was| smoothed(was, much))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The line of the measurements (docs/reference/ai/interaction: simplify.md, smooth.md).
    fn line() -> Contour {
        let down = [
            0, 10, 19, 24, 28, 30, 27, 24, 18, 10, 0, -7, -16, -24, -29, -30, -27, -23, -17, -8, 0,
        ];
        let one =
            |(i, y): (usize, i32)| Anchor::corner([200.0 + 16.0 * i as f64, 330.0 + f64::from(y)]);
        Contour {
            closed: false,
            anchors: down.into_iter().enumerate().map(one).collect(),
        }
    }

    fn polygon(points: &[[f64; 2]]) -> Contour {
        Contour {
            closed: true,
            anchors: points.iter().map(|p| Anchor::corner(*p)).collect(),
        }
    }

    #[test]
    fn as_many_anchors_stay_as_in_illustrator() {
        for (curve, wanted) in [(0.75, 11), (1.0, 20)] {
            let is = simplified(&[line()], curve, 150.0, false);
            let count = is[0].anchors.len();
            assert!(count <= wanted && count + 6 >= wanted, "{curve}: {count}");
        }
        let least = simplified(&[line()], 0.0, 150.0, false);
        assert_eq!(least[0].anchors.len(), 2);
        let straight = simplified(&[line()], 0.5, 150.0, true);
        let all = &straight[0].anchors;
        assert!(all.len() < 21 && all.iter().all(|a| a.out == [0.0; 2]));
        // (Its ends stay where they are.)
        assert_eq!(
            [all[0].at, all[all.len() - 1].at],
            [[200.0, 330.0], [520.0, 330.0]]
        );
    }

    #[test]
    fn a_smooth_line_has_few_anchors_and_is_near_the_old_one() {
        let is = smoothed(&[line()], 1.0);
        let anchors = &is[0].anchors;
        assert!((3..=6).contains(&anchors.len()), "{anchors:?}");
        assert!(anchors[1..anchors.len() - 1].iter().all(|a| a.smooth));
        assert_eq!(smoothed(&[line()], 0.0), [line()]);
    }

    /// Corners are kept, wherever the contour begins; a round one stays round.
    #[test]
    fn corners_stay() {
        let square = [[0.0, 0.0], [100.0, 0.0], [100.0, 100.0], [0.0, 100.0]];
        // (With an anchor more in the middle of each side.)
        for first in 0..8 {
            let mut points: Vec<[f64; 2]> = Vec::new();
            for i in 0..4 {
                let (a, b) = (square[i], square[(i + 1) % 4]);
                points.extend([a, [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0]]);
            }
            points.rotate_left(first);
            let is = simplified(&[polygon(&points)], 0.0, 150.0, false);
            let mut at: Vec<[f64; 2]> = is[0].anchors.iter().map(|a| a.at).collect();
            at.sort_by(|a, b| a[0].total_cmp(&b[0]).then(a[1].total_cmp(&b[1])));
            let corners = [[0.0, 0.0], [0.0, 100.0], [100.0, 0.0], [100.0, 100.0]];
            assert_eq!(at, corners, "{first}");
            assert!(is[0].closed && is[0].anchors.iter().all(|a| !a.smooth));
        }
        let round = |i: usize| {
            let a = i as f64 / 24.0 * std::f64::consts::TAU;
            [a.cos() * 50.0, a.sin() * 50.0]
        };
        let circle: Vec<[f64; 2]> = (0..24).map(round).collect();
        let is = simplified(&[polygon(&circle)], 0.2, 150.0, false);
        let anchors = &is[0].anchors;
        assert!(anchors.len() < 10, "{anchors:?}");
        assert!(
            is[0].closed && anchors.iter().all(|a| a.smooth),
            "{anchors:?}"
        );
    }
}
