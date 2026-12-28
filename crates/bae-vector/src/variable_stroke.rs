//! Strokes whose width changes along the path: AE's Taper and Wave
//! (AE-SHP-021, AE-SHP-022). The widths below reproduce AE 26.2.1's, read
//! off its renders column by column; the outline is filled non-zero.

use std::f64::consts::{PI, TAU};
use std::hash::{Hash, Hasher};

use kurbo::{Arc, BezPath, PathEl, PathSeg, Point, Vec2};

use crate::paint::{LineCap, LineJoin, StrokeStyle, hash_f64};

/// Taper: the stroke narrows towards its ends.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Taper {
    /// Lengths in pixels of the stroke's group space, not percent of the path.
    pub pixels: bool,
    pub start_length: f64,
    pub end_length: f64,
    /// Percent of the stroke's width, at the very ends.
    pub start_width: f64,
    pub end_width: f64,
    /// Percent: 0 straight, above rounder, below pointier.
    pub start_ease: f64,
    pub end_ease: f64,
}

/// How many waves a [`Wave`] makes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum WaveLength {
    /// One every so many pixels.
    Pixels(f64),
    /// So many along the path.
    Cycles(f64),
}

/// Wave: the width swings between full and less.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Wave {
    /// Percent of the width taken off where the wave is narrowest.
    pub amount: f64,
    pub length: WaveLength,
    /// Degrees; 360 moves the wave by the whole path.
    pub phase: f64,
}

impl Default for Wave {
    fn default() -> Self {
        Wave {
            amount: 0.0,
            length: WaveLength::Pixels(100.0),
            phase: 0.0,
        }
    }
}

/// The width along a stroke, as a factor of its Stroke Width.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct WidthProfile {
    pub taper: Taper,
    pub wave: Wave,
}

/// AE's taper ease: a Bezier from (0, 0) to (1, 1) with handles (0, e) and
/// (1 − e, 1) for a positive ease `e`, turned around for a negative one.
fn ease(u: f64, e: f64) -> f64 {
    if e < 0.0 {
        return 1.0 - ease(1.0 - u, -e);
    }
    if e == 0.0 {
        return u;
    }
    let (mut lo, mut hi) = (0.0, 1.0);
    for _ in 0..40 {
        let t = 0.5 * (lo + hi);
        if ease_at(t, e).0 < u {
            lo = t;
        } else {
            hi = t;
        }
    }
    ease_at(0.5 * (lo + hi), e).1
}

/// The ease curve at its own parameter: how far along the taper, how wide.
fn ease_at(t: f64, e: f64) -> (f64, f64) {
    let s = 1.0 - t;
    let (a, b, c) = (3.0 * s * s * t, 3.0 * s * t * t, t * t * t);
    (b * (1.0 - e) + c, a * e + b + c)
}

impl WidthProfile {
    /// The stroke has one width all along.
    pub fn is_uniform(&self) -> bool {
        let t = &self.taper;
        t.start_length <= 0.0 && t.end_length <= 0.0 && self.wave.amount <= 0.0
    }

    /// The taper's lengths on a path of length `total`.
    fn tapers(&self, total: f64) -> (f64, f64) {
        let t = &self.taper;
        let k = if t.pixels { 1.0 } else { total / 100.0 };
        (t.start_length.max(0.0) * k, t.end_length.max(0.0) * k)
    }

    /// The waves up to `s` on a path of length `total`.
    fn turns(&self, s: f64, total: f64) -> f64 {
        let along = s + self.wave.phase / 360.0 * total;
        match self.wave.length {
            WaveLength::Pixels(px) if px > 0.0 => along / px,
            WaveLength::Cycles(n) if total > 0.0 => along / total * n,
            _ => 0.0,
        }
    }

