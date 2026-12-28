//! What the tools are set to: the dialogs that two clicks on them in the toolbar open.

use std::collections::BTreeMap;

use bae_ui::theme::color;
use bae_ui::{Accessible as _, Invocation, PanelContext};
use bae_ui_panels::table::{Part, Value as Shown, Values, Window};
use egui::{Sense, Ui, WidgetType, pos2, vec2};
use serde_json::{Map, Value as Json};

use crate::state::{self, DrawState};

/// What OK in them does.
pub const RUN: &str = "tool.set";

pub const PENCIL: &str = "ai.tool.pencil";
pub const PAINTBRUSH: &str = "ai.tool.paintbrush";
pub const SMOOTH: &str = "ai.tool.smooth";
pub const ERASER: &str = "ai.tool.eraser";
pub const BLOB_BRUSH: &str = "ai.tool.blob_brush";

/// By the dialog, then by its control. What nobody set is as in the table.
#[derive(Clone, Debug, Default)]
pub struct ToolOptions(BTreeMap<String, Map<String, Json>>);

/// The tools that push outlines about: how large their brush is they have in common, whichever
/// dialog says it.
const PUSHING: [&str; 7] = [
    "ai.tool.warp",
    "ai.tool.twirl",
    "ai.tool.pucker",
    "ai.tool.bloat",
    "ai.tool.scallop",
    "ai.tool.crystallize",
    "ai.tool.wrinkle",
];

/// Where an option is kept.
fn home<'w>(window: &'w str, id: &str) -> &'w str {
    let shared = ["width", "height", "angle", "intensity", "show_size"].contains(&id);
    match shared && PUSHING.contains(&window) {
        true => PUSHING[0],
        false => window,
    }
}

impl ToolOptions {
    pub fn number(&self, window: &str, id: &str, usual: f64) -> f64 {
        let known = self.get(window, id).and_then(|v| v.as_f64());
        known.unwrap_or(usual)
    }

    pub fn is_on(&self, window: &str, id: &str, usual: bool) -> bool {
        let known = self.get(window, id).and_then(|v| v.as_bool());
        known.unwrap_or(usual)
    }

    pub fn get(&self, window: &str, id: &str) -> Option<Json> {
        self.0.get(home(window, id))?.get(id).cloned()
    }

    pub fn set(&mut self, window: &str, id: &str, value: Json) {
        let window = home(window, id).to_owned();
        let all = self.0.entry(window).or_default();
        all.insert(id.to_owned(), value);
    }
}

/// Points of the screen a line may be beside what was drawn, at the five places of Fidelity, from
/// Accurate to Smooth.
const FIDELITY: [f64; 5] = [0.5, 1.0, 2.0, 5.0, 12.0];
/// It is in the middle at first.
const MIDDLE: f64 = 2.0;

pub fn fidelity(state: &DrawState, window: &str) -> f64 {
    let at = state.tool_options.number(window, "fidelity", MIDDLE);
    FIDELITY[(at.round() as usize).min(4)]
}

/// Those nobody does anything with yet.
pub fn is_missing(window: &Window, control: &str) -> bool {
    let missing: &[&str] = match window.id {
        PENCIL => &["alt_smooth", "edit", "edit_within", "live", "live_curve"],
        PAINTBRUSH => &["edit", "edit_within"],
        SMOOTH => &[],
        "ai.tool.warp" | "ai.tool.twirl" | "ai.tool.pucker" | "ai.tool.bloat" => &["pressure"],
        "ai.tool.scallop" | "ai.tool.crystallize" | "ai.tool.wrinkle" => {
            &["pressure", "anchors", "handles_in", "handles_out"]
        }
        ERASER | BLOB_BRUSH => &[
            "angle_by",
            "angle_variation",
            "roundness_by",
            "roundness_variation",
            "size_by",
            "size_variation",
        ],
        "ai.tool.live_paint" => &[
            "strokes",
            "cursor_swatches",
            "highlight_color",
            "color",
            "tips",
        ],
        _ => return window.runs == Some(RUN),
    };
    missing.contains(&control)
}

