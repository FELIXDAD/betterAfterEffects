//! The tools that push outlines about with a round brush: warp, twirl, pucker, bloat, and those that
//! give them points and folds. What the brush comes near becomes a row of dots, which it moves;
//! the rest of an outline stays as it is. In the end the dots are curves again.

use bae_model::outline::{Contour, Outline};
use bae_vector::kurbo::{
    Affine, BezPath, CubicBez, ParamCurve as _, ParamCurveArclen as _, ParamCurveExtrema as _,
    Point, Rect, Vec2,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::{fit, place};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Push {
    /// Along with the brush.
    #[default]
    Warp,
    /// Around its middle.
    Twirl,
    /// To its middle.
    Pucker,
    /// Away from it.
    Bloat,
    /// Arcs towards its middle.
    Scallop,
    /// Points away from it.
    Crystallize,
    /// Up and down, left and right.
    Wrinkle,
}

/// What the brush is like.
#[derive(Clone, Copy, Debug, PartialEq, Deserialize, Serialize, JsonSchema)]
#[serde(default)]
pub struct Brush {
    pub push: Push,
    /// Points.
    pub width: f64,
    pub height: f64,
    /// Degrees, against the clock.
    pub angle: f64,
    /// Percent.
    pub intensity: f64,
    /// 1 to 10: how close the dots are.
    pub detail: f64,
    /// 0.2 to 100: how far the curves may be from the dots.
    pub simplify: f64,
    /// Degrees a second, in the middle of the brush.
    pub twirl: f64,
    /// 0 to 15: how many folds.
    pub complexity: f64,
    /// Percent.
    pub horizontal: f64,
    pub vertical: f64,
}

impl Default for Brush {
    /// (Illustrator's.)
    fn default() -> Self {
        Brush {
            push: Push::Warp,
            width: 100.0,
            height: 100.0,
            angle: 0.0,
            intensity: 50.0,
            detail: 2.0,
            simplify: 50.0,
            twirl: 40.0,
            complexity: 1.0,
            horizontal: 0.0,
            vertical: 100.0,
        }
    }
}

/// The brush was here, for so long, in seconds.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stay {
    pub at: Point,
    pub time: f64,
}

/// More dots than these a contour does not get.
const MOST: usize = 20_000;
/// How much faster than its number says a brush works that stays in one place.
const FAST: f64 = 4.0;

impl Brush {
    /// From the drawing to where it is a circle of 1 around its middle.
    fn round(&self, middle: Point) -> Affine {
        let half = Vec2::new(self.width.max(0.01) / 2.0, self.height.max(0.01) / 2.0);
        Affine::scale_non_uniform(1.0 / half.x, 1.0 / half.y)
            * Affine::rotate(self.angle.to_radians())
            * Affine::translate(-middle.to_vec2())
    }

    /// What it covers there.
    pub fn covers(&self, middle: Point) -> Rect {
        let circle = Rect::new(-1.0, -1.0, 1.0, 1.0);
        self.round(middle).inverse().transform_rect_bbox(circle)
    }

    fn step(&self) -> f64 {
        let small = self.width.min(self.height).max(0.1);
        small / 10.0 / self.detail.clamp(1.0, 10.0)
    }

    /// Where a dot goes in a step of the brush. `along`: how far along its outline it is.
    fn moved(&self, dot: Point, along: f64, last: Point, now: Stay) -> Point {
        let round = self.round(now.at);
        let far = (round * dot).to_vec2().hypot();
        if far >= 1.0 {
            return dot;
        }
        // Full in the middle, nothing at the edge.
        let part = (1.0 - far * far).powi(2) * self.intensity.clamp(0.0, 100.0) / 100.0;
        let much = (part * now.time * FAST).min(0.9);
        let by = dot - now.at;
        // One fold after the other along the outline, 0 to 1 and back.
        let fold = || {
            let long = self.width.min(self.height) / 2.0 / (1.0 + self.complexity.max(0.0));
            let at = along / long.max(1e-6);
            1.0 - (2.0 * at.rem_euclid(1.0) - 1.0).abs()
        };
        match self.push {
            Push::Warp => dot + (now.at - last) * (part * 1.6).min(1.0),
            Push::Twirl => {
                // (Against the clock.)
                let turn = -self.twirl.to_radians() * part * now.time * FAST;
                Affine::rotate_about(turn, now.at) * dot
            }
            Push::Pucker => dot - by * much,
            Push::Bloat => {
                // (Not beyond the edge: there it comes to rest.)
                dot + by * (much * (1.0 - far) / far.max(0.05)).min(1.0)
            }
            Push::Scallop => dot - by * (much * (1.0 - (fold() - 1.0).powi(2)).max(0.0).sqrt()),
            Push::Crystallize => dot + by * (much * fold().powi(3)),
            Push::Wrinkle => {
                let long = self.width.min(self.height) / 4.0 / (1.0 + self.complexity.max(0.0));
                let at = (along / long.max(1e-6)).floor() as i64;
                let size = Vec2::new(
                    noise(at * 2) * self.width * self.horizontal / 100.0,
                    noise(at * 2 + 1) * self.height * self.vertical / 100.0,
                );
                dot + size * (much * 0.5)
            }
        }
    }
}

