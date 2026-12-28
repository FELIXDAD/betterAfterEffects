//! Effects that draw something else instead of what is there: a scribble within an area, the areas
//! that strokes cover, what the Pathfinder makes of objects that lie on each other, a shape around
//! all of them.

use bae_model::Value;
use bae_vector::kurbo::{
    Affine, BezPath, Line, PathSeg, Point, Rect, RoundedRect, Shape as _, Vec2,
};
use bae_vector::paint::{LineCap, LineJoin};
use bae_vector::scene::{DrawItem, StrokeDraw};
use bae_vector::{Brush, FillRule, StrokeStyle, content::MergeMode, operators};

use super::{OUTLINE_STROKE, PATHFINDER, SCRIBBLE, Set, noise};
use crate::commands::{PathfinderHow, area, merged, pieces};
use crate::scene::filled;

/// Whether what is drawn after `effect` is other artwork, and not the same outlines changed.
pub fn is_made(effect: &Set) -> bool {
    is_made_name(effect.name)
}

pub(super) fn is_made_name(effect: &str) -> bool {
    [SCRIBBLE, OUTLINE_STROKE, PATHFINDER].contains(&effect)
}

/// What the Pathfinder effect does, by its number.
const HOW: [Option<PathfinderHow>; 12] = [
    Some(PathfinderHow::Unite),
    Some(PathfinderHow::Intersect),
    Some(PathfinderHow::Exclude),
    Some(PathfinderHow::MinusFront),
    Some(PathfinderHow::MinusBack),
    Some(PathfinderHow::Divide),
    Some(PathfinderHow::Trim),
    Some(PathfinderHow::Merge),
    Some(PathfinderHow::Crop),
    // (Outline, Hard Mix, Soft Mix.)
    None,
    None,
    None,
];

/// `items` after `effect`.
pub(super) fn done(items: Vec<DrawItem>, effect: &Set) -> Vec<DrawItem> {
    match effect.name {
        OUTLINE_STROKE => filled(&items),
        SCRIBBLE => {
            let scribble = Scribble::of(effect);
            let mut out = Vec::with_capacity(items.len());
            items.iter().for_each(|item| scribble.item(item, &mut out));
            out
        }
        PATHFINDER => pathfinder(&items, effect),
        _ => items,
    }
}

/// An outline and what is painted with it, the lowest first.
struct Thing {
    path: BezPath,
    paints: Vec<DrawItem>,
}

/// What of the drawing `item` paints, as one area.
fn covers(item: &DrawItem) -> Option<BezPath> {
    let (path, even_odd) = match item {
        DrawItem::Fill(f) => (f.transform * &f.path, f.rule == FillRule::EvenOdd),
        DrawItem::Stroke(s) => (s.transform * &s.path, false),
        _ => return None,
    };
    let closed = operators::merge(&[path], MergeMode::Add);
    Some(operators::uncrossed(&closed, even_odd).unwrap_or(closed))
}

fn dimmed(item: &DrawItem, by: f32) -> DrawItem {
    let mut item = item.clone();
    match &mut item {
        DrawItem::Fill(f) => f.opacity *= by,
        DrawItem::Stroke(s) => s.opacity *= by,
        DrawItem::Image(i) => i.opacity *= by,
        DrawItem::Layer(l) => l.opacity *= by,
    }
    item
}

/// The objects in `items`, the lowest first: a fill and a stroke of the same outline are one.
fn things(items: &[DrawItem], opacity: f32, out: &mut Vec<Thing>) {
    let mut last: Option<(&BezPath, Affine)> = None;
    for item in items {
        let own = match item {
            DrawItem::Fill(f) => (&f.path, f.transform),
            DrawItem::Stroke(s) => (&s.path, s.transform),
            DrawItem::Image(_) => continue,
            DrawItem::Layer(l) => {
                last = None;
                let from = out.len();
                things(&l.items, opacity * l.opacity, out);
                if let Some(clip) = &l.clip {
                    let clip = clip.transform * &clip.path;
                    for thing in &mut out[from..] {
                        thing.path = merged(&thing.path, &clip, MergeMode::Intersect);
                    }
                }
                continue;
            }
        };
        let paint = dimmed(item, opacity);
        match out.last_mut().filter(|_| last == Some(own)) {
            Some(thing) => thing.paints.push(paint),
            None => {
                let Some(path) = covers(item) else { continue };
                out.push(Thing {
                    path,
                    paints: vec![paint],
                });
            }
        }
        last = Some(own);
    }
}

