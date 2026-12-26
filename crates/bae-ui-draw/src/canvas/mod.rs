//! The canvas: artboards and artwork of the open drawing, that can be moved about and zoomed.

mod rulers;
pub mod select;
mod sources;
#[cfg(test)]
mod tests;
mod tiles;

use std::collections::HashMap;
use std::sync::Arc;

use crate::i18n::tr;
use bae_draw::query::{self, ArtboardInfo};
use bae_gpu::GpuContext;
use bae_gpu::viewport::ViewportTextureRegistry;
use bae_model::{PrimPath, Stage};
use bae_ui::dock::{DocumentTab, DocumentTabAction, TabInfo};
use bae_ui::theme::color;
use bae_ui::{Accessible as _, Panel, PanelContext, PanelSpawn};
use egui::{Color32, Pos2, Rect, Sense, Stroke, Ui, Vec2, pos2, vec2};
use serde_json::json;

use crate::state::{self, SharedDraw};
use crate::tools::Tool;
use select::{Screen, Select};
use tiles::{Tiles, View};

/// Points in one of a unit, as the rulers count.
pub fn points_in(units: &str) -> f64 {
    rulers::unit(units).0
}

/// Of the panel's own actions.
pub mod ids {
    pub const ZOOM_IN: &str = "draw.zoom_in";
    pub const ZOOM_OUT: &str = "draw.zoom_out";
    pub const FIT_ARTBOARD: &str = "draw.fit_artboard";
    pub const FIT_ALL: &str = "draw.fit_all";
    pub const ACTUAL_SIZE: &str = "draw.actual_size";
    pub const RULERS: &str = "draw.rulers";
}

/// Around the artboards.
const PASTEBOARD: Color32 = Color32::from_rgb(0x53, 0x53, 0x53);
const EDGE: Color32 = Color32::from_rgb(0x1a, 0x1a, 0x1a);

/// Illustrator's steps of zooming in and out, percent.
const STEPS: [f64; 24] = [
    3.13, 4.17, 6.25, 8.33, 12.5, 16.67, 25.0, 33.33, 50.0, 66.67, 100.0, 150.0, 200.0, 300.0,
    400.0, 600.0, 800.0, 1200.0, 1600.0, 2400.0, 3200.0, 4800.0, 6400.0, 64000.0,
];
const SMALLEST: f64 = STEPS[0] / 100.0;
const LARGEST: f64 = STEPS[STEPS.len() - 1] / 100.0;

/// What of a drawing is seen.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Look {
    /// Points of the screen to one of the drawing.
    zoom: f64,
    /// What is in the middle of the canvas.
    middle: [f64; 2],
}

pub struct Canvas {
    state: SharedDraw,
    looks: HashMap<PrimPath, Look>,
    tiles: Option<Tiles>,
    select: Select,
    /// Where the canvas was, for what menus and keys do.
    area: Rect,
}

impl Canvas {
    pub fn new(spawn: &PanelSpawn<'_>) -> Self {
        let rulers = spawn.state.and_then(|s| s.get("rulers")?.as_bool());
        let state = state::of(spawn.resources);
        state.lock().rulers = rulers.unwrap_or(false);
        Canvas {
            state,
            looks: HashMap::new(),
            tiles: None,
            select: Select::default(),
            area: Rect::NOTHING,
        }
    }

    fn look(&mut self, stage: &Stage, drawing: &PrimPath) -> Look {
        let boards = boards(stage, drawing);
        let area = self.area.size();
        let first = boards.first().cloned();
        *self
            .looks
            .entry(drawing.clone())
            .or_insert_with(|| fit(first.as_ref(), area))
    }

    /// Closer or farther, with what is at `at` staying there.
    fn zoom(&mut self, drawing: &PrimPath, zoom: f64, at: Pos2) {
        let Some(look) = self.looks.get_mut(drawing) else {
            return;
        };
        let zoom = zoom.clamp(SMALLEST, LARGEST);
        let off = at - self.area.center();
        for (k, off) in [off.x, off.y].into_iter().enumerate() {
            look.middle[k] += f64::from(off) * (1.0 / look.zoom - 1.0 / zoom);
        }
        look.zoom = zoom;
    }

    fn step(&mut self, drawing: &PrimPath, up: bool, at: Pos2) {
        let Some(look) = self.looks.get(drawing) else {
            return;
        };
        let now = look.zoom * 100.0;
        let next = match up {
            true => STEPS.into_iter().find(|s| *s > now * 1.001),
            false => STEPS.into_iter().rev().find(|s| *s < now * 0.999),
        };
        if let Some(next) = next {
            self.zoom(drawing, next / 100.0, at);
        }
    }

