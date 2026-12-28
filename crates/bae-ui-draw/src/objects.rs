//! What the Edit, Object and Select menus do with the selected objects.

use std::collections::BTreeMap;

use bae_app::Resources;
use bae_draw::commands::new_name;
use bae_draw::{pick, place, query};
use bae_model::{PrimPath, PrimType, Stage, Value};
use bae_ui::PanelContext;
use serde_json::{Value as Json, json};

use crate::i18n::tr;
use crate::same;
use crate::selected::ALIGN;
use crate::state;
use crate::tools::Tool;

pub struct Item {
    /// A line of the menus (`windows/menus.txt`), which has its name and key.
    pub id: &'static str,
    /// Without a selection it is grey.
    pub needs: bool,
}

const fn item(id: &'static str, needs: bool) -> Item {
    Item { id, needs }
}

pub const ITEMS: &[Item] = &[
    // Covers in part: `ai:menu/clear`: not compared in a window yet
    item("draw.clear", true),
    // Covers in part: `ai:menu/sendToFront`: undo has another name
    item("draw.to_front", true),
    // Covers in part: `ai:menu/sendForward`: undo has another name
    item("draw.forward", true),
    // Covers in part: `ai:menu/sendBackward`: undo has another name
    item("draw.backward", true),
    // Covers in part: `ai:menu/sendToBack`: undo has another name
    item("draw.to_back", true),
    // Covers in part: `ai:menu/group`: undo has another name
    item("draw.group", true),
    // Covers in part: `ai:menu/ungroup`: undo has another name
    item("draw.ungroup", true),
    // Covers in part: `ai:menu/Horizontal Align Left`, `ai:menu/Horizontal Align Center`, `ai:menu/Horizontal Align Right`: not compared in a window yet
    item("draw.align_left", true),
    item("draw.align_center", true),
    item("draw.align_right", true),
    // Covers in part: `ai:menu/Vertical Align Top`, `ai:menu/Vertical Align Center`, `ai:menu/Vertical Align Bottom`: not compared in a window yet
    item("draw.align_top", true),
    item("draw.align_middle", true),
    item("draw.align_bottom", true),
    // Covers in part: `ai:menu/Horizontal Distribute Left`, `ai:menu/Horizontal Distribute Center`, `ai:menu/Horizontal Distribute Right`: not compared in a window yet
    item("draw.dist_left", true),
    item("draw.dist_center", true),
    item("draw.dist_right", true),
    // Covers in part: `ai:menu/Vertical Distribute Top`, `ai:menu/Vertical Distribute Center`, `ai:menu/Vertical Distribute Bottom`: not compared in a window yet
    item("draw.dist_top", true),
    item("draw.dist_middle", true),
    item("draw.dist_bottom", true),
    // Covers in part: `ai:menu/lock`: not compared in a window yet
    item("draw.lock", true),
    // Covers in part: `ai:menu/unlockAll`: not compared in a window yet
    item("draw.unlock_all", false),
    // Covers in part: `ai:menu/hide`: not compared in a window yet
    item("draw.hide", true),
    // Covers in part: `ai:menu/showAll`: not compared in a window yet
    item("draw.show_all", false),
    // Covers in part: `ai:menu/makeMask`: undo has another name
    item("draw.make_mask", true),
    // Covers in part: `ai:menu/releaseMask`: undo has another name
    item("draw.release_mask", true),
    // Covers in part: `ai:menu/join`: not of texts, not compared in a window yet
    item("draw.join", true),
    // Covers in part: `ai:menu/Reverse Path Direction`: not compared in a window yet
    item("draw.reverse_path", true),
    // Covers in part: `ai:menu/Add Anchor Points2`: not compared in a window yet
    item("draw.add_anchors", true),
    // Covers in part: `ai:menu/Remove Anchor Points menu`: not compared in a window yet
    item("draw.remove_anchors", true),
    // Covers in part: `ai:menu/Knife Tool2`: not of texts and pictures, not compared in a window yet
    item("draw.divide_below", true),
    item("draw.isolate", true),
    // Covers in part: `ai:menu/Adobe Make Pattern`: the piece is as large as the objects, not compared in a window yet
    item("draw.pattern_make", true),
    // Covers in part: `ai:menu/Adobe Edit Pattern`: not compared in a window yet
    item("draw.pattern_edit", false),
    // Covers in part: `ai:menu/OffsetPath v22`: not of texts, not compared in a window yet
    item("draw.outline_stroke", true),
    // Covers in part: `ai:menu/expandStyle`: shadows, glows, feathers and blurs stay effects, not of brushes, not compared in a window yet
    item("draw.expand_look", true),
    // Covers in part: `ai:menu/Convert to Shape`: not of rounded rectangles, stars and pies, not compared in a window yet
    item("draw.to_shape", true),
    // Covers in part: `ai:menu/Expand Shape`: not compared in a window yet
    item("draw.expand_shape", true),
    // Covers in part: `ai:menu/AI Reset Bounding Box`: not of texts, pictures and symbols, not compared in a window yet
    item("draw.reset_box", true),
    // Covers in part: `ai:menu/TrimMark v25`: how long and thick the marks are is not measured yet
    item("draw.trim_marks", true),
    // Covers in part: `ai:menu/Make and Expand Image Tracing`: as the panel begins
    item("draw.trace_make_expand", true),
    // Covers in part: `ai:menu/compoundPath`: not compared in a window yet
    item("draw.compound_make", true),
    // Covers in part: `ai:menu/noCompoundPath`: not compared in a window yet
    item("draw.compound_release", true),
    // (What of these is not as in Illustrator yet: `blends.rs`.)
    item("draw.blend_make", true),
    item("draw.blend_release", true),
    item("draw.blend_expand", true),
    item("draw.blend_spine", true),
    item("draw.blend_reverse_spine", true),
    item("draw.blend_reverse_order", true),
    // (And of these: `repeats.rs`, `envelopes.rs`.)
    item("draw.live_paint_make", true),
    item("draw.live_paint_merge", true),
    item("draw.live_paint_release", true),
    item("draw.live_paint_expand", true),
    item("draw.envelope_top", true),
    item("draw.envelope_release", true),
    item("draw.envelope_expand", true),
    item("draw.repeat_radial", true),
    item("draw.repeat_grid", true),
    item("draw.repeat_mirror", true),
    item("draw.repeat_release", true),
    // Covers in part: `ai:menu/selectall`: not compared in a window yet
    item("draw.select_all", false),
    // Covers in part: `ai:menu/deselectall`: not compared in a window yet
    item("draw.deselect", true),
    // Covers in part: `ai:menu/Inverse menu item`: not compared in a window yet
    item("draw.inverse", false),
    // Covers in part: `ai:menu/Find Fill Color menu item`: not of the letters of a text apart
    item("draw.same_fill", true),
    // Covers in part: `ai:menu/Find Stroke Color menu item`: not of the letters of a text apart
    item("draw.same_stroke", true),
    // Covers in part: `ai:menu/Find Stroke Weight menu item`: not compared in a window yet
    item("draw.same_weight", true),
    // Covers in part: `ai:menu/Find Fill & Stroke menu item`: not of the letters of a text apart
    item("draw.same_paint", true),
    // Covers in part: `ai:menu/Find Opacity menu item`: not compared in a window yet
    item("draw.same_opacity", true),
    // Covers in part: `ai:menu/Find Blending Mode menu item`: not compared in a window yet
    item("draw.same_blend", true),
    // Covers in part: `ai:menu/Find Appearance menu item`: not compared in a window yet
    item("draw.same_look", true),
    // Covers in part: `ai:menu/Find Text Font Family menu item`, `ai:menu/Find Text Font Family Style menu item`, `ai:menu/Find Text Font Family Style Size menu item`: not compared in a window yet
    item("draw.same_font", true),
    item("draw.same_font_style", true),
    item("draw.same_font_all", true),
    // Covers in part: `ai:menu/Find Text Font Size menu item`, `ai:menu/Find Text Fill Color menu item`, `ai:menu/Find Text Stroke Color menu item`, `ai:menu/Find Text Fill Stroke Color menu item`: a path that is selected does not count for the colors, not compared in a window yet
    item("draw.same_font_size", true),
    item("draw.same_text_fill", true),
    item("draw.same_text_stroke", true),
    item("draw.same_text_paint", true),
    // Covers in part: `ai:menu/Find Symbol Instance menu item`: not compared in a window yet
    item("draw.same_symbol", true),
    // Covers in part: `ai:menu/Find Style menu item`, `ai:menu/Find Live Shape menu item`: of a shape its kind counts and nothing else, not compared in a window yet
    item("draw.same_style", true),
    item("draw.same_shape", true),
    // Covers in part: `ai:menu/Brush Strokes menu item`, `ai:menu/Bristle Brush Strokes menu item`: not compared in a window yet
    item("draw.select_brush", false),
    item("draw.select_bristle", false),
    // Covers in part: `ai:menu/editMask`: selects what is in the group, the clipping path has no line of its own; not compared in a window yet
    item("draw.edit_mask", true),
    // Covers in part: `ai:menu/Make Pixel Perfect`: straight edges and boxes only, of what is not turned; not compared in a window yet
    item("draw.pixel_perfect", true),
    // Covers in part: `ai:menu/closeAll`: the documents stay in the project, nothing is asked
    item("draw.close_all", false),
    // Covers in part: `ai:menu/Selection Hat 8`: not compared in a window yet
    item("draw.next_above", true),
    // Covers in part: `ai:menu/Selection Hat 9`: not compared in a window yet
    item("draw.next_below", true),
    // Covers in part: `ai:menu/selectallinartboard`: not compared in a window yet
    item("draw.select_artboard", false),
    // Covers in part: `ai:menu/Selection Hat 3`: not compared in a window yet
    item("draw.select_layer", true),
    // Covers in part: `ai:menu/Clipping Masks menu item`: not compared in a window yet
    item("draw.select_masks", false),
    // Covers in part: `ai:menu/Stray Points menu item`: not compared in a window yet
    item("draw.select_stray", false),
    // Covers in part: `ai:menu/Text Objects menu item`: not compared in a window yet
    item("draw.select_text", false),
    // Covers in part: `ai:menu/Point Text Objects menu item`: not compared in a window yet
    item("draw.select_point_text", false),
    // Covers in part: `ai:menu/Area Text Objects menu item`: not compared in a window yet
    item("draw.select_area_text", false),
    // Covers in part: `ai:menu/Find Reselect menu item`: not compared in a window yet
    item("draw.reselect", false),
];

