//! What a stroke with a brush (`stroke:brush`) covers: an ellipse that goes along its path, or
//! artwork that is bent along it. How Illustrator bends it is measured in what it wrote into files:
//! a point of the artwork is as far along the path as it is in its box, and as far beside it as it
//! is from the middle of that; at a corner it goes to where the lines beside the path meet. Or it
//! is laid along it in tiles (`brush/tiles.rs`).

mod tiles;

use bae_model::{PrimPath, PrimView, Stage, Value};
use bae_vector::kurbo::{
    self, Affine, BezPath, CubicBez, ParamCurve as _, ParamCurveArclen as _, ParamCurveDeriv as _,
    PathEl, PathSeg, Point, Shape as _, StrokeOpts, Vec2,
};
use bae_vector::scene::DrawItem;
use bae_vector::{Brush as Paint, FillRule, operators};

pub use tiles::Tiles;

/// How far a bent outline may be off, in points.
const NEAR: f64 = 0.01;
/// Halves of halves until it is near enough.
const DEEP: usize = 6;
/// Places on a curve whose distance along it is known.
const STEPS: usize = 48;

/// What the color of the stroke does with those of the artwork.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tint {
    #[default]
    None,
    /// Black is that color, white stays white.
    Tints,
    /// Grey is that color; black stays black, too.
    TintsShades,
    /// The key color is that color, and the others are as far from it as they were.
    HueShift,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Brush {
    /// How wide and high it is, and its angle: radians, against the clock.
    Nib {
        size: [f64; 2],
        angle: f64,
    },
    Art(Art),
    Pattern(Tiles),
}

/// Artwork that goes along a path.
#[derive(Clone, Debug, PartialEq)]
pub struct Art {
    /// The lowest first.
    pieces: Vec<Piece>,
    /// Half of how high its box is, at a stroke width of 1.
    half: f64,
    /// How long its box is, where it keeps its proportions.
    long: Option<f64>,
    tint: Tint,
    key: [f32; 3],
}

#[derive(Clone, Debug, PartialEq)]
struct Piece {
    /// Along the path from 0 to 1; to the right of it in points, at a stroke width of 1. What is in
    /// it goes round one way.
    path: BezPath,
    color: [f32; 4],
}

/// The colors of a brush that has artwork, and what the stroke's does with them.
fn tint_of(view: &PrimView<'_>) -> (Tint, [f32; 3]) {
    let tint = match view.value("tint").and_then(Value::as_str) {
        Some("tints") => Tint::Tints,
        Some("tints_shades") => Tint::TintsShades,
        Some("hue_shift") => Tint::HueShift,
        _ => Tint::None,
    };
    let key = match view.value("key_color") {
        Some(Value::Color([r, g, b, _])) => [*r, *g, *b].map(|v| v as f32),
        _ => [0.0; 3],
    };
    (tint, key)
}

