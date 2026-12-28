//! Edit ▸ Preferences: what is the user's and not the document's. It is kept with the program's own
//! preferences, for this workspace alone.
// Covers in part: `ai:menu/preference`: keyboard increment, corner radius, isolating by a double click, scaling of strokes and tiles; not compared with Illustrator in a window yet
// Covers in part: `ai:menu/selectPref`: tolerance, Snap to Point, and the rubber band of the two tools
// Covers in part: `ai:menu/keyboardPref`: how many recent fonts there are
// Covers in part: `ai:menu/unitundoPref`: the general ones, of the document that is open
// Covers in part: `ai:menu/guidegridPref`: colors, distance and parts; no dots, always before the artwork
// Covers in part: `ai:menu/snapPref`: alignment, labels and the tolerance; no construction guides

use std::sync::Arc;

use bae_draw::query;
use bae_prefs::PrefsStore;
use bae_ui::{Invocation, PanelContext};
use bae_ui_panels::table::{Value as Shown, Values, Window};
use egui::Color32;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value as Json, json};

use crate::state::{self, DrawState};

pub const DIALOG: &str = "ai.preferences";
/// What OK runs.
pub const SET: &str = "prefs.set_drawing";

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Prefs {
    /// Points an arrow key moves something.
    pub nudge: f64,
    /// Of a rounded rectangle that is drawn.
    pub corner_radius: f64,
    /// Two clicks go into a group.
    pub double_click: bool,
    pub transform_tiles: bool,
    pub scale_strokes: bool,
    /// Points of the screen the pointer hits something at.
    pub tolerance: f64,
    pub recent_fonts: usize,
    pub guide_color: [u8; 3],
    pub grid_color: [u8; 3],
    /// Points between two lines of the grid, and how many parts these have.
    pub grid_every: f64,
    pub grid_parts: f64,
    /// Smart guides: lines, names of what holds, how far something goes.
    pub alignment: bool,
    pub anchor_labels: bool,
    pub measurements: bool,
    /// Points of the screen from which on something is held.
    pub snapping: f64,
    /// With the pen and the curvature tool what the next click makes is seen before it.
    pub rubber_pen: bool,
    pub rubber_curvature: bool,
    /// Window ▸ Control.
    pub control: bool,
}

impl Default for Prefs {
    fn default() -> Self {
        Self {
            nudge: 1.0,
            corner_radius: 12.0,
            double_click: true,
            transform_tiles: true,
            scale_strokes: false,
            tolerance: 3.0,
            recent_fonts: 10,
            guide_color: [74, 255, 255],
            grid_color: [0xa0; 3],
            grid_every: 72.0,
            grid_parts: 8.0,
            alignment: true,
            anchor_labels: true,
            measurements: true,
            snapping: 4.0,
            rubber_pen: true,
            rubber_curvature: true,
            control: true,
        }
    }
}

impl Prefs {
    /// What a drag that transforms something does beside that.
    pub fn with(&self, mut does: Json) -> Json {
        if self.scale_strokes && does.get("scale").is_some() {
            does["strokes"] = true.into();
        }
        if !self.transform_tiles {
            does["patterns"] = false.into();
        }
        does
    }

    pub fn guides(&self) -> Color32 {
        let [r, g, b] = self.guide_color;
        Color32::from_rgb(r, g, b)
    }

    /// Those kept with the program's.
    fn read(store: &PrefsStore) -> Self {
        let kept = store.current().of_craft(crate::WORKSPACE).cloned();
        let kept = kept.map(|kept| serde_json::from_value(Json::Object(kept)));
        kept.and_then(Result::ok).unwrap_or_default()
    }

    fn keep(&self, store: &PrefsStore) {
        let Ok(Json::Object(all)) = serde_json::to_value(self) else {
            return;
        };
        let mut prefs = (*store.current()).clone();
        prefs.set_of_craft(crate::WORKSPACE, all);
        if let Err(e) = store.set(prefs) {
            tracing::warn!("the preferences are not kept: {e}");
        }
    }
}

/// The program starts.
pub fn begin(store: Option<&Arc<PrefsStore>>, state: &mut DrawState) {
    if let Some(store) = store {
        state.prefs = Prefs::read(store);
    }
}

