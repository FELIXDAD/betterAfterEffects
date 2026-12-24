//! Paint strokes as the renderer sees them (the Paint effect, `ADBE Paint`).
//! The comp conversion packs the strokes visible at the frame into the
//! effect's parameter [`STROKES_PARAM`]; the effect unpacks them. Packing keeps
//! them in the effect's parameters, so the frame cache sees every change.

use bae_anim::EvaluatedPrim;
use bae_model::stroke::{even_timing, point, segment};
use bae_model::{BezierPath, PrimPath, Time, Value};
use glam::{DAffine2, DMat2, DVec2};

/// The Paint effect's matchName.
pub const PAINT_EFFECT: &str = "ADBE Paint";
/// The effect parameter holding the packed strokes (AE parameters start at 1).
pub const STROKES_PARAM: u32 = 0;
/// Clone Stamp source layers: source `k` (1-based) is parameter
/// `SOURCE_PARAM + k`, a `PrimRef`.
pub const SOURCE_PARAM: u32 = 1_000;

/// When a Clone Stamp stroke reads its source.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum CloneTime {
    /// The current time shifted (Source Time Shift; zero: the same frame).
    #[default]
    Now,
    Shift(Time),
    /// Lock Source Time: always this time.
    Locked(Time),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tool {
    Brush,
    Clone,
    Eraser,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Erase {
    LayerAndPaint,
    PaintOnly,
    LastStroke,
}

/// One stroke at the frame. Lengths are layer pixels before `transform`.
#[derive(Clone, Debug, PartialEq)]
pub struct Stroke {
    pub tool: Tool,
    pub erase: Erase,
    /// The path, without the stroke's transform (its feather points unused).
    pub path: BezierPath,
    /// When the brush passed the path's vertices: pairs of the time (0–1)
    /// and the vertex (empty: at an even speed).
    pub timing: Vec<[f64; 2]>,
    /// The pen's factors over that time (empty: 1).
    pub pressure: Pressure,
    /// The time drawn from and to (Start and End), 0–1.
    pub from: f64,
    pub to: f64,
    /// Places the whole stroke, brush included.
    pub transform: DAffine2,
    /// Straight RGBA.
    pub color: [f32; 4],
    /// Blend mode: its place in [`bae_model::schema::BLEND_MODES`].
    pub mode: usize,
    pub diameter: f64,
    /// Degrees, counter-clockwise.
    pub angle: f64,
    /// 0–1.
    pub hardness: f64,
    pub roundness: f64,
    /// Distance between dabs as a fraction of the brush's shorter diameter.
    pub spacing: f64,
    pub opacity: f64,
    pub flow: f64,
    /// 0 RGBA, 1 RGB, 2 Alpha.
    pub channels: u8,
    /// Clone Stamp: where the source is read, from the path's own place.
    pub clone_offset: DVec2,
    /// Clone Stamp: the layer to read (`None`: the image painted so far).
    pub clone_source: Option<PrimPath>,
    /// Clone Stamp: when to read it.
    pub clone_time: CloneTime,
}

/// What a pen made of the brush: pairs of the time and a factor each.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Pressure {
    pub diameter: Vec<[f64; 2]>,
    pub opacity: Vec<[f64; 2]>,
    pub flow: Vec<[f64; 2]>,
    pub roundness: Vec<[f64; 2]>,
}

impl Default for Stroke {
    /// A stroke as the schema's defaults have it.
    fn default() -> Self {
        Self {
            tool: Tool::Brush,
            erase: Erase::LayerAndPaint,
            path: BezierPath::default(),
            timing: Vec::new(),
            pressure: Pressure::default(),
            from: 0.0,
            to: 1.0,
            transform: DAffine2::IDENTITY,
            color: [1.0; 4],
            mode: 0,
            diameter: 10.0,
            angle: 0.0,
            hardness: 1.0,
            roundness: 1.0,
            spacing: 0.25,
            opacity: 1.0,
            flow: 1.0,
            channels: 0,
            clone_offset: DVec2::ZERO,
            clone_source: None,
            clone_time: CloneTime::Now,
        }
    }
}