impl Brush {
    /// `items`: some of the artwork of a brush, drawn in its own coordinates. `None`: nothing here
    /// draws with one of this kind.
    pub fn read(view: &PrimView<'_>, items: impl Fn(&[PrimPath]) -> Vec<DrawItem>) -> Option<Self> {
        let artwork = || crate::query::artwork(view.stage(), view.path());
        let number = |attr: &str, or: f64| view.value(attr).and_then(Value::as_f64).unwrap_or(or);
        let word = |attr: &str| view.value(attr).and_then(Value::as_str);
        let on = |attr: &str| view.value(attr) == Some(&Value::Bool(true));
        match word("brush_kind").unwrap_or("calligraphic") {
            "calligraphic" => {
                let wide = number("diameter", 5.0).max(0.0);
                let round = (number("roundness", 100.0) / 100.0).clamp(0.0, 1.0);
                Some(Brush::Nib {
                    size: [wide, wide * round],
                    angle: number("angle", 0.0).to_radians(),
                })
            }
            "art" => {
                let [w, h] = match view.value("size") {
                    Some(Value::Vec2(size)) if size.iter().all(|v| *v > 0.0) => *size,
                    _ => return None,
                };
                let high = number("scale", 100.0).max(0.0) / 100.0;
                let mut to =
                    Affine::scale_non_uniform(1.0 / w, high) * Affine::translate((0.0, -h / 2.0));
                if on("flip_along") {
                    to = Affine::new([-1.0, 0.0, 0.0, 1.0, 1.0, 0.0]) * to;
                }
                if on("flip_across") {
                    to = Affine::scale_non_uniform(1.0, -1.0) * to;
                }
                let mut pieces = Vec::new();
                add(items(&artwork()), to, 1.0, &mut pieces);
                let (tint, key) = tint_of(view);
                Some(Brush::Art(Art {
                    pieces,
                    half: h / 2.0 * high,
                    long: on("proportional").then_some(w),
                    tint,
                    key,
                }))
            }
            "pattern" => Tiles::read(view, &artwork(), &items).map(Brush::Pattern),
            _ => None,
        }
    }

    /// How far beside a path of this width something of it can be.
    pub fn reach(&self, width: f64) -> f64 {
        match self {
            Brush::Nib { size, .. } => size[0] / 2.0 * width,
            Brush::Art(art) => {
                let far = |p: &Piece| {
                    let b = p.path.bounding_box();
                    b.y0.abs().max(b.y1.abs())
                };
                art.pieces.iter().map(far).fold(art.half, f64::max) * width
            }
            Brush::Pattern(tiles) => tiles.reach() * width,
        }
    }

    /// What covers the stroke of `path`, the lowest first, each with its color. `color`: that of
    /// the stroke.
    pub fn along(&self, path: &BezPath, width: f64, color: [f32; 4]) -> Vec<(BezPath, [f32; 4])> {
        if width <= 0.0 {
            return Vec::new();
        }
        match self {
            Brush::Nib { size, angle } => {
                vec![(nib(path, size.map(|v| v * width), *angle), color)]
            }
            Brush::Art(art) => art.along(path, width, color),
            Brush::Pattern(tiles) => tiles.along(path, width, color),
        }
    }
}

/// The fills and strokes of `items` as pieces, `to`: into how these are kept.
fn add(items: Vec<DrawItem>, to: Affine, opacity: f32, out: &mut Vec<Piece>) {
    let plain = |paint: &Paint, opacity: f32| match paint {
        Paint::Solid([r, g, b, a]) => [*r, *g, *b, a * opacity],
        // (Illustrator has none in a brush.)
        Paint::Gradient(gradient) => {
            let count = gradient.stops.len().max(1) as f32;
            let mut all = [0.0; 4];
            for stop in &gradient.stops {
                for (sum, v) in all.iter_mut().zip(stop.color) {
                    *sum += v / count;
                }
            }
            all[3] *= opacity;
            all
        }
    };
    for item in items {
        match item {
            DrawItem::Fill(fill) => {
                let mut path = fill.path;
                if fill.rule == FillRule::EvenOdd {
                    path = operators::uncrossed(&path, true).unwrap_or(path);
                }
                out.push(Piece {
                    path: to * fill.transform * path,
                    color: plain(&fill.brush, fill.opacity * opacity),
                });
            }
            DrawItem::Stroke(stroke) => {
                let outline = stroke.outline.unwrap_or_else(|| {
                    let path = stroke.path.iter();
                    kurbo::stroke(path, &stroke.style.to_kurbo(), &StrokeOpts::default(), NEAR)
                });
                out.push(Piece {
                    path: to * stroke.transform * outline,
                    color: plain(&stroke.brush, stroke.opacity * opacity),
                });
            }
            DrawItem::Layer(layer) => add(layer.items, to, opacity * layer.opacity, out),
            DrawItem::Image(_) => {}
        }
    }
}