impl Thing {
    /// Its first fill in one color.
    fn color(&self) -> Option<[f32; 4]> {
        self.paints.iter().find_map(|paint| match paint {
            DrawItem::Fill(f) => match f.brush {
                Brush::Solid(color) => Some(color),
                Brush::Gradient(_) => None,
            },
            _ => None,
        })
    }

    /// `path` of the drawing painted as it is; `plain`: only its fills.
    fn paint(&self, path: &BezPath, plain: bool, out: &mut Vec<DrawItem>) {
        for paint in &self.paints {
            let mut paint = paint.clone();
            match &mut paint {
                DrawItem::Fill(f) => {
                    let back = f.transform.inverse();
                    if back.is_finite() {
                        f.path = back * path.clone();
                        f.rule = FillRule::NonZero;
                    }
                }
                DrawItem::Stroke(s) if !plain => {
                    let back = s.transform.inverse();
                    if back.is_finite() {
                        s.path = back * path.clone();
                        s.outline = None;
                    }
                }
                _ => continue,
            }
            out.push(paint);
        }
    }
}

fn pathfinder(items: &[DrawItem], effect: &Set) -> Vec<DrawItem> {
    let mut all = Vec::new();
    things(items, 1.0, &mut all);
    all.retain(|thing| !thing.path.is_empty());
    if all.is_empty() {
        return items.to_vec();
    }
    let paths: Vec<BezPath> = all.iter().map(|thing| thing.path.clone()).collect();
    let command = effect.get("Command").clamp(0.0, 11.0) as usize;
    let mut out = Vec::new();
    let Some(how) = HOW[command] else {
        if command == 9 {
            return outlines(&all, &paths);
        }
        // (Hard: of each ink the most there is.)
        let rate = (command == 11).then(|| effect.get("Mix").clamp(0.0, 1.0) as f32);
        return mixed(&all, &paths, rate);
    };
    let color = |thing: &Thing| thing.color().map(|c| Value::Color(c.map(f64::from)));
    let colors: Vec<Option<Value>> = all.iter().map(color).collect();
    // (The topmost is the first there.)
    for piece in pieces(&paths, &colors, how).iter().rev() {
        if !piece.bare && !piece.path.is_empty() {
            all[piece.of].paint(&piece.path, piece.plain, &mut out);
        }
    }
    out
}

/// Every edge in the color of what it is the edge of.
fn outlines(all: &[Thing], paths: &[BezPath]) -> Vec<DrawItem> {
    let none = vec![None; all.len()];
    let mut out = Vec::new();
    for piece in pieces(paths, &none, PathfinderHow::Divide).iter().rev() {
        let brush = all[piece.of].paints.iter().find_map(|paint| match paint {
            DrawItem::Fill(f) => Some((f.brush.clone(), f.transform, f.opacity)),
            _ => None,
        });
        let Some((brush, transform, opacity)) = brush else {
            continue;
        };
        out.push(DrawItem::Stroke(StrokeDraw {
            path: transform.inverse() * piece.path.clone(),
            transform,
            style: StrokeStyle {
                // (There they are as thin as the screen has them.)
                width: 0.25 / size_of(transform),
                ..StrokeStyle::default()
            },
            brush,
            opacity,
            outline: None,
        }));
    }
    out
}

/// How much larger lengths are after `to`.
fn size_of(to: Affine) -> f64 {
    to.determinant().abs().sqrt().max(1e-9)
}

/// Hard Mix (`rate` is `None`) and Soft Mix: where things lie on each other their colors are mixed.
fn mixed(all: &[Thing], paths: &[BezPath], rate: Option<f32>) -> Vec<DrawItem> {
    let mix = |below: [f32; 4], above: [f32; 4]| -> [f32; 4] {
        std::array::from_fn(|i| match rate {
            // (The most ink is the least light.)
            None if i < 3 => below[i].min(above[i]),
            Some(rate) if i < 3 => above[i] + (below[i] - above[i]) * rate,
            _ => below[i].max(above[i]),
        })
    };
    // The pieces so far, with whose paint and in which color.
    let mut now: Vec<(BezPath, usize, Option<[f32; 4]>)> = Vec::new();
    for (i, (thing, path)) in all.iter().zip(paths).enumerate() {
        let own = thing.color();
        let mut next = Vec::new();
        let mut rest = path.clone();
        for (piece, of, color) in now {
            let both = merged(&piece, path, MergeMode::Intersect);
            if area(&both) > crate::commands::NOTHING {
                rest = merged(&rest, &piece, MergeMode::Subtract);
                let left = merged(&piece, path, MergeMode::Subtract);
                next.push((left, of, color));
                let color = match (color, own) {
                    (Some(below), Some(above)) => Some(mix(below, above)),
                    _ => own,
                };
                next.push((both, i, color));
            } else {
                next.push((piece, of, color));
            }
        }
        next.push((rest, i, own));
        next.retain(|(path, ..)| area(path) > crate::commands::NOTHING);
        now = next;
    }
    let mut out = Vec::new();
    for (path, of, color) in now {
        let from = out.len();
        all[of].paint(&path, true, &mut out);
        for item in &mut out[from..] {
            if let (DrawItem::Fill(f), Some(color)) = (item, color) {
                f.brush = Brush::Solid(color);
            }
        }
    }
    out
}

