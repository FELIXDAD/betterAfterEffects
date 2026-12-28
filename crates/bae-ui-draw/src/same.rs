//! Select ▸ Same: everything that is painted as what is selected, as measured in Illustrator 30.4:
//! no fill is like no fill, texts count as paths do, and a group is selected when all of it is.
//! Select ▸ Object, and the next object above and below.

use std::collections::HashSet;

use bae_draw::{look, place, query};
use bae_model::{PrimPath, PrimType, PrimView, Stage, TextDocument, TextStyle, Value};
use bae_vector::kurbo::Rect;

/// What of an object is looked at.
#[derive(Clone, Copy, PartialEq)]
enum Of {
    Fill,
    Stroke,
    Weight,
    Paint,
    Opacity,
    Blend,
    Style,
    /// The kind of a live shape.
    Shape,
    /// All of it. (A text is not like a path then.)
    Look,
}

/// Whether something can be selected at all: it is seen and not locked.
fn is_there(view: &PrimView<'_>) -> bool {
    let is = |attr: &str, value: bool| view.value(attr) == Some(&Value::Bool(value));
    !is("visible", false) && !is("locked", true) && !is("guide", true)
}

/// The first item of a kind that is painted.
fn top(view: &PrimView<'_>, kind: &str) -> Option<String> {
    look::items(view).into_iter().find(|item| {
        let painted = view.value(&look::attr(item, "kind"));
        let painted = painted.and_then(Value::as_str).unwrap_or("none") != "none";
        painted && item.starts_with(kind)
    })
}

/// The colors of a text are those of its letters.
fn letters(view: &PrimView<'_>, kind: &str) -> Option<String> {
    let Some(Value::TextDocument(text)) = view.value("text:source") else {
        return None;
    };
    let style = &text.style;
    // (As the colors of a path.)
    let color = |c: [f64; 4]| format!("color {:?}", [Some(Value::Color(c))]);
    let none = || "none".to_owned();
    Some(match kind {
        "fill" => color(style.fill_color),
        "stroke" => style.stroke_color.map_or_else(none, color),
        _ => match style.stroke_color {
            Some(_) => format!("{:?}", Some(Value::Float(style.stroke_width))),
            None => none(),
        },
    })
}

/// What `item` is painted with, as text: two that are alike say the same.
fn paint(view: &PrimView<'_>, kind: &str) -> String {
    if let Some(letters) = letters(view, kind) {
        return letters;
    }
    let Some(item) = top(view, kind) else {
        return "none".to_owned();
    };
    let of = |what: &str| view.static_value(&look::attr(&item, what));
    let word = of("kind").and_then(|v| v.as_str().map(str::to_owned));
    let says: &[&str] = match word.as_deref() {
        Some("color") => &["color"],
        Some("swatch") => &["swatch", "tint"],
        Some("gradient") => &["gradient_type", "colors", "color_stops", "opacity_stops"],
        _ => &["pattern"],
    };
    let all: Vec<_> = says.iter().map(|what| of(what)).collect();
    format!("{} {all:?}", word.unwrap_or_default())
}

fn weight(view: &PrimView<'_>) -> String {
    if let Some(letters) = letters(view, "weight") {
        return letters;
    }
    match top(view, "stroke") {
        Some(item) => format!("{:?}", view.static_value(&look::attr(&item, "width"))),
        None => "none".to_owned(),
    }
}

fn whole(view: &PrimView<'_>, attr: &str) -> String {
    format!("{:?}", view.static_value(attr))
}

fn says(view: &PrimView<'_>, of: Of) -> String {
    match of {
        Of::Fill => paint(view, "fill"),
        Of::Stroke => paint(view, "stroke"),
        Of::Weight => weight(view),
        Of::Paint => [paint(view, "fill"), paint(view, "stroke"), weight(view)].join(" / "),
        Of::Opacity => whole(view, "transform:opacity"),
        Of::Blend => whole(view, "blend_mode"),
        Of::Style => whole(view, "style"),
        Of::Shape => whole(view, "shape:kind"),
        Of::Look => {
            let mut all: Vec<String> = Vec::new();
            for item in look::items(view) {
                let kind = view.static_value(&look::attr(&item, "kind"));
                if matches!(kind.as_ref().and_then(Value::as_str), None | Some("none")) {
                    continue;
                }
                let prefix = format!("{item}:");
                let mut names: Vec<_> = view
                    .attr_names()
                    .into_iter()
                    .filter(|n| n.starts_with(&prefix))
                    .collect();
                names.sort_unstable();
                // (Where a gradient is, is another place in each.)
                names.retain(|n| {
                    !["start_point", "end_point", "pattern_at"]
                        .iter()
                        .any(|p| n.ends_with(p))
                });
                all.extend(
                    names
                        .into_iter()
                        .map(|n| format!("{n} {:?}", view.static_value(n))),
                );
            }
            let text = view.is_a(&PrimType::ART_TEXT);
            let rest = ["transform:opacity", "blend_mode"].map(|a| whole(view, a));
            format!("{text} {all:?} {rest:?}")
        }
    }
}

