//! The free transform tool: as the selection tool with its box; with Ctrl or Command a corner goes
//! its own way, with Shift and Alt, too, the one beside it goes the other way (perspective).
// Covers in part: `ai:tool/Adobe Free Transform Tool`: by keys, without the little bar with the four ways, texts and pictures are not distorted, not compared with Illustrator in a window yet

use bae_model::{PrimPath, Stage};
use bae_ui::PanelContext;
use bae_ui_panels::table::Step;
use bae_ui_panels::view::Screen;
use bae_vector::kurbo::{Point, Vec2};
use egui::{Color32, CursorIcon, Key, Painter, Stroke, Ui};
use serde_json::json;

use super::select::Frame;
use crate::paint::Shows;
use crate::state::DrawState;

/// Points of the screen: how near a corner is taken hold of.
const NEAR: f32 = 7.0;
/// From the left top one on, clockwise.
const CORNERS: [[f64; 2]; 4] = [[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]];

#[derive(Debug)]
struct Held {
    corner: usize,
    objects: Vec<PrimPath>,
    from: [Point; 4],
    now: [Point; 4],
}

#[derive(Debug, Default)]
pub struct Distort {
    held: Option<Held>,
    shows: Shows,
}

fn corners(stage: &Stage, objects: &[PrimPath]) -> Option<[Point; 4]> {
    let frame = Frame::of(stage, objects)?;
    Some(CORNERS.map(|at| frame.at(at)))
}

/// Where the corners are when `corner` goes to `to`. `perspective`: the one beside it, on the side
/// that is longer in this direction, goes as far the other way.
fn moved(from: [Point; 4], corner: usize, to: Point, perspective: bool) -> [Point; 4] {
    let mut now = from;
    if !perspective {
        now[corner] = to;
        return now;
    }
    let by = to - from[corner];
    // (The next corner clockwise is across for the first and the third, down for the others.)
    let (next, last) = ((corner + 1) % 4, (corner + 3) % 4);
    let way = |other: usize| (from[other] - from[corner]).normalize();
    let part = |other: usize| by.dot(way(other));
    let other = match part(next).abs() >= part(last).abs() {
        true => next,
        false => last,
    };
    let along: Vec2 = way(other) * part(other);
    now[corner] = from[corner] + along;
    now[other] = from[other] - along;
    now
}

impl Distort {
    pub fn is_busy(&self) -> bool {
        self.held.is_some()
    }

    pub fn stop(&mut self, cx: &mut PanelContext<'_>) {
        self.held = None;
        self.shows.run(cx, Vec::new(), Step::Back);
    }

    /// One frame of the pointer over the canvas. `true`: a corner goes its own way, and nothing
    /// else is to be done with the pointer.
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
        let Some(held) = &mut self.held else {
            if !keys.command || !response.contains_pointer() {
                return false;
            }
            let objects = state.selection(cx.stage);
            let Some(from) = corners(cx.stage, &objects) else {
                return false;
            };
            let near = |p: &Point| (screen.place_of(*p) - at).length() <= NEAR;
            let Some(corner) = from.iter().position(near) else {
                return false;
            };
            ui.ctx().set_cursor_icon(CursorIcon::Move);
            if pressed {
                self.held = Some(Held {
                    corner,
                    objects,
                    from,
                    now: from,
                });
            }
            return true;
        };
        ui.ctx().set_cursor_icon(CursorIcon::Move);
        held.now = moved(
            held.from,
            held.corner,
            screen.point_at(at),
            keys.shift && keys.alt,
        );
        let points = |all: [Point; 4]| all.map(|p| [p.x, p.y]);
        let does = json!({
            "objects": held.objects,
            "from": points(held.from),
            "to": points(held.now),
        });
        let moves = held.now != held.from;
        if !down {
            self.held = None;
        }
        if moves || self.shows.is_on() {
            let step = if down { Step::Going } else { Step::Done };
            self.shows.run(cx, vec![("art.distort", does)], step);
        }
        true
    }

    /// The four corners while one of them goes its own way.
    pub fn paint(&self, p: &Painter, screen: Screen) {
        if let Some(held) = &self.held {
            let corners = held.now.map(|at| screen.place_of(at)).to_vec();
            let line = Stroke::new(1.0, Color32::from_rgb(79, 128, 255));
            p.add(egui::Shape::closed_line(corners, line));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_corner_goes_alone_or_with_the_one_beside_it() {
        let square = CORNERS.map(|[x, y]| Point::new(x * 100.0, y * 100.0));
        let is = moved(square, 1, Point::new(130.0, -20.0), false);
        assert_eq!(is[1], Point::new(130.0, -20.0));
        assert_eq!([is[0], is[2], is[3]], [square[0], square[2], square[3]]);
        // Inwards along the top: both of its corners.
        let is = moved(square, 1, Point::new(80.0, 5.0), true);
        assert_eq!(is[..2], [Point::new(20.0, 0.0), Point::new(80.0, 0.0)]);
        assert_eq!(is[2..], square[2..]);
        // Down along the right side.
        let is = moved(square, 1, Point::new(98.0, 10.0), true);
        assert_eq!((is[1].y, is[2].y), (10.0, 90.0));
    }
}
