//! Keyframe interpolation with AE semantics (AE-ANI-030 … AE-ANI-054).
//!
//! A [`Curve`] is the compiled form of an attribute's keyframes: values decoded to
//! numeric components, spatial segments with arc-length tables, roving spans. Compile
//! once (the [`Evaluator`](crate::Evaluator) caches curves) and sample many times.
//!
//! Times passed to [`Curve::sample`] are in the keyframes' own time base (for layer
//! attributes: layer time, see [`crate::time`]).

use std::collections::BTreeMap;

use bae_model::{BezierPath, Ease, FeatherPoint, Interpolation, Keyframe, Time, Value};

use crate::bezier::{SpatialSegment, cubic, solve_monotonic_x};
use crate::transform::turn_between;

/// How a multi-dimensional value is interpolated over time.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CurveKind {
    /// Each dimension has its own temporal ease (AE `TwoD`/`ThreeD` properties such as
    /// Scale). One-dimensional values, colours and paths are also this kind.
    PerDimension,
    /// One temporal ease drives the distance along a Bezier motion path (AE
    /// `TwoD_SPATIAL`/`ThreeD_SPATIAL`: Position, Anchor Point, Point of Interest,
    /// point effect parameters).
    Spatial,
    /// The shortest turn from one key's angles to the next's, with one temporal
    /// ease (AE: Orientation). Its speed counts whole turns from key to key in the
    /// time from key to key: 1 is linear, however far and long that is.
    Turn,
}

/// Lowest influence (fraction). AE's UI clamps entries to 0.1 %, but keys converted
/// from Linear to Bezier by scripts store 0, and AE evaluates them with 0 (measured on
/// roving key times in AE 26), so 0 is allowed.
const MIN_INFLUENCE: f64 = 0.0;
/// Influence AE uses for the Linear side of a mixed Linear/Bezier segment.
const LINEAR_INFLUENCE: f64 = 1.0 / 6.0;

#[derive(Clone, Debug)]
enum Comps {
    /// Numeric components (float, vec2, vec3, color, float list).
    Num(Vec<f64>),
    /// Mask / shape path; interpolated vertex by vertex with one shared ease.
    Path(BezierPath),
    /// Anything else: only hold interpolation makes sense.
    Discrete,
}

#[derive(Clone, Debug)]
struct Key {
    time: Time,
    value: Value,
    comps: Comps,
    interp_in: Interpolation,
    interp_out: Interpolation,
    ease_in: Vec<Ease>,
    ease_out: Vec<Ease>,
    spatial_in: [f64; 3],
    spatial_out: [f64; 3],
    roving: bool,
}

#[derive(Clone, Debug)]
struct Span {
    /// First and last key index of the span (all keys strictly between are roving).
    first: usize,
    last: usize,
    /// Cumulative arc length at each key of the span (`len = last - first + 1`).
    cumulative: Vec<f64>,
}

/// Compiled keyframes of one attribute.
#[derive(Clone, Debug)]
pub struct Curve {
    keys: Vec<Key>,
    kind: CurveKind,
    /// Spatial curves: segment `i` joins key `i` and `i + 1`.
    segments: Vec<SpatialSegment>,
    /// Spatial curves: span index for each segment.
    span_of: Vec<usize>,
    spans: Vec<Span>,
    /// Clamp the result to this range (Opacity, …), applied after interpolation.
    clamp: Option<(f64, f64)>,
}

/// One side of a segment's temporal ease, after AE's Linear and clamping rules.
#[derive(Clone, Copy, Debug)]
struct Handle {
    linear: bool,
    speed: f64,
    influence: f64,
}

impl Curve {
    /// What [`Self::new`] makes of `keyframes`, as far as it is needed at `t`: of the
    /// keyframe before it, the one after it and those that rove between them. (A tracked
    /// camera has hundreds.)
    pub fn around(keyframes: &BTreeMap<Time, Keyframe>, kind: CurveKind, t: Time) -> Option<Curve> {
        use std::ops::Bound::{Excluded, Unbounded};
        let stays = |(at, k): (&Time, &Keyframe)| (!k.flags.roving).then_some(*at);
        let first = keyframes.range(..=t).rev().find_map(stays);
        let last = keyframes.range((Excluded(t), Unbounded)).find_map(stays);
        let first = first.or(keyframes.keys().next().copied())?;
        let last = last.or(keyframes.keys().next_back().copied())?;
        let near = keyframes.range(first..=last);
        let near = near.map(|(at, k)| (*at, k.clone())).collect();
        Self::new(&near, kind)
    }