/// The paths and texts in `art`.
fn leaves(stage: &Stage, art: &PrimPath, out: &mut Vec<PrimPath>) {
    let Some(view) = stage.prim(art).filter(is_there) else {
        return;
    };
    if view.is_a(&PrimType::ART_PATH) || view.is_a(&PrimType::ART_TEXT) {
        out.push(art.clone());
    }
    if view.is_a(&PrimType::ART_GROUP) || view.is_a(&PrimType::ART_LAYER) {
        for inside in query::artwork(stage, art) {
            leaves(stage, &inside, out);
        }
    }
}

/// `art`, or what of it is in `found`: a group of which all is, as the group.
fn chosen(stage: &Stage, art: &PrimPath, found: &HashSet<PrimPath>, out: &mut Vec<PrimPath>) {
    let is = |kind: &PrimType| stage.prim(art).is_some_and(|v| v.is_a(kind));
    let mut inside = Vec::new();
    leaves(stage, art, &mut inside);
    let some = inside.iter().any(|leaf| found.contains(leaf));
    let all = inside.iter().all(|leaf| found.contains(leaf));
    if some && all && !is(&PrimType::ART_LAYER) {
        out.push(art.clone());
    } else if some {
        for one in query::artwork(stage, art) {
            chosen(stage, &one, found, out);
        }
    }
}

/// What is like any of `selection`; `action`: `draw.same_fill` and the others.
pub fn like(
    stage: &Stage,
    drawing: &PrimPath,
    selection: &[PrimPath],
    action: &str,
) -> Vec<PrimPath> {
    let of = match action {
        "draw.same_fill" => Of::Fill,
        "draw.same_stroke" => Of::Stroke,
        "draw.same_weight" => Of::Weight,
        "draw.same_paint" => Of::Paint,
        "draw.same_opacity" => Of::Opacity,
        "draw.same_blend" => Of::Blend,
        "draw.same_style" => Of::Style,
        "draw.same_shape" => Of::Shape,
        _ => Of::Look,
    };
    let says = |art: &PrimPath| stage.prim(art).map(|v| says(&v, of));
    let mut own = Vec::new();
    selection.iter().for_each(|o| leaves(stage, o, &mut own));
    let wanted: HashSet<String> = own.iter().filter_map(says).collect();
    let mut all = Vec::new();
    let layers = query::roots(stage, drawing);
    layers.iter().for_each(|l| leaves(stage, l, &mut all));
    all.retain(|art| says(art).is_some_and(|s| wanted.contains(&s)));
    let found: HashSet<PrimPath> = all.into_iter().collect();
    let mut out = Vec::new();
    for layer in &layers {
        chosen(stage, layer, &found, &mut out);
    }
    out
}

/// What of a text's letters is looked at.
#[derive(Clone, Copy, PartialEq)]
enum Letters {
    Family,
    Font,
    FontAndSize,
    Size,
    Fill,
    Stroke,
    Paint,
}

/// What every letter of a text has. `None`: they have several.
fn of_letters(text: &TextDocument, of: Letters, family: &dyn Fn(&str) -> String) -> Option<String> {
    let says = |style: &TextStyle| {
        let stroke = || format!("{:?}", style.stroke_color);
        match of {
            Letters::Family => family(&style.font),
            Letters::Font => style.font.clone(),
            Letters::FontAndSize => format!("{} {}", style.font, style.font_size),
            Letters::Size => style.font_size.to_string(),
            Letters::Fill => format!("{:?}", style.fill_color),
            Letters::Stroke => stroke(),
            Letters::Paint => format!("{:?} {}", style.fill_color, stroke()),
        }
    };
    let count = text.text.chars().count();
    let runs = text.runs.iter().filter(|r| r.start < count);
    let first = says(text.style_at(0));
    runs.map(|r| says(&r.style))
        .all(|s| s == first)
        .then_some(first)
}