/// One touch of the brush, in the stroke's own space.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Dab {
    pub center: DVec2,
    pub radius: f64,
    pub roundness: f64,
    /// How much of it goes on: the flow, and the part of it drawn yet.
    pub flow: f64,
    /// What the paint builds up to, a part of the stroke's opacity.
    pub opacity: f64,
}

/// The shortest step between dabs, in pixels.
const MIN_STEP: f64 = 0.25;
/// The most dabs of one stroke: a longer path has them further apart.
const MAX_DABS: f64 = 262_144.0;

/// `pairs` (ascending first numbers) at `x`, linear between them.
fn along(pairs: &[[f64; 2]], x: f64) -> Option<f64> {
    let (first, last) = (pairs.first()?, pairs.last()?);
    if x <= first[0] {
        return Some(first[1]);
    }
    let i = pairs.partition_point(|p| p[0] <= x);
    // Not a number, from a damaged project.
    let Some(at) = i.checked_sub(1).map(|i| pairs[i]) else {
        return Some(first[1]);
    };
    let Some(next) = pairs.get(i) else {
        return Some(last[1]);
    };
    Some(at[1] + (next[1] - at[1]) * (x - at[0]) / (next[0] - at[0]))
}

/// A path measured: the length up to points along it, a few per curve.
struct Track {
    points: Vec<DVec2>,
    lengths: Vec<f64>,
    /// The length up to each vertex.
    vertices: Vec<f64>,
}

impl Track {
    fn new(path: &BezierPath) -> Self {
        let mut track = Track {
            points: path
                .vertices
                .first()
                .map(|v| DVec2::from_array(*v))
                .into_iter()
                .collect(),
            lengths: vec![0.0],
            vertices: vec![0.0],
        };
        for i in 1..path.vertices.len() {
            let s = segment(path, i - 1);
            let straight = s[0] == s[1] && s[2] == s[3];
            let steps = if straight { 1 } else { 32 };
            for k in 1..=steps {
                let p = DVec2::from_array(point(s, f64::from(k) / f64::from(steps)));
                let from = track.points[track.points.len() - 1];
                track.lengths.push(track.length() + from.distance(p));
                track.points.push(p);
            }
            track.vertices.push(track.length());
        }
        track
    }

    fn length(&self) -> f64 {
        self.lengths.last().copied().unwrap_or(0.0)
    }

    /// The length up to vertex `v` (its fraction: of the way to the next).
    fn up_to(&self, v: f64) -> f64 {
        let i = (v.max(0.0) as usize).min(self.vertices.len() - 1);
        let next = self
            .vertices
            .get(i + 1)
            .copied()
            .unwrap_or(self.vertices[i]);
        self.vertices[i] + (next - self.vertices[i]) * (v - i as f64).clamp(0.0, 1.0)
    }

    fn at(&self, length: f64) -> DVec2 {
        let i = self.lengths.partition_point(|l| *l <= length);
        if i == 0 || i >= self.points.len() {
            return self.points[i.min(self.points.len() - 1)];
        }
        let (a, b) = (self.lengths[i - 1], self.lengths[i]);
        self.points[i - 1].lerp(self.points[i], (length - a) / (b - a))
    }
}

impl Stroke {
    /// Whether the Clone Stamp reads another layer or another time (not the
    /// image being painted).
    pub fn clones_elsewhere(&self) -> bool {
        self.tool == Tool::Clone
            && (self.clone_source.is_some() || self.clone_time != CloneTime::Now)
    }

    /// The stroke's dabs in drawing order, as AE 26.2.1 lays them (measured):
    /// every `spacing` of the brush's shorter diameter from the path's
    /// start, whatever Start and End are, each on as much as the drawn part
    /// covers of the way to the next one.
    pub fn dabs(&self) -> Vec<Dab> {
        self.dabs_apart(MIN_STEP)
    }