    /// Compile keyframes. Returns `None` when there are none.
    ///
    /// `kind` only matters for `vec2`/`vec3` values; spatial curves need it to be
    /// [`CurveKind::Spatial`] (see [`crate::schema::curve_kind`]).
    pub fn new(keyframes: &BTreeMap<Time, Keyframe>, kind: CurveKind) -> Option<Curve> {
        if keyframes.is_empty() {
            return None;
        }
        let n = keyframes.len();
        let keys: Vec<Key> = keyframes
            .iter()
            .enumerate()
            .map(|(i, (t, k))| Key {
                time: *t,
                comps: decompose(&k.value),
                value: k.value.clone(),
                interp_in: k.interp_in,
                interp_out: k.interp_out,
                ease_in: k.ease_in.clone(),
                ease_out: k.ease_out.clone(),
                spatial_in: k.spatial_in.unwrap_or_default(),
                spatial_out: k.spatial_out.unwrap_or_default(),
                // The first and last keys cannot rove; neither can Hold keys.
                roving: k.flags.roving
                    && i > 0
                    && i + 1 < n
                    && k.interp_in != Interpolation::Hold
                    && k.interp_out != Interpolation::Hold,
            })
            .collect();
        let spatial = kind == CurveKind::Spatial
            && keys
                .iter()
                .all(|k| matches!(k.value, Value::Vec2(_) | Value::Vec3(_)));
        let mut curve = Curve {
            keys,
            kind: match kind {
                CurveKind::Spatial if !spatial => CurveKind::PerDimension,
                kind => kind,
            },
            segments: Vec::new(),
            span_of: Vec::new(),
            spans: Vec::new(),
            clamp: None,
        };
        if spatial {
            curve.build_spatial();
        }
        Some(curve)
    }

    /// Clamp every component of the result to `[min, max]` after interpolation (AE
    /// clamps Opacity to 0–100 even when a Bezier ease overshoots).
    pub fn with_clamp(mut self, min: f64, max: f64) -> Self {
        self.clamp = Some((min, max));
        self
    }

    /// Whole numbers pass through the ones between two keys, rounded, as AE's
    /// integer sliders do. (Without it one waits for the next key: a menu's
    /// choice is a number here as well.)
    pub fn counting(mut self) -> Self {
        for k in &mut self.keys {
            if let Value::Int(n) = k.value {
                k.comps = Comps::Num(vec![n as f64]);
            }
        }
        self
    }

    /// The keys as an expression sees them on a slider of percentages (of its
    /// range).
    pub(crate) fn shown(mut self, share: crate::effect_params::Share) -> Self {
        self.clamp = self.clamp.map(|_| (0.0, 100.0));
        for k in &mut self.keys {
            k.value = share.shown(std::mem::replace(&mut k.value, Value::Bool(false)));
            k.comps = decompose(&k.value);
            for ease in k.ease_in.iter_mut().chain(&mut k.ease_out) {
                ease.speed = share.speed(ease.speed);
            }
        }
        self
    }

    /// Each key's value until the next key.
    pub(crate) fn held(mut self) -> Self {
        for k in &mut self.keys {
            k.interp_out = Interpolation::Hold;
        }
        self
    }

    pub fn kind(&self) -> CurveKind {
        self.kind
    }

    /// Time of the first and last keyframe.
    pub fn time_range(&self) -> (Time, Time) {
        (self.keys[0].time, self.keys[self.keys.len() - 1].time)
    }

    /// Keyframe times and values, in time order.
    pub fn keys(&self) -> impl Iterator<Item = (Time, &Value)> {
        self.keys.iter().map(|k| (k.time, &k.value))
    }

    /// The keyframe `index`, from 0.
    pub fn key(&self, index: usize) -> Option<(Time, &Value)> {
        self.keys.get(index).map(|k| (k.time, &k.value))
    }

    /// Number of keyframes.
    pub fn len(&self) -> usize {
        self.keys.len()
    }

    /// Always false: a curve has at least one keyframe.
    pub fn is_empty(&self) -> bool {
        self.keys.is_empty()
    }

    fn build_spatial(&mut self) {
        let n = self.keys.len();
        for i in 0..n.saturating_sub(1) {
            let (a, b) = (&self.keys[i], &self.keys[i + 1]);
            let p0 = vec3_of(&a.comps);
            let p3 = vec3_of(&b.comps);
            let p1 = add3(p0, a.spatial_out);
            let p2 = add3(p3, b.spatial_in);
            self.segments.push(SpatialSegment::new(p0, p1, p2, p3));
        }
        // Spans: maximal runs whose inner keys are roving.
        let mut first = 0;
        for i in 1..n {
            if !self.keys[i].roving {
                let mut cumulative = vec![0.0];
                let mut acc = 0.0;
                for s in &self.segments[first..i] {
                    acc += s.length();
                    cumulative.push(acc);
                }
                let idx = self.spans.len();
                self.spans.push(Span {
                    first,
                    last: i,
                    cumulative,
                });
                self.span_of.extend(std::iter::repeat_n(idx, i - first));
                first = i;
            }
        }
    }

    /// Index `i` of the segment `[keys[i], keys[i+1])` containing `t`, or `Err` with the
    /// key to return when `t` is outside the keyframe range.
    fn locate(&self, t: Time) -> Result<usize, usize> {
        let n = self.keys.len();
        if n == 1 || t <= self.keys[0].time {
            return Err(0);
        }
        if t >= self.keys[n - 1].time {
            return Err(n - 1);
        }
        // Last key with time <= t.
        let i = self.keys.partition_point(|k| k.time <= t) - 1;
        Ok(i)
    }

