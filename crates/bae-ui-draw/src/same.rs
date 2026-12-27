//! Select ▸ Same: everything that is painted as what is selected, as measured in Illustrator 30.4:
//! no fill is like no fill, texts count as paths do, and a group is selected when all of it is.
//! Select ▸ Object, and the next object above and below.

use std::collections::HashSet;

use bae_draw::{look, place, query};
use bae_model::{PrimPath, PrimType, PrimView, Stage, Value};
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
        _ => Of::Look,
    };
    let says = |art: &PrimPath| stage.prim(art).map(|v| says(&v, of));
    let mut own = Vec::new();
    selection.iter().for_each(|o| leaves(stage, o, &mut own));
    let wanted: HashSet<String> = own.iter().filter_map(says).collect();
    let mut all = Vec::new();
    let layers = query::layers(stage, drawing);
    layers.iter().for_each(|l| leaves(stage, l, &mut all));
    all.retain(|art| says(art).is_some_and(|s| wanted.contains(&s)));
    let found: HashSet<PrimPath> = all.into_iter().collect();
    let mut out = Vec::new();
    for layer in &layers {
        chosen(stage, layer, &found, &mut out);
    }
    out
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
    let layers = query::layers(stage, drawing);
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
}
