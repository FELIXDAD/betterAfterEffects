//! Objects of what is drawn: for what has none of its own.

use std::collections::BTreeMap;

use bae_model::schema::BLEND_MODES;
use bae_vector::kurbo::{Affine, BezPath, Point, Shape as _};
use bae_vector::scene::{DrawItem, FillDraw, MaskBy, StrokeDraw};
use bae_vector::{BlendMode, Brush, FillRule, Gradient, GradientKind, LineCap, LineJoin};

use super::art::{NewArt, NewKind, NewMask};
use super::pathfinder::new_path;
use super::*;

type Set = BTreeMap<String, Value>;

/// `items` (the lowest first) as objects, the topmost first. A picture is none.
pub(super) fn art_of(items: &[DrawItem]) -> Vec<NewArt> {
    let mut out = Vec::new();
    let mut at = 0;
    while let Some(item) = items.get(at) {
        at += 1;
        match item {
            DrawItem::Fill(fill) => {
                // The stroke on the same outline is one object with it.
                let stroke = match items.get(at) {
                    Some(DrawItem::Stroke(s))
                        if s.path == fill.path
                            && s.transform == fill.transform
                            && s.opacity == fill.opacity
                            && s.outline.is_none() =>
                    {
                        Some(s)
                    }
                    _ => None,
                };
                at += usize::from(stroke.is_some());
                out.extend(filled(fill, stroke));
            }
            DrawItem::Stroke(stroke) => out.extend(stroked(stroke)),
            DrawItem::Image(_) => {}
            DrawItem::Layer(layer) => {
                let mut objects = art_of(&layer.items);
                if objects.is_empty() {
                    continue;
                }
                if let Some(clip) = &layer.clip {
                    let path = clip.transform * clip.path.clone();
                    if path.is_empty() {
                        continue;
                    }
                    let mut path = new_path(&path, Affine::IDENTITY, None, false);
                    path.set.insert("clips".into(), Value::Bool(true));
                    rule(clip.rule, &mut path.set);
                    objects.insert(0, path);
                }
                let mut set = Set::new();
                opacity(layer.opacity, &mut set);
                let named = |token: &&&str| BlendMode::from_token(token) == Some(layer.blend);
                if let Some(token) = BLEND_MODES.iter().find(named)
                    && layer.blend != BlendMode::Normal
                {
                    set.insert("blend_mode".into(), Value::Enum((*token).into()));
                }
                // (Only a light one can be a mask of its own.)
                let mask = layer.mask.as_ref().filter(|m| m.by == MaskBy::Light);
                let mask = mask.map(|mask| {
                    let mut set = Set::new();
                    set.insert("inverted".into(), Value::Bool(mask.inverted));
                    Box::new(NewMask {
                        objects: art_of(&mask.items),
                        set,
                    })
                });
                out.push(NewArt {
                    kind: NewKind::Group { objects },
                    name: None,
                    set,
                    mask,
                    effects: Vec::new(),
                });
            }
        }
    }
    out.reverse();
    out
}

fn filled(fill: &FillDraw, stroke: Option<&StrokeDraw>) -> Option<NewArt> {
    let path = fill.transform * fill.path.clone();
    let middle = middle(&path)?;
    let mut new = new_path(&path, Affine::IDENTITY, None, false);
    paint("fill", &fill.brush, fill.transform, middle, &mut new.set);
    rule(fill.rule, &mut new.set);
    if let Some(stroke) = stroke {
        line(stroke, middle, &mut new.set);
    }
    opacity(fill.opacity, &mut new.set);
    Some(new)
}

fn stroked(stroke: &StrokeDraw) -> Option<NewArt> {
    // One whose width changes is what it covers.
    if let Some(outline) = &stroke.outline {
        let fill = FillDraw {
            path: outline.clone(),
            transform: stroke.transform,
            rule: FillRule::NonZero,
            brush: stroke.brush.clone(),
            opacity: stroke.opacity,
        };
        return filled(&fill, None);
    }
    let path = stroke.transform * stroke.path.clone();
    let middle = middle(&path)?;
    let mut new = new_path(&path, Affine::IDENTITY, None, false);
    line(stroke, middle, &mut new.set);
    opacity(stroke.opacity, &mut new.set);
    Some(new)
}

fn middle(path: &BezPath) -> Option<Point> {
    (!path.is_empty()).then(|| path.bounding_box().center())
}

