//! The canvas: artboards and artwork of the open drawing, that can be moved about and zoomed.

mod select;
mod sources;
#[cfg(test)]
mod tests;
mod tiles;

use std::collections::HashMap;
use std::sync::Arc;

use bae_draw::query::{self, ArtboardInfo};
use bae_gpu::GpuContext;
use bae_gpu::viewport::ViewportTextureRegistry;
use bae_model::{PrimPath, Stage};
use bae_ui::dock::{DocumentTab, DocumentTabAction, TabInfo};
use bae_ui::theme::color;
use bae_ui::{Accessible as _, Panel, PanelContext, PanelSpawn};
use bae_ui_panels::view::{self, Look, Screen, rulers};
use egui::{Color32, Rect, Sense, Stroke, Ui, Vec2, pos2, vec2};
use serde_json::json;

use crate::i18n::tr;
use crate::state::{self, SharedDraw};
use crate::tools::Tool;
use select::Select;
use tiles::{Tiles, View};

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

    /// Where the drawing is on the screen: as [`Canvas::paint`] has it, on whole pixels.
    fn screen(&self, ui: &Ui, drawing: &PrimPath) -> Option<Screen> {
        let look = self.looks.get(drawing)?;
        Some(look.screen(self.area, ui.pixels_per_point()))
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
        let area = self.area;
        let mut look = self.look(stage, drawing);
        match action {
            ids::ZOOM_IN => look.step(area, true, area.center(), view::DRAWING),
            ids::ZOOM_OUT => look.step(area, false, area.center(), view::DRAWING),
            ids::ACTUAL_SIZE => look.zoom_to(area, 1.0, area.center(), view::DRAWING),
            ids::RULERS => {
                let mut state = self.state.lock();
                state.rulers = !state.rulers;
            }
            ids::FIT_ARTBOARD => look = fit(boards(stage, drawing).first(), area.size()),
            _ => {
                let all = boards(stage, drawing).into_iter().map(|b| around(&b));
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
                    look = Look::fit(all, area.size(), view::DRAWING);
                }
            }
        }
        self.looks.insert(drawing.clone(), look);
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

/// Left, top, right and bottom.
fn around(board: &ArtboardInfo) -> [f64; 4] {
    let ([x, y], [w, h]) = (board.origin, board.size);
    [x, y, x + w, y + h]
}

/// All of `board` in a canvas as large as `area`, with some room around it.
fn fit(board: Option<&ArtboardInfo>, area: Vec2) -> Look {
    let board = board.map_or([0.0, 0.0, 1920.0, 1080.0], around);
    Look::fit(board, area, view::DRAWING)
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
                view::percent(zoom),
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
        let asked = self.state.lock().asked();
        for action in asked {
            self.act(&action, cx.stage, &drawing);
        }
        let mut look = self.look(cx.stage, &drawing);
        let tool = self.state.lock().tool;
        let tools = view::Tools {
            hand: tool == Tool::Hand,
            zoom: tool == Tool::Zoom,
            busy: false,
        };
        let taken = view::navigate(ui, &response, self.area, &mut look, tools, view::DRAWING);
        self.looks.insert(drawing.clone(), look);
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
