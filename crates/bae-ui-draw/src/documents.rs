//! The dialogs about a document, its artboards and layers: what they show when they open, and
//! which command their OK is.
// Covers in part: `ai:menu/new`: size, artboards, units, bleed, color mode and resolution; the lists of presets are missing
// Covers in part: `ai:menu/document`: units and bleed only
// Covers in part: `ai:menu/ReArrange Artboards`: not compared with Illustrator in a window yet
// Covers in part: `ai:menu/Live Rasterize Effect Setting`: the resolution only

use bae_draw::query::{self, ArtboardInfo};
use bae_model::{PrimPath, PrimView, Value};
use bae_ui::{Invocation, PanelContext};
use bae_ui_panels::table::{Part, Value as Shown, Values, Window};
use serde_json::{Map, Value as Json, json};

use crate::state;

/// The commands of these dialogs, by their names in the tables.
pub const COMMANDS: &[&str] = &[
    "drawing.create",
    "drawing.set",
    "drawing.set_raster_effects",
    "artboard.set",
    "artboard.rearrange",
    "layer.set",
];

const BLEED: [&str; 4] = ["bleed_left", "bleed_top", "bleed_right", "bleed_bottom"];

/// What of a dialog is still to be made.
pub fn is_missing(window: &str, control: &str) -> bool {
    let missing: &[&str] = match window {
        "ai.new_document" => &["preview", "more"],
        "ai.document_setup" => &[
            "edit_artboards",
            "outline_images",
            "highlight_glyphs",
            "grid_size",
            "grid_colors",
            "grid_1",
            "grid_2",
            "colored_paper",
            "flattener",
            "discard_white",
            "typographers_quotes",
            "language",
            "double_quotes",
            "single_quotes",
            "super_size",
            "super_position",
            "sub_size",
            "sub_position",
            "small_caps",
            "export",
        ],
        "ai.raster_settings" => &["space", "background", "antialias", "clip", "around", "spot"],
        "ai.artboard_options" => &[
            "preset", "origin", "fill", "color", "center", "cross", "safe", "ratio", "fade",
            "update",
        ],
        "ai.layer_options" => &["color_name", "color"],
        "ai.ask.rectangle" | "ai.ask.rounded_rectangle" | "ai.ask.ellipse" => &["link"],
        "ai.ask.line" => &["fill"],
        // (All of it.)
        "ai.tool.flare" | "ai.ask.arc" | "ai.ask.spiral" => return true,
        "ai.ask.rectangular_grid" | "ai.ask.polar_grid" => return true,
        _ => &[],
    };
    missing.contains(&control)
}

fn open_drawing(cx: &PanelContext<'_>) -> Option<PrimPath> {
    state::of(cx.resources).lock().drawing(cx.stage)
}

/// The active artboard.
fn board(cx: &PanelContext<'_>) -> Option<ArtboardInfo> {
    let board = state::of(cx.resources).lock().board(cx.stage)?;
    query::artboard_info(cx.stage, &board)
}

fn number(view: &PrimView<'_>, attr: &str) -> f64 {
    let value = view.static_value(attr);
    value.and_then(|v| v.as_f64()).unwrap_or(0.0)
}

fn on(view: &PrimView<'_>, attr: &str) -> bool {
    view.static_value(attr) == Some(Value::Bool(true))
}

/// The dialog shows what is there.
pub fn opens(cx: &PanelContext<'_>, window: &Window, values: &mut Values) {
    let mut put = |id: &'static str, value: Shown| _ = values.insert(id, value);
    if window.id == "ai.new_document" {
        let new = crate::names::new_drawing(cx.stage);
        let name = new["name"].as_str().unwrap_or_default();
        return put("name", Shown::Text(name.to_owned()));
    }
    let Some(drawing) = open_drawing(cx) else {
        return;
    };
    let Some(view) = cx.stage.prim(&drawing) else {
        return;
    };
    match window.id {
        "ai.document_setup" => {
            put("units", Shown::Text(query::units(cx.stage, &drawing)));
            let bleed = BLEED.map(|side| number(&view, side));
            for (side, v) in BLEED.into_iter().zip(bleed) {
                put(side, Shown::Number(v));
            }
            put(
                "bleed_link",
                Shown::On(bleed.iter().all(|v| *v == bleed[0])),
            );
        }
        "ai.raster_settings" => {
            let ppi = number(&view, "raster:resolution");
            let known = [72.0, 150.0, 300.0].contains(&ppi);
            let token = if known {
                format!("{ppi}")
            } else {
                "other".into()
            };
            put("ppi", Shown::Text(token));
            put("other_ppi", Shown::Number(ppi));
        }
        "ai.artboard_options" => {
            let Some(board) = board(cx) else {
                return;
            };
            put("name", Shown::Text(board.name.clone()));
            let [w, h] = board.size;
            put("width", Shown::Number(w));
            put("height", Shown::Number(h));
            put("orientation", Shown::Text(orientation(w, h).into()));
            put("x", Shown::Number(board.origin[0] + w / 2.0));
            put("y", Shown::Number(board.origin[1] + h / 2.0));
        }
        "ai.layer_options" => {
            let layer = state::of(cx.resources).lock().own_layer(cx.stage);
            let Some(layer) = layer.as_ref().and_then(|l| cx.stage.prim(l)) else {
                return;
            };
            put("name", Shown::Text(layer.display_name()));
            put("template", Shown::On(on(&layer, "template")));
            put("locked", Shown::On(on(&layer, "locked")));
            put("visible", Shown::On(on(&layer, "visible")));
            put("prints", Shown::On(on(&layer, "print")));
            put("preview", Shown::On(!on(&layer, "outline")));
            let dim = number(&layer, "dim");
            put("dims", Shown::On(dim > 0.0 && dim < 100.0));
            if dim > 0.0 {
                put("dim_to", Shown::Number(dim));
            }
        }
        _ => {}
    }
}

