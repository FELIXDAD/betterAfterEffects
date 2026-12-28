//! The canvas: artboards and artwork of the open drawing, that can be moved about and zoomed.

mod boards;
pub mod bucket;
mod builder;
mod corners;
pub mod curvature;
mod direct;
mod distort;
mod eyedropper;
pub mod figures;
mod freehand;
mod gradients;
pub mod guides;
#[cfg(test)]
mod hand;
pub mod letters;
pub mod liquify;
pub mod measure;
mod pen;
pub mod placing;
mod pull;
mod repeats;
mod rub;
pub mod ruled;
pub mod select;
pub mod shapes;
pub mod sources;
#[cfg(test)]
mod tests;
mod tiles;
mod turn;
pub mod viewing;
pub mod wand;
mod way;
pub mod width;

use std::collections::HashMap;
use std::sync::Arc;

use crate::i18n::tr;
use bae_draw::query::{self, ArtboardInfo};
use bae_draw::units::{Part, Units};
use bae_draw::{pick, place};
use bae_gpu::GpuContext;
use bae_gpu::viewport::ViewportTextureRegistry;
use bae_model::{PrimPath, Stage};
use bae_ui::dock::{DocumentTab, DocumentTabAction, TabInfo};
use bae_ui::theme::color;
use bae_ui::{Accessible as _, Panel, PanelContext, PanelSpawn};
use bae_ui_panels::view::{self, Look, Screen, rulers};
use egui::{Color32, Rect, Sense, Stroke, Ui, Vec2, pos2, vec2};
use serde_json::json;

use crate::state::{self, Isolated, SharedDraw};
use crate::tools::Tool;
use boards::Boards;
use direct::Direct;
use letters::Letters;
use pen::Pen;
use select::Select;
use shapes::Shapes;
use tiles::{Tiles, View};
use turn::Turns;

/// File ▸ Reopen Closed Document.
pub const REOPEN: &str = "draw.reopen";

/// Of the panel's own actions.
pub mod ids {
    pub const ZOOM_IN: &str = "draw.zoom_in";
    pub const ZOOM_OUT: &str = "draw.zoom_out";
    pub const FIT_ARTBOARD: &str = "draw.fit_artboard";
    pub const FIT_ALL: &str = "draw.fit_all";
    pub const ACTUAL_SIZE: &str = "draw.actual_size";
    pub const RULERS: &str = "draw.rulers";
    pub const SMART_GUIDES: &str = "draw.smart_guides";
    pub const SNAP_TO_POINT: &str = "draw.point_snap";
    pub const GUIDES_SHOW: &str = "draw.guides_show";
    pub const GUIDES_LOCK: &str = "draw.guides_lock";
    pub const GUIDES_MAKE: &str = "draw.guides_make";
    pub const GUIDES_RELEASE: &str = "draw.guides_release";
    pub const GUIDES_CLEAR: &str = "draw.guides_clear";
    pub const CLEAR: &str = "draw.clear";
    pub const OUTLINE: &str = "draw.outline";
    pub const EDGES: &str = "draw.edges";
    pub const BOUNDING_BOX: &str = "draw.bounding_box";
    pub const SHOW_ARTBOARDS: &str = "draw.show_artboards";
    pub const GRADIENT_ANNOTATOR: &str = "draw.gradient_annotator";
    pub const CORNERS: &str = "draw.corner_widget";
    pub const TRANSPARENCY_GRID: &str = "draw.transparency_grid";
    pub const TRIM: &str = "draw.trim_view";
    pub const GRID_SHOW: &str = "draw.grid_show";
    pub const GRID_SNAP: &str = "draw.grid_snap";
    pub const PIXEL_SNAP: &str = "draw.pixel_snap";
    pub const PIXEL_PREVIEW: &str = "draw.pixel_preview";
    pub const PAINT_GAPS: &str = "draw.live_paint_show_gaps";
    /// How the drawing is looked at (`viewing.rs`).
    pub const VIEWING: &[&str] = &[
        OUTLINE,
        EDGES,
        BOUNDING_BOX,
        SHOW_ARTBOARDS,
        GRADIENT_ANNOTATOR,
        CORNERS,
        TRANSPARENCY_GRID,
        TRIM,
        GRID_SHOW,
        GRID_SNAP,
        PIXEL_SNAP,
        PIXEL_PREVIEW,
        PAINT_GAPS,
    ];
}