    /// The width at `s` of a path of length `total` (0–1). Both tapers and
    /// the wave multiply. Past an end of the path its own taper goes on
    /// narrowing (the caps follow it), the other one is over.
    pub fn factor(&self, s: f64, total: f64) -> f64 {
        let t = &self.taper;
        let side = |d: f64, length: f64, width: f64, e: f64| {
            if length <= 0.0 || d >= length {
                return 1.0;
            }
            let w = (width / 100.0).clamp(0.0, 1.0);
            let u = (d.abs() / length).min(1.0);
            w + (1.0 - w) * ease(u, (e / 100.0).clamp(-1.0, 1.0)) * d.signum()
        };
        let (start, end) = self.tapers(total);
        let tapered = side(s, start, t.start_width, t.start_ease)
            * side(total - s, end, t.end_width, t.end_ease);
        let amount = (self.wave.amount / 100.0).clamp(0.0, 1.0);
        let wave = if amount > 0.0 {
            1.0 - amount * (0.5 + 0.5 * (TAU * self.turns(s, total)).cos())
        } else {
            1.0
        };
        (tapered * wave).max(0.0)
    }

    /// Where the width has to be looked at for straight edges between to
    /// stay close to it.
    fn breaks(&self, total: f64) -> Vec<f64> {
        const EASE: usize = 32;
        const WAVE: f64 = 32.0;
        const MOST: f64 = 20_000.0;
        let mut out = Vec::new();
        let (start, end) = self.tapers(total);
        let t = &self.taper;
        for (length, e, from_end) in [(start, t.start_ease, false), (end, t.end_ease, true)] {
            if length <= 0.0 {
                continue;
            }
            let e = (e / 100.0).clamp(-1.0, 1.0);
            for i in 0..=EASE {
                let i = i as f64 / EASE as f64;
                let u = if e < 0.0 {
                    1.0 - ease_at(i, -e).0
                } else {
                    ease_at(i, e).0
                };
                let d = u * length;
                out.push(if from_end { total - d } else { d });
            }
        }
        if self.wave.amount > 0.0 {
            let waves = (self.turns(total, total) - self.turns(0.0, total)).abs();
            let n = (waves * WAVE).ceil().clamp(1.0, MOST) as usize;
            out.extend((0..=n).map(|i| total * i as f64 / n as f64));
        }
        out.retain(|s| *s > 0.0 && *s < total);
        out.sort_by(f64::total_cmp);
        out
    }

    pub(crate) fn hash_into(&self, h: &mut impl Hasher) {
        let (t, w) = (&self.taper, &self.wave);
        t.pixels.hash(h);
        let (cycles, length) = match w.length {
            WaveLength::Pixels(v) => (false, v),
            WaveLength::Cycles(v) => (true, v),
        };
        cycles.hash(h);
        for v in [
            t.start_length,
            t.end_length,
            t.start_width,
            t.end_width,
            t.start_ease,
            t.end_ease,
            w.amount,
            length,
            w.phase,
        ] {
            hash_f64(v, h);
        }
    }
}

/// A point of a flattened sub-path.
#[derive(Clone, Copy, Debug)]
struct Node {
    p: Point,
    /// Its distance along the sub-path.
    s: f64,
    /// Between two segments of the path (joined by the Line Join), not
    /// inside a curve.
    corner: bool,
}

struct SubPath {
    nodes: Vec<Node>,
    closed: bool,
}

/// The sub-paths of `path` as straight pieces within `tolerance`.
fn flatten(path: &BezPath, tolerance: f64) -> Vec<SubPath> {
    let mut out: Vec<SubPath> = Vec::new();
    let mut start = Point::ZERO;
    let mut last = Point::ZERO;
    let push = |out: &mut Vec<SubPath>, p: Point, corner: bool| {
        let Some(sub) = out.last_mut() else { return };
        let Some(prev) = sub.nodes.last_mut() else {
            return;
        };
        let d = p.distance(prev.p);
        if d > 1e-9 {
            let s = prev.s + d;
            sub.nodes.push(Node { p, s, corner });
        } else {
            prev.corner |= corner;
        }
    };
    for el in path.iter() {
        let segment = match el {
            PathEl::MoveTo(p) => {
                out.push(SubPath {
                    nodes: vec![Node {
                        p,
                        s: 0.0,
                        corner: true,
                    }],
                    closed: false,
                });
                (start, last) = (p, p);
                continue;
            }
            PathEl::ClosePath => {
                push(&mut out, start, true);
                if let Some(sub) = out.last_mut() {
                    sub.closed = true;
                }
                last = start;
                continue;
            }
            PathEl::LineTo(p) => {
                push(&mut out, p, true);
                last = p;
                continue;
            }
            PathEl::QuadTo(a, p) => PathSeg::Quad(kurbo::QuadBez::new(last, a, p)),
            PathEl::CurveTo(a, b, p) => PathSeg::Cubic(kurbo::CubicBez::new(last, a, b, p)),
        };
        let end = match segment {
            PathSeg::Quad(q) => q.p2,
            PathSeg::Cubic(c) => c.p3,
            PathSeg::Line(l) => l.p1,
        };
        let curve = [PathEl::MoveTo(last), segment.as_path_el()];
        kurbo::flatten(curve, tolerance, |e| {
            if let PathEl::LineTo(p) = e {
                push(&mut out, p, p == end);
            }
        });
        last = end;
    }
    out.retain(|s| s.nodes.len() > 1);
    out
}