/// They show what the tool is set to, by its dialog or by a key.
pub fn opens(cx: &PanelContext<'_>, window: &Window, values: &mut Values) {
    if window.runs != Some(RUN) {
        return;
    }
    if [PENCIL, PAINTBRUSH, SMOOTH, BLOB_BRUSH].contains(&window.id) {
        values.insert("fidelity", Shown::Number(MIDDLE));
    }
    let state = state::of(cx.resources);
    let state = state.lock();
    window.each(
        &mut |part| match state.tool_options.get(window.id, part.id) {
            Some(Json::Bool(on)) => _ = values.insert(part.id, Shown::On(on)),
            Some(Json::Number(n)) => {
                values.extend(n.as_f64().map(|n| (part.id, Shown::Number(n))));
            }
            _ => {}
        },
    );
}

pub fn runs(window: &str, mut values: Map<String, Json>) -> Option<Invocation> {
    values.insert("window".into(), window.into());
    Some(Invocation::with_params(RUN, Json::Object(values)))
}

/// Whether it was [`RUN`].
pub fn act(id: &str, params: &Json, cx: &PanelContext<'_>) -> bool {
    if id != RUN {
        return false;
    }
    let state = state::of(cx.resources);
    let mut state = state.lock();
    if let (Some(window), Some(all)) = (params["window"].as_str(), params.as_object()) {
        for (id, value) in all.iter().filter(|(id, _)| *id != "window") {
            state.tool_options.set(window, id, value.clone());
        }
    }
    true
}

/// The slider of Fidelity, with five places.
pub fn own(ui: &mut Ui, part: &Part, values: &mut Values) -> bool {
    if part.id != "fidelity" {
        return false;
    }
    let at = match values.get("fidelity") {
        Some(Shown::Number(at)) => *at,
        _ => MIDDLE,
    };
    let size = vec2(ui.available_width().min(170.0), 20.0);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click_and_drag());
    let name = format!("{} {}", part.name.get(), at + 1.0);
    let response = response.labeled(WidgetType::Slider, &name);
    let (from, to) = (rect.left() + 8.0, rect.right() - 8.0);
    let place = |i: f32| pos2(from + (to - from) * i / 4.0, rect.center().y);
    let mut now = at as f32;
    if let Some(p) = response.interact_pointer_pos() {
        now = ((p.x - from) / (to - from) * 4.0).round().clamp(0.0, 4.0);
        values.insert("fidelity", Shown::Number(now.into()));
    }
    let p = ui.painter();
    p.hline(
        from..=to,
        rect.center().y,
        egui::Stroke::new(2.0, color::FIELD),
    );
    for i in 0..5 {
        p.circle_filled(place(i as f32), 2.0, color::TEXT_DIM);
    }
    p.circle_filled(place(now), 5.5, color::TEXT);
    true
}

pub const ZH: &[(&str, &str)] = &[
    ("Select a path first", "先选中一条路径"),
    ("Erase", "擦除"),
    ("Knife", "美工刀"),
    ("Erase Path", "擦除路径"),
    ("Smooth Path", "平滑路径"),
    ("Type on a Path", "路径文字"),
    ("Click on a path", "点在一条路径上"),
];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::Desk;
    use crate::windows::tables;

    /// What is set in the dialog is what the tool does, and the dialog shows it again.
    #[test]
    fn a_tool_is_as_its_dialog_says() {
        let mut desk = Desk::new(Vec::new());
        assert_eq!(fidelity(&desk.state.lock(), PENCIL), 2.0);
        for id in [PENCIL, PAINTBRUSH, SMOOTH, ERASER] {
            let window = tables().get(id).unwrap();
            assert!(!is_missing(window, "ok"), "{id}");
            let mut none = Vec::new();
            window.each(&mut |part| none.push(part.id));
            assert!(none.iter().any(|part| !is_missing(window, part)));
        }
        let blob = tables().get("ai.tool.blob_brush").unwrap();
        assert!(is_missing(blob, "ok"));
        let mut values = Map::new();
        values.insert("size".into(), 24.0.into());
        values.insert("fidelity".into(), 4.0.into());
        let does = runs(ERASER, values).unwrap();
        desk.go(|cx| assert!(act(&does.id, &does.params, cx)));
        let mut shown = Values::new();
        let window = tables().get(ERASER).unwrap();
        desk.go(|cx| opens(cx, window, &mut shown));
        assert_eq!(shown.get("size"), Some(&Shown::Number(24.0)));
        assert_eq!(
            desk.state.lock().tool_options.number(ERASER, "size", 10.0),
            24.0
        );
        assert_eq!(fidelity(&desk.state.lock(), ERASER), 12.0);
    }
}