    /// Value at time `t` (in the keyframes' time base).
    pub fn sample(&self, t: Time) -> Value {
        let i = match self.locate(t) {
            Ok(i) => i,
            Err(k) => return self.finish(self.keys[k].value.clone()),
        };
        // Roving keys before a key that holds on its way in stay with the first
        // one: AE 26.2 has nothing to time them by.
        if let Some(span) = self.span_of.get(i).map(|s| &self.spans[*s])
            && span.last - span.first > 1
            && self.keys[span.last].interp_in == Interpolation::Hold
        {
            return self.finish(self.keys[span.first].value.clone());
        }
        let (a, b) = (&self.keys[i], &self.keys[i + 1]);
        if t == a.time {
            return self.finish(a.value.clone());
        }
        // Hold: an outgoing Hold keeps the start value; an incoming Hold (with a
        // non-Hold outgoing side) jumps to the end value right after the start key
        // (measured in AE 26).
        if a.interp_out == Interpolation::Hold {
            return self.finish(a.value.clone());
        }
        if b.interp_in == Interpolation::Hold {
            return self.finish(b.value.clone());
        }
        if self.kind == CurveKind::Spatial {
            return self.finish(self.sample_spatial(i, t));
        }
        let x = (t - a.time).as_seconds();
        let dt = (b.time - a.time).as_seconds();
        let v = match (&a.comps, &b.comps) {
            _ if self.kind == CurveKind::Turn
                && let (Value::Vec3(va), Value::Vec3(vb)) = (&a.value, &b.value) =>
            {
                let ho = turn_handle(&a.ease_out, a.interp_out, *va, *vb, dt);
                let hi = turn_handle(&b.ease_in, b.interp_in, *va, *vb, dt);
                Value::Vec3(turn_between(*va, *vb, ease_1d(dt, x, 0.0, 1.0, ho, hi)))
            }
            (Comps::Num(va), Comps::Num(vb)) if va.len() == vb.len() => {
                if matches!(a.value, Value::Color(_)) {
                    progress_lerp(va, vb, color_distance(va, vb), dt, x, a, b)
                } else {
                    let out: Vec<f64> = (0..va.len())
                        .map(|d| {
                            let ho = handle(&a.ease_out, d, a.interp_out, va[d], vb[d], dt);
                            let hi = handle(&b.ease_in, d, b.interp_in, va[d], vb[d], dt);
                            ease_1d(dt, x, va[d], vb[d], ho, hi)
                        })
                        .collect();
                    recompose(&a.value, &out)
                }
            }
            (Comps::Path(pa), Comps::Path(pb)) if same_topology(pa, pb) => {
                let ho = path_handle(&a.ease_out, a.interp_out, dt);
                let hi = path_handle(&b.ease_in, b.interp_in, dt);
                let p = ease_1d(dt, x, 0.0, 1.0, ho, hi);
                Value::Bezier(lerp_path(pa, pb, p).into())
            }
            // Mismatched dimensions or discrete values hold.
            _ => a.value.clone(),
        };
        self.finish(v)
    }

    /// Key times with roving keys re-timed: each roving key at the time the span's
    /// ease reaches its cumulative distance (AE-ANI-051). Non-spatial curves and
    /// non-roving keys keep their times.
    pub fn roving_times(&self) -> Vec<Time> {
        let mut out: Vec<Time> = self.keys.iter().map(|k| k.time).collect();
        if self.kind != CurveKind::Spatial {
            return out;
        }
        for span in &self.spans {
            if span.last - span.first < 2 {
                continue;
            }
            let (a, b) = (&self.keys[span.first], &self.keys[span.last]);
            let total = *span.cumulative.last().expect("span");
            let dt = (b.time - a.time).as_seconds();
            if total <= 0.0 || dt <= 0.0 {
                continue;
            }
            let ho = spatial_handle(&a.ease_out, a.interp_out, total, dt);
            let hi = spatial_handle(&b.ease_in, b.interp_in, total, dt);
            for k in span.first + 1..span.last {
                let target = span.cumulative[k - span.first];
                let (mut lo, mut hi_t) = (0.0, dt);
                for _ in 0..80 {
                    let mid = 0.5 * (lo + hi_t);
                    if ease_1d(dt, mid, 0.0, total, ho, hi) < target {
                        lo = mid;
                    } else {
                        hi_t = mid;
                    }
                }
                out[k] = a.time + Time::from_seconds(0.5 * (lo + hi_t));
            }
        }
        out
    }

    fn sample_spatial(&self, seg: usize, t: Time) -> Value {
        let span = &self.spans[self.span_of[seg]];
        let (a, b) = (&self.keys[span.first], &self.keys[span.last]);
        let total = *span.cumulative.last().expect("span");
        let dt = (b.time - a.time).as_seconds();
        let x = (t - a.time).as_seconds();
        let s = if total <= 0.0 {
            0.0
        } else {
            let ho = spatial_handle(&a.ease_out, a.interp_out, total, dt);
            let hi = spatial_handle(&b.ease_in, b.interp_in, total, dt);
            ease_1d(dt, x, 0.0, total, ho, hi)
        };
        // Segment within the span holding distance s.
        let rel = span
            .cumulative
            .partition_point(|c| *c <= s)
            .clamp(1, span.cumulative.len() - 1)
            - 1;
        let k = span.first + rel;
        let p = self.segments[k].point_at_length(s - span.cumulative[rel]);
        match self.keys[k].value {
            Value::Vec2(_) => Value::Vec2([p[0], p[1]]),
            _ => Value::Vec3(p),
        }
    }