/// The controls of the dialog somebody does something with.
const DONE: &[&str] = &[
    "page",
    "nudge",
    "corner_radius",
    "double_click",
    "transform_tiles",
    "scale_strokes",
    "tolerance",
    "snap_point",
    "rubber_pen",
    "rubber_curvature",
    "recent_fonts",
    "general",
    "guide_color",
    "grid_color",
    "grid_every",
    "grid_parts",
    "alignment",
    "anchor_labels",
    "measurements",
    "snapping",
    "reset_preferences",
];

pub fn is_missing(window: &str, control: &str) -> bool {
    window == DIALOG && !DONE.contains(&control)
}

/// The lines of Edit ▸ Preferences, in the order of the dialog's pages.
const PAGES: &[&str] = &[
    "draw.pref_general",
    "draw.pref_selection",
    "draw.pref_type",
    "draw.pref_units",
    "draw.pref_guides",
    "draw.pref_smart_guides",
    "draw.pref_slices",
    "draw.pref_hyphenation",
    "draw.pref_plugins",
    "draw.pref_interface",
    "draw.pref_performance",
    "draw.pref_files",
    "draw.pref_clipboard",
    "draw.pref_black",
    "draw.pref_devices",
    "draw.pref_touch",
];

/// Which page a line of the menu opens. `None`: it is another line.
pub fn page_of(line: &str) -> Option<usize> {
    PAGES.iter().position(|page| *page == line)
}

fn color([r, g, b]: [u8; 3]) -> Shown {
    let part = |v: u8| f64::from(v) / 255.0;
    Shown::Color([part(r), part(g), part(b), 1.0])
}

fn show(prefs: &Prefs, values: &mut Values) {
    let number = Shown::Number;
    for (id, value) in [
        ("nudge", number(prefs.nudge)),
        ("corner_radius", number(prefs.corner_radius)),
        ("double_click", Shown::On(prefs.double_click)),
        ("transform_tiles", Shown::On(prefs.transform_tiles)),
        ("scale_strokes", Shown::On(prefs.scale_strokes)),
        ("tolerance", number(prefs.tolerance)),
        ("recent_fonts", number(prefs.recent_fonts as f64)),
        ("guide_color", color(prefs.guide_color)),
        ("grid_color", color(prefs.grid_color)),
        ("grid_every", number(prefs.grid_every)),
        ("grid_parts", number(prefs.grid_parts)),
        ("alignment", Shown::On(prefs.alignment)),
        ("anchor_labels", Shown::On(prefs.anchor_labels)),
        ("measurements", Shown::On(prefs.measurements)),
        ("snapping", number(prefs.snapping)),
        ("rubber_pen", Shown::On(prefs.rubber_pen)),
        ("rubber_curvature", Shown::On(prefs.rubber_curvature)),
    ] {
        values.insert(id, value);
    }
}

pub fn opens(cx: &PanelContext<'_>, window: &Window, values: &mut Values) {
    if window.id != DIALOG {
        return;
    }
    let shared = state::of(cx.resources);
    let mut state = shared.lock();
    show(&state.prefs, values);
    values.insert("snap_point", Shown::On(state.guides.points));
    // (Each time it opens it is another begin, also of the same page.)
    let (page, times) = state.page;
    state.page = (page, times + 1);
    let begin = page + times * bae_ui_panels::table::PAGES;
    values.insert("page", Shown::Number(begin as f64));
    match state.drawing(cx.stage) {
        Some(drawing) => {
            let units = query::units(cx.stage, &drawing);
            values.insert("general", Shown::Text(units));
        }
        None => _ = values.remove("general"),
    }
}

/// The button that has all of them be as in the beginning, on OK.
pub fn press(button: &str, values: &mut Values) {
    if button == "reset_preferences" {
        show(&Prefs::default(), values);
        values.insert("snap_point", Shown::On(true));
    }
}

pub fn takes(button: &str) -> bool {
    button == "reset_preferences"
}