    /// What fingers, wheels and dragging do, and the tools for it.
    /// `true`: the pointer is taken.
    fn navigate(
        &mut self,
        ui: &Ui,
        drawing: &PrimPath,
        response: &egui::Response,
        tool: Tool,
    ) -> bool {
        let space =
            ui.input(|i| i.key_down(egui::Key::Space)) && !ui.ctx().egui_wants_keyboard_input();
        // (The key is the hand while it is down.)
        let zooms = tool == Tool::Zoom && !space;
        let space = space || tool == Tool::Hand && response.contains_pointer();
        if zooms {
            self.zoom_tool(ui, drawing, response);
        }
        let middle = response.dragged_by(egui::PointerButton::Middle);
        if space {
            ui.ctx().set_cursor_icon(match response.dragged() {
                true => egui::CursorIcon::Grabbing,
                false => egui::CursorIcon::Grab,
            });
        }
        let mut by = Vec2::ZERO;
        if middle || space && response.dragged() {
            by += response.drag_delta();
        }
        if let Some(pointer) = response.hover_pos() {
            let (scroll, pinch, alt) =
                ui.input(|i| (i.smooth_scroll_delta, i.zoom_delta(), i.modifiers.alt));
            let zoom = self.looks.get(drawing).map_or(1.0, |l| l.zoom);
            if pinch != 1.0 {
                self.zoom(drawing, zoom * f64::from(pinch), pointer);
            } else if alt && scroll.y != 0.0 {
                self.zoom(drawing, zoom * f64::from((scroll.y / 200.0).exp()), pointer);
            } else {
                by += scroll;
            }
        }
        if by != Vec2::ZERO
            && let Some(look) = self.looks.get_mut(drawing)
        {
            look.middle[0] -= f64::from(by.x) / look.zoom;
            look.middle[1] -= f64::from(by.y) / look.zoom;
        }
        space || middle || zooms
    }

    /// A click goes a step closer, with Alt farther; dragged to the right it comes closer.
    fn zoom_tool(&mut self, ui: &Ui, drawing: &PrimPath, response: &egui::Response) {
        let out = ui.input(|i| i.modifiers.alt);
        if response.hovered() {
            ui.ctx().set_cursor_icon(match out {
                true => egui::CursorIcon::ZoomOut,
                false => egui::CursorIcon::ZoomIn,
            });
        }
        let from = ui.input(|i| i.pointer.press_origin());
        if response.clicked()
            && let Some(at) = response.interact_pointer_pos()
        {
            self.step(drawing, !out, at);
        } else if response.dragged_by(egui::PointerButton::Primary)
            && let Some(from) = from
        {
            let by = f64::from(response.drag_delta().x);
            let now = self.looks.get(drawing).map_or(1.0, |l| l.zoom);
            self.zoom(drawing, now * (by / 100.0).exp(), from);
        }
    }

    /// Where the drawing is on the screen: as [`Canvas::paint`] has it, on whole pixels.
    fn screen(&self, ui: &Ui, drawing: &PrimPath) -> Option<Screen> {
        let look = self.looks.get(drawing)?;
        let pixels = f64::from(ui.pixels_per_point());
        let at = |k: usize| {
            let (from, size) = match k {
                0 => (self.area.min.x, self.area.width()),
                _ => (self.area.min.y, self.area.height()),
            };
            let half = (f64::from(size) * pixels).ceil() / 2.0;
            let origin = (look.middle[k] * look.zoom * pixels - half).round();
            (((f64::from(from) * pixels).round() - origin) / pixels) as f32
        };
        Some(Screen {
            origin: pos2(at(0), at(1)),
            zoom: look.zoom,
        })
    }

