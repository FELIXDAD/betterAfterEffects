//! The tools that turn, mirror, scale and slant what is selected about a point: a click says which,
//! a drag does it, a click with Alt asks for the numbers.
// Covers in part: `ai:tool/Adobe Rotate Tool`, `ai:tool/Adobe Reflect Tool`, `ai:tool/Adobe Scale Tool`: not compared with Illustrator in a window yet
// Covers in part: `ai:tool/Adobe Shear Tool`: only across and down, not compared with Illustrator in a window yet

use bae_draw::pick;
use bae_draw::units::Units;
use bae_model::{PrimPath, Stage};
use bae_ui::PanelContext;
use bae_ui_panels::view::Screen;
use bae_vector::kurbo::{Point, Vec2};
use egui::{Color32, CursorIcon, Key, Modifiers, Stroke, Ui, vec2};
use serde_json::{Value as Json, json};

use super::select::{Dragged, REACH};
use crate::state::DrawState;
use crate::tools::Tool;

/// Points the pointer goes before it is a drag.
const FAR: f32 = 3.0;

#[derive(Debug, Default)]
pub struct Turns {
    /// The point that was chosen, and what for: of something else it is the middle again.
    about: Option<(Vec<PrimPath>, Point)>,
    down: Option<Down>,
    dragged: Dragged,
}

/// The button is down.
#[derive(Clone, Copy, Debug)]
struct Down {
    at: Point,
    /// The point as it was then: what is dragged takes its middle along. `None`: nothing is
    /// selected.
    about: Option<Point>,
    /// The pointer went away from there.
    moved: bool,
}

impl Turns {
    pub fn is_busy(&self) -> bool {
        self.down.is_some_and(|down| down.moved)
    }

    /// Nothing comes of what is being done.
    pub fn stop(&mut self, cx: &mut PanelContext<'_>, state: &mut DrawState) {
        self.dragged.stop(cx, state);
        self.down = None;
    }

    fn about(&self, stage: &Stage, state: &mut DrawState) -> Option<Point> {
        let selection = state.selection(stage);
        match &self.about {
            Some((of, about)) if *of == selection => Some(*about),
            _ => Some(state.frame(stage)?.at([0.5; 2])),
        }
    }

    /// One frame of the pointer over the canvas with `tool`.
    #[allow(clippy::too_many_arguments)]
    pub fn pointer(
        &mut self,
        ui: &Ui,
        cx: &mut PanelContext<'_>,
        response: &egui::Response,
        screen: Screen,
        units: &Units,
        state: &mut DrawState,
        tool: Tool,
    ) {
        if response.hovered() {
            ui.ctx().set_cursor_icon(CursorIcon::Crosshair);
        }
        let (pressed, down, at, keys, escape) = ui.input(|i| {
            let p = &i.pointer;
            let escape = i.key_pressed(Key::Escape);
            (
                p.primary_pressed(),
                p.primary_down(),
                p.interact_pos(),
                i.modifiers,
                escape,
            )
        });
        let Some(at) = at else { return };
        let to = screen.point_at(at);
        let selection = state.selection(cx.stage);
        let Some(mut begun) = self.down else {
            if pressed && response.contains_pointer() {
                self.down = Some(Down {
                    at: to,
                    about: self.about(cx.stage, state),
                    moved: false,
                });
            }
            return;
        };
        if escape {
            return self.stop(cx, state);
        }
        begun.moved |= (screen.place_of(begun.at) - at).length() > FAR;
        self.down = down.then_some(begun);
        let Some(about) = begun.about else {
            // (Without anything selected a click selects.)
            if !down {
                let hit = pick::at(units, cx.stage, to, REACH / screen.zoom);
                state.select(hit.into_iter().collect());
            }
            return;
        };
        if begun.moved {
            let Some(mut command) = dragged(tool, about, begun.at, to, keys.shift) else {
                return;
            };
            command["about"] = json!([about.x, about.y]);
            let dragged = &mut self.dragged;
            dragged.step(ui, cx, units, state, &selection, command, keys.alt, down);
        } else if !down {
            if let Some(command) = self.click(cx, selection, to, keys, tool, about) {
                state.did(&command);
                cx.invoke_with("art.transform", command);
            }
        }
    }

