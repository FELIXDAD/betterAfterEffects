//! What a shape layer draws as objects of Illustrator's, and an object as what a file can say of
//! it: outlines, a fill, a stroke on it. For everything that writes ([`crate::write_native`],
//! [`crate::write_pdf`], [`crate::write_svg`]).

use std::borrow::Cow;

use bae_model::BezierPath;
use bae_vector::kurbo::{self, Affine, BezPath};
use bae_vector::path::from_bez_path;
use bae_vector::{
    BlendMode, Brush, Composite, DrawItem, FillDraw, FillRule, Gradient, Paint, PaintKind,
    StrokeDraw, StrokeStyle, VectorScene, variable_stroke,
};

use crate::doc::{AiGroup, AiItem, AiPath, path_group};
use crate::native::place_gradient;

/// How far an outline made of a stroke may be from it, in points.
const FINE: f64 = 0.02;

/// A colour of a gradient, with its place from 0 to 1.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Stop {
    pub at: f64,
    pub color: [f32; 3],
    pub opacity: f64,
}

/// The colours of `g` in order, two at least.
pub(crate) fn stops(g: &Gradient) -> Vec<Stop> {
    let stop = |s: &bae_vector::GradientStop| {
        let [r, green, b, a] = s.color;
        Stop {
            at: f64::from(s.offset).clamp(0.0, 1.0),
            color: [r, green, b],
            opacity: f64::from(a),
        }
    };
    let mut all: Vec<Stop> = g.stops.iter().map(stop).collect();
    if all.is_empty() {
        all.push(Stop {
            at: 0.0,
            color: [1.0; 3],
            opacity: 1.0,
        });
    }
    if let [one] = all.as_slice() {
        let end = Stop {
            at: 1.0,
            ..one.clone()
        };
        all[0].at = 0.0;
        all.push(end);
    }
    all
}

/// Whether something of `g` lets through what is below.
pub(crate) fn is_clear(g: &Gradient) -> bool {
    g.stops.iter().any(|s| s.color[3] < 1.0)
}

/// Outlines with a fill at most, and a stroke on that.
pub(crate) struct Look<'a> {
    pub subpaths: Cow<'a, [BezierPath]>,
    pub fill: Option<(&'a Brush, FillRule)>,
    pub stroke: Option<(&'a Brush, StrokeStyle)>,
    /// `[0, 1]`.
    pub opacity: f64,
    pub blend: BlendMode,
}

/// `path` in parts of one fill and one stroke, the topmost first. One alone has the opacity and
/// the blending mode of the path; of several each has its own only.
pub(crate) fn parts(path: &AiPath) -> Vec<Look<'_>> {
    let clear = |paint: &Paint| {
        let own = match &paint.brush {
            Brush::Solid(c) => f64::from(c[3]),
            Brush::Gradient(_) => 1.0,
        };
        paint.opacity * own
    };
    let mut parts: Vec<Look<'_>> = Vec::new();
    let mut last: Option<&Paint> = None;
    for paint in &path.paints {
        let below = parts.last_mut().filter(|part| {
            // (A fill under the stroke before it is one object with that.)
            part.fill.is_none()
                && part.opacity == clear(paint)
                && last.is_some_and(|l| l.blend == paint.blend)
                && (part.opacity == 1.0 && paint.blend == BlendMode::Normal)
        });
        last = Some(paint);
        let mut look = Look {
            subpaths: Cow::Borrowed(path.subpaths.as_slice()),
            fill: None,
            stroke: None,
            opacity: clear(paint),
            blend: paint.blend,
        };
        match (&paint.kind, below) {
            (PaintKind::Fill(rule), Some(part)) => {
                part.fill = Some((&paint.brush, *rule));
                continue;
            }
            (PaintKind::Fill(rule), None) => look.fill = Some((&paint.brush, *rule)),
            (PaintKind::Stroke(style), _) => look.stroke = Some((&paint.brush, style.clone())),
        }
        parts.push(look);
    }
    if parts.is_empty() {
        parts.push(Look {
            subpaths: Cow::Borrowed(path.subpaths.as_slice()),
            fill: None,
            stroke: None,
            opacity: 1.0,
            blend: BlendMode::Normal,
        });
    }
    if let [one] = parts.as_mut_slice() {
        one.opacity *= path.opacity;
        if path.blend != BlendMode::Normal {
            one.blend = path.blend;
        }
    }
    parts
}

/// Puts the points of `path` where `by` puts them.
pub(crate) fn place(path: &mut BezierPath, by: Affine) {
    let [a, b, c, d, x, y] = by.as_coeffs();
    for v in &mut path.vertices {
        *v = [a * v[0] + c * v[1] + x, b * v[0] + d * v[1] + y];
    }
    for t in path.in_tangents.iter_mut().chain(&mut path.out_tangents) {
        *t = [a * t[0] + c * t[1], b * t[0] + d * t[1]];
    }
}

