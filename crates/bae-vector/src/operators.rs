//! AE shape operators evaluated in the containing group's coordinate system.

use crate::{
    Composite, MergeMode,
    ops::merge_concat,
    path::{append_bezier, from_bez_path, point, to_bez_path, xy},
};
use bae_model::BezierPath;
use kurbo::{
    Affine, BezPath, Cap, CubicBez, Join, ParamCurve, ParamCurveArclen, ParamCurveDeriv, Point,
    Shape as _, Stroke, Vec2,
};
use linesweeper::{BinaryOp, FillRule, binary_op};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Repeater {
    pub copies: f64,
    pub offset: f64,
    pub order: Composite,
    pub anchor: [f64; 2],
    pub position: [f64; 2],
    pub scale: [f64; 2],
    pub rotation: f64,
    pub start_opacity: f64,
    pub end_opacity: f64,
}

impl Repeater {
    pub(crate) fn transform(&self, index: usize) -> Affine {
        let n = index as f64 + self.offset;
        let anchor = point(self.anchor).to_vec2();
        let scale = |s: f64| {
            let s = s / 100.0;
            // AE alternates reflection by copy index, independent of Offset.
            if s == 0.0 && n < 0.0 {
                return 0.0;
            }
            let magnitude = s.abs().powf(n);
            if s < 0.0 && index % 2 == 1 {
                -magnitude
            } else {
                magnitude
            }
        };
        Affine::translate(point(self.position).to_vec2() * n + anchor)
            * Affine::rotate(self.rotation.to_radians() * n)
            * Affine::scale_non_uniform(scale(self.scale[0]), scale(self.scale[1]))
            * Affine::translate(-anchor)
    }