/// From -1 to 1, the same for the same `i`.
fn noise(i: i64) -> f64 {
    let mut x = (i as u64).wrapping_add(0x9e37_79b9_7f4a_7c15);
    x = (x ^ (x >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    ((x ^ (x >> 31)) >> 11) as f64 / (1u64 << 52) as f64 - 1.0
}

/// A piece of an outline: as it was, or dots, each with how far along the outline it was.
#[derive(Clone, Debug)]
enum Piece {
    Kept(CubicBez),
    Dots(Vec<(Point, f64)>),
}

#[derive(Clone, Debug)]
struct Line {
    pieces: Vec<Piece>,
    closed: bool,
    /// The brush was never near.
    same: Contour,
    touched: bool,
}

/// An outline that is pushed about, in the drawing's coordinates.
#[derive(Clone, Debug)]
pub struct Soft {
    lines: Vec<Line>,
}

impl Soft {
    pub fn new(outline: &Outline) -> Self {
        let line = |contour: &Contour| {
            let one = place::bez_path(&Outline::new(vec![contour.clone()]));
            let pieces = one.segments().map(|s| Piece::Kept(s.to_cubic()));
            Line {
                pieces: pieces.collect(),
                closed: contour.closed,
                same: contour.clone(),
                touched: false,
            }
        };
        Soft {
            lines: outline.contours.iter().map(line).collect(),
        }
    }

    /// The brush went from `last` to `now`. `true`: something of it is elsewhere.
    pub fn push(&mut self, brush: &Brush, last: Point, now: Stay) -> bool {
        let area = brush.covers(now.at);
        let step = brush.step();
        let mut any = false;
        for line in &mut self.lines {
            let mut along = 0.0;
            let mut count = 0;
            for piece in &mut line.pieces {
                match piece {
                    Piece::Kept(c) if c.bounding_box().overlaps(area) => {
                        *piece = Piece::Dots(dots(c, along, step));
                        line.touched = true;
                    }
                    Piece::Kept(c) => {
                        along += c.arclen(0.01);
                        continue;
                    }
                    Piece::Dots(_) => {}
                }
                let Piece::Dots(all) = piece else { continue };
                along = all.last().map_or(along, |(_, far)| *far);
                count += all.len();
                for (dot, far) in all.iter_mut() {
                    let is = brush.moved(*dot, *far, last, now);
                    any |= is != *dot;
                    *dot = is;
                }
                if count < MOST {
                    *all = closer(std::mem::take(all), area, step);
                }
            }
            // (Two pieces have the dot between them both: it is in one place.)
            join(&mut line.pieces, line.closed);
        }
        any
    }

    pub fn is_touched(&self) -> bool {
        self.lines.iter().any(|line| line.touched)
    }

    /// As it is now, to be seen.
    pub fn path(&self) -> BezPath {
        let mut out = BezPath::new();
        for line in &self.lines {
            let mut first = true;
            for piece in &line.pieces {
                match piece {
                    Piece::Kept(c) => {
                        if std::mem::take(&mut first) {
                            out.move_to(c.p0);
                        }
                        out.curve_to(c.p1, c.p2, c.p3);
                    }
                    Piece::Dots(all) => {
                        for (dot, _) in all {
                            match std::mem::take(&mut first) {
                                true => out.move_to(*dot),
                                false => out.line_to(*dot),
                            }
                        }
                    }
                }
            }
            if line.closed && !first {
                out.close_path();
            }
        }
        out
    }

    /// Curves again, as far from the dots as the brush lets them be.
    pub fn outline(&self, brush: &Brush) -> Outline {
        let error = (brush.simplify.clamp(0.2, 100.0) / 100.0).max(0.02);
        Outline::new(self.lines.iter().map(|line| line.contour(error)).collect())
    }
}

/// `c` as dots that are not farther from each other than `step`; `along`: how far along the outline
/// it begins.
fn dots(c: &CubicBez, along: f64, step: f64) -> Vec<(Point, f64)> {
    let long = c.arclen(0.01);
    let count = ((long / step).ceil() as usize).clamp(2, MOST);
    let at = |i: usize| {
        let part = i as f64 / count as f64;
        let t = match i {
            0 => 0.0,
            _ if i == count => 1.0,
            _ => c.inv_arclen(long * part, 0.01),
        };
        (c.eval(t), along + long * part)
    };
    (0..=count).map(at).collect()
}

/// With one more dot between two in `area` that are farther from each other than `step`.
fn closer(all: Vec<(Point, f64)>, area: Rect, step: f64) -> Vec<(Point, f64)> {
    let far = |a: Point, b: Point| {
        let near = area.contains(a) || area.contains(b);
        near && a.distance(b) > step * 2.0
    };
    if !all.windows(2).any(|p| far(p[0].0, p[1].0)) {
        return all;
    }
    let mut out = Vec::with_capacity(all.len() + 16);
    for pair in all.windows(2) {
        let ((a, from), (b, to)) = (pair[0], pair[1]);
        out.push((a, from));
        if far(a, b) {
            out.push((a.midpoint(b), (from + to) / 2.0));
        }
    }
    out.extend(all.last().copied());
    out
}

/// Has each piece begin where the one before it ends.
fn join(pieces: &mut [Piece], closed: bool) {
    let end = |piece: &Piece| match piece {
        Piece::Kept(c) => Some(c.p3),
        Piece::Dots(all) => all.last().map(|(p, _)| *p),
    };
    let begin = |piece: &mut Piece, at: Point| match piece {
        // (Its handle goes with it.)
        Piece::Kept(c) => {
            let by = at - c.p0;
            (c.p0, c.p1) = (at, c.p1 + by);
        }
        Piece::Dots(all) => {
            if let Some(first) = all.first_mut() {
                first.0 = at;
            }
        }
    };
    for i in 1..pieces.len() {
        let (before, after) = pieces.split_at_mut(i);
        if let Some(at) = before.last().and_then(end) {
            begin(&mut after[0], at);
        }
    }
    if closed
        && let Some(at) = pieces.last().and_then(end)
        && let Some(first) = pieces.first_mut()
    {
        begin(first, at);
    }
}

impl Line {
    fn contour(&self, error: f64) -> Contour {
        if !self.touched {
            return self.same.clone();
        }
        let points = |piece: &Piece| match piece {
            Piece::Dots(all) => all.iter().map(|(p, _)| *p).collect::<Vec<_>>(),
            Piece::Kept(_) => Vec::new(),
        };
        // (How sharp a turn is still none: folds and points are to stay.)
        const CORNER: f64 = 0.5;
        if self.pieces.iter().all(|p| matches!(p, Piece::Dots(_))) {
            let mut all: Vec<Point> = Vec::new();
            for piece in &self.pieces {
                all.extend(points(piece).into_iter().skip(usize::from(!all.is_empty())));
            }
            return fit::along_with(&all, error, self.closed, CORNER);
        }
        // It begins with a piece that is as it was, that no dots go over its end.
        let first = self.pieces.iter().position(|p| matches!(p, Piece::Kept(_)));
        let mut pieces = self.pieces.clone();
        if self.closed {
            pieces.rotate_left(first.unwrap_or(0));
        }
        let mut out: Vec<CubicBez> = Vec::new();
        let mut run: Vec<Point> = Vec::new();
        let flush = |run: &mut Vec<Point>, out: &mut Vec<CubicBez>| {
            if run.len() > 1 {
                let is = fit::along_with(run, error, false, CORNER);
                let path = place::bez_path(&Outline::new(vec![is]));
                out.extend(path.segments().map(|s| s.to_cubic()));
            }
            run.clear();
        };
        for piece in &pieces {
            match piece {
                Piece::Kept(c) => {
                    flush(&mut run, &mut out);
                    out.push(*c);
                }
                Piece::Dots(_) => {
                    let more = points(piece);
                    run.extend(more.into_iter().skip(usize::from(!run.is_empty())));
                }
            }
        }
        flush(&mut run, &mut out);
        contour_of(&out, self.closed)
    }
}

/// `curves`, each of which begins where the one before it ends.
fn contour_of(curves: &[CubicBez], closed: bool) -> Contour {
    let mut path = BezPath::new();
    for (i, c) in curves.iter().enumerate() {
        if i == 0 {
            path.move_to(c.p0);
        }
        match c.p1 == c.p0 && c.p2 == c.p3 {
            true => path.line_to(c.p3),
            false => path.curve_to(c.p1, c.p2, c.p3),
        }
    }
    if closed {
        path.close_path();
    }
    let outline = crate::commands::new_outline(&path);
    outline.contours.into_iter().next().unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use bae_vector::kurbo::Shape as _;

    /// 200 wide and high, with a corner at 0, 0.
    fn square() -> Outline {
        let numbers = crate::shape::Numbers {
            size: [200.0; 2],
            ..Default::default()
        };
        let own = crate::shape::of("rectangle", &numbers).unwrap();
        let path = Affine::translate((100.0, 100.0)) * place::bez_path(&own);
        crate::commands::new_outline(&path)
    }

    fn go(push: Push, way: &[[f64; 2]], time: f64) -> (Outline, Brush) {
        let brush = Brush {
            push,
            ..Brush::default()
        };
        let mut soft = Soft::new(&square());
        let mut last = Point::new(way[0][0], way[0][1]);
        for [x, y] in way {
            let at = Point::new(*x, *y);
            soft.push(&brush, last, Stay { at, time });
            last = at;
        }
        (soft.outline(&brush), brush)
    }

    fn bounds(outline: &Outline) -> Rect {
        place::bez_path(outline).bounding_box()
    }

    #[test]
    fn a_warp_takes_the_outline_along() {
        // Over the middle of the right side, to the right.
        let way: Vec<[f64; 2]> = (0..=20)
            .map(|i| [180.0 + f64::from(i) * 2.0, 100.0])
            .collect();
        let (is, _) = go(Push::Warp, &way, 0.02);
        let all = bounds(&is);
        assert!((205.0..245.0).contains(&all.x1), "{all:?}");
        assert!(
            all.x0.abs() < 1e-9 && all.y0.abs() < 1e-9,
            "the rest stays: {all:?}"
        );
        // The three other sides are as they were.
        let anchors = &is.contours[0].anchors;
        for corner in [[0.0, 0.0], [0.0, 200.0], [200.0, 0.0], [200.0, 200.0]] {
            assert!(anchors.iter().any(|a| a.at == corner), "{corner:?}");
        }
        assert!(anchors.len() < 30, "{}", anchors.len());
    }

    #[test]
    fn a_brush_that_is_not_near_changes_nothing() {
        let (is, _) = go(Push::Bloat, &[[500.0, 500.0]], 1.0);
        assert_eq!(is, square());
    }

    #[test]
    fn corners_go_to_the_middle_of_a_pucker_and_away_from_that_of_a_bloat() {
        let still = vec![[20.0, 20.0]; 30];
        let area = |push| place::bez_path(&go(push, &still, 0.02).0).area().abs();
        let was = 40_000.0;
        assert!(area(Push::Pucker) < was - 50.0, "{}", area(Push::Pucker));
        assert!(area(Push::Bloat) > was + 50.0, "{}", area(Push::Bloat));
        for push in [Push::Twirl, Push::Scallop, Push::Crystallize, Push::Wrinkle] {
            let (is, brush) = go(push, &still, 0.02);
            assert_ne!(is, square(), "{push:?}");
            let all = bounds(&is);
            let around = brush.covers(Point::new(20.0, 20.0)).inflate(60.0, 60.0);
            assert!(
                all.x1 <= 200.0 + 1e-6 && all.y1 <= 200.0 + 1e-6,
                "{push:?} {all:?}"
            );
            assert!(
                all.x0 >= around.x0 && all.y0 >= around.y0,
                "{push:?} {all:?}"
            );
        }
    }
}