/// The family of the font with this name; the name where that is not known.
fn family(font: &str) -> String {
    let known = bae_ui_panels::fonts::catalog().and_then(|catalog| {
        let (at, _) = catalog.lookup(font)?;
        Some(catalog.families[at].name.clone())
    });
    known.unwrap_or_else(|| font.to_owned())
}

/// All that this module and [`edits`](crate::edits) do.
pub fn all_items() -> impl Iterator<Item = &'static Item> {
    ITEMS.iter().chain(crate::edits::ITEMS)
}

/// The pattern of the swatch that is selected, or that something selected is painted with.
pub fn pattern(stage: &Stage, swatches: &[PrimPath], selection: &[PrimPath]) -> Option<PrimPath> {
    let of = |path: &PrimPath, attrs: &[&str]| {
        let view = stage.prim(path)?;
        let mut all = attrs.iter().filter_map(|a| view.value(a)?.as_prim_ref());
        all.next().cloned()
    };
    let own = ["fill:pattern", "stroke:pattern"];
    let of_art = selection.iter().find_map(|art| of(art, &own));
    let of_swatch = || swatches.iter().find_map(|s| of(s, &["pattern"]));
    of_art.or_else(of_swatch).filter(|p| stage.has_prim(p))
}

/// `art.average`'s `points`: some anchors, by the paths they are of.
pub fn points(anchors: &[(PrimPath, usize, usize)]) -> Json {
    let mut of: BTreeMap<&PrimPath, Vec<[usize; 2]>> = BTreeMap::new();
    for (path, contour, anchor) in anchors {
        of.entry(path).or_default().push([*contour, *anchor]);
    }
    let one = |(path, anchors)| json!({"path": path, "anchors": anchors});
    of.into_iter().map(one).collect()
}