fn orientation(w: f64, h: f64) -> &'static str {
    if w > h { "landscape" } else { "portrait" }
}

/// What goes with a value.
pub fn changed(control: &Part, values: &mut Values) {
    let number = |values: &Values, id: &str| values.get(id).and_then(Shown::number);
    let is_on = |values: &Values, id: &str| values.get(id) == Some(&Shown::On(true));
    match control.id {
        side if BLEED.contains(&side) && is_on(values, "bleed_link") => {
            if let Some(v) = number(values, side) {
                values.extend(BLEED.map(|side| (side, Shown::Number(v))));
            }
        }
        "orientation" | "width" | "height" => {
            let size = (number(values, "width"), number(values, "height"));
            let (Some(w), Some(h)) = size else { return };
            let wanted = values.get("orientation").and_then(Shown::text);
            let is = orientation(w, h);
            if control.id != "orientation" {
                values.insert("orientation", Shown::Text(is.into()));
            } else if wanted.is_some_and(|wanted| wanted != is) {
                values.insert("width", Shown::Number(h));
                values.insert("height", Shown::Number(w));
            }
        }
        // Move: across and down, or how far and which way (angles go up).
        "x" | "y" if values.contains_key("distance") => {
            let by = (number(values, "x"), number(values, "y"));
            let (Some(x), Some(y)) = by else { return };
            values.insert("distance", Shown::Number(x.hypot(y)));
            let way = if x == 0.0 && y == 0.0 {
                0.0
            } else {
                (-y).atan2(x).to_degrees()
            };
            values.insert("angle", Shown::Number(way));
        }
        "distance" | "angle" if values.contains_key("distance") => {
            let by = (number(values, "distance"), number(values, "angle"));
            let (Some(far), Some(way)) = by else { return };
            let way = way.to_radians();
            // (A billionth less or more is a rounding.)
            let near = |v: f64| (v * 1e9).round() / 1e9 + 0.0;
            values.insert("x", Shown::Number(near(far * way.cos())));
            values.insert("y", Shown::Number(near(-far * way.sin())));
        }
        "gap" => {
            let size = match values.get("gap").and_then(Shown::text) {
                Some("small") => 3.0,
                Some("medium") => 6.0,
                Some("large") => 12.0,
                _ => return,
            };
            values.insert("gap_size", Shown::Number(size));
        }
        _ => {}
    }
}