/// `nodes` with points added at the distances `at` (sorted).
fn refine(nodes: &[Node], at: &[f64]) -> Vec<Node> {
    let mut out = Vec::with_capacity(nodes.len() + at.len());
    let mut at = at.iter().copied().peekable();
    out.push(nodes[0]);
    for w in nodes.windows(2) {
        let (a, b) = (w[0], w[1]);
        while let Some(s) = at.next_if(|s| *s < b.s - 1e-9) {
            if s > a.s + 1e-9 {
                out.push(Node {
                    p: a.p.lerp(b.p, (s - a.s) / (b.s - a.s)),
                    s,
                    corner: false,
                });
            }
        }
        out.push(b);
    }
    out
}

/// The part of `nodes` from distance `from` to `to`.
fn cut(nodes: &[Node], from: f64, to: f64) -> Vec<Node> {
    let at = |s: f64| -> Node {
        let i = nodes
            .partition_point(|n| n.s <= s)
            .clamp(1, nodes.len() - 1);
        let (a, b) = (nodes[i - 1], nodes[i]);
        let t = ((s - a.s) / (b.s - a.s)).clamp(0.0, 1.0);
        Node {
            p: a.p.lerp(b.p, t),
            s,
            corner: false,
        }
    };
    let mut out = vec![at(from)];
    out.extend(
        nodes
            .iter()
            .filter(|n| n.s > from + 1e-9 && n.s < to - 1e-9),
    );
    out.push(at(to));
    out
}

/// The stretches of a path of length `total` a dash pattern draws.
fn dashes(style: &StrokeStyle, total: f64) -> Option<Vec<(f64, f64)>> {
    let (offset, pattern) = style.drawn_dashes();
    let length: f64 = pattern.iter().sum();
    if pattern.is_empty() || length <= 0.0 {
        return None;
    }
    // More dashes than a stroke can show: solid, as wide as it is.
    if total / length * pattern.len() as f64 > 100_000.0 {
        return None;
    }
    let mut out = Vec::new();
    let mut s = -offset.rem_euclid(length);
    'path: loop {
        for (i, d) in pattern.iter().enumerate() {
            if s > total {
                break 'path;
            }
            if i % 2 == 0 && s + d >= 0.0 {
                let (a, b) = (s.max(0.0), (s + d).min(total));
                if b > a {
                    out.push((a, b));
                }
            }
            s += d;
        }
    }
    Some(out)
}

/// One point of a side of the outline: the directions, half widths and how
/// fast they change before and after it.
#[derive(Clone, Copy)]
struct Turn {
    p: Point,
    before: Vec2,
    after: Vec2,
    r_before: f64,
    r_after: f64,
    slope_before: f64,
    slope_after: f64,
    corner: bool,
}

impl Turn {
    /// The same point walked the other way.
    fn back(self) -> Turn {
        Turn {
            p: self.p,
            before: -self.after,
            after: -self.before,
            r_before: self.r_after,
            r_after: self.r_before,
            slope_before: -self.slope_after,
            slope_after: -self.slope_before,
            corner: self.corner,
        }
    }
}

/// The left of direction `d`, `r` away.
fn left(d: Vec2, r: f64) -> Vec2 {
    Vec2::new(d.y, -d.x) * r
}

fn arc(out: &mut BezPath, center: Point, from: Vec2, sweep: f64) {
    let r = from.hypot();
    if r <= 0.0 {
        return;
    }
    for el in Arc::new(center, (r, r), from.atan2(), sweep, 0.0).append_iter(0.01) {
        out.push(el);
    }
}