/// `art.join`'s `ends`, if two ends of open paths are all that is selected.
fn ends(stage: &Stage, anchors: &[(PrimPath, usize, usize)]) -> Option<Json> {
    let [_, _] = anchors else { return None };
    let end = |(path, contour, anchor): &(PrimPath, usize, usize)| {
        let outline = bae_draw::shape::outline(&stage.prim(path)?)?;
        let [one] = outline.contours.as_slice() else {
            return None;
        };
        let last = one.anchors.len().checked_sub(1)?;
        let is_end = !one.closed && *contour == 0 && (*anchor == 0 || *anchor == last);
        is_end.then(|| json!([path, *anchor == last]))
    };
    anchors.iter().map(end).collect()
}

pub fn has_selection(stage: &Stage, resources: &Resources) -> bool {
    !state::of(resources).lock().selection(stage).is_empty()
}

/// `false`: it is none of [`ITEMS`].
pub fn act(id: &str, cx: &mut PanelContext<'_>) -> bool {
    if !ITEMS.iter().any(|i| i.id == id) {
        return false;
    }
    let shared = state::of(cx.resources);
    let mut state = shared.lock();
    let Some(drawing) = state.drawing(cx.stage) else {
        return true;
    };
    // (What is worked on alone is all there is.)
    let within = state.within(cx.stage).unwrap_or_else(|| drawing.clone());
    let selection = state.selection(cx.stage);
    let stage = cx.stage;
    // (Reselect: the last of these again.)
    let id = match (id, state.last_choice) {
        ("draw.reselect", Some(last)) => last,
        _ => id,
    };
    let of_kind = id.starts_with("draw.select_") && id != "draw.select_all";
    if of_kind || id.starts_with("draw.same_") {
        state.last_choice = ITEMS.iter().map(|i| i.id).find(|i| *i == id);
    }
    let mut run = |command: &str, params| cx.invoke_with(command, params);
    let to = |to: &str| json!({"objects": selection, "to": to});
    match id {
        "draw.close_all" => {
            for open in state.tabs().to_vec() {
                state.close(open);
            }
        }
        "draw.select_all" => state.select(all(stage, &within)),
        "draw.deselect" => state.select(Vec::new()),
        "draw.reselect" => {}
        "draw.next_above" | "draw.next_below" => {
            let next = same::next(&all(stage, &within), &selection, id == "draw.next_above");
            if let Some(next) = next {
                state.select(vec![next]);
            }
        }
        _ if of_kind => {
            let board = state.board(stage);
            let found = same::of_kind(stage, &within, &selection, board.as_ref(), id);
            state.select(found);
        }
        "draw.inverse" => {
            let mut rest = all(stage, &within);
            rest.retain(|o| !selection.contains(o));
            state.select(rest);
        }
        // (Those that come back are selected.)
        "draw.unlock_all" | "draw.show_all" => {
            let (attr, value) = match id {
                "draw.unlock_all" => ("locked", true),
                _ => ("visible", false),
            };
            let mut found = Vec::new();
            for layer in query::roots(stage, &within) {
                with(stage, &layer, attr, value, &mut found);
            }
            if !found.is_empty() {
                state.select(found.clone());
                run("art.update", json!({"objects": found, attr: !value}));
            }
        }
        "draw.clear" if state.tool == Tool::Artboard => {
            let board = state.board(stage);
            if board.is_some() && query::artboards(stage, &drawing).len() > 1 {
                run("artboard.delete", json!({"artboards": [board]}));
            }
        }
        "draw.clear" if state.tool == Tool::Width && state.width_at.is_some() => {
            if let Some((command, params)) = crate::canvas::width::without(stage, &mut state) {
                run(command, params);
            }
        }
        "draw.clear" if state.tool == Tool::Curvature && state.curve_at.is_some() => {
            if let Some((command, params)) = crate::canvas::curvature::without(stage, &mut state) {
                run(command, params);
            }
        }
        _ if selection.is_empty() => {}
        "draw.clear" => {
            state.select(Vec::new());
            run("art.delete", json!({ "objects": selection }));
        }
        "draw.join" => {
            let ends = ends(stage, &state.anchors).filter(|_| state.partly);
            let mut params = json!({"objects": selection});
            if let Some(ends) = ends {
                params["ends"] = ends;
            }
            run("art.join", params);
        }
        "draw.reverse_path" => run("art.reverse", json!({"objects": selection})),
        "draw.add_anchors" => run("art.add_anchors", json!({"objects": selection})),
        "draw.remove_anchors" => match state.partly {
            true => run(
                "art.remove_anchors",
                json!({"points": points(&state.anchors)}),
            ),
            // (All of its anchors: nothing is left.)
            false => {
                state.select(Vec::new());
                run("art.delete", json!({"objects": selection}));
            }
        },
        "draw.isolate" => {
            if let [one] = selection.as_slice() {
                state.go_into(stage, one);
            }
        }
        "draw.pattern_make" => {
            let name = tr("New Pattern");
            let params = json!({"drawing": drawing, "objects": selection, "name": name});
            run("pattern.create", params);
            let text = tr("The new pattern is in the Swatches panel");
            run(bae_ui::action::ids::NOTICE, json!({"text": text}));
        }
        "draw.pattern_edit" => match pattern(stage, &state.swatches, &selection) {
            Some(pattern) => {
                // (Its piece is in the middle of what is seen.)
                let size = stage.prim(&pattern);
                let size = size.and_then(|v| match v.value("tile_size") {
                    Some(Value::Vec2(size)) => Some(*size),
                    _ => None,
                });
                let size = size.unwrap_or_default();
                let middle = state.looks.get(&drawing).map_or([0.0; 2], |l| l.middle);
                let at = [0, 1].map(|k| middle[k] - size[k] / 2.0);
                state.isolate(stage, pattern, Some(at));
            }
            None => {
                let text =
                    tr("Select a pattern in the Swatches panel, or something filled with one");
                run(bae_ui::action::ids::NOTICE, json!({"text": text}));
            }
        },
        "draw.divide_below" => {
            if let [one] = selection.as_slice() {
                state.select_new_after(stage);
                run("art.divide_below", json!({"path": one}));
            }
        }
        "draw.outline_stroke" => {
            state.select_new_after(stage);
            run("art.outline_stroke", json!({"objects": selection}));
        }
        "draw.expand_look" => {
            state.select_new_after(stage);
            run("art.expand_appearance", json!({"objects": selection}));
        }
        "draw.trace_make_expand" => crate::trace::act(cx, &mut state),
        "draw.to_shape" => run("art.to_shape", json!({"objects": selection})),
        "draw.expand_shape" => run("art.expand_shape", json!({"objects": selection})),
        "draw.reset_box" => run("art.reset_box", json!({"objects": selection})),
        "draw.trim_marks" => run("art.trim_marks", json!({"objects": selection})),
        "draw.compound_make" => run("art.make_compound", json!({"objects": selection})),
        "draw.compound_release" => {
            state.select_new_after(stage);
            run("art.release_compound", json!({"objects": selection}));
        }
        "draw.edit_mask" => {
            let groups = selection.iter().filter(|o| clips(stage, o));
            let inside = groups.flat_map(|g| query::artwork(stage, g));
            let is_clip = |path: &PrimPath| {
                let view = stage.prim(path);
                view.is_some_and(|v| v.value("clips") == Some(&Value::Bool(true)))
            };
            let inside: Vec<PrimPath> = inside.filter(|path| !is_clip(path)).collect();
            if !inside.is_empty() {
                state.select(inside);
            }
        }
        "draw.pixel_perfect" => {
            let all = selection.iter().filter_map(|o| on_pixels(stage, o));
            crate::edits::as_one(cx, all.collect());
        }
        "draw.same_symbol" => state.select(same::like_symbol(stage, &within, &selection)),
        id if id.starts_with("draw.same_") => {
            let size = state.text_style.style.font_size;
            let texts = same::like_text(stage, &within, &selection, id, &family, size);
            let found = texts.unwrap_or_else(|| same::like(stage, &within, &selection, id));
            state.select(found);
        }
        _ if id.starts_with("draw.live_paint_") => {
            crate::live_paints::act(id, stage, &mut state, &selection, &mut run);
        }
        _ if id.starts_with("draw.envelope_") => {
            crate::envelopes::act(id, stage, &mut state, &selection, &mut run);
        }
        _ if id.starts_with("draw.repeat_") => {
            crate::repeats::act(id, stage, &mut state, &selection, &mut run);
        }
        _ if id.starts_with("draw.blend_") => {
            crate::blends::act(id, stage, &mut state, &selection, &mut run);
        }
        _ if let Some(how) = aligns(id) => {
            let mut params = json!({"objects": selection, "how": how});
            if selection.len() == 1 {
                params["to"] = json!(state.board(stage));
            }
            run("art.align", params);
        }
        "draw.to_front" => run("art.reorder", to("front")),
        "draw.forward" => run("art.reorder", to("forward")),
        "draw.backward" => run("art.reorder", to("backward")),
        "draw.to_back" => run("art.reorder", to("back")),
        "draw.lock" => {
            state.select(Vec::new());
            run("art.update", json!({"objects": selection, "locked": true}));
        }
        "draw.hide" => {
            state.select(Vec::new());
            run(
                "art.update",
                json!({"objects": selection, "visible": false}),
            );
        }
        "draw.group" | "draw.make_mask" => {
            let prim = new_name("group");
            let clip = id == "draw.make_mask";
            state.select_after(stage, vec![prim.clone()]);
            run(
                "art.group",
                json!({"objects": selection, "prim": prim, "clip": clip}),
            );
        }
        _ => {
            let masks = id == "draw.release_mask";
            let groups: Vec<PrimPath> = selection
                .into_iter()
                .filter(|o| is_group(stage, o) && clips(stage, o) == masks)
                .collect();
            let inside = groups.iter().flat_map(|g| query::artwork(stage, g));
            let names: Vec<String> = inside.map(|o| o.name().to_owned()).collect();
            if !groups.is_empty() {
                state.select_after(stage, names);
                run("art.ungroup", json!({ "groups": groups }));
            }
        }
    }
    true
}

