//! The swatches of a drawing, and what is painted with them.

use std::collections::{HashMap, HashSet};

use bae_model::schema::draw::item;
use bae_model::{PrimPath, PrimType, PrimView, Stage, Value};

use crate::look::attr;
use crate::{SWATCHES, query};

/// What is in the Swatches panel, in its order: single swatches and groups of them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Entry {
    Swatch(PrimPath),
    Group(PrimPath, Vec<PrimPath>),
}

/// All of a drawing.
pub fn entries(stage: &Stage, drawing: &PrimPath) -> Vec<Entry> {
    let Ok(folder) = drawing.child(SWATCHES) else {
        return Vec::new();
    };
    let is = |path: &PrimPath, what| stage.prim(path).is_some_and(|v| v.is_a(&what));
    let all = stage.children(&folder).into_iter();
    all.filter_map(|path| {
        if is(&path, PrimType::SWATCH) {
            return Some(Entry::Swatch(path));
        }
        is(&path, PrimType::SWATCH_GROUP).then(|| {
            let mut inside = stage.children(&path);
            inside.retain(|p| is(p, PrimType::SWATCH));
            Entry::Group(path, inside)
        })
    })
    .collect()
}

/// Those of [`entries`] alone, also what is in groups.
pub fn all(stage: &Stage, drawing: &PrimPath) -> Vec<PrimPath> {
    let all = entries(stage, drawing).into_iter();
    all.flat_map(|entry| match entry {
        Entry::Swatch(one) => vec![one],
        Entry::Group(_, inside) => inside,
    })
    .collect()
}

/// The color it shows, as light and as inks, and how much of it: a tint of another one has that
/// one's.
pub fn shown(stage: &Stage, swatch: &PrimPath) -> Option<(Option<Value>, Option<Value>, f64)> {
    let view = stage.prim(swatch)?;
    let of = |view: &PrimView<'_>| (view.value("color").cloned(), view.value("ink").cloned());
    let base = view.value("swatch").and_then(Value::as_prim_ref);
    let Some(base) = base.and_then(|b| stage.prim(b)) else {
        let (color, ink) = of(&view);
        return Some((color, ink, 100.0));
    };
    let (color, ink) = of(&base);
    let tint = view.value("tint").and_then(Value::as_f64);
    Some((color, ink, tint.unwrap_or(100.0)))
}

/// Whether what is painted with it changes when it does.
pub fn is_global(swatch: &PrimView<'_>) -> bool {
    let kind = swatch.value("swatch_kind").and_then(Value::as_str);
    match kind.unwrap_or("process") {
        "process" => swatch.value("global") == Some(&Value::Bool(true)),
        kind => kind == "spot",
    }
}

/// The swatch that `swatch` is a tint of, however many are between; itself where it is none. Tints
/// of each other (two people, a broken file) end before they begin again.
fn base(stage: &Stage, swatch: &PrimPath) -> PrimPath {
    let mut seen = HashSet::new();
    let mut at = swatch.clone();
    while seen.insert(at.clone()) {
        let view = stage.prim(&at);
        let next = view.as_ref().and_then(|v| v.value("swatch")?.as_prim_ref());
        match next.filter(|next| stage.has_prim(next) && !seen.contains(*next)) {
            Some(next) => at = next.clone(),
            None => break,
        }
    }
    at
}

/// What painting with `swatch` sets of `fill` or `stroke`: names without the prefix. A gradient is
/// not laid anywhere yet.
pub fn paint(stage: &Stage, swatch: &PrimPath) -> Vec<(&'static str, Value)> {
    let Some(view) = stage.prim(swatch) else {
        return Vec::new();
    };
    let base = base(stage, swatch);
    let mut out = paint_plain(stage, &base);
    if base != *swatch {
        let tint = view.value("tint").and_then(Value::as_f64).unwrap_or(100.0);
        for (name, value) in &mut out {
            if *name == "tint" {
                *value = Value::Float(tint);
            }
        }
    }
    out
}

/// The same of one that is no tint.
fn paint_plain(stage: &Stage, swatch: &PrimPath) -> Vec<(&'static str, Value)> {
    let Some(view) = stage.prim(swatch) else {
        return Vec::new();
    };
    let kind = |kind: &str| ("kind", Value::Enum(kind.into()));
    let own = |all: &[&'static str]| {
        let all = all.iter();
        all.filter_map(|name| Some((*name, view.value(name)?.clone())))
            .collect::<Vec<_>>()
    };
    let mut out = match view.value("swatch_kind").and_then(Value::as_str) {
        Some("gradient") => {
            let mut out = own(&[
                "gradient_type",
                "colors",
                "color_stops",
                "opacity_stops",
                "color_inks",
            ]);
            out.push(kind("gradient"));
            out
        }
        Some("pattern") => {
            let mut out = own(&["pattern"]);
            let grey = Value::Color([0.5, 0.5, 0.5, 1.0]);
            out.extend([kind("pattern"), ("color", grey)]);
            out
        }
        _ if is_global(&view) => {
            // (Its color, too: for whoever does not find it any more.)
            let mut out = own(&["color", "ink"]);
            let of = Value::PrimRef(swatch.clone());
            out.extend([
                kind("swatch"),
                ("swatch", of),
                ("tint", Value::Float(100.0)),
            ]);
            out
        }
        _ => {
            let mut out = own(&["color", "ink"]);
            out.push(kind("color"));
            out
        }
    };
    if !out.iter().any(|(name, _)| *name == "color")
        && out.iter().any(|(_, v)| v.as_str() == Some("color"))
    {
        out.push(("color", Value::Color([0.0, 0.0, 0.0, 1.0])));
    }
    out
}