/// Around the artboards.
const PASTEBOARD: Color32 = Color32::from_rgb(0x53, 0x53, 0x53);
const EDGE: Color32 = Color32::from_rgb(0x1a, 0x1a, 0x1a);
/// How high the line is above what is worked on alone.
const BAR: f32 = 24.0;
/// Over all that is not worked on while something is alone.
const VEIL: Color32 = Color32::from_rgba_premultiplied(0x80, 0x80, 0x80, 0x80);

pub struct Canvas {
    state: SharedDraw,
    looks: HashMap<PrimPath, Look>,
    tiles: Option<Tiles>,
    /// What is worked on alone, above the others.
    inner: Option<Tiles>,
    /// The other pieces of a pattern that is worked on.
    around: Option<Tiles>,
    select: Select,
    shapes: Shapes,
    direct: Direct,
    pen: Pen,
    turns: Turns,
    boards: Boards,
    builder: builder::Builder,
    freehand: freehand::Freehand,
    rub: rub::Rub,
    pulled: ruled::Pulled,
    gradients: gradients::Gradients,
    repeats: repeats::Repeats,
    distort: distort::Distort,
    corners: corners::Corners,
    width: width::Width,
    curvature: curvature::Curvature,
    pull: pull::Pull,
    bucket: bucket::Bucket,
    liquify: liquify::Liquify,
    measure: measure::Measure,
    letters: Letters,
    placing: placing::Placing,
    checks: viewing::Checks,
    /// The menu a right click opened.
    context: &'static str,
    /// The tool of the last frame.
    used: Tool,
    /// The pen changes what is selected, until its button is up.
    edits: bool,
    /// Where the canvas was, for what menus and keys do.
    area: Rect,
}

impl Canvas {
    pub fn new(spawn: &PanelSpawn<'_>) -> Self {
        let rulers = spawn.state.and_then(|s| s.get("rulers")?.as_bool());
        let state = state::of(spawn.resources);
        state.lock().rulers = rulers.unwrap_or(false);
        Self::with(state)
    }