/// What puts the edges of an object on whole points, with a stroke of an odd width half a one
/// beside them. `None`: it is there, or it is turned.
fn on_pixels(stage: &Stage, object: &PrimPath) -> Option<(&'static str, Json)> {
    let within = place::in_drawing(stage, &object.parent()?);
    let own = place::in_drawing(stage, object).as_coeffs();
    if own[1].abs() > 1e-9 || own[2].abs() > 1e-9 {
        return None;
    }
    let area = place::bounds(stage, object, within)?;
    let view = stage.prim(object)?;
    let width = view.value("stroke:width").and_then(Value::as_f64);
    let painted = view.value("stroke:kind").and_then(Value::as_str);
    let painted = painted.is_some_and(|kind| kind != "none");
    let odd = painted && width.unwrap_or(1.0).round() % 2.0 == 1.0;
    let half = if odd { 0.5 } else { 0.0 };
    let whole = |v: f64| (v - half).round() + half;
    let size = [area.width(), area.height()];
    let now = size.map(|v| if v < 1e-6 { v } else { v.round().max(1.0) });
    let scale = [0, 1].map(|i| {
        if size[i] < 1e-6 {
            1.0
        } else {
            now[i] / size[i]
        }
    });
    let by = [whole(area.x0) - area.x0, whole(area.y0) - area.y0];
    let there = by.iter().all(|v| v.abs() < 1e-6) && scale.iter().all(|v| (v - 1.0).abs() < 1e-9);
    (!there).then(|| {
        let does = json!({
            "objects": [object],
            "about": [area.x0, area.y0],
            "scale": scale.map(|v| v * 100.0),
            "move": by,
        });
        ("art.transform", does)
    })
}