/// `path` with what its operators and its repeater make of it.
pub(crate) fn drawn(path: &AiPath) -> AiGroup {
    let mut shapes = path_group(path);
    (shapes.transform.opacity, shapes.blend) = (100.0, BlendMode::Normal);
    let scene = VectorScene::from_group(&shapes);
    let mut group = AiGroup::new(path.name.clone());
    (group.opacity, group.blend) = (path.opacity, path.blend);
    group.hidden = path.hidden;
    group.items = objects(&scene.items, Affine::IDENTITY);
    group
}

/// How many times larger `by` makes a stroke; `None` where not the same in all directions.
fn evenly(by: Affine) -> Option<f64> {
    let [a, b, c, d, ..] = by.as_coeffs();
    let (wide, high) = (a.hypot(b), c.hypot(d));
    let most = wide.max(high);
    let even = (wide - high).abs() <= 1e-3 * most && (a * c + b * d).abs() <= 1e-3 * most * most;
    even.then_some((a * d - b * c).abs().sqrt())
}

/// `brush` where `by` puts what it paints.
pub(crate) fn placed(brush: &Brush, by: Affine) -> Brush {
    let mut brush = brush.clone();
    if let Brush::Gradient(g) = &mut brush {
        place_gradient(g, by);
    }
    brush
}

/// A stroke on the page: its style, or, where that cannot be a stroke there, its outline.
pub(crate) enum Stroked {
    Line(StrokeStyle),
    Outline(Vec<BezierPath>),
}

/// What the stroke `style` along `path` is where `by` puts it. A stroke that is wider at one
/// place than at another, or stretched, has no width of Illustrator's.
pub(crate) fn stroked(path: &BezPath, style: &StrokeStyle, by: Affine) -> Stroked {
    let fine = FINE / by.determinant().abs().sqrt().max(1e-3);
    if style.profile.is_uniform() {
        if let Some(larger) = evenly(by) {
            let mut style = style.clone();
            style.width *= larger;
            style.dash_offset *= larger;
            style.dashes.iter_mut().for_each(|d| *d *= larger);
            return Stroked::Line(style);
        }
        let options = kurbo::StrokeOpts::default();
        let outline = kurbo::stroke(path.iter(), &style.to_kurbo(), &options, fine);
        return Stroked::Outline(from_bez_path(&(by * outline)));
    }
    let outline = variable_stroke::outline(path, style, fine);
    Stroked::Outline(from_bez_path(&(by * outline)))
}

fn paint(kind: PaintKind, brush: Brush, opacity: f32) -> Paint {
    Paint {
        kind,
        brush,
        opacity: f64::from(opacity),
        blend: BlendMode::Normal,
        composite: Composite::Below,
    }
}

/// The objects of a display list, topmost first, where `by` puts them.
pub(crate) fn objects(items: &[DrawItem], by: Affine) -> Vec<AiItem> {
    let mut out: Vec<AiItem> = Vec::new();
    // (What was drawn before is below: the fill of the stroke on it.)
    let mut below: Option<(&BezPath, Affine)> = None;
    for item in items {
        match item {
            DrawItem::Fill(f) => {
                out.push(AiItem::Path(filled(f, by)));
                below = Some((&f.path, f.transform));
            }
            DrawItem::Stroke(s) => {
                let stroke = line(s, by);
                let same = below.take() == Some((&s.path, s.transform));
                match out.last_mut() {
                    Some(AiItem::Path(fill)) if same && fill.subpaths == stroke.subpaths => {
                        fill.paints.splice(0..0, stroke.paints);
                    }
                    _ => out.push(AiItem::Path(stroke)),
                }
            }
            // (Only a drawing of a file has pictures, clips and masks: that is footage.)
            DrawItem::Image(_) => below = None,
            DrawItem::Layer(l) => {
                below = None;
                let mut inside = objects(&l.items, by);
                // One object has the opacity and the mode itself.
                if let [AiItem::Path(one)] = inside.as_mut_slice()
                    && one.opacity == 1.0
                    && one.blend == BlendMode::Normal
                {
                    (one.opacity, one.blend) = (f64::from(l.opacity), l.blend);
                    out.append(&mut inside);
                    continue;
                }
                let mut group = AiGroup::new(None);
                (group.opacity, group.blend) = (f64::from(l.opacity), l.blend);
                group.items = inside;
                out.push(AiItem::Group(group));
            }
        }
    }
    out.reverse();
    out
}

fn filled(f: &FillDraw, by: Affine) -> AiPath {
    let to_page = by * f.transform;
    let kind = PaintKind::Fill(f.rule);
    AiPath::new(from_bez_path(&(to_page * &f.path))).with_paint(paint(
        kind,
        placed(&f.brush, to_page),
        f.opacity,
    ))
}

fn line(s: &StrokeDraw, by: Affine) -> AiPath {
    let to_page = by * s.transform;
    let brush = placed(&s.brush, to_page);
    match stroked(&s.path, &s.style, to_page) {
        Stroked::Line(style) => AiPath::new(from_bez_path(&(to_page * &s.path))).with_paint(paint(
            PaintKind::Stroke(style),
            brush,
            s.opacity,
        )),
        Stroked::Outline(outline) => {
            let kind = PaintKind::Fill(FillRule::NonZero);
            AiPath::new(outline).with_paint(paint(kind, brush, s.opacity))
        }
    }
}
