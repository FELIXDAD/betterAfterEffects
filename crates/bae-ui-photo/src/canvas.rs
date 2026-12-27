//! The canvas: the picture of the open document ([`crate::pictures`]), that can be moved about,
//! zoomed and turned; around it rulers and the status bar.

use bae_model::PrimPath;
use bae_photo::query::{self, PhotoInfo};
use bae_photo::tiles::SIDE;
use bae_ui::dock::{DocumentTab, DocumentTabAction, TabInfo};
use bae_ui::i18n::tr;
use bae_ui::theme::color;
use bae_ui::{Accessible as _, Panel, PanelContext, PanelSpawn};
use bae_ui_panels::view::{self, Look, Screen, rulers};
use bae_vector::kurbo::Point;
use egui::{
    Color32, ColorImage, Mesh, Pos2, Rect, Sense, Stroke, TextureHandle, TextureOptions, Ui, pos2,
    vec2,
};
use serde_json::json;

use crate::pictures::Pictures;
use crate::state::{self, SharedPhoto};
use crate::status::{self, Status};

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
/// Photoshop's steps of zooming in and out, percent: of the pixels of the screen, not of its
/// points ([`steps`]).
const STEPS: &view::Steps = &[
    0.2, 0.3, 0.4, 0.5, 0.7, 1.0, 1.5, 2.0, 3.0, 4.0, 5.0, 6.25, 8.33, 12.5, 16.67, 25.0, 33.33,
    50.0, 66.67, 100.0, 200.0, 300.0, 400.0, 500.0, 600.0, 700.0, 800.0, 1200.0, 1600.0, 3200.0,
    6400.0, 12800.0,
];

/// [`STEPS`] where a point has `fine` pixels.
fn steps(fine: f64) -> Vec<f64> {
    STEPS.iter().map(|step| step / fine).collect()
}

