//! The eyedropper: what is selected gets the look of what is clicked; with Alt what is clicked gets
//! that of what is selected.
// Covers in part: `ai:tool/Adobe Eyedropper Tool`: the first fill and stroke, opacity and blending; no pixels of pictures, no styles of text, its options are missing, not compared with Illustrator in a window yet

use std::collections::{BTreeMap, BTreeSet};

use bae_draw::pick;
use bae_draw::units::Units;
use bae_model::{PrimPath, Stage, Value};
use bae_ui::PanelContext;
use bae_ui_panels::view::Screen;
use egui::{CursorIcon, Ui};
use serde_json::json;

use super::select::REACH;
use crate::state::DrawState;

const REST: [&str; 2] = ["transform:opacity", "blend_mode"];

fn is_paint(attr: &str) -> bool {
    attr.starts_with("fill:") || attr.starts_with("stroke:")
}

/// What an object is painted with, as far as it is not the default.
fn look(stage: &Stage, art: &PrimPath) -> BTreeMap<String, Value> {
    let Some(view) = stage.prim(art) else {
        return BTreeMap::new();
    };
    let names = view.attr_names().into_iter();
    let names = names.filter(|n| is_paint(n) || REST.contains(n));
    let values = names.filter_map(|n| Some((n.to_owned(), view.value(n)?.clone())));
    values.collect()
}

/// One frame of the pointer over the canvas.
pub fn pointer(
    ui: &Ui,
    cx: &mut PanelContext<'_>,
    response: &egui::Response,
    screen: Screen,
    units: &Units,
    state: &mut DrawState,
) {
    if response.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::Crosshair);
    }
    let (at, gives) = ui.input(|i| (i.pointer.interact_pos(), i.modifiers.alt));
    let Some(at) = at.filter(|_| response.clicked()) else {
        return;
    };
    let at = screen.point_at(at);
    let Some(hit) = pick::leaf(units, cx.stage, at, REACH / screen.zoom) else {
        return;
    };
    let selection = state.selection(cx.stage);
    let (look, objects) = match gives {
        true => {
            let own = selection.first().map(|s| look(cx.stage, s));
            (own.unwrap_or_else(|| state.paint.clone()), vec![hit])
        }
        false => {
            let look = look(cx.stage, &hit);
            let paint = look.iter().filter(|(attr, _)| is_paint(attr));
            state.paint = paint.map(|(a, v)| (a.clone(), v.clone())).collect();
            (look, selection)
        }
    };
    if objects.is_empty() {
        return;
    }
    // What they have and it has not goes back to the default.
    let had = objects.iter().flat_map(|o| self::look(cx.stage, o));
    let gone = had.map(|(attr, _)| attr);
    let gone = gone.filter(|a| !look.contains_key(a));
    let gone: BTreeSet<String> = gone.collect();
    let params = json!({"objects": objects, "set": look, "clear": gone});
    cx.invoke_with("art.set_look", params);
}