/// What an ellipse covers that goes along `path`.
fn nib(path: &BezPath, [wide, high]: [f64; 2], angle: f64) -> BezPath {
    // (A flat one covers nothing where it goes the way it lies.)
    let high = high.max(wide * 1e-3);
    if wide <= 0.0 {
        return BezPath::new();
    }
    // Where it is a circle that is as wide as 2.
    let to = Affine::rotate(-angle) * Affine::scale_non_uniform(wide / 2.0, high / 2.0);
    let style = kurbo::Stroke::new(2.0)
        .with_caps(kurbo::Cap::Round)
        .with_join(kurbo::Join::Round);
    let round = to.inverse() * path.clone();
    let near = NEAR / (wide / 2.0);
    to * kurbo::stroke(round.iter(), &style, &StrokeOpts::default(), near)
}

/// One curve of a path.
struct Leg {
    curve: CubicBez,
    is_line: bool,
    /// How far along the path it begins, and how long it is.
    from: f64,
    long: f64,
    /// How far along it each of [`STEPS`] places is.
    known: Vec<f64>,
}

impl Leg {
    fn new(seg: PathSeg, from: f64) -> Self {
        let is_line = matches!(seg, PathSeg::Line(_));
        let (curve, long) = (seg.to_cubic(), seg.arclen(1e-4));
        let mut known = Vec::new();
        if !is_line {
            let (mut at, mut last) = (0.0, curve.p0);
            known.push(0.0);
            for i in 1..=STEPS {
                let next = curve.eval(i as f64 / STEPS as f64);
                at += last.distance(next);
                known.push(at);
                last = next;
            }
            // (Straight from one to the next is a little short.)
            let more = if at > 0.0 { long / at } else { 0.0 };
            known.iter_mut().for_each(|k| *k *= more);
        }
        Leg {
            curve,
            is_line,
            from,
            long,
            known,
        }
    }

    /// The parameter of the place so far along it.
    fn at(&self, far: f64) -> f64 {
        let far = far.clamp(0.0, self.long);
        if self.is_line {
            return if self.long > 0.0 {
                far / self.long
            } else {
                0.0
            };
        }
        let i = self.known.partition_point(|k| *k <= far).clamp(1, STEPS);
        let (a, b) = (self.known[i - 1], self.known[i]);
        let part = if b > a { (far - a) / (b - a) } else { 0.0 };
        (i as f64 - 1.0 + part) / STEPS as f64
    }

    fn direction(&self, t: f64) -> Vec2 {
        let slope = |t: f64| self.curve.deriv().eval(t).to_vec2();
        let mut to = slope(t);
        if to.hypot2() < 1e-18 {
            // (A handle that has no length.)
            to = slope(if t < 0.5 { t + 1e-3 } else { t - 1e-3 });
        }
        if to.hypot2() < 1e-18 {
            to = self.curve.p3 - self.curve.p0;
        }
        let long = to.hypot();
        if long > 0.0 {
            to / long
        } else {
            Vec2::new(1.0, 0.0)
        }
    }
}

/// A corner of a path.
#[derive(Clone, Copy, Debug)]
struct Turn {
    /// How far along the path.
    at: f64,
    /// Of half its angle; more than 0: to the right.
    tan: f64,
    /// How far before and after it what is beside the path goes to where the lines beside it meet.
    before: f64,
    after: f64,
}

/// One contour, by how far along it one is.
struct Line {
    legs: Vec<Leg>,
    turns: Vec<Turn>,
    long: f64,
}