    fn with(state: SharedDraw) -> Self {
        Canvas {
            state,
            looks: HashMap::new(),
            tiles: None,
            inner: None,
            around: None,
            select: Select::default(),
            shapes: Shapes::default(),
            direct: Direct::default(),
            pen: Pen::default(),
            turns: Turns::default(),
            boards: Boards::default(),
            builder: builder::Builder::default(),
            freehand: freehand::Freehand::default(),
            rub: rub::Rub::default(),
            pulled: ruled::Pulled::default(),
            gradients: gradients::Gradients::default(),
            repeats: repeats::Repeats::default(),
            distort: distort::Distort::default(),
            corners: corners::Corners::default(),
            width: width::Width::default(),
            curvature: curvature::Curvature::default(),
            pull: pull::Pull::default(),
            bucket: bucket::Bucket::default(),
            liquify: liquify::Liquify::default(),
            measure: measure::Measure::default(),
            letters: Letters::default(),
            placing: placing::Placing::default(),
            checks: viewing::Checks::default(),
            context: "context.nothing",
            used: Tool::default(),
            edits: false,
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

    /// Where the drawing is on the screen: as [`Canvas::paint`] has it, on whole pixels. `from`:
    /// where the origin of what is worked on is in it.
    fn screen(&self, ui: &Ui, drawing: &PrimPath, from: [f64; 2]) -> Option<Screen> {
        let mut look = *self.looks.get(drawing)?;
        look.middle = [0, 1].map(|k| look.middle[k] - from[k]);
        Some(look.screen(self.area, ui.pixels_per_point()))
    }

    fn paint(
        &mut self,
        ui: &Ui,
        cx: &PanelContext<'_>,
        drawing: &PrimPath,
        isolated: Option<&Isolated>,
    ) {
        let mut look = self.look(cx.stage, drawing);
        let go_to = self.state.lock().go_to.take();
        if let Some(art) = go_to {
            let within = art.parent().map(|p| place::in_drawing(cx.stage, &p));
            let area = within.and_then(|within| place::bounds(cx.stage, &art, within));
            if let Some(area) = area {
                look.middle = [area.center().x, area.center().y];
                self.looks.insert(drawing.clone(), look);
            }
        }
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
        let viewing = self.state.lock().viewing;
        if viewing::is_white(viewing) {
            p.rect_filled(area, 0.0, Color32::WHITE);
        }
        let mut pages = Vec::with_capacity(boards.len());
        for board in boards.iter().filter(|_| !viewing.no_boards || viewing.trim) {
            let (x, y) = (board.origin[0] * scale, board.origin[1] * scale);
            let far = (x + board.size[0] * scale, y + board.size[1] * scale);
            let whole = Rect::from_min_max(
                on_screen(x.round(), y.round()),
                on_screen(far.0.round(), far.1.round()),
            );
            pages.push(whole);
            p.rect(
                whole,
                0.0,
                Color32::WHITE,
                Stroke::new(1.0, EDGE),
                egui::StrokeKind::Outside,
            );
            if viewing.checks && !viewing.outline {
                self.checks.paint(&p, whole);
            }
        }
        if self.tiles.is_none() {
            self.tiles = tiles_of(cx);
        }
        // (What was only shown in the last frame can go in this one.)
        match isolated {
            None => self.inner = None,
            Some(_) if self.inner.is_none() => self.inner = tiles_of(cx),
            Some(_) => {}
        }
        let (carried, copies, edge) = {
            let state = self.state.lock();
            let copies = isolated
                .and_then(|one| crate::pattern_options::around(cx.stage, &state, &one.path));
            let edge =
                isolated.and_then(|one| crate::pattern_options::edge(cx.stage, &state, &one.path));
            (state.carried.clone(), copies, edge)
        };
        match copies {
            None => self.around = None,
            Some(_) if self.around.is_none() => self.around = tiles_of(cx),
            Some(_) => {}
        }
        // (Pixels of the drawing instead of the screen's: one a point, seen as large as that is.)
        let larger = viewing.pixels && !viewing.outline && scale > 1.0;
        let view = |from: [f64; 2]| {
            let origin =
                [0, 1].map(|k| ((look.middle[k] - from[k]) * scale - size[k] / 2.0).round());
            match larger {
                true => {
                    let own = origin.map(|v| (v / scale).floor());
                    let view = View {
                        scale: 1.0,
                        origin: own.map(|v| v as i64),
                        size: size.map(|v| (v / scale).ceil() as u32 + 1),
                        outline: false,
                        squares: true,
                    };
                    (view, [0, 1].map(|k| own[k] * scale - origin[k]))
                }
                false => {
                    let view = View {
                        scale,
                        origin: origin.map(|v| v as i64),
                        size: size.map(|v| v as u32),
                        outline: viewing.outline,
                        squares: false,
                    };
                    (view, [0.0; 2])
                }
            }
        };
        let times = if larger { scale } else { 1.0 };
        let put = |tiles: &Tiles, shift: [f64; 2], tint: Color32| {
            let place = |x: f64, y: f64| {
                let at = [0, 1].map(|k| ([x, y][k] * times + shift[k] + corner[k]) / pixels);
                pos2(at[0] as f32, at[1] as f32)
            };
            for tile in tiles.placed() {
                let [x, y] = tile.at;
                let whole = Rect::from_min_max(place(x, y), place(x + tile.side, y + tile.side));
                let [x0, y0, x1, y1] = tile.within;
                let seen = Rect::from_min_max(place(x0, y0), place(x1, y1)).intersect(area);
                if !seen.is_positive() {
                    continue;
                }
                let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
                let texture = egui::TextureId::User(tile.handle);
                p.with_clip_rect(seen).image(texture, whole, uv, tint);
            }
        };
        if let Some(tiles) = &mut self.tiles {
            // (A symbol is shown wherever its instances are, too.)
            let part = match isolated {
                Some(one) if !query::is_apart(cx.stage, &one.path) => {
                    Part::Without(one.path.clone())
                }
                _ => Part::All,
            };
            let carried = carried.as_ref().filter(|_| isolated.is_none());
            let (view, shift) = view([0.0; 2]);
            tiles.look_at(cx.stage, (drawing, &part), view, carried);
            put(tiles, shift, Color32::WHITE);
            if viewing.trim && isolated.is_none() {
                for beside in viewing::beside(area, &pages) {
                    p.rect_filled(beside, 0.0, PASTEBOARD);
                }
            }
        }
        if let (Some(one), Some(inner)) = (isolated, &mut self.inner) {
            p.rect_filled(area, 0.0, VEIL);
            let (view, shift) = view(one.at);
            if let (Some((copies, dim)), Some(around)) = (copies, &mut self.around) {
                let part = Part::Around(one.path.clone(), copies);
                around.look_at(cx.stage, (drawing, &part), view, None);
                put(
                    around,
                    shift,
                    Color32::from_white_alpha((dim * 255.0).round() as u8),
                );
            }
            let part = Part::Only(one.path.clone());
            inner.look_at(cx.stage, (drawing, &part), view, carried.as_ref());
            put(inner, shift, Color32::WHITE);
            if let Some([w, h]) = edge {
                let at =
                    |x: f64, y: f64| on_screen((one.at[0] + x) * scale, (one.at[1] + y) * scale);
                let edge = Rect::from_min_max(at(0.0, 0.0), at(w, h));
                let line = Stroke::new(1.0, Color32::from_rgb(79, 128, 255));
                p.rect_stroke(edge, 0.0, line, egui::StrokeKind::Middle);
            }
        }
        let (rulers, active) = {
            let mut state = self.state.lock();
            (state.rulers, state.board(cx.stage))
        };
        if rulers {
            let units = query::units(cx.stage, drawing);
            let zero = boards.iter().find(|b| Some(&b.path) == active.as_ref());
            let zero = zero.map_or([0.0; 2], |b| b.origin);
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
            ids::SMART_GUIDES => {
                let on = &mut self.state.lock().guides.lines;
                *on = !*on;
            }
            ids::SNAP_TO_POINT => {
                let on = &mut self.state.lock().guides.points;
                *on = !*on;
            }
            action if viewing::act(&mut self.state.lock(), action) => {}
            ids::RULERS => {
                let mut state = self.state.lock();
                state.rulers = !state.rulers;
            }
            ids::FIT_ARTBOARD => {
                let board = self.state.lock().board(stage);
                let board = board.and_then(|b| query::artboard_info(stage, &b));
                look = fit(board.as_ref(), area.size());
            }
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

    /// What the tool in use does with the pointer and the keys. `free`: the pointer is not taken.
    fn work(
        &mut self,
        ui: &mut Ui,
        cx: &mut PanelContext<'_>,
        response: &egui::Response,
        screen: Screen,
        units: &Units,
        free: bool,
    ) {
        let shared = self.state.clone();
        let mut state = shared.lock();
        let state = &mut *state;
        shapes::follow_paint(state, cx.stage);
        if state.finding.enters && self.letters.is_open() {
            // (The next frame has it in the project.)
            self.letters.finish(cx, state);
            ui.ctx().request_repaint();
        } else if std::mem::take(&mut state.finding.enters)
            && let Some(found) = state.finding.found.take()
        {
            self.letters.go_to(cx.stage, state, found);
            state.tool = Tool::Type;
        }
        let tool = state.tool;
        if tool != self.used {
            // (Another tool was chosen while something was dragged: nothing comes of that.)
            self.used = tool;
            self.select.stop(cx, state);
            self.direct.stop(cx, state);
            self.turns.stop(cx, state);
            self.boards.stop(cx);
            self.shapes.stop();
            self.builder.stop();
            self.freehand.stop();
            self.rub.stop();
            self.gradients.stop(cx);
            self.repeats.stop(cx);
            self.distort.stop(cx);
            self.corners.stop(cx);
            self.width.stop(cx);
            self.curvature.stop(cx);
            self.pull.stop(cx);
            self.bucket.stop();
            self.liquify.stop();
            self.measure.stop(state);
            self.pen.stop();
        }
        let types = tool.types();
        if (!types || !state.placing.is_empty()) && self.letters.is_open() {
            self.letters.finish(cx, state);
        }
        // (With a picture at the pointer the tools wait.)
        if self.placing.pointer(ui, cx, response, screen, state, free) {
            return;
        }
        let direct = [Tool::DirectSelection, Tool::Lasso].contains(&tool);
        if !self.shapes.is_busy()
            && let Some(by) = nudge(ui, cx)
        {
            let by = by.map(|v| v * state.prefs.nudge);
            let selection = state.selection(cx.stage);
            if direct {
                self.direct.nudge(cx, by);
            } else if !selection.is_empty() {
                let command = json!({"objects": selection, "move": by});
                state.did(&command);
                cx.invoke_with("art.transform", command);
            }
        }
        // (Ctrl or Command: the one of the two selection tools that is not in use.)
        let inside = (tool == Tool::GroupSelection) != ui.input(|i| i.modifiers.command);
        let stage = cx.stage;
        // Two clicks on a text with the selection tool go into it.
        if free
            && matches!(tool, Tool::Selection | Tool::DirectSelection)
            && bae_ui::clicks::double_clicked(response)
            && let Some(at) = response.interact_pointer_pos()
            && let Some(hit) = pick::leaf(units, stage, screen.point_at(at), 0.0)
            && self.letters.go_into(stage, state, &hit, at)
        {
            state.tool = Tool::Type;
            return;
        }
        // Two clicks on something else: that is worked on alone; beside all of it no more.
        if free
            && tool == Tool::Selection
            && state.prefs.double_click
            && bae_ui::clicks::double_clicked(response)
            && let Some(at) = response.interact_pointer_pos()
        {
            let reach = select::REACH / screen.zoom;
            self.select.stop(cx, state);
            match pick::at(units, stage, screen.point_at(at), reach) {
                Some(hit) => state.go_into(stage, &hit),
                None => state.leave(stage, true),
            }
            return;
        }
        let escapes =
            !self.select.is_busy() && !types && ![Tool::Pen, Tool::Curvature].contains(&tool);
        if escapes && state.placing.is_empty() && bae_ui::panel_key_pressed(ui, egui::Key::Escape) {
            state.leave(stage, true);
        }
        // The pen is pressed on what is selected: that gets an anchor more or less.
        if tool == Tool::Pen
            && free
            && !self.edits
            && !self.pen.is_drawing()
            && response.contains_pointer()
            && ui.input(|i| i.pointer.primary_pressed())
            && let Some(at) = ui.input(|i| i.pointer.interact_pos())
            && let Some(mode) = {
                let at = screen.point_at(at);
                self.direct.pen(stage, units, state, at, screen.zoom)
            }
        {
            (self.direct.mode, self.edits) = (mode, true);
        }
        match tool {
            tool if tool.types() => {
                (self.letters).frame(ui, cx, response, screen, units, state, free);
            }
            Tool::MagicWand if free => {
                wand::pointer(ui, cx, response, screen, units, state);
            }
            Tool::DirectSelection
            | Tool::Lasso
            | Tool::AddAnchor
            | Tool::DeleteAnchor
            | Tool::AnchorPoint
            | Tool::Scissors
                if free || self.direct.is_busy() || self.corners.is_busy() =>
            {
                self.direct.mode = match tool {
                    Tool::Lasso => direct::Mode::Lasso,
                    Tool::AddAnchor => direct::Mode::Add,
                    Tool::DeleteAnchor => direct::Mode::Delete,
                    Tool::AnchorPoint => direct::Mode::Convert,
                    Tool::Scissors => direct::Mode::Cut,
                    _ => direct::Mode::Select,
                };
                let corners = tool == Tool::DirectSelection && !self.direct.is_busy();
                let direct = Some(&mut self.direct);
                if !(corners && (self.corners).pointer(ui, cx, response, screen, state, direct)) {
                    (self.direct).pointer(ui, cx, response, screen, units, state);
                }
            }
            Tool::Pen if self.edits => {
                (self.direct).pointer(ui, cx, response, screen, units, state);
                self.edits = ui.input(|i| i.pointer.primary_down());
            }
            Tool::Pen if free || self.pen.is_busy() => {
                (self.pen).pointer(ui, cx, response, screen, units, state);
            }
            Tool::Selection | Tool::GroupSelection
                if free
                    || self.select.is_busy()
                    || self.repeats.is_busy()
                    || self.corners.is_busy() =>
            {
                let handles = tool == Tool::Selection && !self.select.is_busy();
                let widgets = handles && !self.repeats.is_busy();
                if !(widgets && (self.corners).pointer(ui, cx, response, screen, state, None))
                    && !(handles && (self.repeats).pointer(ui, cx, response, screen, state))
                {
                    (self.select).pointer(ui, cx, response, screen, units, state, inside);
                }
            }
            Tool::ShapeBuilder if free || self.builder.is_busy() => {
                (self.builder).pointer(ui, cx, response, screen, state);
            }
            Tool::Pencil | Tool::Paintbrush if free || self.freehand.is_busy() => {
                (self.freehand).pointer(ui, cx, response, screen, tool, state);
            }
            Tool::FreeTransform if free || self.select.is_busy() || self.distort.is_busy() => {
                let corners = !self.select.is_busy();
                if !(corners && (self.distort).pointer(ui, cx, response, screen, state)) {
                    (self.select).pointer(ui, cx, response, screen, units, state, false);
                }
            }
            Tool::Curvature if free || self.curvature.is_busy() => {
                (self.curvature).pointer(ui, cx, response, screen, units, state);
            }
            Tool::Width if free || self.width.is_busy() => {
                (self.width).pointer(ui, cx, response, screen, units, state);
            }
            Tool::Measure if free || self.measure.is_busy() => {
                let units = state.units(cx.stage);
                self.measure.pointer(ui, response, screen, &units, state);
            }
            tool if tool.pushes() && (free || self.liquify.is_busy()) => {
                (self.liquify).pointer(ui, cx, response, screen, tool, state);
            }
            Tool::LivePaint if free || self.bucket.is_busy() => {
                (self.bucket).pointer(ui, cx, response, screen, units, state);
            }
            Tool::Reshape if free || self.pull.is_busy() => {
                (self.pull).pointer(ui, cx, response, screen, units, state);
            }
            Tool::Eraser
            | Tool::BlobBrush
            | Tool::Knife
            | Tool::PathEraser
            | Tool::Smooth
            | Tool::Join
                if free || self.rub.is_busy() =>
            {
                (self.rub).pointer(ui, cx, response, screen, tool, state);
            }
            Tool::Gradient if free || self.gradients.is_busy() => {
                (self.gradients).pointer(ui, cx, response, screen, units, state);
            }
            Tool::Eyedropper if free => {
                eyedropper::pointer(ui, cx, response, screen, units, state);
            }
            Tool::Blend if free => {
                crate::blends::pointer(ui, cx, response, screen, units, state);
            }
            Tool::Artboard if free || self.boards.is_busy() => {
                (self.boards).pointer(ui, cx, response, screen, state);
            }
            tool if tool.turns() && (free || self.turns.is_busy()) => {
                (self.turns).pointer(ui, cx, response, screen, units, state, tool);
            }
            tool if tool.draws() && (free || self.shapes.is_busy()) => {
                (self.shapes).pointer(ui, cx, response, screen, units, tool, state);
            }
            _ => {}
        }
        let painter = ui.painter().with_clip_rect(self.area);
        let pointer = ui.input(|i| i.pointer.interact_pos());
        let viewing = state.viewing;
        match tool {
            // (While something is made it is seen all the same.)
            _ if viewing.no_edges
                && !self.select.is_busy()
                && !self.direct.is_busy()
                && !self.pen.is_busy()
                && tool != Tool::Artboard => {}
            Tool::DirectSelection
            | Tool::Lasso
            | Tool::AddAnchor
            | Tool::DeleteAnchor
            | Tool::AnchorPoint
            | Tool::Scissors => {
                (self.direct).paint(&painter, stage, screen, state, pointer);
                if tool == Tool::DirectSelection && !self.direct.is_busy() {
                    let direct = Some(&self.direct);
                    (self.corners).paint(&painter, stage, screen, state, direct, pointer);
                }
            }
            Tool::Pen => {
                if !self.pen.is_drawing() {
                    (self.direct).paint(&painter, stage, screen, state, pointer);
                }
                let over = pointer.filter(|_| response.contains_pointer());
                let band = state.prefs.rubber_pen;
                self.pen.paint(&painter, stage, screen, over, band);
            }
            Tool::Curvature => {
                let over = pointer.filter(|_| response.contains_pointer());
                (self.curvature).paint(&painter, stage, screen, state, over);
            }
            tool if tool.types() && self.letters.is_open() => {}
            Tool::LivePaint => {
                let over = pointer.filter(|_| response.contains_pointer());
                self.bucket.paint(&painter, screen, state, over);
            }
            Tool::Artboard => (self.boards).paint(&painter, stage, screen, state, pointer),
            _ => {
                let bare = [
                    Tool::GroupSelection,
                    Tool::Gradient,
                    Tool::Width,
                    Tool::Reshape,
                ];
                let boxed = !bare.contains(&tool);
                let boxed = boxed && !tool.turns() && !viewing.no_box;
                (self.select).paint(&painter, stage, screen, state, pointer, boxed);
                if tool.turns() {
                    self.turns.paint(&painter, stage, screen, state);
                }
                if tool == Tool::FreeTransform {
                    self.distort.paint(&painter, screen);
                }
                if tool == Tool::Reshape {
                    self.pull.paint(&painter, screen, pointer);
                }
                if tool == Tool::Width {
                    (self.width).paint(&painter, stage, screen, state, pointer);
                }
                if tool == Tool::Selection {
                    (self.repeats).paint(&painter, stage, screen, state);
                    if !self.select.is_busy() {
                        (self.corners).paint(&painter, stage, screen, state, None, pointer);
                    }
                }
                if tool == Tool::Gradient && !viewing.no_annotator {
                    (self.gradients).paint(&painter, stage, screen, state);
                }
            }
        }
        if state.viewing.paint_gaps
            && let Some(drawing) = state.drawing(stage)
        {
            bucket::gaps(&painter, stage, &drawing, screen);
        }
        if let Some(found) = &state.finding.found {
            letters::mark(ui, stage, found, screen, self.area);
        }
        state.partly = direct && self.direct.is_partly();
        state.anchors = match direct {
            true => self.direct.anchors(),
            false => Vec::new(),
        };
    }

    /// The line above what is worked on alone: a step back, and the way there.
    fn way_back(&mut self, ui: &mut Ui, stage: &Stage) {
        let way = self.state.lock().way(stage);
        if way.is_empty() {
            return;
        }
        let bar = Rect::from_min_size(self.area.min, vec2(self.area.width(), BAR));
        ui.painter().rect_filled(bar, 0.0, color::PANEL);
        // (What is pressed here is not pressed on the canvas.)
        ui.interact(bar, ui.id().with("way"), Sense::click_and_drag());
        let mut asked = None;
        let ui = &mut ui.new_child(
            egui::UiBuilder::new()
                .max_rect(bar.shrink2(vec2(6.0, 0.0)))
                .layout(egui::Layout::left_to_right(egui::Align::Center)),
        );
        ui.set_clip_rect(bar);
        let says = tr("Back One Level");
        let back = bae_ui::form::icon_button(ui, bae_ui::Icon::ChevronLeft, 20.0, says);
        if back.on_hover_text(says).clicked() {
            self.state.lock().leave(stage, false);
        }
        let last = way.len() - 1;
        for (i, (one, name)) in way.into_iter().enumerate() {
            let text = egui::RichText::new(&name);
            let text = if i == last { text.strong() } else { text };
            let step = ui.add(egui::Button::new(text).frame(false).truncate());
            if step.clicked() && i < last {
                asked = Some(one);
            }
            if i < last {
                ui.label("›");
            }
        }
        if let Some(one) = asked {
            self.state.lock().back_to(stage, &one);
        }
    }

    fn empty(&self, ui: &mut Ui, cx: &mut PanelContext<'_>) {
        let area = ui.available_rect_before_wrap();
        ui.painter().rect_filled(area, 0.0, color::PANEL);
        let size = vec2(180.0, 28.0);
        let mut button = Rect::from_center_size(area.center(), size);
        let new = egui::Button::new(tr("New Document"));
        if ui.put(button, new).clicked() {
            cx.invoke_with("drawing.create", crate::names::new_drawing(cx.stage));
        }
        let mut state = self.state.lock();
        for (id, says, can) in [
            (crate::open::OPEN, "Open...", true),
            (REOPEN, "Reopen Closed Document", state.can_reopen(cx.stage)),
        ] {
            button = button.translate(vec2(0.0, size.y + 8.0));
            if can && ui.put(button, egui::Button::new(tr(says))).clicked() {
                match id {
                    REOPEN => state.reopen(cx.stage),
                    id => cx.invoke(id),
                }
            }
        }
    }
}

fn tiles_of(cx: &PanelContext<'_>) -> Option<Tiles> {
    let gpu = cx.resources.get::<Arc<GpuContext>>().cloned()?;
    let registry = cx
        .resources
        .get::<Arc<ViewportTextureRegistry>>()
        .cloned()?;
    let project = cx.resources.get().cloned().unwrap_or_default();
    let sources = || Box::new(sources::CanvasSources::new(project)) as Box<_>;
    let tiles = Tiles::new(gpu, registry, sources);
    tiles.map_err(|e| tracing::warn!("canvas: {e}")).ok()
}

/// The arrow keys: one step, with Shift ten.
fn nudge(ui: &Ui, cx: &PanelContext<'_>) -> Option<[f64; 2]> {
    let ways = [
        (egui::Key::ArrowLeft, [-1.0, 0.0]),
        (egui::Key::ArrowRight, [1.0, 0.0]),
        (egui::Key::ArrowUp, [0.0, -1.0]),
        (egui::Key::ArrowDown, [0.0, 1.0]),
    ];
    let mut ways = ways.into_iter();
    let (_, way) = ways.find(|(key, _)| bae_ui::panel_key_pressed(ui, *key))?;
    let far = if ui.input(|i| i.modifiers.shift) {
        10.0
    } else {
        1.0
    };
    cx.focused.then(|| way.map(|v: f64| v * far))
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
                match state.viewing.outline {
                    true => tr("Outline"),
                    false => tr("Preview"),
                }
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
        cx: &mut PanelContext<'_>,
    ) {
        let Ok(drawing) = PrimPath::new(key) else {
            return;
        };
        let mut state = self.state.lock();
        match action {
            DocumentTabAction::Select => state.show(drawing),
            DocumentTabAction::Close => {
                state.close(drawing);
                // (Nothing is asked, for nothing is lost.)
                let text = tr("The document stays in the project: File > Reopen Closed Document.");
                cx.invoke_with(bae_ui::action::ids::NOTICE, json!({ "text": text }));
            }
        }
    }

    fn ui(&mut self, ui: &mut Ui, cx: &mut PanelContext<'_>) {
        let drawing = self.state.lock().drawing(cx.stage);
        let Some(drawing) = drawing else {
            if !crate::open::dropped(ui, cx.resources, None).is_empty() {
                let text = tr("Make a document first, then put the picture on it.");
                cx.invoke_with(bae_ui::action::ids::NOTICE, json!({ "text": text }));
            }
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
        let (asked, tool) = {
            let mut state = self.state.lock();
            // (Another project has others.)
            self.looks.clone_from(&state.looks);
            (state.asked(), state.tool)
        };
        self.look(cx.stage, &drawing);
        for action in asked {
            match action.as_str() {
                ids::CLEAR => self.direct.delete(cx, &mut self.state.lock()),
                ids::GUIDES_SHOW
                | ids::GUIDES_LOCK
                | ids::GUIDES_MAKE
                | ids::GUIDES_RELEASE
                | ids::GUIDES_CLEAR => ruled::act(cx, &mut self.state.lock(), &action),
                action => self.act(action, cx.stage, &drawing),
            }
        }
        let tools = view::Tools {
            hand: tool == Tool::Hand,
            zoom: tool == Tool::Zoom,
            // (A shape that is being drawn goes with the pointer.)
            busy: self.shapes.is_busy(),
        };
        let mut look = self.look(cx.stage, &drawing);
        let taken = view::navigate(ui, &response, self.area, &mut look, tools, view::DRAWING);
        self.looks.insert(drawing.clone(), look);
        let isolated = self.state.lock().isolated(cx.stage);
        self.paint(ui, cx, &drawing, isolated.as_ref());
        let from = isolated.as_ref().map_or([0.0; 2], |i| i.at);
        // (A symbol has no guides; those of the drawing are elsewhere.)
        let in_symbol = isolated
            .as_ref()
            .is_some_and(|i| query::is_apart(cx.stage, &i.path));
        let screen = self.screen(ui, &drawing, from);
        {
            let mut state = self.state.lock();
            state.looks.clone_from(&self.looks);
            let pointer = response.hover_pos();
            state.pointer = pointer.zip(screen).map(|(p, screen)| screen.point_at(p));
            match state.guide_lines.hidden || in_symbol {
                true => state.lines = ruled::Lines::default(),
                false => {
                    let mut lines = std::mem::take(&mut state.lines);
                    lines.look(cx.stage, &drawing);
                    state.lines = lines;
                }
            }
            if let Some(screen) = screen {
                let selection = state.selection(cx.stage);
                let p = ui.painter().with_clip_rect(self.area);
                if state.viewing.grid && !state.viewing.trim {
                    viewing::paint_grid(
                        &p,
                        screen,
                        viewing::zero(cx.stage, &drawing),
                        &state.prefs,
                    );
                }
                if !in_symbol && !state.viewing.trim {
                    state
                        .lines
                        .paint(&p, screen, &selection, state.prefs.guides());
                    (self.pulled).frame(ui, cx, self.area, screen, &mut state);
                }
            }
        }
        let tiles = match isolated {
            Some(_) => self.inner.as_ref(),
            None => self.tiles.as_ref(),
        };
        let (Some(screen), Some(tiles)) = (screen, tiles) else {
            return;
        };
        let units = tiles.units();
        let at = ui.input(|i| i.pointer.latest_pos());
        let at = at.filter(|at| self.area.contains(*at));
        let at = screen.point_at(at.unwrap_or(self.area.center()));
        let dropped = crate::open::dropped(ui, cx.resources, Some([at.x, at.y]));
        if !dropped.is_empty() {
            placing::drop_at(cx, &mut self.state.lock(), at, dropped);
        }
        self.work(ui, cx, &response, screen, &units, !taken);
        // (While a text is typed the right button is not for objects.)
        if response.secondary_clicked() && !self.letters.is_open() {
            let mut state = self.state.lock();
            let at = response.interact_pointer_pos();
            let hit = at.and_then(|at| {
                let reach = select::REACH / screen.zoom;
                pick::at(&units, cx.stage, screen.point_at(at), reach)
            });
            crate::context::choose(cx.stage, &mut state, hit);
            let selection = state.selection(cx.stage);
            self.context = crate::context::of(cx.stage, &selection);
        }
        if !self.letters.is_open() {
            egui::Popup::context_menu(&response)
                .show(|ui| crate::context::menu(ui, cx, self.context));
        }
        self.way_back(ui, cx.stage);
    }

    fn save_state(&self) -> Option<serde_json::Value> {
        Some(json!({ "rulers": self.state.lock().rulers }))
    }
}