/// Texts whose letters are like those of the texts in `selection`; `action`: `draw.same_font` and
/// the others. As measured in Illustrator 30.4: only where all that are selected have one; a text
/// with several is not like any, and nothing is selected then. `None`: `action` is another.
/// `family`: of a font's name. `size`: that of new text, for a selection without texts.
pub fn like_text(
    stage: &Stage,
    drawing: &PrimPath,
    selection: &[PrimPath],
    action: &str,
    family: &dyn Fn(&str) -> String,
    size: f64,
) -> Option<Vec<PrimPath>> {
    let of = match action {
        "draw.same_font" => Letters::Family,
        "draw.same_font_style" => Letters::Font,
        "draw.same_font_all" => Letters::FontAndSize,
        "draw.same_font_size" => Letters::Size,
        "draw.same_text_fill" => Letters::Fill,
        "draw.same_text_stroke" => Letters::Stroke,
        "draw.same_text_paint" => Letters::Paint,
        _ => return None,
    };
    let text = |art: &PrimPath| match stage.prim(art)?.value("text:source") {
        Some(Value::TextDocument(text)) => Some((**text).clone()),
        _ => None,
    };
    let mut own = Vec::new();
    selection.iter().for_each(|o| leaves(stage, o, &mut own));
    let mut wanted: HashSet<Option<String>> = own
        .iter()
        .filter_map(text)
        .map(|text| of_letters(&text, of, family))
        .collect();
    if wanted.is_empty() && of == Letters::Size {
        wanted.insert(Some(size.to_string()));
    }
    let mut all = Vec::new();
    let layers = query::roots(stage, drawing);
    layers.iter().for_each(|l| leaves(stage, l, &mut all));
    let one = wanted.len() == 1 && !wanted.contains(&None);
    all.retain(|art| {
        let is = text(art).and_then(|text| of_letters(&text, of, family));
        one && is.is_some() && wanted.contains(&is)
    });
    let found: HashSet<PrimPath> = all.into_iter().collect();
    let mut out = Vec::new();
    for layer in &layers {
        chosen(stage, layer, &found, &mut out);
    }
    Some(out)
}

/// All instances of the symbol that is selected. As measured: of two symbols, or of something
/// else, what is selected stays.
pub fn like_symbol(stage: &Stage, drawing: &PrimPath, selection: &[PrimPath]) -> Vec<PrimPath> {
    fn instances(stage: &Stage, art: &PrimPath, out: &mut Vec<(PrimPath, PrimPath)>) {
        let Some(view) = stage.prim(art).filter(is_there) else {
            return;
        };
        if view.is_a(&PrimType::ART_INSTANCE)
            && let Some(symbol) = view.value("source").and_then(Value::as_prim_ref)
        {
            out.push((art.clone(), symbol.clone()));
        } else {
            for inside in query::artwork(stage, art) {
                instances(stage, &inside, out);
            }
        }
    }
    let mut own = Vec::new();
    selection.iter().for_each(|o| instances(stage, o, &mut own));
    let symbols: HashSet<PrimPath> = own.into_iter().map(|(_, symbol)| symbol).collect();
    if symbols.len() != 1 {
        return selection.to_vec();
    }
    let mut all = Vec::new();
    let layers = query::roots(stage, drawing);
    layers.iter().for_each(|l| instances(stage, l, &mut all));
    let all = all.into_iter().filter(|(_, s)| symbols.contains(s));
    all.map(|(art, _)| art).collect()
}

/// The object above or below in `all`, topmost first; at the end the same again.
pub fn next(all: &[PrimPath], selection: &[PrimPath], above: bool) -> Option<PrimPath> {
    // (What is in a group goes on from that.)
    let is = |object: &PrimPath| selection.iter().any(|s| object.is_prefix_of(s));
    let at = match above {
        true => all.iter().position(is)?.saturating_sub(1),
        false => (all.iter().rposition(is)? + 1).min(all.len() - 1),
    };
    Some(all[at].clone())
}

