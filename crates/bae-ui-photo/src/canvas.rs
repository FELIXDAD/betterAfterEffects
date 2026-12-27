//! The canvas: a tab for each open document, and what is seen of it. Its picture is still to come:
//! here is only the page.

use bae_model::PrimPath;
use bae_photo::query::{self, PhotoInfo};
use bae_ui::dock::{DocumentTab, DocumentTabAction, TabInfo};
use bae_ui::i18n::tr;
use bae_ui::theme::color;
use bae_ui::{Accessible as _, Panel, PanelContext, PanelSpawn};
use bae_ui_panels::view::{self, Look, Screen, rulers};
use bae_vector::kurbo::Point;
use egui::{Color32, Pos2, Rect, Sense, Stroke, Ui, vec2};
use serde_json::json;

use crate::state::{self, SharedPhoto};

/// Of the panel's own actions.
pub mod ids {
    pub const ZOOM_IN: &str = "photo.zoom_in";
    pub const ZOOM_OUT: &str = "photo.zoom_out";
    pub const FIT: &str = "photo.fit_on_screen";
    pub const ACTUAL: &str = "photo.actual_pixels";
    pub const DOUBLE: &str = "photo.view_200";
    pub const RULERS: &str = "photo.rulers";
}

/// Around the canvas: PS-WORKSPACE-001.
const OUTSIDE: Color32 = Color32::from_rgb(0x19, 0x19, 0x19);
/// Photoshop's steps of zooming in and out, percent.
pub const STEPS: &view::Steps = &[
    0.2, 0.3, 0.4, 0.5, 0.7, 1.0, 1.5, 2.0, 3.0, 4.0, 5.0, 6.25, 8.33, 12.5, 16.67, 25.0, 33.33,
    50.0, 66.67, 100.0, 200.0, 300.0, 400.0, 500.0, 600.0, 700.0, 800.0, 1200.0, 1600.0, 3200.0,
    6400.0, 12800.0,
];
pub struct Canvas {
    state: SharedPhoto,
    area: Rect,
}

impl Canvas {
    pub fn new(spawn: &PanelSpawn<'_>) -> Self {
        let state = state::of(spawn.resources);
        if let Some(rulers) = spawn.state.and_then(|s| s.get("rulers")?.as_bool()) {
            state.lock().rulers = rulers;
        }
        Canvas {
            state,
            area: Rect::NOTHING,
        }
    }

    /// What a menu item or a key asks.
    fn act(&self, action: &str, info: &PhotoInfo) {
        let mut state = self.state.lock();
        let area = self.area;
        let middle = area.center();
        if action == ids::RULERS {
            state.rulers = !state.rulers;
            return;
        }
        let look = state.looks.entry(info.path.clone());
        let look = look.or_insert_with(|| first(info, area));
        match action {
            ids::ZOOM_IN => look.step(area, true, middle, STEPS),
            ids::ZOOM_OUT => look.step(area, false, middle, STEPS),
            ids::ACTUAL => look.zoom_to(area, 1.0, middle, STEPS),
            ids::DOUBLE => look.zoom_to(area, 2.0, middle, STEPS),
            _ => *look = Look::fit(bounds(info), area.size(), STEPS),
        }
    }

    fn page(&self, ui: &Ui, info: &PhotoInfo, screen: Screen) {
        let [x0, y0, x1, y1] = bounds(info);
        let corners = [[x0, y0], [x1, y0], [x1, y1], [x0, y1]];
        let corners = corners.map(|[x, y]| screen.place_of(Point::new(x, y)));
        let edge = Stroke::new(1.0, Color32::from_rgb(0x0a, 0x0a, 0x0a));
        let p = ui.painter().with_clip_rect(self.area);
        p.add(egui::Shape::convex_polygon(
            corners.to_vec(),
            Color32::WHITE,
            edge,
        ));
    }

    fn empty(&self, ui: &mut Ui, cx: &mut PanelContext<'_>) {
        let area = ui.available_rect_before_wrap();
        ui.painter().rect_filled(area, 0.0, color::PANEL);
        let button = Rect::from_center_size(area.center(), vec2(180.0, 28.0));
        let new = egui::Button::new(tr("New Document"));
        if ui.put(button, new).clicked() {
            cx.invoke_with("photo.create", crate::names::new_photo(cx.stage));
        }
    }
}

/// Left, top, right, bottom of the canvas, as the layers count.
fn bounds(info: &PhotoInfo) -> [f64; 4] {
    let [x, y] = info.origin.map(f64::from);
    let [w, h] = info.size.map(f64::from);
    [x, y, x + w, y + h]
}

/// All of it, but no larger than it is.
fn first(info: &PhotoInfo, area: Rect) -> Look {
    let mut look = Look::fit(bounds(info), area.size(), STEPS);
    look.zoom = look.zoom.min(1.0);
    look
}