/// [`SET`].
pub fn set(cx: &mut PanelContext<'_>, values: &Json) {
    let shared = state::of(cx.resources);
    let mut state = shared.lock();
    let number = |id: &str| values.get(id).and_then(Json::as_f64);
    let on = |id: &str, or: bool| values.get(id).and_then(Json::as_bool).unwrap_or(or);
    let was = state.prefs.clone();
    let color = |id: &str, or: [u8; 3]| -> [u8; 3] {
        let all: Option<Vec<f64>> = values
            .get(id)
            .and_then(|v| serde_json::from_value(v.clone()).ok());
        match all.as_deref() {
            Some([r, g, b, ..]) => [r, g, b].map(|v| (v * 255.0).round() as u8),
            _ => or,
        }
    };
    state.prefs = Prefs {
        nudge: number("nudge").unwrap_or(was.nudge),
        corner_radius: number("corner_radius").unwrap_or(was.corner_radius),
        double_click: on("double_click", was.double_click),
        transform_tiles: on("transform_tiles", was.transform_tiles),
        scale_strokes: on("scale_strokes", was.scale_strokes),
        tolerance: number("tolerance").unwrap_or(was.tolerance).max(1.0),
        recent_fonts: number("recent_fonts").map_or(was.recent_fonts, |v| v.max(0.0) as usize),
        guide_color: color("guide_color", was.guide_color),
        grid_color: color("grid_color", was.grid_color),
        grid_every: number("grid_every").unwrap_or(was.grid_every).max(0.01),
        grid_parts: number("grid_parts").unwrap_or(was.grid_parts).max(1.0),
        alignment: on("alignment", was.alignment),
        anchor_labels: on("anchor_labels", was.anchor_labels),
        measurements: on("measurements", was.measurements),
        snapping: number("snapping").unwrap_or(was.snapping),
        rubber_pen: on("rubber_pen", was.rubber_pen),
        rubber_curvature: on("rubber_curvature", was.rubber_curvature),
        control: was.control,
    };
    state.guides.points = on("snap_point", state.guides.points);
    let recent = state.prefs.recent_fonts;
    state.recent_fonts.truncate(recent);
    if state.prefs != was
        && let Some(store) = cx.resources.get::<Arc<PrefsStore>>()
    {
        state.prefs.keep(store);
    }
    let units = values.get("general").and_then(Json::as_str);
    if let (Some(units), Some(drawing)) = (units, state.drawing(cx.stage))
        && units != query::units(cx.stage, &drawing)
    {
        let params = json!({"drawing": drawing, "units": units});
        cx.invoke_with("drawing.update", params);
    }
}

/// Window ▸ Control: the line is there, or not.
pub fn turn_control(cx: &PanelContext<'_>) {
    let shared = state::of(cx.resources);
    let mut state = shared.lock();
    state.prefs.control = !state.prefs.control;
    if let Some(store) = cx.resources.get::<Arc<PrefsStore>>() {
        state.prefs.keep(store);
    }
}

/// OK does nothing to the document but its units.
pub fn runs(values: Map<String, Json>) -> Option<Invocation> {
    Some(Invocation::with_params(SET, Json::Object(values)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::Desk;

    #[test]
    fn preferences_are_kept() {
        let mut desk = Desk::new(Vec::new());
        let store = Arc::new(PrefsStore::new(Default::default()));
        desk.resources.insert(store.clone());
        let values = json!({
            "nudge": 5, "double_click": false, "guide_color": [1.0, 0.0, 0.0, 1.0],
            "grid_every": 10, "snap_point": false, "general": "mm",
        });
        desk.go(|cx| set(cx, &values));
        let now = desk.state.lock().prefs.clone();
        let is = (now.nudge, now.double_click, now.guide_color, now.grid_every);
        assert_eq!(is, (5.0, false, [255, 0, 0], 10.0));
        assert_eq!(now.corner_radius, 12.0);
        assert!(!desk.state.lock().guides.points);
        assert_eq!(query::units(&desk.stage, &desk.drawing), "mm");
        // Another start of the program has them.
        let mut other = DrawState::default();
        begin(Some(&store), &mut other);
        assert_eq!(other.prefs, now);
        let does = now.with(json!({"scale": [50, 50]}));
        assert_eq!(does, json!({"scale": [50, 50]}));
    }

    #[test]
    fn every_line_of_the_menu_has_its_page() {
        let tables = crate::windows::tables();
        let dialog = tables.get(DIALOG).unwrap();
        let pages = dialog.parts.iter().find(|p| p.id == "page").unwrap();
        assert_eq!(pages.parts.len(), PAGES.len());
        for id in DONE {
            let known = *id == "page" || tables_have(&dialog.parts, id);
            assert!(known, "{id}");
        }
    }

    fn tables_have(parts: &[bae_ui_panels::table::Part], id: &str) -> bool {
        parts
            .iter()
            .any(|p| p.id == id || tables_have(&p.parts, id))
    }
}
