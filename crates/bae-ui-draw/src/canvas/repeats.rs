//! The handles of a repeat that is selected: the point it goes around, the sides of a grid, the line
//! of a mirror and its ends.

use bae_draw::place;
use bae_draw::repeat::Repeat;
use bae_model::{PrimPath, Stage};
use bae_ui::PanelContext;
use bae_ui_panels::table::Step;
use bae_ui_panels::view::Screen;
use bae_vector::kurbo::{Affine, Point, Vec2};
use egui::{Color32, CursorIcon, Key, Painter, Stroke, Ui};
use serde_json::json;

use super::select::along;
use crate::paint::Shows;
use crate::state::DrawState;

/// Points of the screen: how near a handle is taken hold of, and how far the line of a mirror goes
/// beyond the artwork.
const NEAR: f32 = 7.0;
const BEYOND: f64 = 24.0;

#[derive(Clone, Copy, Debug, PartialEq)]
enum What {
    /// The point it goes around, or the middle of the mirror's line.
    Middle,
    /// Left, top, right, bottom.
    Side(usize),
    /// Of the mirror's line.
    End,
}

/// A repeat as it was when a handle was taken hold of.
#[derive(Clone, Debug)]
struct Held {
    art: PrimPath,
    what: What,
    was: Repeat,
    /// From its coordinates to the drawing's.
    to: Affine,
}

#[derive(Debug, Default)]
pub struct Repeats {
    held: Option<Held>,
    shows: Shows,
}

/// The one that is selected, alone.
fn selected(stage: &Stage, state: &mut DrawState) -> Option<(PrimPath, Repeat)> {
    let [art] = <[PrimPath; 1]>::try_from(state.selection(stage)).ok()?;
    let repeat = Repeat::of(&stage.prim(&art)?)?;
    Some((art, repeat))
}

/// Its handles in the drawing, and the line of a mirror.
fn handles(
    stage: &Stage,
    art: &PrimPath,
    repeat: &Repeat,
    screen: Screen,
) -> (Vec<(What, Point)>, Option<[Point; 2]>) {
    let to = place::in_drawing(stage, art);
    match *repeat {
        Repeat::Radial { middle, .. } => (vec![(What::Middle, to * middle)], None),
        Repeat::Grid { area, .. } => {
            let (x, y) = (area.center().x, area.center().y);
            let sides = [(area.x0, y), (x, area.y0), (area.x1, y), (x, area.y1)];
            let one = |(i, (x, y))| (What::Side(i), to * Point::new(x, y));
            (sides.into_iter().enumerate().map(one).collect(), None)
        }
        Repeat::Mirror { through, angle } => {
            let inside = crate::repeats::inside(stage, art).unwrap_or_default();
            let half = inside.width().max(inside.height()) / 2.0 + BEYOND / screen.zoom;
            let way = Vec2::from_angle(-angle.to_radians()) * half;
            let ends = [through - way, through + way].map(|p| to * p);
            let mut all = vec![(What::Middle, to * through)];
            all.extend(ends.map(|p| (What::End, p)));
            (all, Some(ends))
        }
    }
}

impl Repeats {
    pub fn is_busy(&self) -> bool {
        self.held.is_some()
    }

    pub fn stop(&mut self, cx: &mut PanelContext<'_>) {
        self.held = None;
        self.shows.run(cx, Vec::new(), Step::Back);
    }

    /// One frame of the pointer over the canvas with the selection tool. `true`: it is at a handle,
    /// and nothing else is to be done with it.
    pub fn pointer(
        &mut self,
        ui: &Ui,
        cx: &mut PanelContext<'_>,
        response: &egui::Response,
        screen: Screen,
        state: &mut DrawState,
    ) -> bool {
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
            self.stop(cx);
            return true;
        }
        let Some(at) = at else { return self.is_busy() };
        let Some(held) = self.held.clone() else {
            let Some((art, was)) = selected(cx.stage, state) else {
                return false;
            };
            if !response.contains_pointer() {
                return false;
            }
            let (all, _) = handles(cx.stage, &art, &was, screen);
            let near = |(_, p): &&(What, Point)| (screen.place_of(*p) - at).length() <= NEAR;
            let Some((what, _)) = all.iter().find(near) else {
                return false;
            };
            let what = *what;
            ui.ctx().set_cursor_icon(CursorIcon::Grab);
            if pressed {
                let to = place::in_drawing(cx.stage, &art);
                self.held = Some(Held { art, what, was, to });
            }
            return true;
        };
        ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
        if held.to.determinant() == 0.0 {
            self.held = None;
            return true;
        }
        let point = held.to.inverse() * screen.point_at(at);
        let in_drawing = |p: Point| {
            let p = held.to * p;
            [p.x, p.y]
        };
        let mut params = json!({"objects": [held.art]});
        match (held.what, held.was) {
            (What::Side(i), Repeat::Grid { area, .. }) => {
                let mut sides = [area.x0, area.y0, area.x1, area.y1];
                let new = if i % 2 == 0 { point.x } else { point.y };
                // (It does not turn inside out.)
                sides[i] = match i < 2 {
                    true => new.min(sides[i + 2]),
                    false => new.max(sides[i - 2]),
                };
                let [x0, y0, x1, y1] = sides;
                params["at"] = json!(in_drawing(Point::new(x0, y0)));
                params["size"] = json!([x1 - x0, y1 - y0]);
            }
            (What::End, Repeat::Mirror { through, .. }) => {
                let mut way = point - through;
                if keys.shift {
                    way = along(way, 45.0);
                }
                // (A line has no beginning: from 0 to 180 all of them are there.)
                let angle = (-way.atan2().to_degrees()).rem_euclid(180.0);
                params["axis"] = json!((angle * 100.0).round() / 100.0);
            }
            _ => params["at"] = json!(in_drawing(point)),
        }
        let step = if down { Step::Going } else { Step::Done };
        self.shows.run(cx, vec![("repeat.set", params)], step);
        if !down {
            self.held = None;
        }
        true
    }

    pub fn paint(&self, p: &Painter, stage: &Stage, screen: Screen, state: &mut DrawState) {
        let Some((art, repeat)) = selected(stage, state) else {
            return;
        };
        let blue = Color32::from_rgb(79, 128, 255);
        let (all, line) = handles(stage, &art, &repeat, screen);
        if let Some(ends) = line {
            let ends = ends.map(|p| screen.place_of(p));
            p.line_segment(ends, Stroke::new(1.0, blue));
        }
        if let Repeat::Grid { area, .. } = repeat {
            let to = place::in_drawing(stage, &art);
            let corners = [
                (area.x0, area.y0),
                (area.x1, area.y0),
                (area.x1, area.y1),
                (area.x0, area.y1),
            ];
            let corners = corners.map(|(x, y)| screen.place_of(to * Point::new(x, y)));
            let line = Stroke::new(1.0, blue);
            p.add(egui::Shape::closed_line(corners.to_vec(), line));
        }
        for (what, at) in all {
            let radius = if what == What::Middle { 5.0 } else { 4.0 };
            let line = Stroke::new(1.0, blue);
            p.circle(screen.place_of(at), radius, Color32::WHITE, line);
        }
    }
}