    fn finish(&self, v: Value) -> Value {
        match (self.clamp, v) {
            (Some((lo, hi)), Value::Float(x)) => Value::Float(x.clamp(lo, hi)),
            (Some((lo, hi)), Value::Int(n)) => Value::Int((n as f64).clamp(lo, hi) as i64),
            (Some((lo, hi)), Value::Time(t)) if !(lo..=hi).contains(&t.as_seconds()) => {
                Value::Time(Time::from_seconds(t.as_seconds().clamp(lo, hi)))
            }
            (Some((lo, hi)), Value::Vec2(x)) => Value::Vec2(x.map(|c| c.clamp(lo, hi))),
            (Some((lo, hi)), Value::Vec3(x)) => Value::Vec3(x.map(|c| c.clamp(lo, hi))),
            (_, v) => v,
        }
    }
}

/// Temporal ease handle for one dimension of a non-spatial segment.
fn handle(eases: &[Ease], d: usize, interp: Interpolation, v0: f64, v1: f64, dt: f64) -> Handle {
    if interp != Interpolation::Bezier {
        // Linear side: speed is the segment's average rate, influence 1/6 (AE-ANI-031,
        // verified against AE 26 on a Linear → Bezier segment).
        return Handle {
            linear: true,
            speed: (v1 - v0) / dt,
            influence: LINEAR_INFLUENCE,
        };
    }
    let e = eases
        .get(d)
        .or_else(|| eases.first())
        .copied()
        .unwrap_or_default();
    Handle {
        linear: false,
        speed: e.speed,
        influence: (e.influence / 100.0).clamp(MIN_INFLUENCE, 1.0),
    }
}

/// Temporal ease handle of a spatial span: speeds are path speeds (px/s ≥ 0).
fn spatial_handle(eases: &[Ease], interp: Interpolation, length: f64, dt: f64) -> Handle {
    if interp != Interpolation::Bezier {
        return Handle {
            linear: true,
            speed: length / dt,
            influence: LINEAR_INFLUENCE,
        };
    }
    let e = eases.first().copied().unwrap_or_default();
    let speed = e.speed.abs();
    let mut influence = (e.influence / 100.0).clamp(MIN_INFLUENCE, 1.0);
    // The handle may not reach past the end of the path (AE-ANI-035).
    if speed * influence * dt > length && speed > 0.0 {
        influence = (length / (speed * dt)).max(MIN_INFLUENCE);
    }
    Handle {
        linear: false,
        speed,
        influence,
    }
}

/// How far it is from keyframe `a` to `b`, 0 to 1, `x` of the `dt` seconds between
/// them: for values that only have a way from one to the other, as a path does and
/// what a plug-in keeps in bytes of its own.
pub fn progress(a: &Keyframe, b: &Keyframe, dt: f64, x: f64) -> f64 {
    if a.interp_out == Interpolation::Hold {
        return 0.0;
    }
    if b.interp_in == Interpolation::Hold {
        return 1.0;
    }
    let ho = path_handle(&a.ease_out, a.interp_out, dt);
    let hi = path_handle(&b.ease_in, b.interp_in, dt);
    ease_1d(dt, x, 0.0, 1.0, ho, hi)
}

/// Temporal ease handle of a path, as progress per second. AE's speed of a path is of
/// the segment, however long: 1 is linear (AE 26.2.1, segments of 0.5, 1 and 4 s).
fn path_handle(eases: &[Ease], interp: Interpolation, dt: f64) -> Handle {
    let mut h = handle(eases, 0, interp, 0.0, 1.0, dt);
    if interp == Interpolation::Bezier {
        h.speed /= dt;
    }
    h
}

/// Temporal ease handle of a turn from `v0` to `v1`, as progress per second.
fn turn_handle(
    eases: &[Ease],
    interp: Interpolation,
    v0: [f64; 3],
    v1: [f64; 3],
    dt: f64,
) -> Handle {
    let change = |d: usize| v1[d] - v0[d];
    // Projects from before a turn had one ease: one per angle, in degrees per
    // second. The angle that changes most speaks for all.
    let per_angle = eases.len() == 3;
    let d = (0..3).max_by(|a, b| change(*a).abs().total_cmp(&change(*b).abs()));
    let d = d.filter(|_| per_angle).unwrap_or(0);
    let mut h = handle(eases, d, interp, 0.0, 1.0, dt);
    if interp == Interpolation::Bezier {
        h.speed /= match per_angle {
            true if change(d) == 0.0 => 1.0,
            true => change(d),
            false => dt,
        };
        // It neither turns back nor past where it goes: AE 26.2.1 leaves the direction and
        // makes the handle as long as it may be.
        let whole = h.speed * dt;
        if !per_angle && whole < 0.0 {
            h.speed = 0.0;
        } else if !per_angle && whole * h.influence > 1.0 {
            h.influence = 1.0 / whole;
        }
    }
    h
}

/// AE temporal Bezier (AE-ANI-033) on one dimension: `x` seconds into a segment of
/// `dt` seconds from `y0` to `y1`.
fn ease_1d(dt: f64, x: f64, y0: f64, y1: f64, out: Handle, inn: Handle) -> f64 {
    if dt <= 0.0 {
        return y1;
    }
    if out.linear && inn.linear {
        return y0 + (y1 - y0) * (x / dt);
    }
    let x1 = out.influence * dt;
    let x2 = dt - inn.influence * dt;
    let y1c = y0 + out.speed * out.influence * dt;
    let y2c = y1 - inn.speed * inn.influence * dt;
    let u = solve_monotonic_x(x1, x2, dt, x);
    cubic(y0, y1c, y2c, y1, u)
}