impl Line {
    /// `half`: how far beside it the edge of what goes along it is.
    fn new(segments: &[PathSeg], half: f64) -> Option<Self> {
        let mut legs: Vec<Leg> = Vec::new();
        let mut long = 0.0;
        for seg in segments {
            let leg = Leg::new(*seg, long);
            if leg.long > 1e-9 {
                long += leg.long;
                legs.push(leg);
            }
        }
        if legs.is_empty() {
            return None;
        }
        let corners = legs.windows(2).filter_map(|two| {
            let (a, b) = (two[0].direction(1.0), two[1].direction(0.0));
            let angle = a.cross(b).atan2(a.dot(b));
            (angle.abs() > 0.01).then(|| (two[1].from, (angle / 2.0).tan()))
        });
        let corners: Vec<(f64, f64)> = corners.collect();
        // Where a side is too short for that, nothing of it is done at the corner.
        let needs = |i: usize| {
            let (at, tan) = corners[i];
            let before = i.checked_sub(1).map_or(0.0, |i| corners[i].0);
            let after = corners.get(i + 1).map_or(long, |c| c.0);
            let need = half * tan.abs();
            (need <= at - before && need <= after - at).then_some(need)
        };
        let turns = (0..corners.len()).filter_map(|i| {
            let (at, tan) = corners[i];
            let need = needs(i)?;
            // (The next one has its part of the side first.)
            let left = match corners.get(i + 1) {
                Some((next, _)) => next - at - needs(i + 1).unwrap_or(0.0),
                None => need,
            };
            Some(Turn {
                at,
                tan,
                before: need,
                after: need.min(left),
            })
        });
        Some(Line {
            turns: turns.collect(),
            legs,
            long,
        })
    }

    /// Where something is that is so far along the path and so far to the right of it.
    fn place(&self, Point { x: far, y: beside }: Point) -> Point {
        let i = self.legs.partition_point(|leg| leg.from < far).max(1) - 1;
        let leg = &self.legs[i];
        let t = leg.at(far - leg.from);
        let to = leg.direction(t);
        // (Beyond the ends it goes straight on.)
        let mut on = far - far.clamp(0.0, self.long);
        let next = self.turns.partition_point(|turn| turn.at < far);
        if let Some(turn) = self.turns.get(next)
            && turn.at - far < turn.before
        {
            on -= beside * turn.tan * (1.0 - (turn.at - far) / turn.before);
        }
        if let Some(turn) = next.checked_sub(1).map(|i| self.turns[i])
            && far - turn.at < turn.after
        {
            on += beside * turn.tan * (1.0 - (far - turn.at) / turn.after);
        }
        leg.curve.eval(t) + to * on + Vec2::new(-to.y, to.x) * beside
    }

    /// `path`, whose points say how far along and beside this one they are.
    fn bent(&self, path: &BezPath) -> BezPath {
        let mut cuts: Vec<f64> = Vec::new();
        for turn in &self.turns {
            cuts.extend([turn.at - turn.before, turn.at, turn.at + turn.after]);
        }
        let mut out = BezPath::new();
        let (mut first, mut last) = (Point::ZERO, Point::ZERO);
        for el in path.elements() {
            let seg = match *el {
                PathEl::MoveTo(p) => {
                    (first, last) = (p, p);
                    out.move_to(self.place(p));
                    continue;
                }
                PathEl::LineTo(p) => PathSeg::Line(kurbo::Line::new(last, p)),
                PathEl::QuadTo(a, p) => PathSeg::Quad(kurbo::QuadBez::new(last, a, p)),
                PathEl::CurveTo(a, b, p) => PathSeg::Cubic(CubicBez::new(last, a, b, p)),
                PathEl::ClosePath => {
                    if first != last {
                        let back = PathSeg::Line(kurbo::Line::new(last, first));
                        self.curve(back.to_cubic(), &cuts, &mut out);
                    }
                    out.close_path();
                    last = first;
                    continue;
                }
            };
            let curve = seg.to_cubic();
            self.curve(curve, &cuts, &mut out);
            last = curve.p3;
        }
        out
    }