/// Select ▸ Object ▸ …; `board`: the active artboard.
pub fn of_kind(
    stage: &Stage,
    drawing: &PrimPath,
    selection: &[PrimPath],
    board: Option<&PrimPath>,
    action: &str,
) -> Vec<PrimPath> {
    let layers = query::roots(stage, drawing);
    let mut all = Vec::new();
    layers.iter().for_each(|l| leaves(stage, l, &mut all));
    let text = |path: &PrimPath, kinds: &[&str]| {
        let view = stage.prim(path);
        view.is_some_and(|v| {
            let kind = v.value("text:kind").and_then(Value::as_str);
            // (One in a box says so by that.)
            let boxed = matches!(v.value("text:source"), Some(Value::TextDocument(t)) if t.box_size.is_some());
            let kind = kind.filter(|k| *k != "point").unwrap_or(if boxed { "area" } else { "point" });
            v.is_a(&PrimType::ART_TEXT) && (kinds.is_empty() || kinds.contains(&kind))
        })
    };
    match action {
        "draw.select_text" => all.retain(|p| text(p, &[])),
        "draw.select_point_text" => all.retain(|p| text(p, &["point"])),
        "draw.select_area_text" => all.retain(|p| text(p, &["area"])),
        "draw.select_masks" => all.retain(|p| {
            let view = stage.prim(p);
            view.is_some_and(|v| v.value("clips") == Some(&Value::Bool(true)))
        }),
        "draw.select_brush" | "draw.select_bristle" => all.retain(|p| {
            let brush = stage.prim(p).and_then(|view| {
                let kind = view.value("stroke:kind").and_then(Value::as_str);
                kind.filter(|kind| *kind != "none")?;
                view.value("stroke:brush")?.as_prim_ref().cloned()
            });
            let kind = brush.and_then(|b| stage.prim(&b)?.static_value("brush_kind"));
            let bristle = kind.as_ref().and_then(Value::as_str) == Some("bristle");
            kind.is_some() && (action == "draw.select_brush" || bristle)
        }),
        "draw.select_stray" => all.retain(|p| {
            let outline = stage.prim(p).and_then(|v| bae_draw::shape::outline(&v));
            outline.is_some_and(|o| o.anchors().count() == 1)
        }),
        _ => {
            let found: HashSet<PrimPath> = match action {
                "draw.select_layer" => {
                    let on = |l: &&PrimPath| selection.iter().any(|s| l.is_prefix_of(s));
                    let on: Vec<&PrimPath> = layers.iter().filter(on).collect();
                    all.retain(|p| on.iter().any(|l| l.is_prefix_of(p)));
                    all.into_iter().collect()
                }
                _ => {
                    let area = board.and_then(|b| query::artboard_info(stage, b)).map(|b| {
                        let ([x, y], [w, h]) = (b.origin, b.size);
                        Rect::new(x, y, x + w, y + h)
                    });
                    all.retain(|p| {
                        let within = p.parent().map(|p| place::in_drawing(stage, &p));
                        let is = place::bounds(stage, p, within.unwrap_or_default());
                        is.zip(area).is_some_and(|(is, area)| is.overlaps(area))
                    });
                    all.into_iter().collect()
                }
            };
            let mut out = Vec::new();
            for layer in &layers {
                chosen(stage, layer, &found, &mut out);
            }
            return out;
        }
    }
    all
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{Desk, rectangle};
    use bae_draw::{NewArt, NewKind};

    /// As measured in Illustrator 30.4.
    #[test]
    fn what_is_painted_alike_is_found() {
        let color = |c: [f64; 3]| Value::Color([c[0], c[1], c[2], 1.0]);
        let (red, blue) = (color([1.0, 0.0, 0.0]), color([0.0, 0.0, 1.0]));
        let one = |name: &str, fill: Option<&Value>, stroke: Option<&Value>, width: f64| {
            let kind = |v: Option<&Value>| Value::Enum(v.map_or("none", |_| "color").into());
            let mut set = vec![("fill:kind", kind(fill)), ("stroke:kind", kind(stroke))];
            set.extend(fill.map(|v| ("fill:color", v.clone())));
            set.extend(stroke.map(|v| ("stroke:color", v.clone())));
            set.push(("stroke:width", Value::Float(width)));
            let art = rectangle([0.0, 0.0, 9.0, 9.0], &set);
            NewArt {
                name: Some(name.into()),
                ..art
            }
        };
        let with = |mut art: NewArt, attr: &str, value: Value| {
            art.set.insert(attr.into(), value);
            art
        };
        let group = |name: &str, objects: Vec<NewArt>| NewArt {
            kind: NewKind::Group { objects },
            name: Some(name.into()),
            ..rectangle([0.0; 4], &[])
        };
        let (r, b) = (Some(&red), Some(&blue));
        let half = with(
            one("half", r, r, 1.0),
            "transform:opacity",
            Value::Float(50.0),
        );
        let desk = Desk::new(vec![
            group("g", vec![one("in g", r, r, 1.0)]),
            group(
                "h",
                vec![one("in h", r, r, 1.0), one("blue in h", b, b, 1.0)],
            ),
            half,
            one("no stroke", r, None, 1.0),
            one("no fill", None, r, 1.0),
            one("blue", b, r, 1.0),
            one("wide", r, b, 5.0),
            one("red", r, r, 1.0),
        ]);
        let named = |name: &str| {
            let mut all = desk.objects.clone();
            while let Some(path) = all.pop() {
                let view = desk.stage.prim(&path).unwrap();
                if view.value("name").and_then(Value::as_str) == Some(name) {
                    return path;
                }
                all.extend(query::artwork(&desk.stage, &path));
            }
            panic!("no {name}")
        };
        let found = |from: &str, action: &str| {
            let all = like(&desk.stage, &desk.drawing, &[named(from)], action);
            let name = |p: &PrimPath| {
                let view = desk.stage.prim(p).unwrap();
                view.value("name")
                    .and_then(Value::as_str)
                    .unwrap()
                    .to_owned()
            };
            all.iter().map(name).collect::<Vec<_>>().join(", ")
        };
        let fill = "g, in h, half, no stroke, wide, red";
        assert_eq!(found("red", "draw.same_fill"), fill);
        assert_eq!(found("no fill", "draw.same_fill"), "no fill");
        let stroke = "g, in h, half, no fill, blue, red";
        assert_eq!(found("red", "draw.same_stroke"), stroke);
        assert_eq!(found("no stroke", "draw.same_stroke"), "no stroke");
        assert_eq!(found("wide", "draw.same_weight"), "wide");
        assert_eq!(found("red", "draw.same_paint"), "g, in h, half, red");
        assert_eq!(found("half", "draw.same_opacity"), "half");
        assert_eq!(found("red", "draw.same_look"), "g, in h, red");
        assert_eq!(found("half", "draw.same_look"), "half");
        // More than one: like any of them. All of a group: the group.
        let two = [named("wide"), named("no fill")];
        let all = like(&desk.stage, &desk.drawing, &two, "draw.same_fill");
        assert_eq!(all.len(), 7);
        // The next one above and below, past what is in a group; at the end it stays.
        let step = |from: &str, above: bool| next(&desk.objects, &[named(from)], above).unwrap();
        assert_eq!(step("red", true), named("wide"));
        assert_eq!(step("red", false), named("red"));
        assert_eq!(step("in h", true), named("g"));
        assert_eq!(step("blue in h", false), named("half"));
        assert_eq!(step("g", true), named("g"));
    }

    #[test]
    fn what_is_of_a_kind_is_found() {
        let text = |name: &str, at: [f64; 2], size: Option<[f64; 2]>| {
            let mut source = bae_model::TextDocument::new("Text", "Helvetica", 12.0);
            source.box_size = size;
            NewArt {
                kind: NewKind::Text {
                    at,
                    source: Box::new(source),
                    along: None,
                },
                name: Some(name.into()),
                ..rectangle([0.0; 4], &[])
            }
        };
        let far = [5000.0, 0.0, 9.0, 9.0];
        let desk = Desk::new(vec![
            text("point", [10.0, 10.0], None),
            text("area", [10.0, 50.0], Some([40.0, 20.0])),
            rectangle([0.0, 0.0, 9.0, 9.0], &[("clips", Value::Bool(true))]),
            rectangle(far, &[]),
        ]);
        let found = |action: &str| {
            let (stage, drawing) = (&desk.stage, &desk.drawing);
            let board = query::artboards(stage, drawing).remove(0);
            let one = [desk.objects[3].clone()];
            let all = of_kind(stage, drawing, &one, Some(&board), action);
            let at = |p: &PrimPath| desk.objects.iter().position(|o| o == p).unwrap();
            all.iter().map(at).collect::<Vec<_>>()
        };
        assert_eq!(found("draw.select_text"), [0, 1]);
        assert_eq!(found("draw.select_point_text"), [0]);
        assert_eq!(found("draw.select_area_text"), [1]);
        assert_eq!(found("draw.select_masks"), [2]);
        assert_eq!(found("draw.select_stray"), [] as [usize; 0]);
        assert_eq!(found("draw.select_layer"), [0, 1, 2, 3]);
        assert!(!found("draw.select_artboard").contains(&3));
    }
    /// As measured in Illustrator 30.4: which texts are like which.
    #[test]
    fn texts_with_letters_alike_are_found() {
        let red = [1.0, 0.0, 0.0, 1.0];
        let blue = [0.0, 0.0, 1.0, 1.0];
        let text = |name: &str, font: &str, size: f64, fill, stroke: Option<[f64; 4]>| {
            let mut source = TextDocument::new("Hello world", font, size);
            (source.style.fill_color, source.style.stroke_color) = (fill, stroke);
            (name.to_owned(), source)
        };
        let mut mixed = text("mixed", "Arial", 12.0, red, None);
        (mixed.1).edit_styles(6..11, |s| s.font = "Times".into());
        let all = [
            text("a", "Arial", 12.0, red, None),
            text("bold", "Arial-Bold", 12.0, red, None),
            text("large", "Arial", 24.0, red, None),
            text("times", "Times", 12.0, red, None),
            text("blue", "Arial", 12.0, blue, None),
            text("lined", "Arial", 12.0, red, Some(blue)),
            mixed,
        ];
        let names: Vec<String> = all.iter().map(|(name, _)| name.clone()).collect();
        let art = all.into_iter().map(|(name, source)| NewArt {
            kind: NewKind::Text {
                at: [0.0; 2],
                source: Box::new(source),
                along: None,
            },
            name: Some(name),
            ..rectangle([0.0; 4], &[])
        });
        let art = art.chain([rectangle([0.0, 0.0, 9.0, 9.0], &[])]);
        let desk = Desk::new(art.collect());
        let family = |font: &str| font.trim_end_matches("-Bold").to_owned();
        let found = |from: &[usize], action: &str| {
            let own: Vec<PrimPath> = from.iter().map(|i| desk.objects[*i].clone()).collect();
            let (stage, drawing) = (&desk.stage, &desk.drawing);
            let all = like_text(stage, drawing, &own, action, &family, 12.0).unwrap();
            let at = |p: &PrimPath| desk.objects.iter().position(|o| o == p).unwrap();
            let all = all.iter().map(|p| names[at(p)].as_str());
            all.collect::<Vec<_>>().join(" ")
        };
        let (a, times, mixed, path) = (0, 3, 6, 7);
        assert_eq!(found(&[a], "draw.same_font"), "a bold large blue lined");
        assert_eq!(found(&[a], "draw.same_font_style"), "a large blue lined");
        assert_eq!(found(&[a], "draw.same_font_all"), "a blue lined");
        let twelve = "a bold times blue lined mixed";
        assert_eq!(found(&[a], "draw.same_font_size"), twelve);
        assert_eq!(found(&[path], "draw.same_font_size"), twelve);
        assert_eq!(found(&[a, times], "draw.same_font_size"), twelve);
        for from in [&[mixed][..], &[a, times], &[path]] {
            assert_eq!(found(from, "draw.same_font"), "");
        }
        let fill = "a bold large times lined mixed";
        assert_eq!(found(&[mixed], "draw.same_text_fill"), fill);
        assert_eq!(found(&[5], "draw.same_text_stroke"), "lined");
        assert_eq!(
            found(&[a], "draw.same_text_paint"),
            "a bold large times mixed"
        );
        let (stage, drawing) = (&desk.stage, &desk.drawing);
        assert!(like_text(stage, drawing, &[], "draw.same_fill", &family, 12.0).is_none());
        // Nothing is an instance: it stays.
        let own = [desk.objects[a].clone()];
        assert_eq!(like_symbol(stage, drawing, &own), own);
    }
}
