//! The canvas: the picture of the open document ([`crate::pictures`]), that can be moved about,
//! zoomed and turned; around it rulers and the status bar.

use std::sync::Arc;

use bae_blocks::{Blocks, OpenBlocks};
use bae_gpu::GpuContext;
use bae_gpu::viewport::ViewportTextureRegistry;
use bae_model::{PrimPath, Stage};
use bae_photo::commands::{Painter, StrokeParams};
use bae_photo::query::{self, PhotoInfo};
use bae_photo::tiles::SIDE;
use bae_ui::dock::{DocumentTab, DocumentTabAction, TabInfo};
use bae_ui::i18n::tr;
use bae_ui::theme::color;
use bae_ui::{Accessible as _, Panel, PanelContext, PanelSpawn};
use bae_ui_panels::view::{self, Look, Screen, rulers};
use bae_vector::kurbo::Point;
use egui::{
    Color32, ColorImage, Mesh, PointerButton, Pos2, Rect, Sense, Stroke, TextureHandle,
    TextureOptions, Ui, pos2, vec2,
};
use serde_json::json;

use crate::painting::{Asks, Painting};
use crate::pictures::{self, Pictures};
use crate::screen::{Card, Drew, Seen, Shaders};
use crate::selecting::{self, Desk, Selecting};
use crate::state::{self, SharedPhoto};
use crate::status::{self, Status};
use crate::{brushes, tools};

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
    /// Where there is a graphics card. It draws, if `by_card`; else the processor does.
    screen: Option<Card>,
    by_card: bool,
    painting: Painting,
    selecting: Selecting,
    /// The tool of the last frame.
    tool: &'static str,
    /// Where the last stroke ended: with Shift the next one begins there.
    last: Option<(PrimPath, [f64; 2])>,
    /// A drag that makes the brush larger or harder: where the pointer was pressed.
    sizes: Option<Pos2>,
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
            screen: screen(spawn.resources),
            by_card: false,
            painting: Painting::default(),
            selecting: Selecting::default(),
            tool: "",
            last: None,
            sizes: None,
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
        let mut all = match &self.screen {
            Some(screen) if self.by_card => screen.all(),
            _ => Vec::new(),
        };
        if all.is_empty() {
            for (level, at) in self.pictures.empty() {
                p.extend(quad(checks, level, at, &squares).map(egui::Shape::mesh));
            }
            let whole = Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0));
            let made = self.pictures.all().into_iter();
            all = made.map(|(key, texture)| (key, texture, whole)).collect();
        } else {
            self.pictures.rest();
        }
        for ((level, at), texture, uv) in all {
            let inside = |x: f64, y: f64, _| uv.lerp_inside(vec2(x as f32, y as f32));
            p.extend(quad(checks, level, at, &squares).map(egui::Shape::mesh));
            p.extend(quad(texture, level, at, &inside).map(egui::Shape::mesh));
        }
        let edge = Stroke::new(1.0, Color32::from_rgb(0x0a, 0x0a, 0x0a));
        p.add(egui::Shape::closed_line(on_screen.to_vec(), edge));
    }

    /// `false`: it did not, the processor has to.
    fn draw_by_card(
        &mut self,
        ui: &Ui,
        cx: &PanelContext<'_>,
        info: &PhotoInfo,
        look: Screen,
    ) -> bool {
        let by_processor = self.painting.is_by_card() == Some(false);
        let blocks = cx.resources.get::<OpenBlocks>().and_then(OpenBlocks::get);
        let (Some(screen), Some(blocks), false) = (&mut self.screen, blocks, by_processor) else {
            return false;
        };
        let Some((_, plan, _)) = self.pictures.seen() else {
            return false;
        };
        let near = pictures::level(look.zoom * f64::from(ui.pixels_per_point()));
        for level in near..=pictures::FARTHEST {
            let tiles = pictures::seen(info, look, self.area, level);
            let seen = Seen {
                plan: &plan,
                level,
                tiles: &tiles,
            };
            match screen.draw(ui.ctx(), &blocks, &seen) {
                Drew::All => return true,
                Drew::TooMuch => {}
                Drew::No => return false,
            }
        }
        false
    }

    /// The brush and the eraser. `tool`: which, if the pointer is theirs.
    fn paint_with(
        &mut self,
        ui: &Ui,
        cx: &mut PanelContext<'_>,
        info: &PhotoInfo,
        response: &egui::Response,
        screen: Screen,
        tool: Option<&'static str>,
    ) {
        let blocks = cx.resources.get::<OpenBlocks>().and_then(OpenBlocks::get);
        let Some(blocks) = blocks else { return };
        let events = ui.input(|i| i.events.clone());
        let mut points = Vec::new();
        for event in events {
            match event {
                egui::Event::PointerButton {
                    pos,
                    button: PointerButton::Primary,
                    pressed: true,
                    modifiers,
                } if response.contains_pointer() && self.area.contains(pos) => {
                    let Some(tool) = tool else { continue };
                    if modifiers.alt {
                        continue;
                    }
                    match self.begin(ui, cx, &blocks, tool) {
                        Err(why) => cx.notice(why),
                        Ok(()) => {
                            let last = self.last.take().filter(|(p, _)| *p == info.path);
                            if let (Some((_, at)), true) = (last, modifiers.shift) {
                                points.push(pen(at));
                            }
                            points.push(pen(on(screen, pos)));
                        }
                    }
                }
                egui::Event::PointerMoved(pos) if self.painting.is_down() => {
                    points.push(pen(on(screen, pos)));
                }
                egui::Event::PointerButton {
                    pos,
                    button: PointerButton::Primary,
                    pressed: false,
                    ..
                } if self.painting.is_down() => {
                    let at = on(screen, pos);
                    points.push(pen(at));
                    let some = std::mem::take(&mut points);
                    self.painting.go(some, self.screen.as_mut());
                    self.painting.end();
                    self.last = Some((info.path.clone(), at));
                }
                _ => {}
            }
        }
        self.painting.go(points, self.screen.as_mut());
        // (Released where nobody saw it: over another window, or while a dialog came.)
        if self.painting.is_down() && !ui.input(|i| i.pointer.primary_down()) {
            self.painting.end();
        }
        self.painting.look(cx.stage, &self.pictures);
        let screen_of = self
            .screen
            .as_mut()
            .filter(|_| self.painting.is_by_card() == Some(true));
        let asked = self
            .painting
            .take(ui, &blocks, &mut self.pictures, screen_of);
        for asks in asked {
            match asks {
                Asks::Put(params) => cx.invoke_with("photo.put_pixels", params),
                Asks::NotHere => cx.notice(tr(NOT_HERE)),
            }
        }
        if tool.is_some() {
            self.pick(ui, response, &blocks, screen, false);
            self.resize(ui, response, tool.unwrap_or_default());
        }
    }

    fn begin(
        &mut self,
        ui: &Ui,
        cx: &PanelContext<'_>,
        blocks: &Blocks,
        tool: &'static str,
    ) -> Result<(), String> {
        let mut state = self.state.lock();
        let to = state.active(cx.stage).ok_or_else(|| tr(NO_LAYER))?;
        let layer = query::layer(cx.stage, &to).ok_or_else(|| tr(NO_LAYER))?;
        if layer.kind != query::LayerKind::Pixels {
            return Err(tr(NO_PIXELS).to_owned());
        }
        if !is_seen(cx.stage, &to) {
            return Err(tr(HIDDEN).to_owned());
        }
        let set = state.set_of(tool);
        let erases = tool == brushes::ERASER;
        // (On a Background the eraser paints with that color.)
        let color = if erases {
            state.background
        } else {
            state.foreground
        };
        let mode = query::photo_of(cx.stage, &to).and_then(|p| query::photo_info(cx.stage, &p));
        let mode = mode.map_or(query::ColorMode::Rgb, |info| info.mode);
        let chosen = query::photo_of(cx.stage, &to).and_then(|p| state.chosen(&p));
        let params = StrokeParams {
            to,
            points: Vec::new(),
            brush: set.brush,
            color: Some(bae_photo::paint::ink(mode, color)),
            opacity: Some(set.opacity),
            erase: erases || set.mode == "clear",
            blend_mode: (set.mode != "clear").then_some(set.mode),
            selection: chosen.map(|chosen| chosen.parts()),
        };
        let step = if erases { "Eraser Tool" } else { "Brush Tool" };
        drop(state);
        // (Those that are open are shown by one or the other, and this one with them.)
        let by_card = self.painting.is_by_card().unwrap_or(self.by_card);
        let screen = self.screen.as_mut().filter(|_| by_card);
        let pictures = &self.pictures;
        let painter = Painter::begin(cx.stage, blocks.clone(), &params);
        let painter = painter.map_err(|e| e.to_string())?;
        self.painting
            .begin(ui.ctx(), painter, blocks, pictures, screen, step)
    }

    /// With Alt the brush is a pipette (PS-BRUSHTOOL-012). `own`: it is the Eyedropper Tool, which needs no key; with Alt it is the background color.
    fn pick(&self, ui: &Ui, response: &egui::Response, blocks: &Blocks, screen: Screen, own: bool) {
        let alone = |m: egui::Modifiers| m.alt && !m.ctrl;
        let (alt, down) = ui.input(|i| (alone(i.modifiers), i.pointer.primary_down()));
        if !(alt || own) || !down || self.painting.is_down() || self.sizes.is_some() {
            return;
        }
        let Some(pos) = response.interact_pointer_pos() else {
            return;
        };
        let at = on(screen, pos).map(|v| v.floor() as i32);
        if let Some(color) = self.pictures.color_at(blocks, at) {
            *self.state.lock().color_of(own && alt) = color;
        }
    }

    /// Dragged with Alt and the right button (on a Mac Control, Option and the left one): to the
    /// right the brush is larger, down it is harder (PS-BRUSHTOOL-017 to 020).
    fn resize(&mut self, ui: &Ui, response: &egui::Response, tool: &'static str) {
        let (m, pointer) = ui.input(|i| (i.modifiers, i.pointer.clone()));
        let button = match m.mac_cmd || cfg!(target_os = "macos") {
            true => m.ctrl && pointer.primary_down(),
            false => pointer.secondary_down(),
        };
        if !m.alt || !button {
            self.sizes = None;
            return;
        }
        if self.sizes.is_none() && response.contains_pointer() {
            self.sizes = pointer.press_origin();
        }
        if self.sizes.is_some() {
            let by = pointer.delta();
            let mut state = self.state.lock();
            let mut set = state.set_of(tool);
            let size = set.brush.size + f64::from(by.x) * 2.0;
            set.brush.size = size.clamp(1.0, bae_photo::brush::MAX_SIZE);
            let hardness = set.brush.hardness + f64::from(by.y) * 0.25;
            set.brush.hardness = hardness.clamp(0.0, 100.0);
            state.sets.insert(tool, set);
        }
    }

    /// How large the brush is, where the pointer is.
    fn cursor(&self, ui: &Ui, response: &egui::Response, screen: Screen, tool: &str) {
        let at = self.sizes.or_else(|| response.hover_pos());
        let Some(at) = at.filter(|at| self.area.contains(*at)) else {
            return;
        };
        if ui.input(|i| i.modifiers.alt) && self.sizes.is_none() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::Crosshair);
            return;
        }
        ui.ctx().set_cursor_icon(egui::CursorIcon::None);
        let state = self.state.lock();
        let set = state.set_of(tool);
        let photo = state.now().0;
        let turned = photo
            .and_then(|p| state.looks.get(p))
            .map_or(0.0, |l| l.turned);
        let p = ui.painter().with_clip_rect(self.area);
        brushes::ring(&p, at, &set.brush, screen.zoom, turned);
    }

    fn empty(&self, ui: &mut Ui, cx: &mut PanelContext<'_>) {
        let area = ui.available_rect_before_wrap();
        ui.painter().rect_filled(area, 0.0, color::PANEL);
        let mut state = self.state.lock();
        let closed = state.closed(cx.stage);
        let names = closed.iter().filter_map(|photo| {
            let info = query::photo_info(cx.stage, photo)?;
            Some((info.name, Some(photo)))
        });
        // What can be done here, and the documents of the project that have no tab.
        let mut lines = vec![
            (tr("New...").to_owned(), None),
            (tr("Open...").to_owned(), None),
        ];
        lines.extend(names);
        let first = area.center().y - lines.len() as f32 * 17.0;
        for (i, (name, photo)) in lines.iter().enumerate() {
            let gap = if i > 1 { 14.0 } else { 0.0 };
            let middle = pos2(area.center().x, first + i as f32 * 34.0 + gap);
            let button = Rect::from_center_size(middle, vec2(220.0, 28.0));
            if ui.put(button, egui::Button::new(name).truncate()).clicked() {
                match photo {
                    Some(photo) => state.show((*photo).clone()),
                    None if i == 0 => cx.invoke(crate::shell_part::NEW_DOCUMENT),
                    None => cx.invoke(crate::open::OPEN),
                }
            }
        }
    }
}