    /// One curve of it. `cuts`: how far along the path nothing goes on smoothly.
    fn curve(&self, c: CubicBez, cuts: &[f64], out: &mut BezPath) {
        let x = [c.p0.x, c.p1.x, c.p2.x, c.p3.x];
        let (min, max) = x
            .iter()
            .fold((f64::MAX, f64::MIN), |(a, b), v| (a.min(*v), b.max(*v)));
        let mut parts = vec![0.0, 1.0];
        let from = cuts.partition_point(|cut| *cut <= min);
        for cut in cuts[from..].iter().take_while(|cut| **cut < max) {
            let [a, b, c, d] = x;
            let roots = kurbo::common::solve_cubic(
                a - cut,
                3.0 * (b - a),
                3.0 * (c - 2.0 * b + a),
                d - 3.0 * c + 3.0 * b - a,
            );
            parts.extend(roots.into_iter().filter(|t| (1e-6..1.0 - 1e-6).contains(t)));
        }
        parts.sort_by(f64::total_cmp);
        for two in parts.windows(2) {
            if two[1] - two[0] > 1e-9 {
                self.fit(c.subsegment(two[0]..two[1]), 0, out);
            }
        }
    }

    fn fit(&self, c: CubicBez, deep: usize, out: &mut BezPath) {
        // (Not on a cut itself, where two sides meet.)
        const SIDE: f64 = 1e-6;
        const STEP: f64 = 1e-3;
        let at = |t: f64| self.place(c.eval(t));
        let (p0, p3) = (at(SIDE), at(1.0 - SIDE));
        let begins = (at(STEP) - p0) / (STEP - SIDE);
        let ends = (p3 - at(1.0 - STEP)) / (STEP - SIDE);
        let new = CubicBez::new(p0, p0 + begins / 3.0, p3 - ends / 3.0, p3);
        let off = |t: f64| new.eval(t).distance(at(t));
        if deep < DEEP && [0.25, 0.5, 0.75].into_iter().any(|t| off(t) > NEAR) {
            let (a, b) = c.subdivide();
            self.fit(a, deep + 1, out);
            self.fit(b, deep + 1, out);
            return;
        }
        let chord = new.p3 - new.p0;
        let beside = |p: Point| chord.cross(p - new.p0).abs() / chord.hypot().max(1e-12);
        match beside(new.p1).max(beside(new.p2)) < NEAR / 10.0 {
            true => out.line_to(new.p3),
            false => out.curve_to(new.p1, new.p2, new.p3),
        }
    }
}

impl Art {
    fn along(&self, path: &BezPath, width: f64, color: [f32; 4]) -> Vec<(BezPath, [f32; 4])> {
        let mut out: Vec<(BezPath, [f32; 4])> = Vec::new();
        // (Every contour has all of it.)
        for (contour, _) in contours(path) {
            // (As much higher as it is longer.)
            let wide = self.long.map_or(width, |own| {
                let long: f64 = contour.iter().map(|s| s.arclen(1e-4)).sum();
                width * long / own
            });
            let Some(line) = Line::new(&contour, self.half * wide) else {
                continue;
            };
            let to = Affine::scale_non_uniform(line.long, wide);
            for piece in &self.pieces {
                let mut bent = line.bent(&(to * piece.path.clone()));
                // One way round: where two pieces lie on each other there is no hole.
                if bent.area() < 0.0 {
                    bent = bent.reverse_subpaths();
                }
                let color = colored((self.tint, self.key), piece.color, color);
                match out.last_mut() {
                    Some((all, last)) if *last == color => all.extend(bent),
                    _ => out.push((bent, color)),
                }
            }
        }
        out
    }
}