/// Shared-ease interpolation (colours): one curve over the distance between the two
/// values, then every component moves by the same fraction.
fn progress_lerp(va: &[f64], vb: &[f64], dist: f64, dt: f64, x: f64, a: &Key, b: &Key) -> Value {
    let p = if dist <= 0.0 {
        0.0
    } else {
        let ho = handle(&a.ease_out, 0, a.interp_out, 0.0, dist, dt);
        let hi = handle(&b.ease_in, 0, b.interp_in, 0.0, dist, dt);
        ease_1d(dt, x, 0.0, dist, ho, hi) / dist
    };
    let out: Vec<f64> = va.iter().zip(vb).map(|(a, b)| a + (b - a) * p).collect();
    recompose(&a.value, &out)
}

/// Distance used for colour ease speeds (AE-ANI-034): AE's colour speeds are 8-bit
/// units per second along the Euclidean length of the 0–255 RGBA difference (verified
/// against AE 26 with one-, two- and three-channel changes, error < 1e-12).
fn color_distance(va: &[f64], vb: &[f64]) -> f64 {
    va.iter()
        .zip(vb)
        .map(|(a, b)| ((b - a) * 255.0).powi(2))
        .sum::<f64>()
        .sqrt()
}

fn decompose(v: &Value) -> Comps {
    match v {
        Value::Float(x) => Comps::Num(vec![*x]),
        Value::Vec2(x) => Comps::Num(x.to_vec()),
        Value::Vec3(x) => Comps::Num(x.to_vec()),
        Value::Color(x) => Comps::Num(x.to_vec()),
        Value::FloatList(x) => Comps::Num(x.clone()),
        // Times (time remap) interpolate in seconds, so speeds are seconds per second.
        Value::Time(t) => Comps::Num(vec![t.as_seconds()]),
        Value::Bezier(p) => Comps::Path(BezierPath::clone(p)),
        _ => Comps::Discrete,
    }
}

fn recompose(template: &Value, c: &[f64]) -> Value {
    match template {
        Value::Float(_) => Value::Float(c[0]),
        Value::Vec2(_) => Value::Vec2([c[0], c[1]]),
        Value::Vec3(_) => Value::Vec3([c[0], c[1], c[2]]),
        Value::Color(_) => Value::Color([c[0], c[1], c[2], c[3]]),
        Value::FloatList(_) => Value::FloatList(c.to_vec()),
        Value::Time(_) => Value::Time(Time::from_seconds(c[0])),
        Value::Int(_) => Value::Int(c[0].round() as i64),
        other => other.clone(),
    }
}

fn vec3_of(c: &Comps) -> [f64; 3] {
    match c {
        Comps::Num(v) => [
            v.first().copied().unwrap_or(0.0),
            v.get(1).copied().unwrap_or(0.0),
            v.get(2).copied().unwrap_or(0.0),
        ],
        _ => [0.0; 3],
    }
}