fn on(screen: Screen, pos: Pos2) -> [f64; 2] {
    let at = screen.point_at(pos);
    [at.x, at.y]
}

/// Neither the layer nor a group it is in is hidden.
fn is_seen(stage: &Stage, layer: &PrimPath) -> bool {
    let mut at = Some(layer.clone());
    while let Some(layer) = at.as_ref().and_then(|p| query::layer(stage, p)) {
        if !layer.visible {
            return false;
        }
        at = layer.path.parent();
    }
    true
}

/// (No pen says how much it is pressed yet.)
fn pen(at: [f64; 2]) -> bae_photo::brush::Point {
    bae_photo::brush::Point { at, pressure: 1.0 }
}

const NOT_HERE: &str = "Pixels somebody else painted are on their way: try again in a moment";
const NO_LAYER: &str = "There is no layer to paint on";
const NO_PIXELS: &str = "This layer has no pixels of its own to paint on";
const CLOSED: &str =
    "“{name}” is still in the project: Window > Reopen Closed Document brings it back";
const HIDDEN: &str = "The layer is hidden: nothing can be painted on it";

pub const ZH: &[(&str, &str)] = &[
    (NOT_HERE, "别人刚画的像素还没传到，稍等再画"),
    (NO_LAYER, "没有可以画的图层"),
    (
        CLOSED,
        "“{name}”还在工程里：用“窗口 > 重新打开关掉的文档”找回来",
    ),
    ("New...", "新建..."),
    ("Open...", "打开..."),
    (NO_PIXELS, "这个图层没有自己的像素，画不上去"),
    (HIDDEN, "图层是隐藏的，画不上去"),
];

