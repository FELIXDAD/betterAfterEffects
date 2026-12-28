//! What a scribble, the Pathfinder and outlined strokes make of artwork, as artwork of its own.

use bae_vector::kurbo::Affine;
use bae_vector::scene::{DrawItem, FillDraw, StrokeDraw};
use bae_vector::{BlendMode, Brush, FillRule, LineCap, LineJoin};

use super::expand::{as_fill, as_new, grouped, named, whole};
use super::pathfinder::{Look, look_of, new_path};
use super::paths::paths_of;
use super::*;
use crate::effects::{self, Set, is_made, is_soft};
use crate::look;
use crate::scene::{NoSources, Painter};

/// The blending modes artwork can have.
const BLENDS: [&str; 15] = [
    "multiply",
    "screen",
    "overlay",
    "soft_light",
    "hard_light",
    "color_dodge",
    "color_burn",
    "darken",
    "lighten",
    "difference",
    "exclusion",
    "hue",
    "saturation",
    "color",
    "luminosity",
];

/// Whose paint something can have: what it is drawn with, and how that object says it.
struct Paint {
    brush: Brush,
    at: Affine,
    stroke: bool,
    look: Look,
}

/// The effects of `art` up to the last that is no picture, where one of them makes other artwork;
/// the others stay. `None`: none does, or one of them needs a picture.
fn split(stage: &Stage, art: &PrimPath) -> Option<Vec<NewEffect>> {
    let all: Vec<Set> = effects::sets(stage, art);
    let last = all.iter().rposition(|set| !is_soft(set))?;
    let (done, rest) = all.split_at(last + 1);
    if !done.iter().any(is_made) || done.iter().any(is_soft) {
        return None;
    }
    Some(rest.iter().map(|set| as_new(set, false)).collect())
}

/// Whether [`artwork`] has something to do with `art`.
pub(super) fn has(stage: &Stage, art: &PrimPath) -> bool {
    split(stage, art).is_some()
}

/// All that is drawn of `art`, as a group. `None`: some of it is no outline in one paint.
pub(super) fn artwork(stage: &Stage, art: &PrimPath) -> Result<Option<NewArt>, CommandError> {
    let Some(rest) = split(stage, art) else {
        return Ok(None);
    };
    let drawing = query::drawing_of(stage, art).unwrap_or_else(PrimPath::root);
    let painter = Painter::new(stage, &drawing, &NoSources);
    let within = art.parent().map(|p| place::in_drawing(stage, &p));
    let within = within.unwrap_or_default();
    let mut paints = Vec::new();
    for leaf in paths_of(stage, std::slice::from_ref(art))? {
        let view = stage.require_prim(&leaf)?;
        let to = leaf.parent().map(|p| place::in_drawing(stage, &p));
        let mut drawn = Vec::new();
        flat(&painter.art(&leaf, to.unwrap_or_default()), &mut drawn);
        let own = look_of(stage, &leaf)?;
        // (The lowest is drawn first.)
        for item in look::items(&view).iter().rev() {
            let stroke = item.starts_with("stroke");
            let is = |d: &&(Brush, Affine, bool)| d.2 == stroke;
            let Some(at) = drawn.iter().position(|d| is(&d)) else {
                continue;
            };
            let (brush, at, _) = drawn.remove(at);
            paints.push(Paint {
                brush,
                at,
                stroke,
                look: named(&own, item),
            });
        }
    }
    let items = painter.undimmed(art, within);
    let Some(objects) = all(&items, within, &paints) else {
        return Ok(None);
    };
    let view = stage.require_prim(art)?;
    let mut new = grouped(objects, whole(&view));
    new.name = view
        .value("name")
        .and_then(Value::as_str)
        .map(str::to_owned);
    new.effects = rest;
    Ok(Some(new))
}

/// What the fills and strokes of `items` are painted with, the lowest first.
fn flat(items: &[DrawItem], out: &mut Vec<(Brush, Affine, bool)>) {
    for item in items {
        match item {
            DrawItem::Fill(f) => out.push((f.brush.clone(), f.transform, false)),
            DrawItem::Stroke(s) => out.push((s.brush.clone(), s.transform, true)),
            DrawItem::Layer(l) => flat(&l.items, out),
            DrawItem::Image(_) => {}
        }
    }
}