    fn paint(&mut self, ui: &Ui, cx: &PanelContext<'_>, drawing: &PrimPath) {
        let look = self.look(cx.stage, drawing);
        let area = self.area;
        let p = ui.painter().with_clip_rect(area);
        let pixels = f64::from(ui.pixels_per_point());
        // Everything is on whole pixels of the screen: squares fit together, edges are sharp.
        let scale = look.zoom * pixels;
        let corner = [area.min.x, area.min.y].map(|v| (f64::from(v) * pixels).round());
        let size = [area.width(), area.height()].map(|v| (f64::from(v) * pixels).ceil());
        let origin = [0, 1].map(|k| (look.middle[k] * scale - size[k] / 2.0).round() as i64);
        let on_screen = |x: f64, y: f64| {
            let at = [x, y];
            let at = [0, 1].map(|k| (at[k] - origin[k] as f64 + corner[k]) / pixels);
            pos2(at[0] as f32, at[1] as f32)
        };
        let boards = boards(cx.stage, drawing);
        for board in &boards {
            let (x, y) = (board.origin[0] * scale, board.origin[1] * scale);
            let far = (x + board.size[0] * scale, y + board.size[1] * scale);
            let whole = Rect::from_min_max(
                on_screen(x.round(), y.round()),
                on_screen(far.0.round(), far.1.round()),
            );
            p.rect(
                whole,
                0.0,
                Color32::WHITE,
                Stroke::new(1.0, EDGE),
                egui::StrokeKind::Outside,
            );
        }
        if self.tiles.is_none() {
            let gpu = cx.resources.get::<Arc<GpuContext>>().cloned();
            let registry = cx.resources.get::<Arc<ViewportTextureRegistry>>().cloned();
            if let Some((gpu, registry)) = gpu.zip(registry) {
                let project = cx.resources.get().cloned().unwrap_or_default();
                let sources = || Box::new(sources::CanvasSources::new(project)) as Box<_>;
                match Tiles::new(gpu, registry, sources) {
                    Ok(tiles) => self.tiles = Some(tiles),
                    Err(e) => tracing::warn!("canvas: {e}"),
                }
            }
        }
        if let Some(tiles) = &mut self.tiles {
            let view = View {
                scale,
                origin,
                size: size.map(|v| v as u32),
            };
            tiles.look_at(cx.stage, drawing, view);
            for tile in tiles.placed() {
                let place = |x: f64, y: f64| on_screen(x + origin[0] as f64, y + origin[1] as f64);
                let [x, y] = tile.at;
                let whole = Rect::from_min_max(place(x, y), place(x + tile.side, y + tile.side));
                let [x0, y0, x1, y1] = tile.within;
                let seen = Rect::from_min_max(place(x0, y0), place(x1, y1)).intersect(area);
                if !seen.is_positive() {
                    continue;
                }
                let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
                let texture = egui::TextureId::User(tile.handle);
                p.with_clip_rect(seen)
                    .image(texture, whole, uv, Color32::WHITE);
            }
        }
        if self.state.lock().rulers {
            let units = query::units(cx.stage, drawing);
            let zero = boards.first().map_or([0.0; 2], |b| b.origin);
            rulers::paint(ui, area, &units, look.zoom, |x, y| {
                on_screen((x + zero[0]) * scale, (y + zero[1]) * scale)
            });
        }
    }

    /// What a menu item or a key asks.
    fn act(&mut self, action: &str, stage: &Stage, drawing: &PrimPath) {
        let area = self.area.size();
        match action {
            ids::ZOOM_IN => self.step(drawing, true, self.area.center()),
            ids::ZOOM_OUT => self.step(drawing, false, self.area.center()),
            ids::ACTUAL_SIZE => self.zoom(drawing, 1.0, self.area.center()),
            ids::RULERS => {
                let mut state = self.state.lock();
                state.rulers = !state.rulers;
            }
            ids::FIT_ARTBOARD => {
                let look = fit(boards(stage, drawing).first(), area);
                self.looks.insert(drawing.clone(), look);
            }
            _ => {
                let all = boards(stage, drawing).into_iter().map(|b| {
                    let ([x, y], [w, h]) = (b.origin, b.size);
                    [x, y, x + w, y + h]
                });
                let all = all.reduce(|a, b| {
                    let (min, max) = (f64::min, f64::max);
                    [
                        min(a[0], b[0]),
                        min(a[1], b[1]),
                        max(a[2], b[2]),
                        max(a[3], b[3]),
                    ]
                });
                if let Some(all) = all {
                    self.looks.insert(drawing.clone(), fit_area(all, area));
                }
            }
        }
    }

    fn empty(&self, ui: &mut Ui, cx: &mut PanelContext<'_>) {
        let area = ui.available_rect_before_wrap();
        ui.painter().rect_filled(area, 0.0, color::PANEL);
        let size = vec2(180.0, 28.0);
        let button = Rect::from_center_size(area.center(), size);
        let new = egui::Button::new(tr("New Document"));
        if ui.put(button, new).clicked() {
            cx.invoke_with("drawing.create", crate::names::new_drawing(cx.stage));
        }
    }
}

/// The arrow keys: a point, with Shift ten.
fn nudge(ui: &Ui, cx: &mut PanelContext<'_>, state: &mut state::DrawState) {
    let ways = [
        (egui::Key::ArrowLeft, [-1.0, 0.0]),
        (egui::Key::ArrowRight, [1.0, 0.0]),
        (egui::Key::ArrowUp, [0.0, -1.0]),
        (egui::Key::ArrowDown, [0.0, 1.0]),
    ];
    let pressed = ways
        .into_iter()
        .find(|(key, _)| bae_ui::panel_key_pressed(ui, *key));
    let Some((_, way)) = pressed.filter(|_| cx.focused) else {
        return;
    };
    let selection = state.selection(cx.stage);
    if !selection.is_empty() {
        let far = if ui.input(|i| i.modifiers.shift) {
            10.0
        } else {
            1.0
        };
        let by = way.map(|v: f64| v * far);
        cx.invoke_with("art.transform", json!({"objects": selection, "move": by}));
    }
}