/// The shape of Convert to Shape around `area`.
pub(super) fn shape(effect: &Set, area: Rect) -> BezPath {
    let size = if effect.on("Absolute") {
        Vec2::new(effect.get("AbsWidth"), effect.get("AbsHeight"))
    } else {
        let more = Vec2::new(effect.get("RelWidth"), effect.get("RelHeight"));
        Vec2::new(area.width(), area.height()) + more * 2.0
    };
    let half = Vec2::new(size.x.max(0.0), size.y.max(0.0)) / 2.0;
    let middle = area.center();
    let rect = Rect::from_points(middle - half, middle + half);
    match effect.get("Shape") as i64 {
        0 => rect.to_path(0.01),
        1 => {
            let radius = effect.get("CornerRadius").clamp(0.0, half.x.min(half.y));
            RoundedRect::from_rect(rect, radius).to_path(0.01)
        }
        _ => bae_vector::kurbo::Ellipse::new(middle, half, 0.0).to_path(0.01),
    }
}

/// `path` painted as each of `items`; what lies one on the other and is the same is one.
pub(super) fn around(items: &[DrawItem], path: &BezPath) -> Vec<DrawItem> {
    let (mut all, mut out) = (Vec::new(), Vec::<DrawItem>::new());
    things(items, 1.0, &mut all);
    for thing in all {
        let mut own = Vec::new();
        thing.paint(path, false, &mut own);
        for paint in own {
            if !out.contains(&paint) {
                out.push(paint);
            }
        }
    }
    out
}

/// Lines to and fro within an area. Lengths are points; the parts of the hand are drawn by chance.
struct Scribble {
    /// Degrees, against the clock.
    angle: f64,
    width: f64,
    spacing: [f64; 2],
    overlap: [f64; 2],
    curve: [f64; 2],
}

/// More turns than this are no scribble any more.
const MOST: usize = 20_000;

impl Scribble {
    fn of(effect: &Set) -> Self {
        let both = |key: &str, more: &str| [effect.get(key), effect.get(more)];
        Scribble {
            angle: effect.get("Angle"),
            width: effect.get("StrokeWidth").max(0.0),
            spacing: both("Spacing", "SpacingVariation"),
            overlap: both("EdgeOverlap", "EdgeOverlapVariation"),
            curve: both("Scribbliness", "ScribbleVariation"),
        }
    }

    fn item(&self, item: &DrawItem, out: &mut Vec<DrawItem>) {
        let (path, transform, brush, opacity) = match item {
            DrawItem::Image(_) => return out.push(item.clone()),
            DrawItem::Layer(l) => {
                let mut l = l.clone();
                let mut inside = Vec::new();
                l.items.iter().for_each(|i| self.item(i, &mut inside));
                l.items = inside;
                return out.push(DrawItem::Layer(l));
            }
            DrawItem::Stroke(_) => {
                let area = filled(std::slice::from_ref(item));
                return area.iter().for_each(|i| self.item(i, out));
            }
            DrawItem::Fill(f) => (covers(item), f.transform, &f.brush, f.opacity),
        };
        let back = transform.inverse();
        let Some(path) = path.filter(|_| back.is_finite()) else {
            return;
        };
        out.push(DrawItem::Stroke(StrokeDraw {
            path: back * self.lines(&path),
            transform,
            style: StrokeStyle {
                width: self.width / size_of(transform),
                cap: LineCap::Round,
                join: LineJoin::Round,
                ..StrokeStyle::default()
            },
            brush: brush.clone(),
            opacity,
            outline: None,
        }));
    }

