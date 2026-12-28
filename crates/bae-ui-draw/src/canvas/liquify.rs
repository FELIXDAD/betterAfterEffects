//! The tools that push outlines about: warp, twirl, pucker, bloat, scallop, crystallize, wrinkle.
//! They work while the button is down, also when the pointer stays where it is.
// Covers in part: `ai:tool/Adobe Warp Tool`, `ai:tool/Adobe New Twirl Tool`, `ai:tool/Adobe Pucker Tool`, `ai:tool/Adobe Bloat Tool`: how fast they work is not compared with Illustrator, no pen pressure
// Covers in part: `ai:tool/Adobe Scallop Tool`, `ai:tool/Adobe Cyrstallize Tool`, `ai:tool/Adobe Wrinkle Tool`: folds lie elsewhere than in Illustrator, and always change the outline itself

use bae_draw::liquify::{Brush, Push, Soft, Stay};
use bae_draw::{commands, place, shape};
use bae_model::PrimPath;
use bae_ui::PanelContext;
use bae_ui_panels::view::Screen;
use bae_vector::kurbo::{self, Point, Shape as _};
use egui::{Color32, CursorIcon, Key, Stroke, Ui};
use serde_json::json;

use crate::state::DrawState;
use crate::tools::Tool;

const BLUE: Color32 = Color32::from_rgb(79, 128, 255);

/// A path that the brush came near to.
#[derive(Debug)]
struct Held {
    path: PrimPath,
    soft: Soft,
}

#[derive(Debug, Default)]
pub struct Liquify {
    /// Where the brush was and for how long; none: the button is up.
    way: Vec<Stay>,
    /// Those that can be changed, and those of them that are.
    open: Vec<PrimPath>,
    held: Vec<Held>,
    /// Alt: the brush gets another size, from there.
    sizes: Option<(egui::Pos2, [f64; 2])>,
}

/// The window with the options of a tool, and what it does.
fn of_tool(tool: Tool) -> Option<(&'static str, Push)> {
    Some(match tool {
        Tool::Warp => ("ai.tool.warp", Push::Warp),
        Tool::Twirl => ("ai.tool.twirl", Push::Twirl),
        Tool::Pucker => ("ai.tool.pucker", Push::Pucker),
        Tool::Bloat => ("ai.tool.bloat", Push::Bloat),
        Tool::Scallop => ("ai.tool.scallop", Push::Scallop),
        Tool::Crystallize => ("ai.tool.crystallize", Push::Crystallize),
        Tool::Wrinkle => ("ai.tool.wrinkle", Push::Wrinkle),
        _ => return None,
    })
}

fn brush(state: &DrawState, window: &str, push: Push) -> Brush {
    let usual = Brush::default();
    let options = &state.tool_options;
    let of = |id: &str, usual: f64| options.number(window, id, usual);
    let on = |id: &str| options.is_on(window, id, true);
    Brush {
        push,
        width: of("width", usual.width),
        height: of("height", usual.height),
        angle: of("angle", usual.angle),
        intensity: of("intensity", usual.intensity),
        detail: if on("detail_on") {
            of("detail", usual.detail)
        } else {
            1.0
        },
        simplify: if on("simplify_on") {
            of("simplify", usual.simplify)
        } else {
            0.2
        },
        // (The number is for a turn of the brush, not for a second.)
        twirl: of("twirl", usual.twirl) * 3.0,
        complexity: of("complexity", usual.complexity),
        horizontal: of("horizontal", usual.horizontal),
        vertical: of("vertical", usual.vertical),
    }
}

/// `path` on the screen.
fn lines(path: &kurbo::BezPath, screen: Screen) -> Vec<Vec<egui::Pos2>> {
    let mut out: Vec<Vec<egui::Pos2>> = Vec::new();
    kurbo::flatten(path, 0.3 / screen.zoom, |el| {
        use kurbo::PathEl;
        match (el, out.last_mut()) {
            (PathEl::MoveTo(p), _) => out.push(vec![screen.place_of(p)]),
            (PathEl::LineTo(p), Some(now)) => now.push(screen.place_of(p)),
            (PathEl::ClosePath, Some(now)) => now.extend(now.first().copied()),
            _ => {}
        }
    });
    out
}

impl Liquify {
    pub fn is_busy(&self) -> bool {
        !self.way.is_empty() || self.sizes.is_some()
    }

    pub fn stop(&mut self) {
        self.way.clear();
        self.open.clear();
        self.held.clear();
        self.sizes = None;
    }