impl Panel for Canvas {
    fn tab(&self, cx: &PanelContext<'_>) -> TabInfo {
        TabInfo {
            min_size: vec2(200.0, 120.0),
            ..TabInfo::new(tr(cx.kind_title))
        }
    }

    fn document_tabs(&self, cx: &PanelContext<'_>) -> Vec<DocumentTab> {
        let mut state = self.state.lock();
        let shown = state.photo(cx.stage);
        let active = state.active(cx.stage);
        let tabs = state.tabs(cx.stage).to_vec();
        let tab = |photo: PrimPath| {
            let info = query::photo_info(cx.stage, &photo)?;
            let zoom = state.looks.get(&photo).map_or(1.0, |l| l.zoom);
            let front = shown.as_ref() == Some(&photo);
            // “name @ 50% (Layer 1, RGB/8)”; of the Background no layer is said.
            let layer = active.as_ref().filter(|_| front);
            let layer = layer.and_then(|l| query::layer(cx.stage, l));
            let layer = layer.filter(|l| !l.background && !l.name.is_empty());
            let layer = layer.map_or(String::new(), |l| format!("{}, ", l.name));
            let mode = info.mode.token().to_uppercase();
            let percent = view::percent(zoom);
            let title = format!("{} @ {percent}% ({layer}{mode}/{})", info.name, info.depth);
            Some(DocumentTab {
                key: photo.as_str().to_owned(),
                info: TabInfo {
                    name: Some(info.name),
                    viewer: true,
                    min_size: vec2(200.0, 120.0),
                    ..TabInfo::new(title)
                },
                selected: front,
            })
        };
        tabs.into_iter().filter_map(tab).collect()
    }

    fn document_tab_action(
        &mut self,
        key: &str,
        action: DocumentTabAction,
        _cx: &mut PanelContext<'_>,
    ) {
        let Ok(photo) = PrimPath::new(key) else {
            return;
        };
        let mut state = self.state.lock();
        match action {
            DocumentTabAction::Select => state.show(photo),
            DocumentTabAction::Close => state.close(photo),
        }
    }

    fn ui(&mut self, ui: &mut Ui, cx: &mut PanelContext<'_>) {
        let photo = self.state.lock().photo(cx.stage);
        let info = photo.and_then(|p| query::photo_info(cx.stage, &p));
        let Some(info) = info else {
            return self.empty(ui, cx);
        };
        let whole = ui.available_rect_before_wrap();
        let (rulers, tool) = {
            let state = self.state.lock();
            (state.rulers, state.tool)
        };
        let ruler = if rulers { rulers::WIDTH } else { 0.0 };
        self.area = Rect::from_min_max(whole.min + vec2(ruler, ruler), whole.max);
        ui.painter().rect_filled(whole, 0.0, OUTSIDE);
        let response = ui.interact(self.area, ui.id().with("canvas"), Sense::click_and_drag());
        let response = response.labeled(egui::WidgetType::Other, tr("Canvas"));
        let asked = self.state.lock().asked();
        for action in asked {
            self.act(&action, &info);
        }
        let area = self.area;
        let screen = {
            let mut state = self.state.lock();
            let look = state.looks.entry(info.path.clone());
            let look = look.or_insert_with(|| first(&info, area));
            let tools = view::Tools {
                hand: tool == "hand",
                zoom: tool == "zoom",
                busy: false,
            };
            let taken = view::navigate(ui, &response, area, look, tools, STEPS);
            if tool == "rotate_view" && !taken {
                turn(ui, &response, area, look);
            }
            let screen = look.screen(area, ui.pixels_per_point());
            let at = response.hover_pos().map(|p| screen.point_at(p));
            state.pointer = at.map(|p| [p.x, p.y]);
            screen
        };
        self.page(ui, &info, screen);
        if rulers {
            let [x, y, ..] = bounds(&info);
            rulers::paint(ui, area, "px", screen.zoom, |px, py| {
                screen.place_of(Point::new(x + px, y + py))
            });
        }
    }

    fn save_state(&self) -> Option<serde_json::Value> {
        Some(json!({ "rulers": self.state.lock().rulers }))
    }
}

/// The Rotate View tool: the picture goes round its middle with the pointer; Shift in steps of 15.
fn turn(ui: &Ui, response: &egui::Response, area: Rect, look: &mut Look) {
    if response.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::Grab);
    }
    if !response.dragged() {
        return;
    }
    let Some(now) = response.interact_pointer_pos() else {
        return;
    };
    let before: Pos2 = now - response.drag_delta();
    let middle = area.center();
    let angle = |p: Pos2| f64::from((p - middle).angle()).to_degrees();
    let by = (angle(now) - angle(before) + 540.0).rem_euclid(360.0) - 180.0;
    look.turn(area, by, middle);
}