    /// [`Stroke::dabs`] at least `apart` pixels from one to the next.
    pub fn dabs_apart(&self, apart: f64) -> Vec<Dab> {
        let mut out = Vec::new();
        let (from, to) = (self.from.clamp(0.0, 1.0), self.to.clamp(0.0, 1.0));
        if self.path.vertices.is_empty() || from >= to {
            return out;
        }
        let track = Track::new(&self.path);
        let length = track.length();
        // A path or a brush out of all bounds (a damaged project).
        if !length.is_finite() || !self.diameter.is_finite() {
            return out;
        }
        let apart = apart.max(length / MAX_DABS);
        // The time against the length.
        let even;
        let times: Vec<[f64; 2]> = if self.timing.len() > 1 {
            self.timing
                .iter()
                .map(|[t, v]| [*t, track.up_to(*v)])
                .collect()
        } else {
            even = even_timing(&self.path);
            even.iter()
                .zip(&track.vertices)
                .map(|(t, l)| [*t, *l])
                .collect()
        };
        let lengths: Vec<[f64; 2]> = times.iter().map(|[t, l]| [*l, *t]).collect();
        let (start, end) = (along(&times, from), along(&times, to));
        let (Some(start), Some(end)) = (start, end) else {
            return out;
        };
        let factor = |pairs: &[[f64; 2]], t: f64| along(pairs, t).unwrap_or(1.0).max(0.0);
        let mut at = 0.0;
        loop {
            let t = along(&lengths, at).unwrap_or(0.0);
            let diameter = self.diameter * factor(&self.pressure.diameter, t);
            let roundness = (self.roundness * factor(&self.pressure.roundness, t)).clamp(0.01, 1.0);
            let step = (self.spacing * diameter * roundness).max(apart);
            // A click: one whole dab.
            let on = if length < step {
                1.0
            } else {
                ((end.min(at + step) - start.max(at)) / step).max(0.0)
            };
            if on > 0.0 && diameter > 0.0 {
                out.push(Dab {
                    center: track.at(at),
                    radius: diameter / 2.0,
                    roundness,
                    flow: self.flow * factor(&self.pressure.flow, t).min(1.0) * on,
                    opacity: factor(&self.pressure.opacity, t).min(1.0),
                });
            }
            at += step;
            if at >= end || at > length {
                return out;
            }
        }
    }

    /// Maps a brush of radius 1 (before `roundness`) onto the layer: its
    /// angle, then the stroke's scale and rotation.
    pub fn brush(&self, roundness: f64) -> DMat2 {
        self.transform.matrix2
            * DMat2::from_angle(-self.angle.to_radians())
            * DMat2::from_diagonal(DVec2::new(1.0, roundness))
    }
}

fn token(p: &EvaluatedPrim, attr: &str) -> String {
    match p.get(attr) {
        Some(Value::Enum(s) | Value::String(s)) => s.clone(),
        _ => String::new(),
    }
}

/// The strokes of a Paint effect visible at layer time `t`, oldest first.
pub fn strokes(children: &[EvaluatedPrim], t: Time) -> Vec<Stroke> {
    children.iter().filter_map(|p| stroke(p, t)).collect()
}