    /// The lines within `path`.
    fn lines(&self, path: &BezPath) -> BezPath {
        // (Lying flat, one below the other.)
        let turn = Affine::rotate(self.angle.to_radians());
        let flat = turn * path;
        let area = flat.bounding_box();
        let segments: Vec<PathSeg> = flat.segments().collect();
        let mut chance = 0;
        let mut by = |most: f64| {
            chance += 1;
            most * noise(chance)
        };
        let least = (area.height() / MOST as f64)
            .max(self.width / 20.0)
            .max(0.01);
        let step = self.spacing[0].max(least);
        // What a line is about: where the last one was, and its turns.
        let (mut open, mut ended) = (Vec::<([f64; 2], Vec<Point>)>::new(), Vec::new());
        let mut y = area.y0 + step / 2.0;
        while y < area.y1 {
            let spans = spans(&segments, y, area);
            let mut free: Vec<Option<[f64; 2]>> = spans.into_iter().map(Some).collect();
            for (span, turns) in std::mem::take(&mut open) {
                let common = |s: &[f64; 2]| s[1].min(span[1]) - s[0].max(span[0]);
                let next = (0..free.len())
                    .filter(|i| free[*i].is_some_and(|s| common(&s) > 0.0))
                    .max_by(|a, b| {
                        let of = |i: &usize| free[*i].map_or(0.0, |s| common(&s));
                        of(a).total_cmp(&of(b))
                    });
                match next.and_then(|i| free[i].take()) {
                    Some(now) => open.push((now, turns)),
                    None => ended.push(turns),
                }
            }
            // (An area that begins here: its first line goes all the way.)
            let new = free.into_iter().flatten().map(|span| (span, Vec::new()));
            open.extend(new);
            for (span, turns) in &mut open {
                let ends = if turns.is_empty() { 2 } else { 1 };
                for _ in 0..ends {
                    let beyond = self.overlap[0] + by(self.overlap[1]);
                    let at = match turns.len() % 2 {
                        0 => span[0] - beyond,
                        _ => span[1] + beyond,
                    };
                    turns.push(Point::new(at, y));
                }
            }
            y += (step + by(self.spacing[1])).max(least);
        }
        ended.extend(open.into_iter().map(|(_, turns)| turns));
        let mut out = BezPath::new();
        for turns in ended {
            self.line(&turns, &mut by, &mut out);
        }
        turn.inverse() * out
    }

    /// From turn to turn; the more of a curve, the rounder it goes around each.
    fn line(&self, turns: &[Point], by: &mut impl FnMut(f64) -> f64, out: &mut BezPath) {
        let Some(first) = turns.first() else { return };
        out.move_to(*first);
        let mut from = Vec2::ZERO;
        for pair in turns.windows(2) {
            let long = pair[0].distance(pair[1]);
            let curve = (self.curve[0] + by(self.curve[1])).clamp(0.0, 1.0);
            // (Down: that is where the next line is.)
            let to = Vec2::new(0.0, curve * long.min(self.spacing[0] * 4.0) / 2.0);
            if from == Vec2::ZERO && to == Vec2::ZERO {
                out.line_to(pair[1]);
            } else {
                out.curve_to(pair[0] + from, pair[1] - to, pair[1]);
            }
            from = to;
        }
    }
}

/// Where the line at `y` is within what `segments` are around: from and to, from the left.
fn spans(segments: &[PathSeg], y: f64, area: Rect) -> Vec<[f64; 2]> {
    let line = Line::new((area.x0 - 1.0, y), (area.x1 + 1.0, y));
    let mut at: Vec<(f64, i32)> = Vec::new();
    for segment in segments {
        let box_of = segment.bounding_box();
        if box_of.y0 > y || box_of.y1 < y {
            continue;
        }
        for hit in segment.intersect_line(line) {
            use bae_vector::kurbo::ParamCurve as _;
            let near = |t: f64| segment.eval(t.clamp(0.0, 1.0)).y;
            let down = near(hit.segment_t + 1e-4) - near(hit.segment_t - 1e-4);
            at.push((
                segment.eval(hit.segment_t).x,
                if down > 0.0 { 1 } else { -1 },
            ));
        }
    }
    at.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut out: Vec<[f64; 2]> = Vec::new();
    let (mut inside, mut from) = (0, 0.0);
    for (x, way) in at {
        let was = inside;
        inside += way;
        match (was, inside) {
            (0, _) => from = x,
            (_, 0) if x > from => out.push([from, x]),
            _ => {}
        }
    }
    out
}