/// Walks past `t` on its left, joining the edges there.
fn turn(out: &mut BezPath, t: &Turn, style: &StrokeStyle) {
    let (a, b) = (left(t.before, t.r_before), left(t.after, t.r_after));
    let cross = t.before.cross(t.after);
    let dot = t.before.dot(t.after);
    out.line_to(t.p + a);
    if !t.corner || cross.abs() < 1e-6 && dot > 0.0 {
        out.line_to(t.p + b);
        return;
    }
    // Turning left, the left side is the inside of the corner.
    if cross < 0.0 {
        out.line_to(t.p);
        out.line_to(t.p + b);
        return;
    }
    match style.join {
        LineJoin::Round => {
            let sweep = cross.atan2(dot).rem_euclid(TAU);
            arc(out, t.p, a, sweep);
        }
        LineJoin::Miter => {
            let limit = style.miter_limit.max(1.0);
            // How far the corner sticks out, against the width.
            let half = ((1.0 + dot) / 2.0).max(0.0).sqrt();
            // Where the two edges meet, slanted as the width changes.
            let u = t.before + left(t.before, t.slope_before);
            let v = t.after + left(t.after, t.slope_after);
            let turned = u.cross(v);
            if half * limit >= 1.0 && cross > 1e-9 && turned > 1e-9 {
                let k = (b - a).cross(v) / turned;
                out.line_to(t.p + a + u * k);
            }
        }
        LineJoin::Bevel => {}
    }
    out.line_to(t.p + b);
}

/// Goes round the end at `t` (walking out along `before`), from its left to
/// its right, which is `other` away. `slope`: how the half width changes
/// there, outward.
fn cap(out: &mut BezPath, t: &Turn, other: f64, slope: f64, style: &StrokeStyle) {
    // (Around the middle of the two.)
    let (d, r) = (t.before, (t.r_before + other) / 2.0);
    let t = Turn {
        p: t.p + left(d, (t.r_before - other) / 2.0),
        ..*t
    };
    out.line_to(t.p + left(d, r));
    match style.cap {
        LineCap::Butt => {}
        // The circle the two edges run into: a half circle when they are
        // parallel.
        LineCap::Round => {
            let inward = d * (r * slope);
            let sweep = 2.0 * (PI / 2.0 + slope.atan());
            arc(out, t.p + inward, left(d, r) - inward, sweep);
        }
        // As long as the stroke is wide at its end, going on tapering.
        LineCap::Projecting => {
            let far = (r + slope * r).max(0.0);
            out.line_to(t.p + d * r + left(d, far));
            out.line_to(t.p + d * r - left(d, far));
        }
    }
    out.line_to(t.p - left(d, r));
}

/// The outline of `path` stroked with `style`, whose width follows its
/// profile, in the path's space.
pub fn outline(path: &BezPath, style: &StrokeStyle, tolerance: f64) -> BezPath {
    let mut out = BezPath::new();
    let half = style.width.max(0.0) / 2.0;
    if half <= 0.0 {
        return out;
    }
    for sub in flatten(path, tolerance) {
        let total = sub.nodes.last().map_or(0.0, |n| n.s);
        if total <= 0.0 {
            continue;
        }
        let nodes = refine(&sub.nodes, &style.profile.breaks(total));
        let radius = |s: f64| half * style.profile.factor(s, total);
        match dashes(style, total) {
            Some(runs) => {
                for (from, to) in runs {
                    open(&mut out, &cut(&nodes, from, to), &radius, style);
                }
            }
            None if sub.closed => ring(&mut out, &nodes, &radius, style),
            None => open(&mut out, &nodes, &radius, style),
        }
    }
    out
}