fn stroke(p: &EvaluatedPrim, t: Time) -> Option<Stroke> {
    let time = |a: &str| match p.get(a) {
        Some(Value::Time(t)) => Some(*t),
        _ => None,
    };
    let (from, to) = (time("in_point")?, time("out_point")?);
    if t < from || t >= to || p.get("enabled") == Some(&Value::Bool(false)) {
        return None;
    }
    let Some(Value::Bezier(path)) = p.get("path") else {
        return None;
    };
    let f = |a: &str, d: f64| p.f64(a).unwrap_or(d);
    let percent = |a: &str, d: f64| (f(a, d) / 100.0).clamp(0.0, 1.0);
    let v2 = |a: &str, d: [f64; 2]| match p.get(a) {
        Some(Value::Vec2(v)) => DVec2::from_array(*v),
        _ => DVec2::from_array(d),
    };
    let pairs = |a: &str| match p.get(a) {
        Some(Value::FloatList(v)) => v.as_chunks::<2>().0.to_vec(),
        _ => Vec::new(),
    };
    let transform = DAffine2::from_scale_angle_translation(
        v2("transform:scale", [100.0; 2]) / 100.0,
        f("transform:rotation", 0.0).to_radians(),
        v2("transform:position", [0.0; 2]),
    ) * DAffine2::from_translation(-v2("transform:anchor_point", [0.0; 2]));
    // Times of another path (its vertices changed since): an even speed.
    let last = path.vertices.len().saturating_sub(1) as f64;
    let mut timing = pairs("timing");
    if timing.last().is_some_and(|[_, v]| (v - last).abs() > 1e-9) {
        timing.clear();
    }
    let mode = token(p, "mode");
    Some(Stroke {
        tool: match token(p, "tool").as_str() {
            "clone" => Tool::Clone,
            "eraser" => Tool::Eraser,
            _ => Tool::Brush,
        },
        erase: match token(p, "erase").as_str() {
            "paint" => Erase::PaintOnly,
            "last_stroke" => Erase::LastStroke,
            _ => Erase::LayerAndPaint,
        },
        timing,
        pressure: Pressure {
            diameter: pairs("pressure:diameter"),
            opacity: pairs("pressure:opacity"),
            flow: pairs("pressure:flow"),
            roundness: pairs("pressure:roundness"),
        },
        from: percent("start", 0.0),
        to: percent("end", 100.0),
        transform,
        color: match p.get("color") {
            Some(Value::Color(c)) => c.map(|v| v as f32),
            _ => [1.0; 4],
        },
        mode: bae_model::schema::BLEND_MODES
            .iter()
            .position(|m| *m == mode)
            .unwrap_or(0),
        diameter: f("diameter", 10.0).max(0.0),
        angle: f("angle", 0.0),
        hardness: percent("hardness", 100.0),
        roundness: percent("roundness", 100.0),
        spacing: (f("spacing", 25.0) / 100.0).max(0.01),
        opacity: percent("opacity", 100.0),
        flow: percent("flow", 100.0),
        channels: match token(p, "channels").as_str() {
            "rgb" => 1,
            "alpha" => 2,
            _ => 0,
        },
        // Strokes of earlier versions say where the first point reads.
        clone_offset: match p.get("clone:position") {
            Some(Value::Vec2(at)) => {
                let first = path.vertices.first().copied().unwrap_or_default();
                DVec2::from_array(*at) - DVec2::from_array(first)
            }
            _ => v2("clone:offset", [0.0; 2]),
        },
        clone_source: match p.get("clone:source") {
            Some(Value::PrimRef(r)) => Some(r.clone()),
            _ => None,
        },
        clone_time: match (p.get("clone:lock_time"), time("clone:time")) {
            (Some(Value::Bool(true)), Some(t)) => CloneTime::Locked(t),
            _ => match time("clone:time_shift") {
                Some(t) if t != Time::ZERO => CloneTime::Shift(t),
                _ => CloneTime::Now,
            },
        },
        path: BezierPath::clone(path),
    })
}

/// [`unpack`]'s stand-in for Clone Stamp source `k`, until [`strokes_of`]
/// resolves it.
const PLACEHOLDER: &str = "/clone_source_";

/// The distinct Clone Stamp source layers of `strokes`, in first-use order.
fn sources(strokes: &[Stroke]) -> Vec<&PrimPath> {
    let mut out: Vec<&PrimPath> = Vec::new();
    for s in strokes {
        if let Some(src) = &s.clone_source
            && !out.contains(&src)
        {
            out.push(src);
        }
    }
    out
}

/// The parameters naming the strokes' Clone Stamp source layers
/// ([`SOURCE_PARAM`] + k).
pub fn source_params(strokes: &[Stroke]) -> Vec<(u32, Value)> {
    sources(strokes)
        .into_iter()
        .enumerate()
        .map(|(i, p)| (SOURCE_PARAM + i as u32 + 1, Value::PrimRef(p.clone())))
        .collect()
}