    /// One frame of the pointer over the canvas.
    pub fn pointer(
        &mut self,
        ui: &Ui,
        cx: &mut PanelContext<'_>,
        response: &egui::Response,
        screen: Screen,
        tool: Tool,
        state: &mut DrawState,
    ) {
        let Some((window, push)) = of_tool(tool) else {
            return;
        };
        let brush = brush(state, window, push);
        let (pressed, down, at, keys, escape, dt) = ui.input(|i| {
            let p = &i.pointer;
            (
                p.primary_pressed(),
                p.primary_down(),
                p.interact_pos(),
                i.modifiers,
                i.key_pressed(Key::Escape),
                f64::from(i.stable_dt).min(0.1),
            )
        });
        if escape && self.is_busy() {
            return self.stop();
        }
        let Some(at) = at else { return };
        let over = response.contains_pointer() || self.is_busy();
        if over && state.tool_options.is_on(window, "show_size", true) {
            ui.ctx().set_cursor_icon(CursorIcon::None);
            self.paint_brush(ui, response, &brush, screen, at);
        } else if over {
            ui.ctx().set_cursor_icon(CursorIcon::Crosshair);
        }
        let point = screen.point_at(at);
        // Alt and a drag: the brush is another size; with Shift as wide as high.
        if let Some((from, [w, h])) = self.sizes {
            let by = (at - from) / screen.zoom as f32 * 2.0;
            let (mut w, mut h) = (w + f64::from(by.x), h - f64::from(by.y));
            if keys.shift {
                (w, h) = (w.max(h), w.max(h));
            }
            for (id, value) in [("width", w), ("height", h)] {
                let value = value.clamp(1.0, 1000.0).round();
                state.tool_options.set(window, id, json!(value));
            }
            if !down {
                self.sizes = None;
            }
            return;
        }
        if self.way.is_empty() {
            if !pressed || !response.contains_pointer() {
                return;
            }
            if keys.alt {
                self.sizes = Some((at, [brush.width, brush.height]));
                return;
            }
            self.open = super::rub::reached(cx, state);
            self.held.clear();
        } else if !down {
            let way: Vec<[f64; 3]> = self.way.iter().map(|s| [s.at.x, s.at.y, s.time]).collect();
            let touched = self.held.iter().filter(|held| held.soft.is_touched());
            let objects: Vec<PrimPath> = touched.map(|held| held.path.clone()).collect();
            self.stop();
            if !objects.is_empty() {
                let params = json!({"objects": objects, "brush": brush, "way": way});
                cx.invoke_with("art.push", params);
            }
            return;
        }
        let last = self.way.last().map_or(point, |stay| stay.at);
        let now = Stay {
            at: point,
            time: dt,
        };
        self.way.push(now);
        self.near(cx, &brush, last, point);
        for held in &mut self.held {
            held.soft.push(&brush, last, now);
        }
        // (It goes on while nothing else happens.)
        ui.ctx().request_repaint();
        let p = ui.painter().with_clip_rect(response.rect);
        let line = Stroke::new(1.0, BLUE);
        for held in self.held.iter().filter(|held| held.soft.is_touched()) {
            for points in lines(&held.soft.path(), screen) {
                p.add(egui::Shape::line(points, line));
            }
        }
    }

    /// Takes hold of the paths that the brush comes near to now. (What it was near to before it
    /// had to be taken along from the beginning: the command does that, too.)
    fn near(&mut self, cx: &PanelContext<'_>, brush: &Brush, last: Point, now: Point) {
        let area = brush.covers(last).union(brush.covers(now));
        let mut left = Vec::new();
        for path in std::mem::take(&mut self.open) {
            let Some(view) = cx.stage.prim(&path) else {
                continue;
            };
            let to = place::in_drawing(cx.stage, &path);
            let outline = shape::outline(&view).unwrap_or_default();
            let there = to * place::bez_path(&outline);
            if !there.bounding_box().overlaps(area) {
                left.push(path);
                continue;
            }
            let outline = commands::new_outline(&there);
            let soft = Soft::new(&outline);
            self.held.push(Held { path, soft });
        }
        self.open = left;
    }

    fn paint_brush(
        &self,
        ui: &Ui,
        response: &egui::Response,
        brush: &Brush,
        screen: Screen,
        at: egui::Pos2,
    ) {
        let middle = screen.point_at(at);
        let radii = (brush.width / 2.0, brush.height / 2.0);
        let ellipse = kurbo::Ellipse::new(middle, radii, -brush.angle.to_radians());
        let p = ui.painter().with_clip_rect(response.rect);
        for points in lines(&ellipse.to_path(0.1 / screen.zoom), screen) {
            let wide = Stroke::new(2.0, Color32::WHITE);
            p.add(egui::Shape::line(points.clone(), wide));
            p.add(egui::Shape::line(points, Stroke::new(1.0, Color32::BLACK)));
        }
    }
}
