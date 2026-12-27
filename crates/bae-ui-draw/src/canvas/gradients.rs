//! The gradient tool: a drag over what is selected says where its gradient begins and ends; the ends
//! of the one that is there can be dragged.
// Covers in part: `ai:tool/Adobe Gradient Vector Tool`: no stops on the line, one gradient for each object, not compared with Illustrator in a window yet

use bae_draw::{pick, place, units::Units};
use bae_model::{PrimPath, PrimType, Stage};
use bae_ui::PanelContext;
use bae_ui_panels::table::Step;
use bae_ui_panels::view::Screen;
use bae_vector::kurbo::Point;
use egui::{Color32, CursorIcon, Key, Painter, Stroke, Ui};
use serde_json::json;

use super::select::along;
use crate::gradient::Of;
use crate::paint::{self, Shows};
use crate::state::DrawState;

/// Points of the screen: how near an end is taken hold of, and how far a drag goes at least.
const NEAR: f32 = 7.0;
const FAR: f32 = 3.0;

#[derive(Clone, Copy, Debug, PartialEq)]
enum What {
    /// A new one from where the button went down.
    New,
    Start,
    End,
}

#[derive(Debug, Default)]
pub struct Gradients {
    doing: Option<(Point, What)>,
    /// Both ends before one of them is dragged.
    ends: Option<[Point; 2]>,
    /// What each path had before: while something is shown it has that.
    had: Vec<(PrimPath, Option<Of>)>,
    shows: Shows,
}

/// The paths of what is selected.
fn paths(stage: &Stage, state: &mut DrawState) -> Vec<PrimPath> {
    let seen = state.seen(stage);
    let all = seen.painted().iter();
    let is_path = |p: &&PrimPath| stage.prim(p).is_some_and(|v| v.is_a(&PrimType::ART_PATH));
    all.filter(is_path).cloned().collect()
}

impl Gradients {
    pub fn is_busy(&self) -> bool {
        self.doing.is_some()
    }

    pub fn stop(&mut self, cx: &mut PanelContext<'_>) {
        self.doing = None;
        self.shows.run(cx, Vec::new(), Step::Back);
    }

    /// Where the gradient of the first one that has one begins and ends, in the drawing.
    fn there(stage: &Stage, paths: &[PrimPath], item: &str) -> Option<[Point; 2]> {
        paths.iter().find_map(|path| {
            let view = stage.prim(path)?;
            let to = place::in_drawing(stage, path);
            Some(Of::ends(&view, item)?.map(|p| to * p))
        })
    }

    /// One frame of the pointer over the canvas.
    pub fn pointer(
        &mut self,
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
        let (pressed, down, at, keys, escape) = ui.input(|i| {
            let p = &i.pointer;
            (
                p.primary_pressed(),
                p.primary_down(),
                p.interact_pos(),
                i.modifiers,
                i.key_pressed(Key::Escape),
            )
        });
        if escape && self.is_busy() {
            return self.stop(cx);
        }
        let Some(at) = at else { return };
        let to = screen.point_at(at);
        let item = paint::item(state.stroke_in_front);
        let Some((from, what)) = self.doing else {
            if !pressed || !response.contains_pointer() {
                return;
            }
            // (Nothing is selected: what is under it is.)
            if state.selection(cx.stage).is_empty()
                && let Some(hit) = pick::leaf(units, cx.stage, to, 3.0 / screen.zoom)
            {
                state.select(vec![hit]);
            }
            let paths = paths(cx.stage, state);
            let ends = Self::there(cx.stage, &paths, item);
            let had = paths.into_iter().map(|path| {
                let of = cx.stage.prim(&path).and_then(|v| Of::read(&v, item));
                (path, of)
            });
            self.had = had.collect();
            let near = |p: Point| (screen.place_of(p) - at).length() <= NEAR;
            let what = match ends {
                Some([_, end]) if near(end) => What::End,
                Some([start, _]) if near(start) => What::Start,
                _ => What::New,
            };
            (self.doing, self.ends) = (Some((to, what)), ends);
            return;
        };
        let far = (screen.place_of(from) - at).length() > FAR;
        if !down {
            self.doing = None;
        }
        if !far && !self.shows.is_on() {
            return;
        }
        let ends = match (what, self.ends) {
            (What::Start, Some([_, end])) => [held(end, to, keys.shift), end],
            (What::End, Some([start, _])) => [start, held(start, to, keys.shift)],
            _ => [from, held(from, to, keys.shift)],
        };
        let step = if down { Step::Going } else { Step::Done };
        // What has none gets the one of what is drawn next.
        let next = Of::next(&state.paint, item).unwrap_or_default();
        let mut all = Vec::new();
        for (path, was) in &self.had {
            let own = place::in_drawing(cx.stage, path).inverse();
            let of = was.clone().unwrap_or_else(|| next.clone());
            let ends = ends.map(|p| own * p);
            let mut set: std::collections::BTreeMap<_, _> =
                of.between(item, ends[0], ends[1]).into_iter().collect();
            if was.is_none() {
                set.extend(of.paint(item));
            }
            all.push(("art.set_look", json!({"objects": [path], "set": set})));
        }
        self.shows.run(cx, all, step);
    }

    /// The line from where it begins to where it ends.
    pub fn paint(&self, p: &Painter, stage: &Stage, screen: Screen, state: &mut DrawState) {
        let item = paint::item(state.stroke_in_front);
        let Some(ends) = Self::there(stage, &paths(stage, state), item) else {
            return;
        };
        let [start, end] = ends.map(|p| screen.place_of(p));
        let (dark, light) = (Color32::BLACK, Color32::WHITE);
        p.line_segment([start, end], Stroke::new(3.0, dark));
        p.line_segment([start, end], Stroke::new(1.0, light));
        p.circle(start, 5.0, light, Stroke::new(1.0, dark));
        let square = egui::Rect::from_center_size(end, egui::Vec2::splat(8.0));
        let line = Stroke::new(1.0, dark);
        p.rect(square, 0.0, light, line, egui::StrokeKind::Middle);
    }
}

/// With Shift in steps of an eighth around `about`.
fn held(about: Point, to: Point, shift: bool) -> Point {
    match shift {
        true => about + along(to - about, 45.0),
        false => to,
    }
}