/// The outline of `path` stroked with `style` where each side has a width of
/// its own: `sides` says how far the left and the right one are from the path,
/// as factors of half the stroke's width, at a part (0–1) of each contour's
/// length. `breaks`: the parts between which straight edges are near enough.
pub fn with_sides(
    path: &BezPath,
    style: &StrokeStyle,
    breaks: &[f64],
    sides: &dyn Fn(f64) -> [f64; 2],
    tolerance: f64,
) -> BezPath {
    let mut out = BezPath::new();
    let half = style.width.max(0.0) / 2.0;
    if half <= 0.0 {
        return out;
    }
    for sub in flatten(path, tolerance) {
        let total = sub.nodes.last().map_or(0.0, |n| n.s);
        if total <= 0.0 {
            continue;
        }
        let at: Vec<f64> = breaks.iter().map(|part| part * total).collect();
        let nodes = refine(&sub.nodes, &at);
        let side = |i: usize| move |s: f64| half * sides((s / total).clamp(0.0, 1.0))[i].max(0.0);
        let (left, right) = (side(0), side(1));
        let radii: [&dyn Fn(f64) -> f64; 2] = [&left, &right];
        match dashes(style, total) {
            Some(runs) => {
                for (from, to) in runs {
                    open_between(&mut out, &cut(&nodes, from, to), radii, style);
                }
            }
            None if sub.closed => ring_between(&mut out, &nodes, radii, style),
            None => open_between(&mut out, &nodes, radii, style),
        }
    }
    out
}

/// The outline of `path` stroked with `style` when the stroke is wider than a
/// closed contour of it is long: then the inside of the stroke comes out on
/// the other side and would cancel out there, a hole AE does not leave. Every
/// piece and join is a shape of its own here, all turning the same way, to be
/// filled non-zero. `None`: the usual outline does.
pub fn merged(path: &BezPath, style: &StrokeStyle, tolerance: f64) -> Option<BezPath> {
    if style.width <= smallest_contour(path)?
        || !style.profile.is_uniform()
        || !style.dashes.is_empty()
    {
        return None;
    }
    let mut out = BezPath::new();
    let half = style.width / 2.0;
    // The far side of a tight curve is longer than the curve.
    for sub in flatten(path, tolerance / 4.0) {
        if !sub.closed {
            open(&mut out, &sub.nodes, &|_| half, style);
            continue;
        }
        let nodes = &sub.nodes;
        let dirs = directions(nodes);
        let n = dirs.len();
        for i in 0..n {
            let (p, q, d) = (nodes[i].p, nodes[i + 1].p, dirs[i]);
            let side = left(d, half);
            out.move_to(p + side);
            out.line_to(q + side);
            out.line_to(q - side);
            out.line_to(p - side);
            out.close_path();
            let t = Turn {
                p,
                before: dirs[(i + n - 1) % n],
                after: d,
                r_before: half,
                r_after: half,
                slope_before: 0.0,
                slope_after: 0.0,
                corner: nodes[i].corner,
            };
            let t = if t.before.cross(t.after) < 0.0 {
                t.back()
            } else {
                t
            };
            out.move_to(p);
            turn(&mut out, &t, style);
            out.close_path();
        }
    }
    Some(out)
}

/// The longer side of the smallest box around a closed contour of `path`.
pub fn smallest_contour(path: &BezPath) -> Option<f64> {
    let mut least: Option<f64> = None;
    let mut around: Option<kurbo::Rect> = None;
    for el in path.iter() {
        let mut grow = |points: &[Point]| {
            for p in points {
                let r = around.unwrap_or(kurbo::Rect::from_points(*p, *p));
                around = Some(r.union_pt(*p));
            }
        };
        match el {
            PathEl::MoveTo(p) => around = Some(kurbo::Rect::from_points(p, p)),
            PathEl::LineTo(p) => grow(&[p]),
            PathEl::QuadTo(a, p) => grow(&[a, p]),
            PathEl::CurveTo(a, b, p) => grow(&[a, b, p]),
            PathEl::ClosePath => {
                if let Some(r) = around {
                    let side = r.width().max(r.height());
                    least = Some(least.map_or(side, |l| l.min(side)));
                }
            }
        }
    }
    least
}

/// How the half width changes along each piece between `nodes`.
fn slopes(nodes: &[Node], radius: &dyn Fn(f64) -> f64) -> Vec<f64> {
    nodes
        .windows(2)
        .map(|w| (radius(w[1].s) - radius(w[0].s)) / (w[1].s - w[0].s))
        .collect()
}

/// The directions of the pieces between `nodes`.
fn directions(nodes: &[Node]) -> Vec<Vec2> {
    nodes
        .windows(2)
        .map(|w| (w[1].p - w[0].p).normalize())
        .collect()
}

fn open(out: &mut BezPath, nodes: &[Node], radius: &dyn Fn(f64) -> f64, style: &StrokeStyle) {
    open_between(out, nodes, [radius; 2], style);
}