/// The strokes as one parameter value.
pub fn pack(strokes: &[Stroke]) -> Value {
    let list = sources(strokes);
    let mut v = Vec::new();
    for s in strokes {
        let source = s
            .clone_source
            .as_ref()
            .and_then(|p| list.iter().position(|q| *q == p))
            .map_or(0.0, |i| (i + 1) as f64);
        let (clone_mode, at) = match s.clone_time {
            CloneTime::Now => (0.0, 0.0),
            CloneTime::Shift(t) => (1.0, t.as_seconds()),
            CloneTime::Locked(t) => (2.0, t.as_seconds()),
        };
        v.extend([s.tool as u8, s.erase as u8, s.channels].map(f64::from));
        v.extend([s.mode as f64, s.from, s.to]);
        v.extend(s.transform.to_cols_array());
        v.extend(s.color.map(f64::from));
        v.extend([s.diameter, s.angle, s.hardness, s.roundness, s.spacing]);
        v.extend([s.opacity, s.flow, s.clone_offset.x, s.clone_offset.y]);
        v.extend([source, clone_mode, at]);
        v.push(s.path.vertices.len() as f64);
        for i in 0..s.path.vertices.len() {
            for list in [&s.path.vertices, &s.path.in_tangents, &s.path.out_tangents] {
                v.extend(list.get(i).copied().unwrap_or_default());
            }
        }
        let p = &s.pressure;
        for pairs in [&s.timing, &p.diameter, &p.opacity, &p.flow, &p.roundness] {
            v.push(pairs.len() as f64);
            v.extend(pairs.iter().flatten());
        }
    }
    Value::FloatList(v)
}

/// The strokes a render effect carries, their Clone Stamp sources resolved
/// from its [`SOURCE_PARAM`] parameters.
pub fn strokes_of(effect: &crate::RenderEffect) -> Vec<Stroke> {
    let mut strokes = effect.param(STROKES_PARAM).map(unpack).unwrap_or_default();
    for s in &mut strokes {
        if let Some(k) = s
            .clone_source
            .take()
            .and_then(|p| p.as_str().strip_prefix(PLACEHOLDER).map(str::to_owned))
            && let Ok(k) = k.parse::<u32>()
            && let Some(Value::PrimRef(p)) = effect.param(SOURCE_PARAM + k)
        {
            s.clone_source = Some(p.clone());
        }
    }
    strokes
}

/// The strokes [`pack`] packed (Clone Stamp sources as placeholders; see
/// [`strokes_of`]).
pub fn unpack(value: &Value) -> Vec<Stroke> {
    let Value::FloatList(v) = value else {
        return Vec::new();
    };
    let mut at = v.iter().copied();
    let mut out = Vec::new();
    while let Some(tool) = at.next() {
        let Some(s) = unpack_one(tool, &mut at) else {
            break;
        };
        out.push(s);
    }
    out
}