    /// What it does to the selection, if it does something.
    fn click(
        &mut self,
        cx: &mut PanelContext<'_>,
        selection: Vec<PrimPath>,
        at: Point,
        keys: Modifiers,
        tool: Tool,
        about: Point,
    ) -> Option<Json> {
        let chosen = matches!(&self.about, Some((of, _)) if *of == selection);
        if keys.alt {
            self.about = Some((selection, at));
            if let Some(dialog) = dialog(tool) {
                cx.invoke_with(dialog, json!({"about": [at.x, at.y]}));
            }
        } else if tool == Tool::Reflect && chosen && at.distance(about) > 1e-6 {
            // The second click is the other point of the axis.
            let mut command = mirrored(at - about, keys.shift);
            command["objects"] = json!(selection);
            command["about"] = json!([about.x, about.y]);
            self.about = None;
            return Some(command);
        } else {
            self.about = Some((selection, at));
        }
        None
    }

    /// The point all goes about.
    pub fn paint(&self, p: &egui::Painter, stage: &Stage, screen: Screen, state: &mut DrawState) {
        // (While it is dragged the middle goes with it: it stays where it was.)
        let Some(about) = self.about(stage, state).filter(|_| !self.is_busy()) else {
            return;
        };
        let at = screen.place_of(about);
        let line = Stroke::new(1.0, Color32::from_rgb(79, 128, 255));
        p.circle_stroke(at, 3.0, line);
        for by in [
            vec2(1.0, 0.0),
            vec2(-1.0, 0.0),
            vec2(0.0, 1.0),
            vec2(0.0, -1.0),
        ] {
            p.line_segment([at + by * 3.0, at + by * 7.0], line);
        }
    }
}

fn dialog(tool: Tool) -> Option<&'static str> {
    Some(match tool {
        Tool::Rotate => "ai.rotate",
        Tool::Reflect => "ai.reflect",
        Tool::Scale => "ai.scale",
        Tool::Shear => "ai.shear",
        _ => return None,
    })
}

/// In steps of 45 degrees.
fn even(angle: f64) -> f64 {
    (angle / 45.0).round() * 45.0
}

/// Mirrored about a line that goes that way.
fn mirrored(way: Vec2, straight: bool) -> Json {
    let angle = way.atan2().to_degrees();
    let angle = if straight { even(angle) } else { angle };
    json!({"scale": [100.0, -100.0], "scale_axis": angle})
}

/// What `tool` does when it is dragged from `from` to `to`. `None`: nothing would be left.
fn dragged(tool: Tool, about: Point, from: Point, to: Point, shift: bool) -> Option<Json> {
    let (was, now) = (from - about, to - about);
    let by = to - from;
    Some(match tool {
        Tool::Rotate => {
            let angle = (now.atan2() - was.atan2()).to_degrees();
            let angle = if shift { even(angle) } else { angle };
            json!({"rotate": angle})
        }
        Tool::Reflect => mirrored(now, shift),
        Tool::Scale => {
            let ratio = |now: f64, was: f64| {
                let far = was.abs() > 1e-6 && now.abs() > 1e-6;
                if far { now / was } else { 1.0 }
            };
            let each = [ratio(now.x, was.x), ratio(now.y, was.y)];
            // With Shift: as the pointer goes, across, down, or both alike.
            let scale = match (shift, even(by.atan2().to_degrees()).abs()) {
                (false, _) => each,
                (true, 0.0 | 180.0) => [each[0], 1.0],
                (true, 90.0) => [1.0, each[1]],
                _ => [ratio(now.hypot(), was.hypot()); 2],
            };
            json!({"scale": scale.map(|v| v * 100.0)})
        }
        Tool::Shear => {
            let across = by.x.abs() >= by.y.abs();
            let (slides, far) = match across {
                true => (by.x, was.y),
                false => (by.y, was.x),
            };
            if far.abs() < 1e-6 {
                return None;
            }
            let angle = (slides / far).atan().to_degrees().clamp(-89.0, 89.0);
            // (The angle leans the other way across.)
            match across {
                true => json!({"shear": -angle, "shear_axis": 0.0}),
                false => json!({"shear": angle, "shear_axis": 90.0}),
            }
        }
        _ => return None,
    })
}