/// `radii`: of the left side and of the right one.
fn open_between(
    out: &mut BezPath,
    nodes: &[Node],
    radii: [&dyn Fn(f64) -> f64; 2],
    style: &StrokeStyle,
) {
    let nodes: Vec<Node> = {
        let mut kept: Vec<Node> = Vec::with_capacity(nodes.len());
        for n in nodes {
            if kept.last().is_none_or(|k| k.p.distance(n.p) > 1e-9) {
                kept.push(*n);
            }
        }
        kept
    };
    let dirs = directions(&nodes);
    let (Some(&first), Some(&last)) = (dirs.first(), dirs.last()) else {
        return;
    };
    let side = |radius: &dyn Fn(f64) -> f64| -> Vec<Turn> {
        let slopes = slopes(&nodes, radius);
        let all = nodes.iter().enumerate();
        all.map(|(i, n)| {
            let r = radius(n.s);
            Turn {
                p: n.p,
                before: if i == 0 { first } else { dirs[i - 1] },
                after: *dirs.get(i).unwrap_or(&last),
                r_before: r,
                r_after: r,
                slope_before: slopes[i.max(1) - 1],
                slope_after: slopes[i.min(slopes.len() - 1)],
                corner: n.corner,
            }
        })
        .collect()
    };
    let [lefts, rights] = radii.map(side);
    let n = lefts.len();
    // How the half width goes on changing past each end.
    let slope = |end: f64, inside: f64| {
        let out = (end - inside).signum() * 0.01;
        let one = |radius: &dyn Fn(f64) -> f64| (radius(end + out) - radius(end)) / 0.01;
        (one(radii[0]) + one(radii[1])) / 2.0
    };
    let (s0, s1) = (nodes[0].s, nodes[n - 1].s);
    out.move_to(lefts[0].p + left(first, lefts[0].r_after));
    for t in &lefts[1..n - 1] {
        turn(out, t, style);
    }
    let end = rights[n - 1].r_before;
    cap(out, &lefts[n - 1], end, slope(s1, s0), style);
    for t in rights[1..n - 1].iter().rev() {
        turn(out, &t.back(), style);
    }
    let end = lefts[0].r_after;
    cap(out, &rights[0].back(), end, slope(s0, s1), style);
    out.close_path();
}

fn ring(out: &mut BezPath, nodes: &[Node], radius: &dyn Fn(f64) -> f64, style: &StrokeStyle) {
    ring_between(out, nodes, [radius; 2], style);
}

fn ring_between(
    out: &mut BezPath,
    nodes: &[Node],
    radii: [&dyn Fn(f64) -> f64; 2],
    style: &StrokeStyle,
) {
    let dirs = directions(nodes);
    let n = dirs.len();
    let total = nodes[n].s;
    let side = |radius: &dyn Fn(f64) -> f64| -> Vec<Turn> {
        let slopes = slopes(nodes, radius);
        let all = (0..n).map(|i| {
            let r = radius(nodes[i].s);
            Turn {
                p: nodes[i].p,
                before: dirs[(i + n - 1) % n],
                after: dirs[i],
                // The path's start is where it ends: each side has its own
                // width.
                r_before: if i == 0 { radius(total) } else { r },
                r_after: r,
                slope_before: slopes[(i + n - 1) % n],
                slope_after: slopes[i],
                corner: nodes[i].corner,
            }
        });
        all.collect()
    };
    for (back, radius) in [false, true].into_iter().zip(radii) {
        let turns = side(radius);
        let walk: Vec<Turn> = if back {
            turns.iter().rev().map(|t| t.back()).collect()
        } else {
            turns
        };
        out.move_to(walk[0].p + left(walk[0].before, walk[0].r_before));
        for t in &walk {
            turn(out, t, style);
        }
        out.close_path();
    }
}

#[cfg(test)]
mod tests {
    use kurbo::Shape as _;

    use super::*;

    fn near(a: f64, b: f64, tolerance: f64) {
        assert!((a - b).abs() <= tolerance, "{a} != {b}");
    }

    fn profile(taper: Taper, wave: Wave) -> WidthProfile {
        WidthProfile { taper, wave }
    }