fn boards(stage: &Stage, drawing: &PrimPath) -> Vec<ArtboardInfo> {
    let all = query::artboards(stage, drawing);
    all.iter()
        .filter_map(|a| query::artboard_info(stage, a))
        .collect()
}

/// All of `board` in a canvas as large as `area`, with some room around it.
fn fit(board: Option<&ArtboardInfo>, area: Vec2) -> Look {
    let (origin, size) = board.map_or(([0.0; 2], [1920.0, 1080.0]), |b| (b.origin, b.size));
    fit_area(
        [
            origin[0],
            origin[1],
            origin[0] + size[0],
            origin[1] + size[1],
        ],
        area,
    )
}

fn fit_area([x0, y0, x1, y1]: [f64; 4], area: Vec2) -> Look {
    let room = [area.x, area.y].map(|v| f64::from(v.max(80.0)) - 40.0);
    let zoom = (room[0] / (x1 - x0).max(1.0)).min(room[1] / (y1 - y0).max(1.0));
    Look {
        zoom: zoom.clamp(SMALLEST, LARGEST),
        middle: [(x0 + x1) / 2.0, (y0 + y1) / 2.0],
    }
}

/// As Illustrator says it: two decimals at most.
fn percent(zoom: f64) -> String {
    let text = format!("{:.2}", zoom * 100.0);
    text.trim_end_matches('0').trim_end_matches('.').to_owned()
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
        let shown = state.drawing(cx.stage);
        let tab = |drawing: PrimPath| {
            let info = query::drawing_info(cx.stage, &drawing)?;
            let zoom = self.looks.get(&drawing).map_or(1.0, |l| l.zoom);
            let mode = if info.cmyk { "CMYK" } else { "RGB" };
            let title = format!(
                "{} @ {} % ({mode}/{})",
                info.name,
                percent(zoom),
                tr("Preview")
            );
            Some(DocumentTab {
                key: drawing.as_str().to_owned(),
                info: TabInfo {
                    name: Some(info.name),
                    viewer: true,
                    min_size: vec2(200.0, 120.0),
                    ..TabInfo::new(title)
                },
                selected: shown.as_ref() == Some(&drawing),
            })
        };
        state.open(cx.stage).into_iter().filter_map(tab).collect()
    }

    fn document_tab_action(
        &mut self,
        key: &str,
        action: DocumentTabAction,
        _cx: &mut PanelContext<'_>,
    ) {
        let Ok(drawing) = PrimPath::new(key) else {
            return;
        };
        let mut state = self.state.lock();
        match action {
            DocumentTabAction::Select => state.show(drawing),
            DocumentTabAction::Close => state.close(drawing),
        }
    }

    fn ui(&mut self, ui: &mut Ui, cx: &mut PanelContext<'_>) {
        let drawing = self.state.lock().drawing(cx.stage);
        let Some(drawing) = drawing else {
            return self.empty(ui, cx);
        };
        let whole = ui.available_rect_before_wrap();
        let ruler = if self.state.lock().rulers {
            rulers::WIDTH
        } else {
            0.0
        };
        self.area = Rect::from_min_max(whole.min + vec2(ruler, ruler), whole.max);
        ui.painter().rect_filled(whole, 0.0, PASTEBOARD);
        let response = ui.interact(self.area, ui.id().with("canvas"), Sense::click_and_drag());
        let response = response.labeled(egui::WidgetType::Other, tr("Canvas"));
        self.look(cx.stage, &drawing);
        let (asked, tool) = {
            let mut state = self.state.lock();
            (state.asked(), state.tool)
        };
        for action in asked {
            self.act(&action, cx.stage, &drawing);
        }
        let taken = self.navigate(ui, &drawing, &response, tool);
        self.paint(ui, cx, &drawing);
        let (Some(screen), Some(tiles)) = (self.screen(ui, &drawing), &self.tiles) else {
            return;
        };
        let units = tiles.units();
        let mut state = self.state.lock();
        nudge(ui, cx, &mut state);
        if !taken || self.select.is_busy() {
            self.select
                .pointer(ui, cx, &response, screen, &units, &mut state);
        }
        let painter = ui.painter().with_clip_rect(self.area);
        let pointer = ui.input(|i| i.pointer.interact_pos());
        self.select
            .paint(&painter, cx.stage, screen, &mut state, pointer);
    }

    fn save_state(&self) -> Option<serde_json::Value> {
        Some(json!({ "rulers": self.state.lock().rulers }))
    }
}