/// A color of the artwork in a stroke of the color `with`.
fn colored((tint, key): (Tint, [f32; 3]), art: [f32; 4], with: [f32; 4]) -> [f32; 4] {
    let [r, g, b, clear] = art;
    let light = 0.3 * r + 0.59 * g + 0.11 * b;
    let of = |f: &dyn Fn(f32) -> f32| [f(with[0]), f(with[1]), f(with[2])];
    let [r, g, b] = match tint {
        Tint::None => [r, g, b],
        Tint::Tints => of(&|v| v + (1.0 - v) * light),
        Tint::TintsShades if light < 0.5 => of(&|v| v * light * 2.0),
        Tint::TintsShades => of(&|v| v + (1.0 - v) * (light * 2.0 - 1.0)),
        Tint::HueShift => shifted([r, g, b], key, [with[0], with[1], with[2]]),
    };
    [r, g, b, clear * with[3]]
}

/// `color` as far from `to` as it is from `key`: its hue; grey stays grey.
fn shifted(color: [f32; 3], key: [f32; 3], to: [f32; 3]) -> [f32; 3] {
    let [hue, high, low] = turned(color);
    if high - low < 1e-3 {
        return color;
    }
    let by = turned(to)[0] - turned(key)[0];
    let hue = (hue + by).rem_euclid(6.0);
    [5.0, 3.0, 1.0].map(|n| {
        // (Red, green and blue are a third of the circle from each other.)
        let k = (n + hue) % 6.0;
        high - (high - low) * k.min(4.0 - k).clamp(0.0, 1.0)
    })
}

/// The hue of a color, in sixths of the circle from red on, and its highest and lowest part.
fn turned([r, g, b]: [f32; 3]) -> [f32; 3] {
    let (high, low) = (r.max(g).max(b), r.min(g).min(b));
    let wide = high - low;
    let hue = if wide < 1e-6 {
        0.0
    } else if high == r {
        ((g - b) / wide).rem_euclid(6.0)
    } else if high == g {
        (b - r) / wide + 2.0
    } else {
        (r - g) / wide + 4.0
    };
    [hue, high, low]
}

/// The curves of each contour, that of a closed one back to its beginning, too; and whether it is
/// one.
pub(crate) fn contours(path: &BezPath) -> Vec<(Vec<PathSeg>, bool)> {
    let mut out: Vec<(Vec<PathSeg>, bool)> = Vec::new();
    let mut from = 0;
    let all = path.elements();
    for i in 1..=all.len() {
        if i == all.len() || matches!(all[i], PathEl::MoveTo(_)) {
            let closed = matches!(all[i - 1], PathEl::ClosePath);
            let one = BezPath::from_vec(all[from..i].to_vec());
            out.push((one.segments().collect(), closed));
            from = i;
        }
    }
    out.retain(|(c, _)| !c.is_empty());
    out
}

/// The brushes of `drawing`, in the order of their panel.
pub fn all(stage: &Stage, drawing: &PrimPath) -> Vec<PrimPath> {
    let folder = drawing.child(crate::BRUSHES);
    let mut all = folder.map_or(Vec::new(), |f| stage.children(&f));
    let is = |p: &PrimPath| {
        let view = stage.prim(p);
        view.is_some_and(|v| v.is_a(&bae_model::PrimType::BRUSH))
    };
    all.retain(is);
    all
}