fn add3(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

fn same_topology(a: &BezierPath, b: &BezierPath) -> bool {
    a.vertices.len() == b.vertices.len()
        && a.in_tangents.len() == b.in_tangents.len()
        && a.out_tangents.len() == b.out_tangents.len()
}

fn lerp_path(a: &BezierPath, b: &BezierPath, p: f64) -> BezierPath {
    let lerp = |x: &[[f64; 2]], y: &[[f64; 2]]| -> Vec<[f64; 2]> {
        x.iter()
            .zip(y)
            .map(|(u, v)| [u[0] + (v[0] - u[0]) * p, u[1] + (v[1] - u[1]) * p])
            .collect()
    };
    BezierPath {
        vertices: lerp(&a.vertices, &b.vertices),
        in_tangents: lerp(&a.in_tangents, &b.in_tangents),
        out_tangents: lerp(&a.out_tangents, &b.out_tangents),
        closed: a.closed,
        feather: if a.feather.len() == b.feather.len() {
            a.feather
                .iter()
                .zip(&b.feather)
                .map(|(u, v)| FeatherPoint {
                    t: u.t + (v.t - u.t) * p,
                    radius: u.radius + (v.radius - u.radius) * p,
                    tension: u.tension + (v.tension - u.tension) * p,
                    corner_angle: u.corner_angle + (v.corner_angle - u.corner_angle) * p,
                    ..*u
                })
                .collect()
        } else {
            a.feather.clone()
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bae_model::KeyframeFlags;

    fn secs(s: f64) -> Time {
        Time::from_seconds(s)
    }

    fn bez(v: impl Into<Value>, ease: Vec<Ease>) -> Keyframe {
        Keyframe {
            interp_in: Interpolation::Bezier,
            interp_out: Interpolation::Bezier,
            ease_in: ease.clone(),
            ease_out: ease,
            ..Keyframe::linear(v)
        }
    }

    fn keys(list: Vec<(f64, Keyframe)>) -> BTreeMap<Time, Keyframe> {
        list.into_iter().map(|(t, k)| (secs(t), k)).collect()
    }

    fn f(v: Value) -> f64 {
        v.as_f64().unwrap()
    }

    #[test]
    fn linear_hold_and_outside_range() {
        let c = Curve::new(
            &keys(vec![
                (0.0, Keyframe::linear(0.0)),
                (1.0, Keyframe::hold(10.0)),
                (2.0, Keyframe::linear(20.0)),
            ]),
            CurveKind::PerDimension,
        )
        .unwrap();
        assert_eq!(f(c.sample(secs(-1.0))), 0.0);
        assert_eq!(f(c.sample(secs(0.5))), 5.0);
        assert_eq!(f(c.sample(secs(1.0))), 10.0);
        assert_eq!(f(c.sample(secs(1.999))), 10.0);
        assert_eq!(f(c.sample(secs(2.0))), 20.0);
        assert_eq!(f(c.sample(secs(9.0))), 20.0);
    }

    #[test]
    fn easy_ease_matches_ae() {
        // AE 26: rotation 0 → 360 over 2 s with Easy Ease, sampled at 1/60 s.
        let e = vec![Ease::default()];
        let c = Curve::new(
            &keys(vec![(0.0, bez(0.0, e.clone())), (2.0, bez(360.0, e))]),
            CurveKind::PerDimension,
        )
        .unwrap();
        let v = f(c.sample(Time(11_760_000)));
        assert!((v - 0.074_583_333_333_33).abs() < 1e-9, "{v}");
    }

    /// Position keys at 0, 1 (roving) and 2 s, the last one held on both sides:
    /// AE 26.2.1 stays at the first until the last.
    #[test]
    fn roving_keys_before_a_hold_wait() {
        let key = |x: f64, interp: Interpolation, roving: bool| {
            let mut k = Keyframe::linear(Value::Vec3([x, 540.0, 0.0]));
            (k.interp_in, k.interp_out) = (interp, interp);
            k.flags.roving = roving;
            k
        };
        let keys = [
            (0.0, key(200.0, Interpolation::Bezier, false)),
            (1.0, key(960.0, Interpolation::Linear, true)),
            (2.0, key(1720.0, Interpolation::Hold, false)),
        ];
        let keys = keys.map(|(t, k)| (Time::from_seconds(t), k)).into();
        let curve = Curve::new(&keys, CurveKind::Spatial).unwrap();
        for (t, x) in [(0.5, 200.0), (1.0, 200.0), (1.9, 200.0), (2.0, 1720.0)] {
            let at = curve.sample(Time::from_seconds(t));
            assert_eq!(at, Value::Vec3([x, 540.0, 0.0]), "{t}");
        }
    }

    /// How far AE 26.2.1 tells a plug-in its data is from one keyframe to the next
    /// (`PF_Arbitrary_INTERP_FUNC`): linear, eased, and with speeds over half a
    /// second and over two.
    #[test]
    fn a_plugins_data_goes_as_ae_says() {
        let key = |(speed_in, influence_in): (f64, f64), (speed, influence): (f64, f64)| {
            let mut k = Keyframe::linear(Value::Bytes(Vec::new().into()));
            let ease = |speed, influence| vec![Ease { speed, influence }];
            (k.interp_in, k.ease_in) = (Interpolation::Bezier, ease(speed_in, influence_in));
            (k.interp_out, k.ease_out) = (Interpolation::Bezier, ease(speed, influence));
            k
        };
        let linear = Keyframe::linear(Value::Bytes(Vec::new().into()));
        let easy = key((0.0, 33.3333), (0.0, 33.3333));
        let fast = key((1.0, 50.0), (2.0, 25.0));
        for (k, long, at, want) in [
            (&linear, 1.0, 0.4, 0.4),
            (&easy, 1.0, 0.25, 0.1563),
            (&easy, 1.0, 0.5, 0.5),
            (&easy, 1.0, 0.75, 0.8437),
            (&fast, 0.5, 0.1, 0.3069),
            (&fast, 0.5, 0.25, 0.5729),
            (&fast, 2.0, 0.5, 0.3610),
            (&fast, 2.0, 1.5, 0.7704),
        ] {
            let way = progress(k, k, long, at);
            assert!(
                (way - want).abs() < 1e-4,
                "{way}, not {want}, at {at} of {long}"
            );
        }
    }

    /// A path between two keys in AE 26.2.1, at each eighth of the way: the same for
    /// segments of 0.5, 1 and 4 seconds.
    #[test]
    fn a_paths_speed_is_of_the_segment() {
        let path = |y: f64| {
            Value::Bezier(
                bae_model::BezierPath {
                    vertices: vec![[10., y], [60., y], [60., y + 50.]],
                    in_tangents: vec![[0.; 2]; 3],
                    out_tangents: vec![[0.; 2]; 3],
                    closed: true,
                    ..Default::default()
                }
                .into(),
            )
        };
        for (out, inn, want) in [
            (
                (1., 16.67),
                (1., 16.67),
                [12.5, 25., 37.5, 50., 62.5, 75., 87.5],
            ),
            (
                (0.25, 16.67),
                (0.25, 16.67),
                [9., 21.8, 35.7, 50., 64.3, 78.2, 91.],
            ),
            (
                (0., 33.33),
                (0., 33.33),
                [4.3, 15.6, 31.6, 50., 68.4, 84.4, 95.7],
            ),
            (
                (2., 50.),
                (1., 20.),
                [23.3, 43.1, 59.3, 71.8, 80.8, 86.9, 91.9],
            ),
            (
                (3., 33.33),
                (0., 50.),
                [34.7, 62.3, 81.2, 92., 97.3, 99.3, 99.9],
            ),
        ] {
            for long in [0.5, 1., 4.] {
                let key = |y, (speed, influence)| {
                    let mut k = Keyframe::linear(path(y));
                    let ease = vec![Ease { speed, influence }];
                    (k.interp_in, k.ease_in) = (Interpolation::Bezier, ease.clone());
                    (k.interp_out, k.ease_out) = (Interpolation::Bezier, ease);
                    k
                };
                let keys = [(0., key(0., out)), (long, key(100., inn))];
                let keys = keys.map(|(t, k)| (Time::from_seconds(t), k)).into();
                let curve = Curve::new(&keys, CurveKind::PerDimension).unwrap();
                let pair: Vec<&Keyframe> = keys.values().collect();
                for (i, want) in want.into_iter().enumerate() {
                    // What a plug-in is told of its own data's way is the same.
                    let x = long * (i + 1) as f64 / 8.;
                    let way = 100. * progress(pair[0], pair[1], long, x);
                    assert!((way - want).abs() < 0.06, "{way}, not {want}");
                    let at = Time::from_seconds(long * (i + 1) as f64 / 8.);
                    let Value::Bezier(p) = curve.sample(at) else {
                        panic!();
                    };
                    let got = p.vertices[0][1];
                    assert!(
                        (got - want).abs() < 0.06,
                        "{out:?} {long} s: {got}, AE {want}"
                    );
                }
            }
        }
    }

    /// Orientation keys as AE 26.2.1 shows them in between: the shortest turn,
    /// one ease whose speed 1 is linear.
    #[test]
    fn orientation_takes_the_shortest_turn() {
        type At = (f64, [f64; 3]);
        let bezier = |speed: f64, influence: f64| {
            let ease = vec![Ease { speed, influence }];
            (Interpolation::Bezier, ease)
        };
        let linear = || (Interpolation::Linear, Vec::new());
        let check = |keys: &[At], ease: (Interpolation, Vec<Ease>), want: &[At]| {
            let keys: BTreeMap<Time, Keyframe> = keys
                .iter()
                .map(|(t, v)| {
                    let mut k = Keyframe::linear(Value::Vec3(*v));
                    (k.interp_in, k.ease_in) = ease.clone();
                    (k.interp_out, k.ease_out) = ease.clone();
                    (Time::from_seconds(*t), k)
                })
                .collect();
            let curve = Curve::new(&keys, CurveKind::Turn).unwrap();
            for (t, want) in want {
                let Value::Vec3(got) = curve.sample(Time::from_seconds(*t)) else {
                    panic!();
                };
                for (g, w) in got.iter().zip(want) {
                    assert!((g - w).abs() < 1e-3, "{keys:?} at {t}: {got:?} {want:?}");
                }
            }
        };
        let zero = [0.0; 3];
        let a = [90.0, 45.0, 10.0];
        check(
            &[(0.0, [0.0, 10.0, 0.0]), (1.0, [0.0, 350.0, 0.0])],
            linear(),
            &[(0.25, [0.0, 5.0, 0.0]), (0.75, [0.0, 355.0, 0.0])],
        );
        check(
            &[(0.0, zero), (1.0, a), (2.0, [10.0, 80.0, 200.0])],
            linear(),
            &[
                (0.25, [21.5279, 8.8262, 9.1904]),
                (0.5, [42.3625, 20.3618, 14.7304]),
                (1.0, [90.0, 45.0, 10.0]),
                (1.5, [107.757, 68.2725, 49.4893]),
                (1.875, [49.6097, 83.5288, 147.294]),
            ],
        );
        check(
            &[(0.0, [20.0, 30.0, 40.0]), (1.0, [200.0, 100.0, 300.0])],
            linear(),
            &[
                (0.25, [29.0786, 41.273, 53.3933]),
                (0.875, [34.2914, 74.0146, 96.7265]),
            ],
        );
        check(
            &[(0.0, zero), (1.0, [0.0, 0.0, 200.0])],
            linear(),
            &[(0.25, [0.0, 0.0, 320.0])],
        );
        check(
            &[(0.0, [30.0, 90.0, 0.0]), (1.0, [0.0, 90.0, 30.0])],
            linear(),
            &[(0.5, [0.0, 90.0, 30.0])],
        );
        check(
            &[(0.0, zero), (1.0, a)],
            bezier(0.0, 60.0),
            &[
                (0.25, [7.1154, 2.4757, 3.3294]),
                (0.625, [66.1856, 34.1324, 15.4462]),
            ],
        );
        // The speed is per segment, not per second.
        let y = [0.0, 90.0, 0.0];
        let third = 100.0 / 3.0;
        check(
            &[(0.0, zero), (4.0, y)],
            bezier(1.0, third),
            &[(0.5, [0.0, 11.25, 0.0])],
        );
        check(
            &[(0.0, zero), (4.0, y)],
            bezier(0.25, third),
            &[(1.0, [0.0, 16.1719, 0.0])],
        );
        // A fast one gets there and no further.
        for (speed, influence, at, want) in [
            (3.0, 50.0, 0.25, 43.75),
            (3.0, 50.0, 0.45, 49.95),
            (1.3, 90.0, 0.4, 46.057),
            (-1.0, 50.0, 0.5, 50.0),
        ] {
            check(
                &[(0.0, zero), (1.0, [0.0, 100.0, 0.0])],
                bezier(speed, influence),
                &[(at, [0.0, want, 0.0])],
            );
        }
        // Projects from before: an ease per angle, in degrees per second.
        let old = (
            Interpolation::Bezier,
            vec![
                Ease {
                    speed: 22.5,
                    influence: third
                };
                3
            ],
        );
        check(&[(0.0, zero), (4.0, y)], old, &[(0.5, [0.0, 11.25, 0.0])]);
    }

    #[test]
    fn spatial_straight_linear_is_constant_speed() {
        let k = |v: [f64; 3]| Keyframe {
            spatial_in: Some([0.0; 3]),
            spatial_out: Some([0.0; 3]),
            ..Keyframe::linear(v)
        };
        let c = Curve::new(
            &keys(vec![(0.0, k([0.0, 0.0, 0.0])), (1.0, k([100.0, 0.0, 0.0]))]),
            CurveKind::Spatial,
        )
        .unwrap();
        assert_eq!(c.kind(), CurveKind::Spatial);
        assert_eq!(c.sample(secs(0.25)), Value::Vec3([25.0, 0.0, 0.0]));
    }

    #[test]
    fn roving_span_is_one_ease() {
        // Three collinear keys, the middle one roving: speed is continuous through it,
        // so the middle key's own time does not matter.
        let k = |v: f64, roving: bool| Keyframe {
            spatial_in: Some([0.0; 3]),
            spatial_out: Some([0.0; 3]),
            flags: KeyframeFlags {
                roving,
                ..Default::default()
            },
            ..Keyframe::linear([v, 0.0, 0.0])
        };
        let a = Curve::new(
            &keys(vec![
                (0.0, k(0.0, false)),
                (0.2, k(50.0, true)),
                (1.0, k(100.0, false)),
            ]),
            CurveKind::Spatial,
        )
        .unwrap();
        assert_eq!(a.sample(secs(0.5)), Value::Vec3([50.0, 0.0, 0.0]));
        assert_eq!(a.sample(secs(0.1)), Value::Vec3([10.0, 0.0, 0.0]));
    }

    /// The keyframes around a time make what all of them make there.
    #[test]
    fn a_curve_around_a_time() {
        let mut seed = 7u64;
        let mut random = move |most: f64| {
            seed = seed
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            (seed >> 33) as f64 / f64::from(1u32 << 31) * most
        };
        for kind in [CurveKind::PerDimension, CurveKind::Spatial, CurveKind::Turn] {
            for round in 0..40 {
                let count = 1 + round % 9;
                let all = keys(
                    (0..count)
                        .map(|i| {
                            let mut three = || std::array::from_fn(|_| random(200.0) - 100.0);
                            let mut k = Keyframe::linear(Value::Vec3(three()));
                            if kind == CurveKind::Spatial {
                                (k.spatial_in, k.spatial_out) = (Some(three()), Some(three()));
                            }
                            let side = |random: &mut dyn FnMut(f64) -> f64| {
                                let one = random(3.0);
                                let eases = if kind == CurveKind::PerDimension {
                                    3
                                } else {
                                    1
                                };
                                let ease = (0..eases).map(|_| Ease {
                                    speed: random(300.0),
                                    influence: 1.0 + random(80.0),
                                });
                                let interp = match one as u32 {
                                    0 => Interpolation::Linear,
                                    1 => Interpolation::Bezier,
                                    _ => Interpolation::Hold,
                                };
                                (interp, ease.collect::<Vec<_>>())
                            };
                            (k.interp_in, k.ease_in) = side(&mut random);
                            (k.interp_out, k.ease_out) = side(&mut random);
                            k.flags.roving = kind == CurveKind::Spatial && random(3.0) > 2.0;
                            (f64::from(i) * 0.4, k)
                        })
                        .collect(),
                );
                let whole = Curve::new(&all, kind).unwrap();
                for step in -5..80 {
                    let t = secs(f64::from(step) * 0.05);
                    let near = Curve::around(&all, kind, t).unwrap();
                    assert_eq!(
                        near.sample(t),
                        whole.sample(t),
                        "{kind:?} {step} of {all:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn clamp_after_interpolation() {
        let c = Curve::new(
            &keys(vec![
                (
                    0.0,
                    bez(
                        0.0,
                        vec![Ease {
                            speed: 0.0,
                            influence: 50.0,
                        }],
                    ),
                ),
                (
                    1.0,
                    bez(
                        100.0,
                        vec![Ease {
                            speed: -400.0,
                            influence: 50.0,
                        }],
                    ),
                ),
            ]),
            CurveKind::PerDimension,
        )
        .unwrap()
        .with_clamp(0.0, 100.0);
        let max = (0..=100)
            .map(|i| f(c.sample(secs(i as f64 / 100.0))))
            .fold(f64::MIN, f64::max);
        assert_eq!(max, 100.0);
    }
}