pub struct Canvas {
    state: SharedPhoto,
    pictures: Pictures,
    status: Status,
    checks: Option<TextureHandle>,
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
            pictures: Pictures::default(),
            status: Status::default(),
            checks: None,
            area: Rect::NOTHING,
        }
    }

    #[cfg(test)]
    pub fn waits(&self) -> bool {
        self.pictures.waits()
    }

    #[cfg(test)]
    pub fn made(&self) -> u64 {
        self.pictures.made_so_far()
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
        let fine = state.fine;
        let look = state.looks.entry(info.path.clone());
        let look = look.or_insert_with(|| first(info, area, fine));
        let steps = &steps(fine);
        match action {
            ids::ZOOM_IN => look.step(area, true, middle, steps),
            ids::ZOOM_OUT => look.step(area, false, middle, steps),
            ids::ACTUAL => look.zoom_to(area, 1.0 / fine, middle, steps),
            ids::DOUBLE => look.zoom_to(area, 2.0 / fine, middle, steps),
            _ => *look = Look::fit(bounds(info), area.size(), steps),
        }
    }

    fn paint(&mut self, ui: &Ui, info: &PhotoInfo, screen: Screen) {
        let p = ui.painter().with_clip_rect(self.area);
        let [x0, y0, x1, y1] = bounds(info);
        let corners = [[x0, y0], [x1, y0], [x1, y1], [x0, y1]];
        let on_screen = corners.map(|[x, y]| screen.place_of(Point::new(x, y)));
        p.add(egui::Shape::convex_polygon(
            on_screen.to_vec(),
            color::PANEL,
            Stroke::NONE,
        ));
        // What is not there is seen as squares, as large however close one looks; only where that
        // is known: else there would be holes until a tile is made.
        let checks = self.checks.get_or_insert_with(|| checks(ui)).id();
        let quad = |texture, level: u32, at: [i32; 2], uv: &dyn Fn(f64, f64, Pos2) -> Pos2| {
            let side = f64::from(SIDE) * f64::from(1u32 << level);
            let from = at.map(|v| f64::from(v) * side);
            let (left, top) = (from[0].max(x0), from[1].max(y0));
            let (right, bottom) = ((from[0] + side).min(x1), (from[1] + side).min(y1));
            if left >= right || top >= bottom {
                return None;
            }
            let mut mesh = Mesh::with_texture(texture);
            for [x, y] in [[left, top], [right, top], [right, bottom], [left, bottom]] {
                let pos = screen.place_of(Point::new(x, y));
                mesh.vertices.push(egui::epaint::Vertex {
                    pos,
                    uv: uv((x - from[0]) / side, (y - from[1]) / side, pos),
                    color: Color32::WHITE,
                });
            }
            mesh.indices.extend([0, 1, 2, 0, 2, 3]);
            Some(mesh)
        };
        let squares = |_, _, pos: Pos2| {
            let off = (pos - on_screen[0]) / 16.0;
            pos2(off.x, off.y)
        };
        let inside = |x: f64, y: f64, _| pos2(x as f32, y as f32);
        for (level, at) in self.pictures.empty() {
            p.extend(quad(checks, level, at, &squares).map(egui::Shape::mesh));
        }
        for ((level, at), texture) in self.pictures.all() {
            p.extend(quad(checks, level, at, &squares).map(egui::Shape::mesh));
            p.extend(quad(texture, level, at, &inside).map(egui::Shape::mesh));
        }
        let edge = Stroke::new(1.0, Color32::from_rgb(0x0a, 0x0a, 0x0a));
        p.add(egui::Shape::closed_line(on_screen.to_vec(), edge));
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
pub fn bounds(info: &PhotoInfo) -> [f64; 4] {
    let [x, y] = info.origin.map(f64::from);
    let [w, h] = info.size.map(f64::from);
    [x, y, x + w, y + h]
}

/// All of it, but no larger than it is.
fn first(info: &PhotoInfo, area: Rect, fine: f64) -> Look {
    let mut look = Look::fit(bounds(info), area.size(), &steps(fine));
    look.zoom = look.zoom.min(1.0 / fine);
    look
}

/// Two squares by two, to be repeated.
fn checks(ui: &Ui) -> TextureHandle {
    let pixel = |i: usize| match (i % 2 + i / 2) % 2 {
        0 => Color32::WHITE,
        _ => Color32::from_rgb(0xcc, 0xcc, 0xcc),
    };
    let image = ColorImage::new([2, 2], (0..4).map(pixel).collect());
    let options = TextureOptions {
        wrap_mode: egui::TextureWrapMode::Repeat,
        ..TextureOptions::NEAREST
    };
    ui.ctx().load_texture("transparent", image, options)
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
            let zoom = state.looks.get(&photo).map_or(1.0, |l| l.zoom * state.fine);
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
        let (whole, foot) = whole.split_top_bottom_at_y(whole.bottom() - status::HIGH);
        let fine = f64::from(ui.pixels_per_point());
        let (rulers, tool) = {
            let mut state = self.state.lock();
            state.fine = fine;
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
        let steps = &steps(fine);
        let screen = {
            let mut state = self.state.lock();
            let look = state.looks.entry(info.path.clone());
            let look = look.or_insert_with(|| first(&info, area, fine));
            let tools = view::Tools {
                hand: tool == "hand",
                zoom: tool == "zoom",
                busy: false,
            };
            let taken = view::navigate(ui, &response, area, look, tools, steps);
            if tool == "rotate_view" && !taken {
                turn(ui, &response, area, look);
            }
            let screen = look.screen(area, ui.pixels_per_point());
            let at = response.hover_pos().map(|p| screen.point_at(p));
            state.pointer = at.map(|p| [p.x, p.y]);
            screen
        };
        self.pictures.make(ui, cx, &info, screen, area);
        self.paint(ui, &info, screen);
        if rulers {
            let [x, y, ..] = bounds(&info);
            rulers::paint(ui, area, "px", screen.zoom, |px, py| {
                screen.place_of(Point::new(x + px, y + py))
            });
        }
        let below = status::Below {
            info: &info,
            zoom: screen.zoom * fine,
            tool,
            lacks: self.pictures.lacks(),
            waits: self.pictures.waits(),
        };
        if let Some(zoom) = self.status.ui(ui, cx, foot, &below)
            && let Some(look) = self.state.lock().looks.get_mut(&info.path)
        {
            look.zoom_to(area, zoom / fine, area.center(), steps);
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pictures::{level, seen};
    use bae_photo::query::ColorMode;

    fn info(size: [u32; 2]) -> PhotoInfo {
        PhotoInfo {
            path: PrimPath::new("/photos/a").unwrap(),
            name: "a".into(),
            size,
            origin: [0; 2],
            resolution: 72.0,
            mode: ColorMode::Rgb,
            depth: 8,
        }
    }

    #[test]
    fn only_what_is_seen_is_made_and_far_away_less_of_it() {
        let area = Rect::from_min_size(Pos2::ZERO, vec2(1000.0, 800.0));
        let small = info([1000, 700]);
        let look = first(&small, area, 1.0);
        assert_eq!(look.zoom, 0.96);
        let tiles = |info: &PhotoInfo, look: &Look| {
            let level = level(look.zoom);
            (level, seen(info, look.screen(area, 1.0), area, level).len())
        };
        assert_eq!(tiles(&small, &look), (0, 12));
        // Thirty thousand pixels a side are as many tiles as anything else.
        let large = info([30_000, 30_000]);
        let look = first(&large, area, 1.0);
        let (level, count) = tiles(&large, &look);
        assert!(level >= 5 && count <= 16, "{level} {count}");
        let mut close = look;
        close.zoom_to(area, 1.0, area.center(), STEPS);
        let (level, count) = tiles(&large, &close);
        assert!(level == 0 && count <= 30, "{level} {count}");
        // Turned, the corners are still there.
        close.turn(area, 45.0, area.center());
        assert!(tiles(&large, &close).1 > count);
    }
}