/// `BAE_PHOTO_PROCESSOR=1`: the processor draws, for comparing.
fn screen(resources: &bae_app::Resources) -> Option<Card> {
    let gpu = resources.get::<Arc<GpuContext>>()?.clone();
    let registry = resources.get::<Arc<ViewportTextureRegistry>>()?.clone();
    let not = std::env::var_os("BAE_PHOTO_PROCESSOR").is_some();
    let shaders = resources.get::<Shaders>().cloned().unwrap_or_default();
    (!not).then(|| Card::new(gpu, registry, &shaders))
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
        cx: &mut PanelContext<'_>,
    ) {
        let Ok(photo) = PrimPath::new(key) else {
            return;
        };
        let mut state = self.state.lock();
        match action {
            DocumentTabAction::Select => state.show(photo),
            DocumentTabAction::Close => {
                let info = query::photo_info(cx.stage, &photo);
                state.close(photo);
                let name = info.map(|i| i.name).unwrap_or_default();
                cx.notice(tr(CLOSED).replace("{name}", &name));
            }
        }
    }

    fn ui(&mut self, ui: &mut Ui, cx: &mut PanelContext<'_>) {
        crate::open::dropped(ui, cx);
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
        let (screen, taken) = {
            let mut state = self.state.lock();
            let look = state.looks.entry(info.path.clone());
            let look = look.or_insert_with(|| first(&info, area, fine));
            let tools = view::Tools {
                hand: tool == "hand",
                zoom: tool == "zoom",
                busy: self.painting.is_down() || self.selecting.is_busy(),
            };
            let taken = view::navigate(ui, &response, area, look, tools, steps);
            if tool == "rotate_view" && !taken {
                turn(ui, &response, area, look);
            }
            let screen = look.screen(area, ui.pixels_per_point());
            let at = response.hover_pos().map(|p| screen.point_at(p));
            state.pointer = at.map(|p| [p.x, p.y]);
            (screen, taken)
        };
        self.painting
            .settle(&mut self.pictures, self.screen.as_mut());
        self.pictures.look(cx.stage, &info);
        let paints = brushes::paints(tool).filter(|_| !taken);
        if self.tool != tool {
            self.selecting.leave(cx);
            self.tool = tool;
        }
        self.paint_with(ui, cx, &info, &response, screen, paints);
        self.by_card = self.draw_by_card(ui, cx, &info, screen);
        if !self.by_card {
            self.pictures.make(ui, cx, &info, screen, area);
        }
        self.paint(ui, &info, screen);
        if let Some(tool) = paints {
            self.cursor(ui, &response, screen, tool);
        }
        let blocks = cx.resources.get::<OpenBlocks>().and_then(OpenBlocks::get);
        if let Some(blocks) = blocks {
            let desk = Desk {
                state: &self.state,
                info: &info,
                blocks: &blocks,
                screen,
                area,
            };
            let selects = selecting::selects(tool);
            if let Some(tool) = selects {
                let over = !taken && response.contains_pointer();
                self.selecting.run(ui, cx, &desk, tool, over);
            }
            self.selecting.paint(ui, cx, &desk, selects);
            if tool == tools::EYEDROPPER && !taken {
                self.pick(ui, &response, &blocks, screen, true);
                if response.hovered() {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::Crosshair);
                }
            }
        }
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
            waits: match &self.screen {
                Some(screen) if self.by_card => screen.waits(),
                _ => self.pictures.waits(),
            },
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