    pub(crate) fn opacity(&self, index: usize) -> f64 {
        let t = index as f64 / self.copies.ceil().max(1.0);
        (self.start_opacity + (self.end_opacity - self.start_opacity) * t)
            * (self.copies - index as f64).min(1.0)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Offset {
    pub amount: f64,
    pub join: Join,
    pub miter_limit: f64,
    pub copies: f64,
    pub copy_offset: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Wiggle {
    pub size: f64,
    pub detail: f64,
    pub smooth: bool,
    pub noise: Noise,
}

/// Wiggle Transform's own parameters: how far it goes at the noise's 1, and
/// about where.
#[derive(Clone, Debug, PartialEq)]
pub struct WiggleTransform {
    pub anchor: [f64; 2],
    pub position: [f64; 2],
    /// Percent.
    pub scale: [f64; 2],
    /// Degrees.
    pub rotation: f64,
    pub noise: Noise,
}

/// What Wiggle Paths and Wiggle Transform share.
#[derive(Clone, Debug, PartialEq)]
pub struct Noise {
    pub frequency: f64,
    pub correlation: f64,
    pub temporal_phase: f64,
    pub spatial_phase: f64,
    pub seed: f64,
    /// The groups around the operator and its own place among their items
    /// ([`bae_anim::wiggle::Operator`]).
    pub groups: Box<[usize]>,
    pub index: usize,
}

impl Noise {
    fn at(&self, clock: Clock) -> bae_anim::wiggle::Operator<'_> {
        bae_anim::wiggle::Operator {
            seconds: clock.seconds,
            per_second: self.frequency,
            correlation: self.correlation,
            temporal_phase: self.temporal_phase,
            spatial_phase: self.spatial_phase,
            random_seed: self.seed,
            layer: clock.layer,
            groups: &self.groups,
            index: self.index,
        }
    }
}

/// What wiggles by itself reads beside the contents.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Clock {
    /// Layer time.
    pub seconds: f64,
    /// The layer's place in its comp, 0 on top.
    pub layer: usize,
}

fn boolean(a: &BezPath, b: &BezPath, op: BinaryOp) -> BezPath {
    let mut result = BezPath::new();
    if let Ok(contours) = binary_op(a, b, FillRule::NonZero, op) {
        for contour in contours.contours() {
            result.extend(contour.path.iter());
        }
    }
    result
}

/// The outline `path` as others that do not cross themselves and show the same by either fill
/// rule; `even_odd`: the one it is filled by. `None`: it does already.
pub fn uncrossed(path: &BezPath, even_odd: bool) -> Option<BezPath> {
    let filled = |rule: FillRule| {
        let contours = binary_op(path, &BezPath::new(), rule, BinaryOp::Union).ok()?;
        let mut out = BezPath::new();
        for contour in contours.contours() {
            out.extend(contour.path.iter());
        }
        Some(out)
    };
    let (once, twice) = (filled(FillRule::EvenOdd)?, filled(FillRule::NonZero)?);
    // (Holes run the other way round.)
    let more = twice.area().abs() - once.area().abs();
    let whole = path.bounding_box().area();
    (more > whole * 1e-6).then_some(if even_odd { once } else { twice })
}

pub fn merge(paths: &[BezPath], mode: MergeMode) -> BezPath {
    let op = match mode {
        MergeMode::Merge => return merge_concat(paths),
        MergeMode::Add => BinaryOp::Union,
        MergeMode::Subtract => BinaryOp::Difference,
        MergeMode::Intersect => BinaryOp::Intersection,
        MergeMode::Exclude => BinaryOp::Xor,
    };
    let closed = paths.iter().map(|path| {
        let mut result = BezPath::new();
        for mut part in from_bez_path(path) {
            part.closed = true;
            append_bezier(&part, &mut result);
        }
        result
    });
    closed
        .reduce(|a, b| boolean(&a, &b, op))
        .unwrap_or_default()
}

impl Offset {
    pub fn apply(&self, path: &BezPath) -> BezPath {
        let mut out = BezPath::new();
        for copy in 0..self.copies.ceil() as usize {
            let d = self.amount * (copy as f64 + self.copy_offset);
            if d == 0.0 {
                out.extend(path.iter());
                continue;
            }
            let pen = Stroke::new(2.0 * d.abs())
                .with_join(self.join)
                .with_miter_limit(self.miter_limit)
                .with_caps(Cap::Butt);
            let mut closed = BezPath::new();
            let mut open = BezPath::new();
            for part in from_bez_path(path) {
                append_bezier(&part, if part.closed { &mut closed } else { &mut open });
            }
            if !open.is_empty() {
                out.extend(kurbo::stroke(open, &pen, &Default::default(), 0.02));
            }
            if closed.is_empty() {
                continue;
            }
            let border = kurbo::stroke(closed.iter(), &pen, &Default::default(), 0.02);
            let expanded = boolean(
                &closed,
                &border,
                if d > 0.0 {
                    BinaryOp::Union
                } else {
                    BinaryOp::Difference
                },
            );
            out.extend(expanded.iter());
        }
        out
    }
}

pub(crate) fn pucker(p: &mut BezierPath, amount: f64) {
    let center =
        p.vertices.iter().map(|&v| point(v).to_vec2()).sum::<Vec2>() / p.vertices.len() as f64;
    pucker_about(p, amount, center);
}

fn pucker_about(p: &mut BezierPath, amount: f64, center: Vec2) {
    let k = amount / 100.0;
    for ((v, tin), tout) in p
        .vertices
        .iter_mut()
        .zip(&mut p.in_tangents)
        .zip(&mut p.out_tangents)
    {
        let shift = (center - point(*v).to_vec2()) * k;
        *v = xy(point(*v) + shift);
        for tangent in [tin, tout] {
            *tangent = xy(point(*tangent).to_vec2() * (1.0 + k) - 2.0 * shift);
        }
    }
}

fn vertex(path: &mut BezierPath, v: Point, tin: Vec2, tout: Vec2) {
    path.vertices.push(xy(v));
    path.in_tangents.push(xy(tin));
    path.out_tangents.push(xy(tout));
}

pub(crate) fn round(p: &BezierPath, radius: f64) -> BezierPath {
    round_with(p, radius, 0.5519)
}

/// `handle`: how long a handle is, as part of what is cut off.
fn round_with(p: &BezierPath, radius: f64, handle: f64) -> BezierPath {
    let mut out = BezierPath {
        closed: p.closed,
        ..Default::default()
    };
    let n = p.vertices.len();
    for i in 0..n {
        let v = point(p.vertices[i]);
        if radius <= 0.0
            || (!p.closed && (i == 0 || i + 1 == n))
            || p.in_tangents[i] != [0.0; 2]
            || p.out_tangents[i] != [0.0; 2]
        {
            vertex(
                &mut out,
                v,
                point(p.in_tangents[i]).to_vec2(),
                point(p.out_tangents[i]).to_vec2(),
            );
            continue;
        }
        let cut = |j| {
            let d = point(p.vertices[j]) - v;
            d * (radius / d.hypot()).min(0.5)
        };
        let a = cut((i + n - 1) % n);
        let b = cut((i + 1) % n);
        vertex(&mut out, v + a, Vec2::ZERO, -handle * a);
        vertex(&mut out, v + b, -handle * b, Vec2::ZERO);
    }
    out
}

/// A handle of a point [`ridges`] places, in the path's direction.
#[derive(Clone, Copy)]
enum Handle {
    Own(Vec2),
    /// This long on the line across which the point goes.
    Along(f64),
}

/// Zig Zag and Wiggle Paths place Detail intermediate points on each segment,
/// independent of its length, and move every point across the path. As AE
/// 26.2.1 does it (`sourceRectAtTime` of single vertices): a vertex goes
/// across the line between the control points before and after it; one that
/// falls on it (no handle) is passed over for the next.
fn ridges(
    p: &BezierPath,
    detail: f64,
    smooth: bool,
    displacement: impl Fn(usize) -> f64,
) -> BezierPath {
    let steps = detail.round().clamp(0.0, 100.0) as usize + 1;
    let mut out = BezierPath {
        closed: p.closed,
        ..Default::default()
    };
    // Each segment with its length.
    let segments: Vec<(CubicBez, f64)> = to_bez_path(p)
        .segments()
        .map(|s| s.to_cubic())
        .map(|s| (s, s.arclen(0.01)))
        .filter(|(_, length)| *length > 0.0)
        .collect();
    let after = |s: &CubicBez| if s.p1 != s.p0 { s.p1 } else { s.p2 };
    let before = |s: &CubicBez| if s.p2 != s.p3 { s.p2 } else { s.p1 };
    // Where point `j` of a segment is on it.
    let at = |(s, length): &(CubicBez, f64), j: usize| match j {
        0 => 0.0,
        j if j == steps => 1.0,
        j => s.inv_arclen(length * j as f64 / steps as f64, 0.01),
    };
    // The handle at `t` of the piece of a segment from `t0` to `t1`: the
    // curve's own, or half the piece's length along the line across which
    // the point goes where the curve has none.
    let handle = |(s, length): &(CubicBez, f64), t0: f64, t1: f64, t: f64| {
        let own = s.deriv().eval(t).to_vec2() * ((t1 - t0) / 3.0);
        if (s.p1 == s.p0 && s.p2 == s.p3) || own.hypot2() < 1e-18 {
            Handle::Along(length / (2 * steps) as f64)
        } else {
            Handle::Own(own)
        }
    };
    let mut add = |at: Point, line: Vec2, incoming: Handle, outgoing: Handle| {
        let d = if line.hypot2() > 0.0 {
            line.normalize()
        } else {
            Vec2::ZERO
        };
        let tip = at + Vec2::new(-d.y, d.x) * displacement(out.vertices.len());
        let vector = |h| match h {
            _ if !smooth => Vec2::ZERO,
            Handle::Own(v) => v,
            Handle::Along(length) => d * length,
        };
        vertex(&mut out, tip, -vector(incoming), vector(outgoing));
    };
    // The segment before, and the handle its last piece ends with.
    let mut last = segments.last().filter(|_| p.closed);
    let mut incoming = last.map_or(Handle::Along(0.0), |s| {
        handle(s, at(s, steps - 1), 1.0, 1.0)
    });
    for segment in &segments {
        let (s, _) = segment;
        for j in 0..steps {
            let (t, next) = (at(segment, j), at(segment, j + 1));
            let line = if j == 0 {
                after(s) - last.map_or(s.p0, |(l, _)| before(l))
            } else {
                s.deriv().eval(t).to_vec2()
            };
            add(s.eval(t), line, incoming, handle(segment, t, next, t));
            incoming = handle(segment, t, next, next);
        }
        last = Some(segment);
    }
    if let Some((s, _)) = last.filter(|_| !p.closed) {
        add(s.p3, s.p3 - before(s), incoming, Handle::Along(0.0));
    }
    out
}

impl Wiggle {
    /// `p` wiggled (AE-SHP-038); `copies`: which copy of it, by the Repeaters
    /// above.
    pub(crate) fn apply(&self, p: &BezierPath, clock: Clock, copies: &[usize]) -> BezierPath {
        if self.size == 0.0 {
            return p.clone();
        }
        let wiggle = self.noise.at(clock);
        // To the path's left, `ridges`' displacement being to its right.
        ridges(p, self.detail, self.smooth, |i| {
            -0.5 * self.size * wiggle.vertex(i, copies)
        })
    }
}

impl WiggleTransform {
    /// Where it takes the path item at `index` of the group that `groups`
    /// lead to (AE-SHP-039); `copies`: which copy of it, by the Repeaters
    /// above.
    pub(crate) fn matrix(
        &self,
        groups: &[usize],
        index: usize,
        copies: &[usize],
        clock: Clock,
    ) -> Affine {
        let [x, y] = self.noise.at(clock).transform(groups, index, copies);
        let part = |v: [f64; 2]| Vec2::new(v[0] * x, v[1] * y);
        let anchor = part(self.anchor);
        Affine::translate(anchor + part(self.position))
            * Affine::rotate((self.rotation * x).to_radians())
            * Affine::scale_non_uniform(
                1.0 + self.scale[0] / 100.0 * x,
                1.0 + self.scale[1] / 100.0 * y,
            )
            * Affine::translate(-anchor)
    }
}

pub(crate) fn zigzag(p: &BezierPath, size: f64, detail: f64, smooth: bool) -> BezierPath {
    if size == 0.0 {
        return p.clone();
    }
    ridges(p, detail, smooth, |i| if i % 2 == 0 { size } else { -size })
}

pub(crate) fn twist(p: &BezierPath, angle: f64, center: Point) -> BezierPath {
    if angle == 0.0 {
        return p.clone();
    }
    let pivot = to_bez_path(p).bounding_box().center() + center.to_vec2();
    let all = p.vertices.iter().map(|&v| point(v).distance(pivot));
    twist_about(p, angle, pivot, all.fold(0.0, f64::max))
}

/// Turned by `angle` degrees at `pivot`, not at all `radius` away from it.
fn twist_about(p: &BezierPath, angle: f64, pivot: Point, radius: f64) -> BezierPath {
    if radius == 0.0 || angle == 0.0 {
        return p.clone();
    }
    let path = to_bez_path(p);
    let warp = |v: Point| {
        let delta = v - pivot;
        let rotation = angle.to_radians() * (1.0 - delta.hypot() / radius);
        pivot + (Affine::rotate(rotation) * delta.to_point()).to_vec2()
    };
    let mut result = BezPath::new();
    for seg in path.segments() {
        let cubic = seg.to_cubic();
        let length = seg.arclen(0.02);
        if result.is_empty() {
            result.move_to(warp(cubic.p0));
        }
        // In the AE angle grid the sampling density doubles at 50 and 100
        // degrees. Scale the same spacing with segment length.
        let density = 2.0_f64.powf((angle.abs() / 50.0).log2().ceil().max(0.0));
        let n = (length / 40.0 * density).ceil() as usize;
        if n <= 1 {
            result.curve_to(warp(cubic.p1), warp(cubic.p2), warp(cubic.p3));
            continue;
        }
        // AE samples at evenly spaced Bezier parameters, including on straight
        // segments (their two controls coincide with the endpoints).

        let points = (0..=n)
            .map(|i| warp(cubic.eval(i as f64 / n as f64)))
            .collect::<Vec<_>>();
        let mut prev_handle = warp(cubic.subsegment(0.0..1.0 / n as f64).p1);
        for i in 1..=n {
            let here = points[i];
            let (incoming, outgoing) = if i == n {
                (
                    warp(cubic.subsegment((n - 1) as f64 / n as f64..1.0).p2),
                    here,
                )
            } else {
                let d = points[i + 1] - points[i - 1];
                let t = if d.hypot2() == 0.0 {
                    Vec2::ZERO
                } else {
                    d.normalize() / 3.0
                };
                (
                    here - t * here.distance(points[i - 1]),
                    here + t * here.distance(points[i + 1]),
                )
            };
            result.curve_to(prev_handle, incoming, here);
            prev_handle = outgoing;
        }
    }
    if p.closed && !result.is_empty() {
        result.close_path();
    }
    from_bez_path(&result).pop().unwrap_or_default()
}

// ---------------------------------------------------------------- of whole outlines

/// What [`operators`](self) does to a path, to each contour of an outline.
fn each(path: &BezPath, change: impl Fn(&mut BezierPath)) -> BezPath {
    let mut out = BezPath::new();
    for mut part in from_bez_path(path) {
        if !part.vertices.is_empty() {
            change(&mut part);
        }
        append_bezier(&part, &mut out);
    }
    out
}

/// Illustrator's Round Corners: two neighbours that are both cut to the middle become one anchor.
pub fn rounded(path: &BezPath, radius: f64) -> BezPath {
    each(path, |p| {
        let mut out = round_with(p, radius, 0.55);
        join_same(&mut out);
        *p = out;
    })
}

/// Anchors that are at one place, one after the other, are one.
fn join_same(p: &mut BezierPath) {
    let near = |a: [f64; 2], b: [f64; 2]| point(a).distance(point(b)) < 1e-6;
    let mut i = 0;
    while i < p.vertices.len() && p.vertices.len() > 1 {
        let next = (i + 1) % p.vertices.len();
        let ends = next == 0 && !p.closed;
        if ends || !near(p.vertices[i], p.vertices[next]) {
            i += 1;
            continue;
        }
        p.out_tangents[i] = p.out_tangents[next];
        p.vertices.remove(next);
        p.in_tangents.remove(next);
        p.out_tangents.remove(next);
        if next == 0 {
            break;
        }
    }
}

/// Pucker (above 0 the anchors go to `center`) and Bloat.
pub fn puckered(path: &BezPath, amount: f64, center: Point) -> BezPath {
    each(path, |p| pucker_about(p, amount, center.to_vec2()))
}

/// Zig Zag: `ridges` more anchors a segment, each `size` to the one side or the other in turns.
pub fn zigzagged(path: &BezPath, size: f64, ridges: f64, smooth: bool) -> BezPath {
    each(path, |p| *p = zigzag(p, size, ridges, smooth))
}

/// Roughen: `detail` more anchors a segment, each `by` its number across the path.
pub fn roughened(
    path: &BezPath,
    detail: impl Fn(f64) -> f64,
    smooth: bool,
    by: impl Fn(usize) -> f64,
) -> BezPath {
    each(path, |p| {
        let path = to_bez_path(p);
        let count = path.segments().count().max(1);
        let long = path.segments().map(|s| s.arclen(0.1)).sum::<f64>();
        *p = self::ridges(p, detail(long / count as f64), smooth, &by);
    })
}

/// Twist: `angle` degrees at the middle of `area`, less and less out to its corners.
pub fn twisted(path: &BezPath, angle: f64, area: kurbo::Rect) -> BezPath {
    let radius = area.center().distance(area.origin());
    each(path, |p| *p = twist_about(p, angle, area.center(), radius))
}

/// Model attribute for an AE parameter matchName, using the AE bridge's namespace.
pub fn parameter_attr(match_name: &str) -> String {
    let prefix = match match_name {
        "ADBE Vector Repeater Anchor"
        | "ADBE Vector Repeater Position"
        | "ADBE Vector Repeater Scale"
        | "ADBE Vector Repeater Rotation"
        | "ADBE Vector Repeater Opacity 1"
        | "ADBE Vector Repeater Opacity 2" => "ae:ADBE_Vector_Repeater_Transform:",
        "ADBE Vector Wiggler Anchor"
        | "ADBE Vector Wiggler Position"
        | "ADBE Vector Wiggler Scale"
        | "ADBE Vector Wiggler Rotation" => "ae:ADBE_Vector_Wiggler_Transform:",
        _ => "ae:",
    };
    format!("{prefix}{}", match_name.replace(' ', "_"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wiggle(size: f64, detail: f64, smooth: bool) -> Wiggle {
        Wiggle {
            size,
            detail,
            smooth,
            noise: Noise {
                frequency: 0.0,
                correlation: 100.0,
                temporal_phase: 0.0,
                spatial_phase: 0.0,
                seed: 1.0,
                groups: [0].into(),
                index: 1,
            },
        }
    }

    /// Where the vertices go, by the bounds AE 26.2.1 gives (`sourceRectAtTime`)
    /// for paths with and without handles. With this seed and Correlation
    /// 100 % every vertex moves 48.27 to the path's right.
    #[test]
    fn vertices_go_across_the_line_between_control_points() {
        const Z: [f64; 2] = [0.0; 2];
        const DOWN: [[f64; 2]; 2] = [[0.0, 0.0], [1000.0, 1000.0]];
        const MID: [[f64; 2]; 3] = [[0.0, 1000.0], [1000.0, 0.0], [900.0, 3000.0]];
        const FIRST: [[f64; 2]; 3] = [[1000.0, 0.0], [900.0, 3000.0], [0.0, 1000.0]];
        type Case<'a> = (
            &'a str,
            (&'a [[f64; 2]], &'a [[f64; 2]], &'a [[f64; 2]]),
            f64,
            bool,
            [f64; 4],
        );
        let cases: [Case<'_>; 10] = [
            (
                "line",
                (&DOWN, &[Z, Z], &[Z, Z]),
                0.0,
                false,
                [-34.1323, 34.1323, 1000.0, 1000.0],
            ),
            (
                "handle out",
                (&DOWN, &[[300.0, 0.0], Z], &[Z, Z]),
                0.0,
                false,
                [0.0, 48.2704, 960.4554, 979.4109],
            ),
            (
                "handle in",
                (&DOWN, &[Z, Z], &[Z, [0.0, -300.0]]),
                0.0,
                false,
                [-27.6812, 39.5446, 979.4109, 960.4554],
            ),
            (
                "no handle in the middle",
                (&MID, &[Z; 3], &[Z; 3]),
                0.0,
                false,
                [34.1323, 19.8085, 921.8488, 2978.5834],
            ),
            (
                "one in",
                (&MID, &[Z; 3], &[Z, [-300.0, 0.0], Z]),
                0.0,
                false,
                [39.5446, 3.2109, 912.2919, 2995.181],
            ),
            (
                "one out",
                (&MID, &[Z, [0.0, 300.0], Z], &[Z; 3]),
                0.0,
                false,
                [34.1323, 39.5446, 993.549, 2958.6688],
            ),
            (
                "both",
                (&MID, &[Z, [0.0, 600.0], Z], &[Z, [-300.0, 0.0], Z]),
                0.0,
                false,
                [39.5446, 21.5871, 917.2811, 2976.4033],
            ),
            (
                "closed",
                (&FIRST, &[Z; 3], &[Z; 3]),
                0.0,
                true,
                [48.2436, 19.8085, 907.7376, 2946.0592],
            ),
            (
                "closed, handles",
                (&FIRST, &[[0.0, 300.0], Z, Z], &[[-300.0, 0.0], Z, Z]),
                0.0,
                true,
                [48.1635, 34.1323, 917.7042, 2926.323],
            ),
            (
                "a point on a curve",
                (&DOWN, &[[1600.0, -200.0], Z], &[Z, [0.0, -300.0]]),
                1.0,
                false,
                [5.9872, 47.8976, 945.7424, 952.1024],
            ),
        ];
        for (name, (vertices, out_tangents, in_tangents), detail, closed, ae) in cases {
            let path = BezierPath {
                vertices: vertices.to_vec(),
                in_tangents: in_tangents.to_vec(),
                out_tangents: out_tangents.to_vec(),
                closed,
                feather: Vec::new(),
            };
            let got = wiggle(200.0, detail, false).apply(&path, Clock::default(), &[]);
            let edge = |d: usize, pick: fn(f64, f64) -> f64| {
                got.vertices.iter().map(|v| v[d]).reduce(pick).unwrap()
            };
            let (x, y) = (edge(0, f64::min), edge(1, f64::min));
            let rect = [x, y, edge(0, f64::max) - x, edge(1, f64::max) - y];
            for (got, ae) in rect.iter().zip(ae) {
                assert!((got - ae).abs() < 2e-3, "{name}: {rect:?}, AE {ae}");
            }
        }
    }

    /// Points = Smooth keeps a curve's shape: its handles are cut with it.
    /// Only where it has none a handle of half the piece's length is added
    /// (120 here; fitted to AE 26.2.1's frames).
    #[test]
    fn smooth_points_keep_the_curves_handles() {
        let path = BezierPath {
            vertices: vec![[-110.0, 0.0], [110.0, 0.0]],
            in_tangents: vec![[0.0; 2]; 2],
            out_tangents: vec![[60.0, -90.0], [0.0; 2]],
            closed: false,
            feather: Vec::new(),
        };
        let got = wiggle(1e-6, 0.0, true).apply(&path, Clock::default(), &[]);
        let near = |a: [f64; 2], b: [f64; 2]| (a[0] - b[0]).hypot(a[1] - b[1]) < 0.2;
        assert!(near(got.out_tangents[0], [60.0, -90.0]), "{got:?}");
        assert!(near(got.in_tangents[1], [-104.7, -58.9]), "{got:?}");
    }
}