fn unpack_one(tool: f64, v: &mut impl Iterator<Item = f64>) -> Option<Stroke> {
    fn take<const N: usize>(v: &mut impl Iterator<Item = f64>) -> Option<[f64; N]> {
        let mut out = [0.0; N];
        for x in &mut out {
            *x = v.next()?;
        }
        Some(out)
    }
    let [erase, channels, mode, from, to] = take(v)?;
    let transform = DAffine2::from_cols_array(&take(v)?);
    let color = take::<4>(v)?.map(|c| c as f32);
    let [diameter, angle, hardness, roundness, spacing] = take(v)?;
    let [opacity, flow, x, y, source, clone_mode, clone_at] = take(v)?;
    let mut path = BezierPath::default();
    for _ in 0..v.next()? as usize {
        let [vx, vy, ix, iy, ox, oy] = take(v)?;
        path.vertices.push([vx, vy]);
        path.in_tangents.push([ix, iy]);
        path.out_tangents.push([ox, oy]);
    }
    let mut pairs = || -> Option<Vec<[f64; 2]>> {
        let n = v.next()? as usize;
        (0..n).map(|_| take(v)).collect()
    };
    let timing = pairs()?;
    let pressure = Pressure {
        diameter: pairs()?,
        opacity: pairs()?,
        flow: pairs()?,
        roundness: pairs()?,
    };
    Some(Stroke {
        tool: match tool as u8 {
            1 => Tool::Clone,
            2 => Tool::Eraser,
            _ => Tool::Brush,
        },
        erase: match erase as u8 {
            1 => Erase::PaintOnly,
            2 => Erase::LastStroke,
            _ => Erase::LayerAndPaint,
        },
        path,
        timing,
        pressure,
        from,
        to,
        transform,
        color,
        mode: mode as usize,
        diameter,
        angle,
        hardness,
        roundness,
        spacing,
        opacity,
        flow,
        channels: channels as u8,
        clone_offset: DVec2::new(x, y),
        // Source k, resolved by `strokes_of`.
        clone_source: (source >= 1.0)
            .then(|| PrimPath::new(&format!("{PLACEHOLDER}{}", source as u32)).ok())
            .flatten(),
        clone_time: match clone_mode as u8 {
            1 => CloneTime::Shift(Time::from_seconds(clone_at)),
            2 => CloneTime::Locked(Time::from_seconds(clone_at)),
            _ => CloneTime::Now,
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(points: &[[f64; 2]]) -> BezierPath {
        BezierPath {
            vertices: points.to_vec(),
            in_tangents: vec![[0.0; 2]; points.len()],
            out_tangents: vec![[0.0; 2]; points.len()],
            ..Default::default()
        }
    }

    /// `(place along x, flow)` of the dabs of a stroke 120 px long.
    fn laid(s: Stroke) -> Vec<(f64, f64)> {
        let path = if s.path.vertices.is_empty() {
            line(&[[0.0, 0.0], [120.0, 0.0]])
        } else {
            s.path.clone()
        };
        let round = |v: f64| (v * 1000.0).round() / 1000.0;
        let dabs = Stroke { path, ..s }.dabs();
        dabs.iter()
            .map(|d| (round(d.center.x), round(d.flow)))
            .collect()
    }

    /// Where AE 26.2.1 puts the dabs of the same strokes, and how strong.
    #[test]
    fn dabs_go_where_ae_puts_them() {
        let every = |spacing: f64| Stroke {
            diameter: 20.0,
            spacing,
            ..Default::default()
        };
        // No dab where the path ends on a step; a part of one past the last.
        let whole: Vec<f64> = laid(every(1.0)).iter().map(|d| d.0).collect();
        assert_eq!(whole, [0.0, 20.0, 40.0, 60.0, 80.0, 100.0]);
        assert_eq!(laid(every(0.7)).last(), Some(&(112.0, 0.571)));
        // Start and End do not move the dabs; the ones they cut are weaker.
        let cut = laid(Stroke {
            from: 0.3,
            to: 0.55,
            ..every(0.5)
        });
        assert_eq!(cut, [(30.0, 0.4), (40.0, 1.0), (50.0, 1.0), (60.0, 0.6)]);
        // Steps are of the brush's shorter diameter.
        let flat = Stroke {
            roundness: 0.3,
            ..every(1.0)
        };
        assert_eq!(laid(flat)[1].0, 6.0);
        // End is of the time drawing took: the middle passed at 80 %.
        let slow = Stroke {
            path: line(&[[0.0, 0.0], [60.0, 0.0], [120.0, 0.0]]),
            timing: vec![[0.0, 0.0], [0.8, 1.0], [1.0, 2.0]],
            ..every(1.0)
        };
        let half = laid(Stroke {
            to: 0.5,
            ..slow.clone()
        });
        assert_eq!(half, [(0.0, 1.0), (20.0, 0.875)]);
        assert_eq!(laid(Stroke { to: 0.9, ..slow }).last(), Some(&(80.0, 0.5)));
        // A click is one whole dab.
        let click = Stroke {
            path: line(&[[5.0, 5.0]]),
            ..every(1.0)
        };
        assert_eq!(laid(click), [(5.0, 1.0)]);
        assert!(
            laid(Stroke {
                to: 0.0,
                ..every(1.0)
            })
            .is_empty()
        );
    }

    /// Paths out of all bounds lay nothing, and a very long one no more dabs
    /// than there is room for.
    #[test]
    fn dabs_have_an_end() {
        let brush = |to: f64| Stroke {
            path: line(&[[0.0, 0.0], [to, 0.0]]),
            diameter: 1.0,
            spacing: 0.01,
            ..Default::default()
        };
        for to in [f64::NAN, f64::INFINITY, 1e300] {
            let n = brush(to).dabs().len();
            assert!(n <= MAX_DABS as usize + 1, "{to}: {n}");
        }
        let long = brush(1e6).dabs();
        assert!((250_000..=MAX_DABS as usize + 1).contains(&long.len()));
        assert!(long.last().unwrap().center.x > 999_990.0);
        // Up to there nothing changes.
        assert_eq!(brush(60_000.0).dabs().len(), 240_000);
        let huge = Stroke {
            diameter: f64::INFINITY,
            ..brush(10.0)
        };
        assert!(huge.dabs().is_empty());
        let nan = Stroke {
            timing: vec![[0.0, f64::NAN], [f64::NAN, 1.0]],
            ..brush(10.0)
        };
        assert!(nan.dabs().len() <= 41);
    }

    /// A pen pressed harder along the way: wider dabs further apart.
    #[test]
    fn pressure_changes_the_dabs() {
        let ramp = vec![[0.0, 0.2], [1.0, 1.0]];
        let s = Stroke {
            path: line(&[[0.0, 0.0], [120.0, 0.0]]),
            diameter: 20.0,
            spacing: 1.0,
            pressure: Pressure {
                diameter: ramp.clone(),
                opacity: ramp,
                ..Default::default()
            },
            ..Default::default()
        };
        let dabs = s.dabs();
        assert_eq!((dabs[0].radius, dabs[0].opacity), (2.0, 0.2));
        assert_eq!(dabs[1].center.x, 4.0);
        let steps: Vec<f64> = dabs
            .windows(2)
            .map(|w| w[1].center.x - w[0].center.x)
            .collect();
        assert!(steps.is_sorted(), "{steps:?}");
    }

    #[test]
    fn strokes_pack() {
        let s = Stroke {
            tool: Tool::Eraser,
            erase: Erase::LastStroke,
            path: BezierPath {
                out_tangents: vec![[1.0, 2.0], [0.0; 2]],
                ..line(&[[0.0, 0.0], [10.0, 0.0]])
            },
            timing: vec![[0.0, 0.0], [1.0, 1.0]],
            pressure: Pressure {
                flow: vec![[0.0, 0.5]],
                ..Default::default()
            },
            from: 0.25,
            transform: DAffine2::from_scale_angle_translation(
                DVec2::new(2.0, 1.0),
                0.5,
                DVec2::new(3.0, 4.0),
            ),
            color: [1.0, 0.5, 0.0, 1.0],
            mode: 4,
            channels: 1,
            clone_offset: DVec2::new(3.0, 4.0),
            ..Default::default()
        };
        assert_eq!(
            unpack(&pack(&[s.clone(), s.clone()])),
            vec![s.clone(), s.clone()]
        );
        // A Clone Stamp from another layer, shifted in time: the source goes
        // in its own parameter, `strokes_of` brings it back.
        let source = PrimPath::new("/comps/main/layers/red").unwrap();
        let clone = Stroke {
            tool: Tool::Clone,
            clone_source: Some(source.clone()),
            clone_time: CloneTime::Shift(Time::from_seconds(0.5)),
            ..s
        };
        let strokes = [clone.clone()];
        let mut params = vec![(STROKES_PARAM, pack(&strokes))];
        params.extend(source_params(&strokes));
        assert_eq!(params[1], (SOURCE_PARAM + 1, Value::PrimRef(source)));
        let effect = crate::RenderEffect {
            path: PrimPath::new("/comps/main/layers/white/effects/Paint").unwrap(),
            effect: PAINT_EFFECT.into(),
            enabled: true,
            params,
        };
        assert_eq!(strokes_of(&effect), vec![clone]);
    }
}