/// What a line of Object ▸ Align or Distribute is to `art.align`.
fn aligns(id: &str) -> Option<&'static str> {
    let id = id.strip_prefix("draw.")?;
    let id = id.strip_prefix("align_").unwrap_or(id);
    let how = ALIGN.iter().find(|(button, _)| *button == id)?;
    Some(how.1)
}

/// Everything that a click could select.
fn all(stage: &Stage, drawing: &PrimPath) -> Vec<PrimPath> {
    fn add(stage: &Stage, layer: &PrimPath, out: &mut Vec<PrimPath>) {
        for art in query::artwork(stage, layer) {
            let Some(view) = stage.prim(&art) else {
                continue;
            };
            let off = view.value("locked") == Some(&Value::Bool(true))
                || view.value("visible") == Some(&Value::Bool(false));
            match view.is_a(&PrimType::ART_LAYER) {
                _ if off => {}
                true => add(stage, &art, out),
                false => out.push(pick::whole_in(stage, &art, layer)),
            }
        }
    }
    let mut out = Vec::new();
    for layer in query::roots(stage, drawing) {
        let is = |attr: &str, value: bool| {
            let view = stage.prim(&layer);
            view.is_some_and(|v| v.value(attr) == Some(&Value::Bool(value)))
        };
        if is("locked", true) || is("visible", false) {
            continue;
        }
        let view = stage.prim(&layer);
        let single = [PrimType::ART_PATH, PrimType::ART_TEXT, PrimType::ART_IMAGE];
        // (An object that is worked on alone.)
        match view.is_some_and(|v| single.iter().any(|t| v.is_a(t))) {
            true => out.push(layer),
            false => add(stage, &layer, &mut out),
        }
    }
    out
}