/// What of a drawing has a stroke with `brush`, and the attributes that say so: artwork, what is
/// in symbols, patterns and brushes, graphic styles.
pub fn users(stage: &Stage, drawing: &PrimPath, brush: &PrimPath) -> Vec<(PrimPath, String)> {
    let mut out = Vec::new();
    let mut open = stage.children(drawing);
    while let Some(path) = open.pop() {
        open.extend(stage.children(&path));
        let Some(view) = stage.prim(&path) else {
            continue;
        };
        for name in view.attr_names() {
            let is = name.starts_with("stroke") && name.ends_with(":brush");
            if is && view.value(name).and_then(Value::as_prim_ref) == Some(brush) {
                out.push((path.clone(), name.to_owned()));
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use bae_vector::kurbo::Rect;

    /// A box of 10 × 2 with `path` in it.
    fn art(path: BezPath, tint: Tint) -> Art {
        let to = Affine::scale_non_uniform(0.1, 1.0) * Affine::translate((0.0, -1.0));
        let black = [0.0, 0.0, 0.0, 1.0];
        Art {
            pieces: vec![Piece {
                path: to * path,
                color: black,
            }],
            half: 1.0,
            long: None,
            tint,
            key: [0.0; 3],
        }
    }

    fn sheet() -> BezPath {
        Rect::new(0.0, 0.0, 10.0, 2.0).to_path(0.1)
    }

    fn line(points: &[[f64; 2]]) -> BezPath {
        let mut out = BezPath::new();
        for (i, [x, y]) in points.iter().enumerate() {
            match i {
                0 => out.move_to((*x, *y)),
                _ => out.line_to((*x, *y)),
            }
        }
        out
    }

    fn along(art: &Art, path: &BezPath, width: f64) -> BezPath {
        let all = art.along(path, width, [1.0, 0.0, 0.0, 1.0]);
        assert_eq!(all.len(), 1);
        all[0].0.clone()
    }

    fn has(path: &BezPath, x: f64, y: f64) -> bool {
        let ends = path.elements().iter().filter_map(PathEl::end_point);
        ends.into_iter()
            .any(|p| p.distance(Point::new(x, y)) < 0.02)
    }

    fn near(a: Rect, b: [f64; 4]) {
        let off = [a.x0 - b[0], a.y0 - b[1], a.x1 - b[2], a.y1 - b[3]];
        assert!(off.iter().all(|v| v.abs() < 0.03), "{a:?} {b:?}");
    }

    #[test]
    fn artwork_is_stretched_along_a_path() {
        let straight = line(&[[0.0, 0.0], [100.0, 0.0]]);
        let whole = along(&art(sheet(), Tint::None), &straight, 3.0);
        near(whole.bounding_box(), [0.0, -3.0, 100.0, 3.0]);
        assert!((whole.area() - 600.0).abs() < 0.5);
        // What is above in the brush is above on a path to the right, and its beginning is there.
        let corner = line(&[[0.0, 0.0], [2.0, 0.0], [0.0, 1.0], [0.0, 0.0]]);
        let bent = along(&art(corner.clone(), Tint::None), &straight, 3.0);
        near(bent.bounding_box(), [0.0, -3.0, 20.0, 0.0]);
        // Down: to the right of it is left on the screen.
        let down = line(&[[0.0, 0.0], [0.0, 100.0]]);
        let bent = along(&art(corner, Tint::None), &down, 3.0);
        near(bent.bounding_box(), [0.0, 0.0, 3.0, 20.0]);
    }

    /// As measured in files: twice as long as its box it is twice as thick, too.
    #[test]
    fn artwork_can_keep_its_proportions() {
        let art = Art {
            long: Some(10.0),
            ..art(sheet(), Tint::None)
        };
        let straight = line(&[[0.0, 0.0], [20.0, 0.0]]);
        near(
            along(&art, &straight, 1.5).bounding_box(),
            [0.0, -3.0, 20.0, 3.0],
        );
    }

    #[test]
    fn at_a_corner_the_lines_beside_the_path_meet() {
        let turn = line(&[[0.0, 0.0], [100.0, 0.0], [100.0, 100.0]]);
        let bent = along(&art(sheet(), Tint::None), &turn, 3.0);
        assert!(has(&bent, 103.0, -3.0) && has(&bent, 97.0, 3.0), "{bent:?}");
        assert!((bent.area() - 1200.0).abs() < 1.0);
        // Where a side is shorter than that it is not done.
        let short = line(&[[0.0, 0.0], [100.0, 0.0], [100.0, 2.0]]);
        let bent = along(&art(sheet(), Tint::None), &short, 3.0);
        assert!(
            !has(&bent, 103.0, -3.0) && has(&bent, 100.0, -3.0),
            "{bent:?}"
        );
        // Two corners on one side: the second has its part first.
        let two = line(&[[0.0, 0.0], [50.0, 0.0], [50.0, 4.0], [100.0, 4.0]]);
        let segments: Vec<PathSeg> = two.segments().collect();
        let turns = Line::new(&segments, 3.0).unwrap().turns;
        let said: Vec<_> = turns.iter().map(|t| (t.before, t.after)).collect();
        assert!(
            (said[0].1 - 1.0).abs() < 1e-9 && (said[1].0 - 3.0).abs() < 1e-9,
            "{said:?}"
        );
    }

    #[test]
    fn artwork_goes_round_a_circle() {
        let circle = kurbo::Circle::new((0.0, 0.0), 50.0).to_path(1e-4);
        let bent = along(&art(sheet(), Tint::None), &circle, 2.0);
        // (Its ends meet, as two lines from the inside to the outside.)
        near(bent.bounding_box(), [-52.0, -52.0, 52.0, 52.0]);
        let ring = std::f64::consts::PI * (52.0f64.powi(2) - 48.0f64.powi(2));
        assert!(
            (bent.area().abs() - ring).abs() < 1.0,
            "{} {ring}",
            bent.area()
        );
        assert!(bent.elements().len() < 200, "{}", bent.elements().len());
    }

    #[test]
    fn an_ellipse_goes_along_a_path() {
        let of =
            |size, angle: f64, path: &BezPath| nib(path, size, angle.to_radians()).bounding_box();
        let [across, down] = [[100.0, 0.0], [0.0, 100.0]].map(|to| line(&[[0.0, 0.0], to]));
        near(of([10.0, 4.0], 0.0, &across), [-5.0, -2.0, 105.0, 2.0]);
        near(of([10.0, 4.0], 0.0, &down), [-5.0, -2.0, 5.0, 102.0]);
        near(of([10.0, 4.0], 90.0, &down), [-2.0, -5.0, 2.0, 105.0]);
        // Against the clock: what is right of the middle goes up.
        let dot = line(&[[0.0, 0.0], [0.01, 0.0]]);
        let turned = nib(&dot, [10.0, 0.0], 30f64.to_radians());
        let far = turned.elements().iter().filter_map(PathEl::end_point);
        let right = far.max_by(|a, b| a.x.total_cmp(&b.x)).unwrap();
        assert!(right.y < -2.0, "{right:?}");
    }

    #[test]
    fn the_stroke_colors_the_artwork() {
        let with = [1.0, 0.5, 0.0, 1.0];
        let of = |tint: Tint, art_color: [f32; 3]| {
            let [r, g, b] = art_color;
            let out = colored((tint, [1.0, 0.0, 0.0]), [r, g, b, 1.0], with);
            [out[0], out[1], out[2]].map(|v| (v * 100.0).round() / 100.0)
        };
        let [black, grey, white] = [0.0, 0.5, 1.0].map(|v| [v; 3]);
        assert_eq!(of(Tint::None, grey), grey);
        assert_eq!(of(Tint::Tints, black), [1.0, 0.5, 0.0]);
        assert_eq!(of(Tint::Tints, grey), [1.0, 0.75, 0.5]);
        assert_eq!(of(Tint::Tints, white), white);
        assert_eq!(of(Tint::TintsShades, black), black);
        assert_eq!(of(Tint::TintsShades, grey), [1.0, 0.5, 0.0]);
        assert_eq!(of(Tint::TintsShades, white), white);
        // Red is the key: it becomes orange, green goes as far, and grey stays.
        assert_eq!(of(Tint::HueShift, [1.0, 0.0, 0.0]), [1.0, 0.5, 0.0]);
        assert_eq!(of(Tint::HueShift, [0.0, 1.0, 0.0]), [0.0, 1.0, 0.5]);
        assert_eq!(of(Tint::HueShift, grey), grey);
    }
}