/// What OK runs. `None`: it is another dialog, or there is nothing to do it to.
pub fn runs(cx: &PanelContext<'_>, window: &str, v: &Map<String, Json>) -> Option<Invocation> {
    let number = |id: &str| v.get(id).and_then(Json::as_f64).unwrap_or(0.0);
    let on = |id: &str| v.get(id) == Some(&Json::Bool(true));
    let text = |id: &str| v.get(id).and_then(Json::as_str).unwrap_or_default();
    let bleed = || BLEED.map(number);
    if window == "ai.new_document" {
        let mut new = crate::names::new_drawing(cx.stage);
        let size = [number("width"), number("height")];
        let name = |n: usize| crate::i18n::tr("Artboard {n}").replace("{n}", &n.to_string());
        let boards = 1..=number("artboards").max(1.0) as usize;
        let boards = boards.map(|n| json!({"name": name(n), "size": size}));
        new["artboards"] = boards.collect::<Vec<_>>().into();
        if !text("name").trim().is_empty() {
            new["name"] = text("name").into();
        }
        new["color_mode"] = text("color_mode").into();
        new["swatches"] = crate::swatches::basic(text("color_mode") == "cmyk");
        new["brushes"] = crate::brushes::basic();
        new["resolution"] = json!(text("raster_ppi").parse::<f64>().unwrap_or(300.0));
        new["units"] = text("units").into();
        new["bleed"] = json!(bleed());
        return Some(Invocation::with_params("drawing.create", new));
    }
    let drawing = open_drawing(cx)?;
    let (command, params) = match window {
        "ai.document_setup" => (
            "drawing.update",
            json!({"drawing": drawing, "units": text("units"), "bleed": bleed()}),
        ),
        "ai.raster_settings" => {
            let ppi = text("ppi").parse::<f64>();
            let ppi = ppi.unwrap_or_else(|_| number("other_ppi"));
            (
                "drawing.update",
                json!({"drawing": drawing, "resolution": ppi}),
            )
        }
        "ai.artboard_options" => {
            let board = board(cx)?;
            let size = [number("width"), number("height")];
            let corner = [0, 1].map(|k| number(["x", "y"][k]) - size[k] / 2.0);
            (
                "artboard.update",
                json!({
                    "artboard": board.path,
                    "name": text("name"),
                    "size": size,
                    "origin": corner,
                }),
            )
        }
        "ai.rearrange_artboards" => {
            let layout = match text("layout") {
                "grid_row" => "grid_by_row",
                "grid_column" => "grid_by_column",
                other => other,
            };
            (
                "artboard.rearrange",
                json!({
                    "drawing": drawing,
                    "layout": layout,
                    "columns": number("columns") as u32,
                    "spacing": number("spacing"),
                    "right_to_left": on("right_to_left"),
                    "with_artwork": on("move_art"),
                }),
            )
        }
        "ai.layer_options" => {
            let layer = state::of(cx.resources).lock().own_layer(cx.stage)?;
            let dim = if on("dims") { number("dim_to") } else { 100.0 };
            (
                "art.update",
                json!({
                    "objects": [layer],
                    "name": text("name"),
                    "template": on("template"),
                    "locked": on("locked"),
                    "visible": on("visible"),
                    "print": on("prints"),
                    "outline": !on("preview"),
                    "dim": dim,
                }),
            )
        }
        _ => return None,
    };
    Some(Invocation::with_params(command, params))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::windows::tables;

    /// The dialog's values after `sets`, one after the other.
    fn after(window: &str, sets: &[(&'static str, Shown)]) -> Values {
        let window = tables().get(window).unwrap();
        let mut values = Values::new();
        window.each(&mut |p| {
            if let Some(is) = &p.is {
                values.insert(p.id, is.clone());
            }
        });
        for (id, value) in sets {
            values.insert(id, value.clone());
            changed(window.part(id).unwrap(), &mut values);
        }
        values
    }

    #[test]
    fn values_go_with_each_other() {
        let number = |v: &Values, id: &str| v[id].number().map(|v| (v * 1e6).round() / 1e6);
        let sets = [("bleed_top", Shown::Number(9.0))];
        let v = after("ai.document_setup", &sets);
        assert_eq!(BLEED.map(|side| number(&v, side)), [Some(9.0); 4]);
        let sets = [
            ("bleed_link", Shown::On(false)),
            ("bleed_top", Shown::Number(9.0)),
        ];
        let v = after("ai.document_setup", &sets);
        assert_eq!(number(&v, "bleed_left"), Some(0.0));
        let sets = [
            ("width", Shown::Number(300.0)),
            ("height", Shown::Number(200.0)),
            ("orientation", Shown::Text("portrait".into())),
        ];
        let v = after("ai.new_document", &sets);
        assert_eq!(
            [number(&v, "width"), number(&v, "height")],
            [Some(200.0), Some(300.0)]
        );
        let sets = [("x", Shown::Number(3.0)), ("y", Shown::Number(4.0))];
        let v = after("ai.move", &sets);
        assert_eq!(
            [number(&v, "distance"), number(&v, "angle")],
            [Some(5.0), Some(-53.130102)]
        );
        let sets = [
            ("distance", Shown::Number(10.0)),
            ("angle", Shown::Number(90.0)),
        ];
        let v = after("ai.move", &sets);
        assert_eq!([number(&v, "x"), number(&v, "y")], [Some(0.0), Some(-10.0)]);
    }

    /// All that is said to be missing is there, and what a dialog runs the program knows.
    #[test]
    fn the_dialogs_are_as_in_the_tables() {
        let mut commands = bae_model::CommandRegistry::new();
        bae_draw::register_commands(&mut commands).unwrap();
        let known: Vec<String> = commands.infos().map(|i| i.id.clone()).collect();
        let author = bae_model::AuthorId::new("user:me").unwrap();
        let mut stage = bae_model::Stage::new();
        let new = json!({"name": "A"});
        let made = commands.execute(&mut stage, &author, "drawing.create", new);
        made.unwrap();
        let mut resources = bae_app::Resources::new();
        resources.insert(state::SharedDraw::default());
        let id = bae_ui::PanelId::new("test");
        let mut requests = bae_ui::PanelRequests::default();
        let cx = PanelContext::new(&id, "Test", &stage, &author, &resources, &mut requests);
        let mut all = Vec::new();
        for window in tables().all() {
            if !window.runs.is_some_and(|c| COMMANDS.contains(&c)) {
                continue;
            }
            let mut values = after(window.id, &[]);
            opens(&cx, window, &mut values);
            let values = values.iter().map(|(id, v)| ((*id).to_owned(), v.json()));
            let does = runs(&cx, window.id, &values.collect()).unwrap();
            assert!(known.contains(&does.id), "{}", does.id);
            all.push((window.id, does));
        }
        assert_eq!(all.len(), COMMANDS.len());
        for (window, does) in all {
            let run = commands.execute(&mut stage, &author, &does.id, does.params);
            run.unwrap_or_else(|e| panic!("{window}: {e}"));
        }
    }
}