/// The objects (not layers) in `within` whose `attr` is `value`.
fn with(stage: &Stage, within: &PrimPath, attr: &str, value: bool, out: &mut Vec<PrimPath>) {
    for art in query::artwork(stage, within) {
        let Some(view) = stage.prim(&art) else {
            continue;
        };
        if view.value(attr) == Some(&Value::Bool(value)) && !view.is_a(&PrimType::ART_LAYER) {
            out.push(art.clone());
        }
        with(stage, &art, attr, value, out);
    }
}

pub fn is_group(stage: &Stage, art: &PrimPath) -> bool {
    let view = stage.prim(art);
    view.is_some_and(|v| {
        let live = v.value("live:kind").and_then(Value::as_str);
        v.is_a(&PrimType::ART_GROUP) && live.is_none_or(|kind| kind == "none")
    })
}

/// Whether something in the group is its clipping path.
pub fn clips(stage: &Stage, group: &PrimPath) -> bool {
    query::artwork(stage, group).iter().any(|inside| {
        let view = stage.prim(inside);
        view.is_some_and(|v| v.value("clips") == Some(&Value::Bool(true)))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{Desk, rectangle};

    #[test]
    fn a_pattern_is_made_and_worked_on_alone() {
        let red = [
            ("fill:kind", Value::Enum("color".into())),
            ("fill:color", Value::Color([1.0, 0.0, 0.0, 1.0])),
        ];
        let mut desk = Desk::new(vec![rectangle([50.0, 60.0, 40.0, 20.0], &red)]);
        let art = desk.objects.clone();
        desk.state.lock().select(art);
        assert!(desk.go(|cx| act("draw.pattern_make", cx)));
        let swatches = bae_draw::swatches::all(&desk.stage, &desk.drawing);
        assert_eq!(swatches.len(), 1);
        // Nothing says which: the object is not painted with it.
        desk.go(|cx| act("draw.pattern_edit", cx));
        assert_eq!(desk.state.lock().isolated(&desk.stage), None);
        desk.state.lock().swatches = swatches;
        desk.go(|cx| act("draw.pattern_edit", cx));
        let alone = desk.state.lock().isolated(&desk.stage).unwrap();
        let view = desk.stage.prim(&alone.path).unwrap();
        assert!(view.is_a(&PrimType::PATTERN));
        assert_eq!(alone.at, [-20.0, -10.0], "its middle is in the middle");
        // New artwork goes into it.
        let into = desk.state.lock().layer(&desk.stage);
        assert_eq!(into.as_ref(), Some(&alone.path));
    }

    /// Object ▸ Make Pixel Perfect, Clipping Mask ▸ Edit Contents and Select ▸ Same ▸ Shape.
    #[test]
    fn edges_go_on_pixels_and_groups_open() {
        let odd = [
            ("stroke:kind", Value::Enum("color".into())),
            ("stroke:width", Value::Float(1.0)),
        ];
        let mut desk = Desk::new(vec![
            rectangle([10.3, 20.6, 30.2, 40.7], &[]),
            rectangle([80.2, 20.1, 30.0, 40.0], &odd),
        ]);
        let area = |desk: &Desk, path: &PrimPath| {
            let within = place::in_drawing(&desk.stage, &path.parent().unwrap());
            let r = place::bounds(&desk.stage, path, within).unwrap();
            [r.x0, r.y0, r.x1, r.y1].map(|v| (v * 1e6).round() / 1e6)
        };
        let all = desk.objects.clone();
        desk.state.lock().select(all.clone());
        desk.go(|cx| act("draw.pixel_perfect", cx));
        assert_eq!(area(&desk, &all[0]), [10.0, 21.0, 40.0, 62.0]);
        // (Its stroke is half a point beside its outline.)
        assert_eq!(area(&desk, &all[1]), [80.5, 20.5, 110.5, 60.5]);
        desk.state.lock().select(all[..1].to_vec());
        desk.go(|cx| act("draw.same_shape", cx));
        assert_eq!(desk.state.lock().selection(&desk.stage).len(), 2);
        desk.go(|cx| act("draw.make_mask", cx));
        desk.go(|cx| act("draw.edit_mask", cx));
        let inside = desk.state.lock().selection(&desk.stage);
        assert_eq!(inside.len(), 1);
        assert!(is_group(&desk.stage, &inside[0].parent().unwrap()));
    }
}