    /// The width factors AE 26.2.1 draws along a straight 260 px path.
    #[test]
    fn widths_follow_after_effects() {
        let at = |p: &WidthProfile, x: f64| p.factor(x, 260.0) * 100.0;
        let ease = |e: f64| {
            profile(
                Taper {
                    start_length: 100.0,
                    start_ease: e,
                    ..Taper::default()
                },
                Wave::default(),
            )
        };
        for (e, widths) in [
            (0.0, [7.69, 38.46, 76.92]),
            (100.0, [81.1, 98.0, 99.6]),
            (50.0, [34.8, 75.4, 96.6]),
            (-50.0, [0.5, 9.5, 40.4]),
            (-100.0, [0.0, 0.3, 5.9]),
        ] {
            for (x, w) in [20.0, 100.0, 200.0].into_iter().zip(widths) {
                near(at(&ease(e), x), w, 0.35);
            }
        }
        // Both tapers multiply where they meet.
        let both = profile(
            Taper {
                start_length: 100.0,
                end_length: 50.0,
                start_width: 20.0,
                ..Taper::default()
            },
            Wave::default(),
        );
        for (x, w) in [(0.0, 20.0), (120.0, 57.0), (160.0, 53.3), (240.0, 14.5)] {
            near(at(&both, x), w, 0.35);
        }
        // Pixels go on past the path's end.
        let long = profile(
            Taper {
                pixels: true,
                start_length: 400.0,
                ..Taper::default()
            },
            Wave::default(),
        );
        near(at(&long, 200.0), 50.1, 0.35);
        let wave = |amount, length, phase| {
            profile(
                Taper::default(),
                Wave {
                    amount,
                    length,
                    phase,
                },
            )
        };
        // 90° is a quarter of the path, whatever the wavelength.
        let w = wave(50.0, WaveLength::Pixels(50.0), 90.0);
        for (x, v) in [(0.5, 84.3), (9.5, 100.0), (34.5, 50.0)] {
            near(at(&w, x), v, 0.6);
        }
        let w = wave(60.0, WaveLength::Cycles(3.0), 0.0);
        for (x, v) in [(0.0, 40.0), (40.0, 99.1), (80.0, 43.6)] {
            near(at(&w, x), v, 0.6);
        }
    }

    fn line() -> BezPath {
        let mut p = BezPath::new();
        p.move_to((0.0, 0.0));
        p.line_to((100.0, 0.0));
        p
    }

    #[test]
    fn outlines_have_the_area_of_their_widths() {
        let mut style = StrokeStyle {
            width: 20.0,
            ..StrokeStyle::default()
        };
        // One width all along: the plain rectangle.
        near(outline(&line(), &style, 0.01).area().abs(), 2000.0, 1e-6);
        // To a point: the triangle.
        style.profile.taper.start_length = 100.0;
        near(outline(&line(), &style, 0.01).area().abs(), 1000.0, 1e-6);
        // Caps are as wide as the end they are on.
        style.cap = LineCap::Round;
        near(
            outline(&line(), &style, 0.01).area().abs(),
            1000.0 + PI * 50.0,
            0.1,
        );
        // On a narrowing end the round cap is shorter: 10.47 and 4.43 px in
        // AE 26.2.1, from half widths of 12 and 6 px.
        let mut path = BezPath::new();
        path.move_to((0.0, 0.0));
        path.line_to((260.0, 0.0));
        let mut ends = StrokeStyle {
            width: 60.0,
            cap: LineCap::Round,
            ..StrokeStyle::default()
        };
        ends.profile.taper = Taper {
            start_length: 50.0,
            end_length: 30.0,
            start_width: 40.0,
            end_width: 20.0,
            ..Taper::default()
        };
        let reach = outline(&path, &ends, 0.01).bounding_box();
        near(-reach.x0, 10.47, 0.05);
        near(reach.x1 - 260.0, 4.43, 0.05);
        // Half of it dashed away, evenly.
        style.cap = LineCap::Butt;
        style.dashes = vec![1.0, 1.0];
        near(outline(&line(), &style, 0.01).area().abs(), 500.0, 6.0);
    }