/// `items`, the lowest first, as artwork, the topmost first.
fn all(items: &[DrawItem], within: Affine, paints: &[Paint]) -> Option<Vec<NewArt>> {
    let one = |item: &DrawItem| match item {
        DrawItem::Fill(f) => fill(f, within, paints),
        DrawItem::Stroke(s) => stroke(s, within, paints),
        DrawItem::Layer(l) if l.clip.is_none() && l.mask.is_none() => {
            let mut group = grouped(all(&l.items, within, paints)?, Default::default());
            dim(&mut group, l.opacity);
            if l.blend != BlendMode::Normal {
                let mut names = BLENDS.iter();
                let name = names.find(|n| BlendMode::from_token(n) == Some(l.blend))?;
                let blend = Value::Enum((*name).to_owned());
                group.set.insert("blend_mode".into(), blend);
            }
            Some(group)
        }
        _ => None,
    };
    items.iter().rev().map(one).collect()
}

fn dim(new: &mut NewArt, opacity: f32) {
    if opacity < 1.0 {
        let percent = Value::Float(f64::from(opacity) * 100.0);
        new.set.insert("transform:opacity".into(), percent);
    }
}

/// How something with this brush says what it is painted with. `None`: nobody does.
fn painted(brush: &Brush, at: Affine, stroke: bool, paints: &[Paint]) -> Option<&Paint> {
    // (Where a gradient is belongs to it.)
    let is_flat = matches!(brush, Brush::Solid(_));
    let is = |p: &&Paint| p.brush == *brush && (is_flat || p.at == at);
    let mut same = paints.iter().filter(is);
    let first = same.clone().next();
    same.find(|p| p.stroke == stroke).or(first)
}

fn color(brush: &Brush) -> Option<Value> {
    match brush {
        Brush::Solid(color) => Some(Value::Color(color.map(f64::from))),
        Brush::Gradient(_) => None,
    }
}

fn fill(f: &FillDraw, within: Affine, paints: &[Paint]) -> Option<NewArt> {
    let path = f.transform * f.path.clone();
    let mut new = match painted(&f.brush, f.transform, false, paints) {
        Some(paint) => {
            let new = new_path(&path, within, Some(&paint.look), false);
            if paint.stroke { as_fill(new) } else { new }
        }
        None => {
            let mut new = new_path(&path, within, None, false);
            let kind = Value::Enum("color".into());
            new.set.insert("fill:kind".into(), kind);
            new.set.insert("fill:color".into(), color(&f.brush)?);
            new
        }
    };
    if f.rule == FillRule::EvenOdd {
        let rule = Value::Enum("even_odd".into());
        new.set.insert("fill:fill_rule".into(), rule);
    }
    // (Of the fill and of all around it.)
    new.set.remove("fill:opacity");
    dim(&mut new, f.opacity);
    Some(new)
}

fn stroke(s: &StrokeDraw, within: Affine, paints: &[Paint]) -> Option<NewArt> {
    let path = s.transform * s.path.clone();
    let mut new = match painted(&s.brush, s.transform, true, paints) {
        Some(paint) => {
            let new = new_path(&path, within, Some(&paint.look), false);
            if paint.stroke { new } else { as_stroke(new) }
        }
        None => {
            let mut new = new_path(&path, within, None, false);
            let kind = Value::Enum("color".into());
            new.set.insert("stroke:kind".into(), kind);
            new.set.insert("stroke:color".into(), color(&s.brush)?);
            new
        }
    };
    let larger = s.transform.determinant().abs().sqrt();
    let mut put = |what: &str, value: Value| new.set.insert(format!("stroke:{what}"), value);
    put("width", Value::Float(s.style.width * larger));
    let cap = match s.style.cap {
        LineCap::Butt => "butt",
        LineCap::Round => "round",
        LineCap::Projecting => "projecting",
    };
    let join = match s.style.join {
        LineJoin::Miter => "miter",
        LineJoin::Round => "round",
        LineJoin::Bevel => "bevel",
    };
    put("line_cap", Value::Enum(cap.into()));
    put("line_join", Value::Enum(join.into()));
    put("miter_limit", Value::Float(s.style.miter_limit));
    if !s.style.dashes.is_empty() {
        let dashes = s.style.dashes.iter().map(|d| d * larger).collect();
        put("dashes", Value::FloatList(dashes));
        put("dash_offset", Value::Float(s.style.dash_offset * larger));
    }
    new.set.remove("stroke:opacity");
    new.set.remove("stroke:align");
    dim(&mut new, s.opacity);
    Some(new)
}

/// Stroked with what it was filled with.
fn as_stroke(mut new: NewArt) -> NewArt {
    let set = std::mem::take(&mut new.set).into_iter();
    let set = set.filter_map(|(attr, value)| {
        let what = attr.strip_prefix("fill:")?;
        (what != "fill_rule").then(|| (format!("stroke:{what}"), value))
    });
    new.set = set.collect();
    new
}