fn opacity(opacity: f32, set: &mut Set) {
    if opacity != 1.0 {
        let percent = Value::Float(f64::from(opacity) * 100.0);
        set.insert("transform:opacity".into(), percent);
    }
}

fn rule(rule: FillRule, set: &mut Set) {
    if rule == FillRule::EvenOdd {
        set.insert("fill:fill_rule".into(), Value::Enum("even_odd".into()));
    }
}

/// `to`: from what `brush` is said in to where the object is; `middle`: its own coordinates begin
/// there.
fn paint(item: &str, brush: &Brush, to: Affine, middle: Point, set: &mut Set) {
    let mut say = |what: &str, value| {
        set.insert(format!("{item}:{what}"), value);
    };
    let gradient = match brush {
        Brush::Solid(color) => {
            say("kind", Value::Enum("color".into()));
            say("color", Value::Color(color.map(f64::from)));
            return;
        }
        Brush::Gradient(gradient) => gradient,
    };
    say("kind", Value::Enum("gradient".into()));
    for (what, value) in ramp(gradient) {
        say(what, value);
    }
    // Turned and made larger about its own middle, as far as numbers can say it (a slant is lost).
    let to = to * gradient.transform;
    let [a, b, c, d, ..] = to.as_coeffs();
    let wide = a.hypot(b);
    let high = if wide > 0.0 {
        (a * d - b * c) / wide
    } else {
        0.0
    };
    let is_alike = (wide - high).abs() < 1e-9 * wide.max(1.0);
    let place = match is_alike || wide * high == 0.0 {
        // (Its points say all of it.)
        true => Affine::IDENTITY,
        false => {
            let turn = b.atan2(a);
            say("gradient_rotation", Value::Float(turn.to_degrees()));
            say("gradient_scale", Value::Vec2([wide * 100.0, high * 100.0]));
            Affine::rotate(turn) * Affine::scale_non_uniform(wide, high)
        }
    };
    let own = |at: Point| {
        let at = place.inverse() * (to * at - middle).to_point();
        Value::Vec2([at.x, at.y])
    };
    say("start_point", own(gradient.start));
    say("end_point", own(gradient.end));
}

fn ramp(gradient: &Gradient) -> Vec<(&'static str, Value)> {
    let stops = &gradient.stops;
    let mut all = Vec::with_capacity(stops.len() * 6);
    for stop in stops {
        let [r, g, b, _] = stop.color.map(f64::from);
        all.extend([f64::from(stop.offset), r, g, b]);
    }
    let seen = stops.iter().any(|stop| stop.color[3] != 1.0);
    let alphas = stops.iter().filter(|_| seen);
    let count = alphas.clone().count();
    all.extend(alphas.flat_map(|s| [f64::from(s.offset), f64::from(s.color[3])]));
    let mut out = vec![
        ("colors", Value::FloatList(all)),
        ("color_stops", Value::Int(stops.len() as i64)),
        ("opacity_stops", Value::Int(count as i64)),
    ];
    if let GradientKind::Radial {
        highlight_length,
        highlight_angle,
    } = gradient.kind
    {
        out.push(("gradient_type", Value::Enum("radial".into())));
        out.push(("highlight_length", Value::Float(highlight_length)));
        out.push(("highlight_angle", Value::Float(highlight_angle)));
    }
    out
}

fn line(stroke: &StrokeDraw, middle: Point, set: &mut Set) {
    paint("stroke", &stroke.brush, stroke.transform, middle, set);
    let style = &stroke.style;
    let larger = stroke.transform.determinant().abs().sqrt();
    let mut say = |what: &str, value| {
        set.insert(format!("stroke:{what}"), value);
    };
    say("width", Value::Float(style.width * larger));
    let cap = match style.cap {
        LineCap::Butt => "butt",
        LineCap::Round => "round",
        LineCap::Projecting => "projecting",
    };
    let join = match style.join {
        LineJoin::Miter => "miter",
        LineJoin::Round => "round",
        LineJoin::Bevel => "bevel",
    };
    say("line_cap", Value::Enum(cap.into()));
    say("line_join", Value::Enum(join.into()));
    say("miter_limit", Value::Float(style.miter_limit));
    if !style.dashes.is_empty() {
        let dashes = style.dashes.iter().map(|v| v * larger).collect();
        say("dashes", Value::FloatList(dashes));
        say("dash_offset", Value::Float(style.dash_offset * larger));
    }
}