    #[test]
    fn closed_paths_are_rings_with_their_joins() {
        let mut square = BezPath::new();
        square.move_to((0.0, 0.0));
        for p in [(100.0, 0.0), (100.0, 100.0), (0.0, 100.0)] {
            square.line_to(p);
        }
        square.close_path();
        let mut style = StrokeStyle {
            width: 10.0,
            ..StrokeStyle::default()
        };
        style.profile.wave.amount = 1e-9;
        let ring = outline(&square, &style, 0.01);
        near(ring.bounding_box().width(), 110.0, 1e-6);
        assert_ne!(ring.winding(Point::new(-4.9, -4.9)), 0, "mitred corner");
        assert_ne!(ring.winding(Point::new(50.0, 3.0)), 0);
        assert_eq!(ring.winding(Point::new(50.0, 50.0)), 0, "hole");
        style.join = LineJoin::Bevel;
        let ring = outline(&square, &style, 0.01);
        assert_eq!(ring.winding(Point::new(-4.9, -4.9)), 0);
        assert_ne!(ring.winding(Point::new(-2.0, -2.0)), 0);
    }

    /// A stroke wider than the contour it goes round leaves no hole (AE
    /// 26.2.1), whichever way the contour turns.
    #[test]
    fn a_stroke_wider_than_its_contour_fills_it() {
        let style = |width: f64, join| StrokeStyle {
            width,
            join,
            ..StrokeStyle::default()
        };
        let circle = kurbo::Circle::new((0.0, 0.0), 5.0).to_path(0.01);
        let backwards = circle.reverse_subpaths();
        for path in [&circle, &backwards] {
            // As wide as it is: the usual outline does.
            assert!(merged(path, &style(9.0, LineJoin::Miter), 0.01).is_none());
            let o = merged(path, &style(20.0, LineJoin::Miter), 0.01).unwrap();
            for i in 0..48 {
                let d = Vec2::from_angle(f64::from(i) * TAU / 48.0);
                for r in [0.0, 1.0, 3.0, 4.9, 5.1, 12.0, 14.9] {
                    let p = Point::ZERO + d * r;
                    assert!(o.winding(p) != 0, "{r} from the middle, {i}");
                }
                assert_eq!(o.winding(Point::ZERO + d * 15.1), 0);
            }
        }
        // A square of 6 with miters: a square of 26.
        let square = kurbo::Rect::new(0.0, 0.0, 6.0, 6.0).to_path(0.01);
        let miter = merged(&square, &style(20.0, LineJoin::Miter), 0.01).unwrap();
        let bevel = merged(&square, &style(20.0, LineJoin::Bevel), 0.01).unwrap();
        assert!(miter.winding(Point::new(3.0, 3.0)) != 0);
        assert!(miter.winding(Point::new(-9.5, -9.5)) != 0);
        assert_eq!(bevel.winding(Point::new(-9.5, -9.5)), 0);
        assert_eq!(
            miter.bounding_box(),
            kurbo::Rect::new(-10.0, -10.0, 16.0, 16.0)
        );
        // An open path has no contour to fill.
        let mut line = BezPath::new();
        line.move_to((0.0, 0.0));
        line.line_to((3.0, 0.0));
        assert!(merged(&line, &style(20.0, LineJoin::Miter), 0.01).is_none());
    }

    /// Each side is as far away as it says, and the same on both is the usual outline.
    #[test]
    fn sides_have_widths_of_their_own() {
        let mut path = BezPath::new();
        path.move_to((0.0, 0.0));
        path.line_to((100.0, 0.0));
        let style = StrokeStyle {
            width: 10.0,
            ..StrokeStyle::default()
        };
        // From nothing to 5 above it, and 10 below all along.
        let out = with_sides(&path, &style, &[], &|t| [t, 2.0], 0.1);
        near(out.area().abs(), 100.0 * 2.5 + 100.0 * 10.0, 1e-6);
        let around = out.bounding_box();
        near(around.y0, -5.0, 1e-6);
        near(around.y1, 10.0, 1e-6);
        let mut round = path.clone();
        round.line_to((100.0, 60.0));
        round.close_path();
        for path in [path, round] {
            for cap in [LineCap::Butt, LineCap::Round, LineCap::Projecting] {
                let style = StrokeStyle {
                    cap,
                    ..style.clone()
                };
                let same = with_sides(&path, &style, &[], &|_| [1.0; 2], 0.1);
                near(same.area(), outline(&path, &style, 0.1).area(), 1e-6);
            }
        }
    }
}
