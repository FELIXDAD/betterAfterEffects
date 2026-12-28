//! Object ▸ Blend: what is between objects. It is made of what these draw, whatever they are:
//! outlines go from one to the other anchor by anchor, colors, widths and opacities evenly.
//!
//! What is said in Adobe's help is done as it says: of two blending modes, and of what cannot be
//! between (pictures, patterns), the upper object has its way.

use bae_model::{PrimPath, PrimView, Stage, Value};
use bae_vector::kurbo::{
    Affine, BezPath, CubicBez, ParamCurve as _, ParamCurveArclen as _, ParamCurveDeriv as _,
    PathEl, PathSeg, Point, Rect, Shape as _, Vec2,
};
use bae_vector::scene::{ClipDraw, DrawItem, FillDraw, ImageDraw, LayerDraw, StrokeDraw};
use bae_vector::{BlendMode, Brush, Gradient, GradientStop, Rgba, StrokeStyle};

use crate::query;
use crate::scene::{bounds, place_item};

/// The most steps there can be between two objects.
pub const MOST: usize = 1000;
/// Smooth Color: how far apart steps are that all have one color, in points.
const SMOOTH: f64 = 1.0;
/// Smooth Color: more colors than these are not told apart.
const SHADES: f64 = 255.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Spacing {
    /// As many steps as there are colors between them.
    Smooth,
    Steps(usize),
    /// In points.
    Distance(f64),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Blend {
    pub spacing: Spacing,
    /// Each step is turned as the line is they lie on (Align to Path).
    pub along: bool,
}

impl Blend {
    /// `None`: it is not one, or it was in an .ai file and is there only as it looks.
    pub fn of(group: &PrimView<'_>) -> Option<Self> {
        let named = |attr: &str| group.value(attr).and_then(Value::as_str);
        if named("live:kind") != Some("blend") {
            return None;
        }
        let number = |attr: &str| group.value(attr).and_then(Value::as_f64);
        let spacing = match named("blend:spacing").filter(|how| *how != "none")? {
            "steps" => {
                let steps = number("blend:steps").unwrap_or(8.0).max(1.0);
                Spacing::Steps((steps as usize).min(MOST))
            }
            "distance" => Spacing::Distance(number("blend:distance").unwrap_or(4.0).max(0.1)),
            _ => Spacing::Smooth,
        };
        Some(Blend {
            spacing,
            along: named("blend:orientation") == Some("path"),
        })
    }
}

/// What is in the blend `group`: the line it lies on, if it has one of its own, and its objects that
/// are seen, the lowest first.
pub fn parts(stage: &Stage, group: &PrimPath) -> (Option<PrimPath>, Vec<PrimPath>) {
    let is = |object: &PrimPath, attr: &str, on: bool| {
        let view = stage.prim(object);
        view.is_some_and(|v| v.value(attr) == Some(&Value::Bool(on)))
    };
    let (lines, mut objects): (Vec<PrimPath>, Vec<PrimPath>) = query::artwork(stage, group)
        .into_iter()
        .partition(|object| is(object, "spine", true));
    objects.retain(|object| !is(object, "visible", false));
    objects.reverse();
    (lines.into_iter().next(), objects)
}

/// One of the objects.
#[derive(Clone, Debug)]
pub struct Source {
    pub items: Vec<DrawItem>,
    /// The middle of its outlines.
    pub middle: Point,
}

/// The box around the outlines of `items`, whatever their strokes are.
pub fn outlined(items: &[DrawItem]) -> Option<Rect> {
    fn all(items: &[DrawItem]) -> Option<Rect> {
        let one = |item: &DrawItem| match item {
            DrawItem::Fill(f) => around(f.transform * &f.path),
            DrawItem::Stroke(s) => around(s.transform * &s.path),
            DrawItem::Image(i) => {
                let [w, h] = i.picture.size().map(f64::from);
                Some((i.transform).transform_rect_bbox(Rect::new(0.0, 0.0, w, h)))
            }
            DrawItem::Layer(l) => match &l.clip {
                Some(clip) => around(clip.transform * &clip.path),
                None => all(&l.items),
            },
        };
        let boxes = items.iter().filter_map(one);
        boxes.reduce(|all, one| all.union(one))
    }
    fn around(path: BezPath) -> Option<Rect> {
        (!path.is_empty()).then(|| path.bounding_box())
    }
    all(items)
}

/// The middle of the outlines of `items`.
pub fn middle(items: &[DrawItem]) -> Option<Point> {
    outlined(items).map(|all| all.center())
}

#[derive(Clone, Debug)]
pub struct Step {
    /// One of the objects themselves: which.
    pub of: Option<usize>,
    /// What is done to one: it is turned with the line.
    pub by: Affine,
    /// Where the middle of its outlines is, and how far that is from its place on the line.
    pub middle: Point,
    pub beside: Vec2,
    pub items: Vec<DrawItem>,
}

/// The `sources` (the lowest first) and all that is between them, in the order in which they are
/// drawn. `spine`: the line they lie on; without one it is straight from middle to middle.
pub fn steps(blend: &Blend, sources: &[Source], spine: Option<&BezPath>) -> Vec<Step> {
    let straight = || {
        let mut line = BezPath::new();
        for (i, source) in sources.iter().enumerate() {
            match i {
                0 => line.move_to(source.middle),
                _ => line.line_to(source.middle),
            }
        }
        line
    };
    let line = Line::of(&spine.cloned().unwrap_or_else(straight));
    // Where on it each of them is.
    let places: Vec<f64> = match spine {
        Some(_) => (0..sources.len())
            .map(|i| line.long() * i as f64 / (sources.len().max(2) - 1) as f64)
            .collect(),
        None => line.anchors.clone(),
    };
    let place = |i: usize| places.get(i).copied().unwrap_or(0.0);
    // A step in the middle of two lies there on the line; how far they are beside it goes along.
    let put =
        |of: Option<usize>, mut items: Vec<DrawItem>, middle: Point, at: f64, beside: Vec2| {
            let (on, way) = line.at(at);
            let mut by = match of {
                Some(_) => Affine::IDENTITY,
                None => Affine::translate((on + beside) - middle),
            };
            if blend.along {
                by = Affine::rotate_about(way.atan2(), on + beside) * by;
            }
            items.iter_mut().for_each(|item| place_item(item, by));
            Step {
                of,
                by,
                middle: on + beside,
                beside,
                items,
            }
        };
    let beside = |i: usize| match sources.get(i) {
        Some(source) => source.middle - line.at(place(i)).0,
        None => Vec2::ZERO,
    };
    let mut out = Vec::new();
    for (i, source) in sources.iter().enumerate() {
        let own = source.items.clone();
        out.push(put(Some(i), own, source.middle, place(i), beside(i)));
        let Some(next) = sources.get(i + 1) else {
            break;
        };
        let pairs = pairs(&source.items, &next.items);
        let far = place(i + 1) - place(i);
        let count = count(blend.spacing, far, &pairs, source, next);
        for step in 1..=count {
            let t = step as f64 / (count + 1) as f64;
            let items = pairs.iter().map(|pair| pair.at(t)).collect();
            let (middle, at) = (source.middle.lerp(next.middle, t), place(i) + far * t);
            let beside = beside(i).lerp(beside(i + 1), t);
            out.push(put(None, items, middle, at, beside));
        }
    }
    out
}

fn count(spacing: Spacing, far: f64, pairs: &[Pair], a: &Source, b: &Source) -> usize {
    let every =
        |distance: f64, each: f64| ((distance / each - 1e-9).ceil() as usize).saturating_sub(1);
    let count = match spacing {
        Spacing::Steps(steps) => steps,
        Spacing::Distance(each) => every(far, each),
        Spacing::Smooth => match pairs.iter().map(Pair::shades).fold(Some(0.0), most) {
            Some(shades) if shades >= 1.0 => (shades.round() as usize).saturating_sub(1).max(1),
            // One color, or gradients: by the longest way an edge goes.
            _ => match (bounds(&a.items), bounds(&b.items)) {
                (Some(a), Some(b)) => {
                    let ways = [b.x0 - a.x0, b.x1 - a.x1, b.y0 - a.y0, b.y1 - a.y1];
                    let longest = ways.into_iter().fold(0.0, |all: f64, w| all.max(w.abs()));
                    every(longest, SMOOTH).min(SHADES as usize - 1)
                }
                _ => 0,
            },
        },
    };
    count.min(MOST)
}

/// `None` (a gradient) wins.
fn most(all: Option<f64>, one: Option<f64>) -> Option<f64> {
    Some(all?.max(one?))
}

// ---------------------------------------------------------------- the line they lie on

/// A path measured by its length.
struct Line {
    pieces: Vec<(f64, PathSeg)>,
    /// How far along it each anchor is.
    anchors: Vec<f64>,
}

const FINE: f64 = 1e-4;

impl Line {
    fn of(path: &BezPath) -> Self {
        let mut anchors = vec![0.0];
        let mut pieces = Vec::new();
        let mut far = 0.0;
        for piece in path.segments() {
            pieces.push((far, piece));
            far += piece.arclen(FINE);
            anchors.push(far);
        }
        if pieces.is_empty() {
            // (All in one place.)
            let at = path.elements().iter().find_map(|el| el.end_point());
            let at = at.unwrap_or_default();
            pieces.push((0.0, PathSeg::Line(bae_vector::kurbo::Line::new(at, at))));
        }
        Line { pieces, anchors }
    }

    fn long(&self) -> f64 {
        self.anchors.last().copied().unwrap_or(0.0)
    }

    /// Where it is `far` along, and which way it goes there.
    fn at(&self, far: f64) -> (Point, Vec2) {
        let i = self.pieces.partition_point(|(from, _)| *from <= far);
        let (from, piece) = &self.pieces[i.saturating_sub(1)];
        let long = piece.arclen(FINE);
        let t = match far - from {
            _ if long <= 0.0 => 0.0,
            on if on >= long => 1.0,
            on => piece.inv_arclen(on.max(0.0), FINE),
        };
        let way = piece.to_cubic().deriv().eval(t).to_vec2();
        let way = match way.hypot() > 1e-9 {
            true => way,
            // (A handle lies on its anchor.)
            false => piece.eval((t + 1e-3).min(1.0)) - piece.eval((t - 1e-3).max(0.0)),
        };
        (piece.eval(t), way)
    }
}

// ---------------------------------------------------------------- two drawings

/// The same piece of both.
enum Pair {
    Fill(Box<(FillDraw, FillDraw)>, Outlines),
    /// The second outlines: of a stroke whose width changes.
    Stroke(Box<(StrokeDraw, StrokeDraw)>, Outlines, Option<Outlines>),
    Image(ImageDraw, ImageDraw),
    Layer(Box<(LayerDraw, LayerDraw)>, Vec<Pair>, Option<Outlines>),
}

fn kind(item: &DrawItem) -> usize {
    match item {
        DrawItem::Fill(_) => 0,
        DrawItem::Stroke(_) => 1,
        DrawItem::Image(_) => 2,
        DrawItem::Layer(_) => 3,
    }
}

/// What of `a` becomes what of `b`; what only one of them has comes, or goes.
fn pairs(a: &[DrawItem], b: &[DrawItem]) -> Vec<Pair> {
    let mut out = Vec::new();
    let (mut i, mut k) = (0, 0);
    while i < a.len() || k < b.len() {
        let (one, other) = (a.get(i), b.get(k));
        let next = |all: &[DrawItem], from: usize, of: Option<&DrawItem>| {
            let of = kind(of?);
            all[from..].iter().position(|item| kind(item) == of)
        };
        let (from, to) = match (one, other) {
            (Some(one), Some(other)) if kind(one) == kind(other) => {
                (i, k) = (i + 1, k + 1);
                (one.clone(), other.clone())
            }
            // Which of them has one more: the one whose next is what the other is at.
            (Some(one), Some(other)) => {
                let (in_b, in_a) = (next(b, k, Some(one)), next(a, i, Some(other)));
                let goes = in_b.is_none_or(|in_b| in_a.is_some_and(|in_a| in_a <= in_b));
                if goes {
                    i += 1;
                    (one.clone(), gone(one, Some(other)))
                } else {
                    k += 1;
                    (gone(other, Some(one)), other.clone())
                }
            }
            (Some(one), None) => {
                i += 1;
                (one.clone(), gone(one, b.last()))
            }
            (None, Some(other)) => {
                k += 1;
                (gone(other, a.last()), other.clone())
            }
            (None, None) => break,
        };
        out.push(pair(from, to));
    }
    out
}

/// `item` where it is not there: on the outline of what is there instead, a stroke of no width, a
/// fill that is not seen.
fn gone(item: &DrawItem, instead: Option<&DrawItem>) -> DrawItem {
    let outline = match instead {
        Some(DrawItem::Fill(f)) => Some((&f.path, f.transform)),
        Some(DrawItem::Stroke(s)) => Some((&s.path, s.transform)),
        _ => None,
    };
    let mut item = item.clone();
    match &mut item {
        DrawItem::Fill(f) => {
            if let Some((path, transform)) = outline {
                (f.path, f.transform) = (path.clone(), transform);
            }
            f.opacity = 0.0;
        }
        DrawItem::Stroke(s) => {
            if let Some((path, transform)) = outline {
                (s.path, s.transform) = (path.clone(), transform);
            }
            s.outline = None;
            s.style.width = 0.0;
        }
        DrawItem::Image(i) => i.opacity = 0.0,
        DrawItem::Layer(l) => l.opacity = 0.0,
    }
    item
}

fn pair(from: DrawItem, to: DrawItem) -> Pair {
    match (from, to) {
        (DrawItem::Fill(a), DrawItem::Fill(b)) => {
            let outlines = Outlines::of((&a.path, a.transform), (&b.path, b.transform));
            Pair::Fill(Box::new((a, b)), outlines)
        }
        (DrawItem::Stroke(a), DrawItem::Stroke(b)) => {
            let outlines = Outlines::of((&a.path, a.transform), (&b.path, b.transform));
            let varies = match (&a.outline, &b.outline) {
                (Some(one), Some(other)) => {
                    Some(Outlines::of((one, a.transform), (other, b.transform)))
                }
                _ => None,
            };
            Pair::Stroke(Box::new((a, b)), outlines, varies)
        }
        (DrawItem::Image(a), DrawItem::Image(b)) => Pair::Image(a, b),
        (a, b) => {
            let layer = |item| match item {
                DrawItem::Layer(l) => l,
                other => LayerDraw::new(1.0, BlendMode::Normal, vec![other]),
            };
            let (a, b) = (layer(a), layer(b));
            let items = pairs(&a.items, &b.items);
            let clip = match (&a.clip, &b.clip) {
                (Some(a), Some(b)) => {
                    Some(Outlines::of((&a.path, a.transform), (&b.path, b.transform)))
                }
                _ => None,
            };
            Pair::Layer(Box::new((a, b)), items, clip)
        }
    }
}

impl Pair {
    /// `t` of the way: 0 is the first of them.
    fn at(&self, t: f64) -> DrawItem {
        match self {
            Pair::Fill(both, outlines) => {
                let (a, b) = &**both;
                DrawItem::Fill(FillDraw {
                    path: outlines.at(t),
                    transform: between(a.transform, b.transform, t),
                    rule: b.rule,
                    brush: brush(&a.brush, &b.brush, t),
                    opacity: mix(a.opacity, b.opacity, t),
                })
            }
            Pair::Stroke(both, outlines, varies) => {
                let (a, b) = &**both;
                DrawItem::Stroke(StrokeDraw {
                    path: outlines.at(t),
                    transform: between(a.transform, b.transform, t),
                    style: style(&a.style, &b.style, t),
                    brush: brush(&a.brush, &b.brush, t),
                    opacity: mix(a.opacity, b.opacity, t),
                    outline: varies.as_ref().map(|v| v.at(t)),
                })
            }
            Pair::Image(a, b) => {
                let same = a.picture == b.picture;
                let one = if same || t >= 0.5 { b } else { a };
                DrawItem::Image(ImageDraw {
                    picture: one.picture.clone(),
                    transform: match same {
                        true => between(a.transform, b.transform, t),
                        false => one.transform,
                    },
                    opacity: mix(a.opacity, b.opacity, t),
                })
            }
            Pair::Layer(both, items, clip) => {
                let (a, b) = &**both;
                let mut out = LayerDraw::new(
                    mix(a.opacity, b.opacity, t),
                    b.blend,
                    items.iter().map(|pair| pair.at(t)).collect(),
                );
                out.side_by_side = b.side_by_side;
                out.mask = b.mask.clone();
                out.clip = match (&a.clip, &b.clip, clip) {
                    (Some(a), Some(b), Some(outlines)) => Some(Box::new(ClipDraw {
                        path: outlines.at(t),
                        transform: between(a.transform, b.transform, t),
                        rule: b.rule,
                    })),
                    _ => b.clip.clone(),
                };
                DrawItem::Layer(out)
            }
        }
    }

    /// How many colors one could tell between them; none: it is no plain color.
    fn shades(&self) -> Option<f64> {
        let of = |a: &Brush, b: &Brush, seen: [f32; 2]| match (a, b) {
            (Brush::Solid(a), Brush::Solid(b)) => {
                let colors = a.iter().zip(b).map(|(a, b)| f64::from((a - b).abs()));
                let most = colors.fold(f64::from((seen[0] - seen[1]).abs()), f64::max);
                Some(most * SHADES)
            }
            _ => None,
        };
        match self {
            Pair::Fill(both, _) => of(
                &both.0.brush,
                &both.1.brush,
                [both.0.opacity, both.1.opacity],
            ),
            Pair::Stroke(both, ..) => of(
                &both.0.brush,
                &both.1.brush,
                [both.0.opacity, both.1.opacity],
            ),
            Pair::Image(..) => None,
            Pair::Layer(_, items, _) => items.iter().map(Pair::shades).fold(Some(0.0), most),
        }
    }
}

fn mix(a: f32, b: f32, t: f64) -> f32 {
    (f64::from(a) + (f64::from(b) - f64::from(a)) * t) as f32
}

fn number(a: f64, b: f64, t: f64) -> f64 {
    a + (b - a) * t
}

fn color(a: Rgba, b: Rgba, t: f64) -> Rgba {
    std::array::from_fn(|i| mix(a[i], b[i], t))
}

fn between(a: Affine, b: Affine, t: f64) -> Affine {
    let (a, b) = (a.as_coeffs(), b.as_coeffs());
    Affine::new(std::array::from_fn(|i| number(a[i], b[i], t)))
}

fn style(a: &StrokeStyle, b: &StrokeStyle, t: f64) -> StrokeStyle {
    let mut out = b.clone();
    out.width = number(a.width, b.width, t);
    out.miter_limit = number(a.miter_limit, b.miter_limit, t);
    if a.dashes.len() == b.dashes.len() {
        out.dash_offset = number(a.dash_offset, b.dash_offset, t);
        let dashes = a.dashes.iter().zip(&b.dashes);
        out.dashes = dashes.map(|(a, b)| number(*a, *b, t)).collect();
    }
    out
}

fn brush(a: &Brush, b: &Brush, t: f64) -> Brush {
    // A plain color is a gradient that has it everywhere.
    let as_gradient = |color: Rgba, like: &Gradient| {
        let mut out = like.clone();
        out.stops.iter_mut().for_each(|stop| stop.color = color);
        out
    };
    match (a, b) {
        (Brush::Solid(a), Brush::Solid(b)) => Brush::Solid(color(*a, *b, t)),
        (Brush::Solid(a), Brush::Gradient(b)) => {
            Brush::Gradient(gradient(&as_gradient(*a, b), b, t))
        }
        (Brush::Gradient(a), Brush::Solid(b)) => {
            Brush::Gradient(gradient(a, &as_gradient(*b, a), t))
        }
        (Brush::Gradient(a), Brush::Gradient(b)) => Brush::Gradient(gradient(a, b, t)),
    }
}

fn gradient(a: &Gradient, b: &Gradient, t: f64) -> Gradient {
    let linear = |g: &Gradient| matches!(g.kind, bae_vector::GradientKind::Linear);
    if linear(a) != linear(b) {
        return b.clone();
    }
    // (Where one has a stop the other has the color it has there.)
    let stops = match a.stops.len() == b.stops.len() {
        true => {
            let all = a.stops.iter().zip(&b.stops);
            all.map(|(a, b)| GradientStop {
                offset: mix(a.offset, b.offset, t),
                color: color(a.color, b.color, t),
            })
            .collect()
        }
        false => {
            let mut offsets: Vec<f32> = a.stops.iter().chain(&b.stops).map(|s| s.offset).collect();
            offsets.sort_by(f32::total_cmp);
            offsets.dedup();
            let all = offsets.into_iter();
            all.map(|offset| GradientStop {
                offset,
                color: color(color_at(a, offset), color_at(b, offset), t),
            })
            .collect()
        }
    };
    Gradient {
        kind: b.kind,
        start: a.start.lerp(b.start, t),
        end: a.end.lerp(b.end, t),
        stops,
        transform: between(a.transform, b.transform, t),
    }
}

fn color_at(gradient: &Gradient, offset: f32) -> Rgba {
    let next = gradient.stops.iter().position(|s| s.offset >= offset);
    let stop = |i: usize| gradient.stops.get(i);
    match next {
        Some(0) => stop(0).map_or([0.0; 4], |s| s.color),
        Some(i) => match (stop(i - 1), stop(i)) {
            (Some(a), Some(b)) if b.offset > a.offset => {
                let t = (offset - a.offset) / (b.offset - a.offset);
                color(a.color, b.color, f64::from(t))
            }
            (_, b) => b.map_or([0.0; 4], |s| s.color),
        },
        None => gradient.stops.last().map_or([0.0; 4], |s| s.color),
    }
}

// ---------------------------------------------------------------- two outlines

/// A contour as curves: two handles and an anchor each. The handles of a straight one lie on its
/// anchors.
#[derive(Clone, Debug, PartialEq)]
struct Contour {
    start: Point,
    curves: Vec<[Point; 3]>,
    closed: bool,
}

/// The same contours of the same number of curves, of both.
struct Outlines {
    from: Vec<Contour>,
    to: Vec<Contour>,
}

impl Outlines {
    fn of(a: (&BezPath, Affine), b: (&BezPath, Affine)) -> Self {
        let (mut from, mut to) = (contours(a.0), contours(b.0));
        for (one, other) in from.iter_mut().zip(&mut to) {
            fit(one, a.1, other, b.1);
        }
        // One that the other does not have comes out of its middle, or shrinks to it.
        let (few, many) = match from.len() < to.len() {
            true => (&mut from, &to),
            false => (&mut to, &from),
        };
        for more in &many[few.len()..] {
            let middle = more.path().bounding_box().center();
            few.push(Contour {
                start: middle,
                curves: vec![[middle; 3]; more.curves.len()],
                closed: more.closed,
            });
        }
        Outlines { from, to }
    }

    fn at(&self, t: f64) -> BezPath {
        let mut out = BezPath::new();
        for (a, b) in self.from.iter().zip(&self.to) {
            let curves = a.curves.iter().zip(&b.curves);
            let contour = Contour {
                start: a.start.lerp(b.start, t),
                curves: curves
                    .map(|(a, b)| std::array::from_fn(|i| a[i].lerp(b[i], t)))
                    .collect(),
                closed: a.closed && b.closed,
            };
            out.extend(contour.path());
        }
        out
    }
}

fn contours(path: &BezPath) -> Vec<Contour> {
    let mut out: Vec<Contour> = Vec::new();
    // (Without a start it goes on where the last one began.)
    let mut open = false;
    for el in path.elements() {
        if let PathEl::MoveTo(at) = el {
            out.push(Contour {
                start: *at,
                curves: Vec::new(),
                closed: false,
            });
            open = true;
            continue;
        }
        if !open {
            let start = out.last().map_or(Point::ZERO, |c| c.start);
            out.push(Contour {
                start,
                curves: Vec::new(),
                closed: false,
            });
            open = true;
        }
        let Some(contour) = out.last_mut() else {
            continue;
        };
        let at = contour.curves.last().map_or(contour.start, |c| c[2]);
        match *el {
            PathEl::MoveTo(_) => {}
            PathEl::LineTo(p) => contour.curves.push([at, p, p]),
            PathEl::QuadTo(h, p) => {
                contour
                    .curves
                    .push([at.lerp(h, 2.0 / 3.0), p.lerp(h, 2.0 / 3.0), p]);
            }
            PathEl::CurveTo(a, b, p) => contour.curves.push([a, b, p]),
            PathEl::ClosePath => {
                if at.distance(contour.start) > 1e-9 {
                    contour.curves.push([at, contour.start, contour.start]);
                }
                contour.closed = true;
                open = false;
            }
        }
    }
    out
}

impl Contour {
    fn path(&self) -> BezPath {
        let mut out = BezPath::new();
        out.move_to(self.start);
        let mut at = self.start;
        for [a, b, end] in &self.curves {
            match *a == at && b == end {
                true => out.line_to(*end),
                false => out.curve_to(*a, *b, *end),
            }
            at = *end;
        }
        if self.closed {
            out.close_path();
        }
        out
    }

    /// The `i`th anchor; behind the last curve is its end.
    fn anchor(&self, i: usize) -> Point {
        match i.checked_sub(1).and_then(|i| self.curves.get(i)) {
            Some(curve) => curve[2],
            None => self.start,
        }
    }

    fn curve(&self, i: usize) -> CubicBez {
        let [a, b, end] = self.curves[i];
        CubicBez::new(self.anchor(i), a, b, end)
    }

    /// How far along it each anchor is: from 0 to 1.
    fn places(&self) -> Vec<f64> {
        let mut out = vec![0.0];
        let mut far = 0.0;
        for i in 0..self.curves.len() {
            far += self.curve(i).arclen(FINE);
            out.push(far);
        }
        let count = self.curves.len().max(1) as f64;
        for (i, place) in out.iter_mut().enumerate() {
            *place = match far > 0.0 {
                true => *place / far,
                false => i as f64 / count,
            };
        }
        out
    }

    /// The other way round.
    fn turned(&self) -> Self {
        let mut curves = Vec::with_capacity(self.curves.len());
        for (i, [a, b, _]) in self.curves.iter().enumerate().rev() {
            curves.push([*b, *a, self.anchor(i)]);
        }
        Contour {
            start: self.anchor(self.curves.len()),
            curves,
            closed: self.closed,
        }
    }

    /// A closed one that begins at another anchor.
    fn from_anchor(&self, first: usize) -> Self {
        let mut out = self.clone();
        out.start = self.anchor(first);
        out.curves.rotate_left(first);
        out
    }

    /// With `inside[i]` more anchors in the `i`th curve, at these parts of its length.
    fn cut(&self, inside: &[Vec<f64>]) -> Self {
        let mut curves = Vec::new();
        for (i, own) in self.curves.iter().enumerate() {
            let at = inside.get(i).map_or(&[][..], Vec::as_slice);
            if at.is_empty() {
                curves.push(*own);
                continue;
            }
            let curve = self.curve(i);
            let straight = own[0] == curve.p0 && own[1] == own[2];
            let long = curve.arclen(FINE);
            let mut from = 0.0;
            for part in at.iter().copied().chain([1.0]) {
                let to = match part {
                    _ if part >= 1.0 => 1.0,
                    _ if straight || long <= 0.0 => part,
                    _ => curve.inv_arclen(long * part, FINE).max(from),
                };
                curves.push(match straight {
                    true => {
                        let at = |part: f64| match part >= 1.0 {
                            true => own[2],
                            false => curve.p0.lerp(own[2], part),
                        };
                        [at(from), at(to), at(to)]
                    }
                    false => {
                        let piece = curve.subsegment(from..to);
                        [piece.p1, piece.p2, piece.p3]
                    }
                });
                from = to;
            }
        }
        Contour {
            start: self.start,
            curves,
            closed: self.closed,
        }
    }
}

/// Makes both contours of as many curves, those of the one that has fewer cut where the other has
/// anchors. Closed ones go the same way round, and begin where they fit each other best.
fn fit(a: &mut Contour, to_a: Affine, b: &mut Contour, to_b: Affine) {
    for contour in [&mut *a, &mut *b] {
        if contour.curves.is_empty() {
            let at = contour.start;
            contour.curves.push([at; 3]);
        }
    }
    if a.closed && b.closed {
        let round = |c: &Contour, to: Affine| c.path().area() * to.determinant();
        if round(a, to_a) * round(b, to_b) < 0.0 {
            *b = b.turned();
        }
        *b = b.from_anchor(first(a, to_a, b, to_b));
    }
    let (few, many) = match a.curves.len() <= b.curves.len() {
        true => (a, b),
        false => (b, a),
    };
    let (n, m) = (few.curves.len(), many.curves.len());
    if n == m {
        return;
    }
    let (own, other) = (few.places(), many.places());
    // Which of its anchors each of the few is: the nearest that leaves enough for the others.
    let mut is = vec![0];
    for i in 1..n {
        let next = other.partition_point(|place| *place < own[i]);
        let before = next.saturating_sub(1);
        let near = |k: usize| (other[k.min(m)] - own[i]).abs();
        let nearest = if near(before) <= near(next) {
            before
        } else {
            next
        };
        is.push(nearest.clamp(is[i - 1] + 1, m - (n - i)));
    }
    is.push(m);
    let inside: Vec<Vec<f64>> = is
        .windows(2)
        .map(|ends| {
            let (from, long) = (other[ends[0]], other[ends[1]] - other[ends[0]]);
            let count = ends[1] - ends[0];
            (1..count)
                .map(|k| match long > 0.0 {
                    true => (other[ends[0] + k] - from) / long,
                    false => k as f64 / count as f64,
                })
                .collect()
        })
        .collect();
    *few = few.cut(&inside);
}

/// Which anchor of `b` is the first one of `a`: with which the two, in one place and of one size,
/// are nearest to each other all the way round.
fn first(a: &Contour, to_a: Affine, b: &Contour, to_b: Affine) -> usize {
    const LOOK: usize = 32;
    /// (Among more anchors than these every second, third … one is enough.)
    const TRY: usize = 128;
    let measured = |contour: &Contour, to: Affine| {
        let line = Line::of(&(to * contour.path()));
        let all = (to * contour.path()).bounding_box();
        let size = all.width().hypot(all.height()).max(1e-9);
        (line, all.center(), size)
    };
    let (own, other) = (measured(a, to_a), measured(b, to_b));
    let at = |(line, middle, size): &(Line, Point, f64), from: f64, part: f64| {
        let long = line.long();
        let far = from + part * long;
        (line.at(if far > long { far - long } else { far }).0 - *middle) / *size
    };
    let looks: Vec<Vec2> = (0..LOOK)
        .map(|i| at(&own, 0.0, i as f64 / LOOK as f64))
        .collect();
    let every = b.curves.len().div_ceil(TRY).max(1);
    let mut best = (f64::INFINITY, 0);
    for first in (0..b.curves.len()).step_by(every) {
        let from = other.0.anchors.get(first).copied().unwrap_or(0.0);
        let far = looks
            .iter()
            .enumerate()
            .map(|(i, look)| (at(&other, from, i as f64 / LOOK as f64) - *look).hypot2());
        let far: f64 = far.sum();
        // (As good is not better: the first anchors stay together.)
        if far < best.0 - 1e-6 {
            best = (far, first);
        }
    }
    best.1
}

#[cfg(test)]
mod tests {
    use super::*;

    fn outline(points: &[[f64; 2]]) -> BezPath {
        let mut path = BezPath::new();
        for (i, [x, y]) in points.iter().enumerate() {
            match i {
                0 => path.move_to((*x, *y)),
                _ => path.line_to((*x, *y)),
            }
        }
        path.close_path();
        path
    }

    fn fill(path: BezPath, color: Rgba) -> DrawItem {
        DrawItem::Fill(FillDraw {
            path,
            transform: Affine::IDENTITY,
            rule: Default::default(),
            brush: Brush::Solid(color),
            opacity: 1.0,
        })
    }

    fn between(a: &BezPath, b: &BezPath) -> Outlines {
        Outlines::of((a, Affine::IDENTITY), (b, Affine::IDENTITY))
    }

    const SQUARE: [[f64; 2]; 4] = [[0.0, 0.0], [10.0, 0.0], [10.0, 10.0], [0.0, 10.0]];

    /// The same outline from another anchor on, and the other way round, does not turn.
    #[test]
    fn outlines_begin_where_they_fit() {
        let square = outline(&SQUARE);
        for first in 0..4 {
            let mut other = SQUARE;
            other.rotate_left(first);
            for turned in [false, true] {
                if turned {
                    other.reverse();
                }
                let half = between(&square, &outline(&other)).at(0.5);
                assert_eq!(half.area().abs(), 100.0, "{first} {turned}: {half:?}");
            }
        }
    }

    /// One that has fewer anchors gets as many, where they change nothing.
    #[test]
    fn unlike_outlines_get_as_many_anchors() {
        let triangle = outline(&[[0.0, 0.0], [12.0, 0.0], [6.0, 9.0]]);
        let square = outline(&SQUARE);
        let both = between(&triangle, &square);
        for (t, area) in [(0.0, 54.0), (1.0, 100.0)] {
            let path = both.at(t);
            assert_eq!(path.segments().count(), 4, "{path:?}");
            assert!((path.area().abs() - area).abs() < 1e-6, "{path:?}");
            let lines = path.segments().all(|s| matches!(s, PathSeg::Line(_)));
            assert!(lines, "straight ones stay straight: {path:?}");
        }
        // A hole that only one has comes out of a point.
        let mut ring = square.clone();
        ring.extend(outline(&[[2.0, 2.0], [2.0, 6.0], [6.0, 6.0], [6.0, 2.0]]));
        let both = between(&square, &ring);
        assert_eq!(both.at(0.0).area().abs(), 100.0);
        assert_eq!(both.at(1.0).area().abs(), 84.0);
        assert_eq!(both.at(0.5).area().abs(), 96.0);
    }

    #[test]
    fn a_smooth_blend_has_a_step_for_each_color() {
        let smooth = Blend {
            spacing: Spacing::Smooth,
            along: false,
        };
        let source = |x: f64, grey: f32| Source {
            items: vec![fill(
                outline(&SQUARE.map(|[a, b]| [a + x, b])),
                [grey, grey, grey, 1.0],
            )],
            middle: Point::new(x + 5.0, 5.0),
        };
        let count = |a: Source, b: Source| steps(&smooth, &[a, b], None).len() - 2;
        assert_eq!(count(source(0.0, 0.0), source(50.0, 1.0)), 254);
        assert_eq!(count(source(0.0, 0.2), source(50.0, 0.4)), 50);
        // (All of one color: by how far they are from each other.)
        assert_eq!(count(source(0.0, 1.0), source(50.0, 1.0)), 49);
        assert_eq!(steps(&smooth, &[], None).len(), 0);
    }

    /// What only one of them has comes, or goes.
    #[test]
    fn a_stroke_that_only_one_has_gets_thinner() {
        let square = || outline(&SQUARE);
        let stroke = DrawItem::Stroke(StrokeDraw {
            path: square(),
            transform: Affine::IDENTITY,
            style: StrokeStyle {
                width: 4.0,
                ..StrokeStyle::default()
            },
            brush: Brush::Solid([1.0; 4]),
            opacity: 1.0,
            outline: None,
        });
        let red = [1.0, 0.0, 0.0, 1.0];
        let all = pairs(&[fill(square(), red), stroke], &[fill(square(), red)]);
        let half: Vec<DrawItem> = all.iter().map(|pair| pair.at(0.5)).collect();
        let [DrawItem::Fill(_), DrawItem::Stroke(line)] = half.as_slice() else {
            panic!("{half:?}")
        };
        assert_eq!(line.style.width, 2.0);
    }
}