/// The color and the inks a fill or a stroke has, all of its swatch's. (`fill:tint` says how much
/// of it is seen.)
pub fn color<'s>(
    stage: &'s Stage,
    view: &PrimView<'s>,
    item: &str,
) -> (Option<Value>, Option<Value>) {
    let of = |what: &str| view.value(&attr(item, what)).cloned();
    let is = of("kind").is_some_and(|k| k.as_str() == Some("swatch"));
    let swatch = of("swatch").filter(|_| is);
    let swatch = swatch.as_ref().and_then(Value::as_prim_ref);
    match swatch.and_then(|s| stage.prim(s)) {
        Some(swatch) => (swatch.value("color").cloned(), swatch.value("ink").cloned()),
        None => (of("color"), of("ink")),
    }
}

/// The fills and strokes that are painted with one of `swatches`: the object and the item.
pub fn users(
    stage: &Stage,
    drawing: &PrimPath,
    swatches: &HashSet<PrimPath>,
) -> HashMap<PrimPath, Vec<String>> {
    let mut out: HashMap<PrimPath, Vec<String>> = HashMap::new();
    let mut open = query::layers(stage, drawing);
    for folder in [
        crate::SYMBOLS,
        crate::PATTERNS,
        crate::BRUSHES,
        crate::STYLES,
    ] {
        open.extend(
            drawing
                .child(folder)
                .map(|f| stage.children(&f))
                .unwrap_or_default(),
        );
    }
    while let Some(art) = open.pop() {
        open.extend(query::artwork(stage, &art));
        open.extend(query::mask(stage, &art));
        let Some(view) = stage.prim(&art) else {
            continue;
        };
        for name in view.attr_names() {
            let Some((it, "swatch")) = name.split_once(':') else {
                continue;
            };
            let of = view.value(name).and_then(Value::as_prim_ref);
            if item(it).is_some() && of.is_some_and(|s| swatches.contains(s)) {
                out.entry(art.clone()).or_default().push(it.to_owned());
            }
        }
    }
    out
}

/// Every color, as light and as inks, that something in the drawing is filled or lined with, each
/// once, in the order they are found; and the swatches that something is painted with.
pub fn used(stage: &Stage, drawing: &PrimPath) -> (Vec<(Value, Option<Value>)>, HashSet<PrimPath>) {
    let (mut colors, mut swatches) = (Vec::new(), HashSet::new());
    let mut known = HashSet::new();
    let mut open = query::layers(stage, drawing);
    while let Some(art) = open.pop() {
        open.extend(query::artwork(stage, &art).into_iter().rev());
        open.extend(query::mask(stage, &art));
        let Some(view) = stage.prim(&art) else {
            continue;
        };
        for item in crate::look::items(&view) {
            let of = |what: &str| view.value(&attr(&item, what));
            match of("kind").and_then(Value::as_str) {
                Some("color") => {
                    let color = of("color").cloned().map(|c| (c, of("ink").cloned()));
                    if let Some((color, ink)) = color
                        && known.insert(key(&color, ink.as_ref()))
                    {
                        colors.push((color, ink));
                    }
                }
                Some("swatch") => {
                    swatches.extend(of("swatch").and_then(Value::as_prim_ref).cloned());
                }
                _ => {}
            }
        }
    }
    (colors, swatches)
}

/// A color to look for among many: as light and as inks.
pub type ColorKey = Vec<u64>;

pub fn key(color: &Value, ink: Option<&Value>) -> ColorKey {
    let numbers = |value: &Value| match value {
        Value::Color(all) => all.to_vec(),
        Value::FloatList(all) => all.clone(),
        _ => Vec::new(),
    };
    let ink = ink.map(numbers).unwrap_or_default();
    let all = numbers(color).into_iter().chain(ink);
    // (0 and -0 are the same.)
    all.map(|v| (v + 0.0).to_bits()).collect()
}

/// The [`key`] of a swatch that nobody has to follow.
pub fn plain_key(swatch: &PrimView<'_>) -> Option<ColorKey> {
    let color = swatch.value("color")?;
    let ink = swatch.value("ink");
    is_color(swatch, color, ink).then(|| key(color, ink))
}

/// Whether `swatch` is what `color` and `ink` say, and nobody has to follow it.
pub fn is_color(swatch: &PrimView<'_>, color: &Value, ink: Option<&Value>) -> bool {
    let kind = swatch.value("swatch_kind").and_then(Value::as_str);
    let plain = kind.unwrap_or("process") == "process" && swatch.value("swatch").is_none();
    plain && swatch.value("color") == Some(color) && swatch.value("ink") == ink
}
