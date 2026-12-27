//! What of a document is seen on a canvas, and what fingers, wheels and keys do about it: for
//! every craft that has one. How the document is drawn is the craft's own.
//!
//! A [`Look`] is what is seen; [`Look::screen`] goes between the document and the screen; the
//! [`rulers`] are beside it. Turned, all goes through [`Screen`], too.

pub mod guides;
pub mod rulers;

use bae_vector::kurbo::{Point, Vec2};
use egui::{CursorIcon, Pos2, Rect, Ui, pos2, vec2};
use serde::{Deserialize, Serialize};

/// The zooms of Zoom In and Zoom Out, percent, from the smallest there is to the largest.
pub type Steps = [f64];

/// Illustrator's.
pub const DRAWING: &Steps = &[
    3.13, 4.17, 6.25, 8.33, 12.5, 16.67, 25.0, 33.33, 50.0, 66.67, 100.0, 150.0, 200.0, 300.0,
    400.0, 600.0, 800.0, 1200.0, 1600.0, 2400.0, 3200.0, 4800.0, 6400.0, 64000.0,
];

/// What is seen of a document. Its coordinates go right and down.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Look {
    /// Points of the screen to one of the document.
    pub zoom: f64,
    /// What is in the middle of the canvas.
    pub middle: [f64; 2],
    /// Degrees, clockwise (Rotate View).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub turned: f64,
}

fn is_zero(v: &f64) -> bool {
    *v == 0.0
}

fn clamped(zoom: f64, steps: &Steps) -> f64 {
    let ends = [steps.first(), steps.last()].map(|v| v.map_or(1.0, |v| v / 100.0));
    zoom.clamp(ends[0], ends[1])
}

impl Look {
    /// All of `around` (left, top, right, bottom) on a canvas of this size, with some room.
    pub fn fit([x0, y0, x1, y1]: [f64; 4], size: egui::Vec2, steps: &Steps) -> Self {
        let room = [size.x, size.y].map(|v| f64::from(v.max(80.0)) - 40.0);
        let zoom = (room[0] / (x1 - x0).max(1.0)).min(room[1] / (y1 - y0).max(1.0));
        Look {
            zoom: clamped(zoom, steps),
            middle: [(x0 + x1) / 2.0, (y0 + y1) / 2.0],
            turned: 0.0,
        }
    }

    /// Closer or farther; what is at `at` stays there. `area`: the canvas on the screen.
    pub fn zoom_to(&mut self, area: Rect, zoom: f64, at: Pos2, steps: &Steps) {
        let zoom = clamped(zoom, steps);
        let off = self.unturned(at - area.center());
        let by = off * (1.0 / self.zoom - 1.0 / zoom);
        self.middle = [self.middle[0] + by.x, self.middle[1] + by.y];
        self.zoom = zoom;
    }

    /// The next of the steps, up or down.
    pub fn step(&mut self, area: Rect, up: bool, at: Pos2, steps: &Steps) {
        let now = self.zoom * 100.0;
        let next = match up {
            true => steps.iter().find(|s| **s > now * 1.001),
            false => steps.iter().rev().find(|s| **s < now * 0.999),
        };
        if let Some(next) = next {
            self.zoom_to(area, next / 100.0, at, steps);
        }
    }

    /// The document goes with a finger that goes `by` on the screen.
    pub fn shift(&mut self, by: egui::Vec2) {
        let by = self.unturned(by) / self.zoom;
        self.middle = [self.middle[0] - by.x, self.middle[1] - by.y];
    }

    /// Turned by `degrees` more about what is at `at`.
    pub fn turn(&mut self, area: Rect, degrees: f64, at: Pos2) {
        let off = at - area.center();
        let there = self.unturned(off) / self.zoom;
        self.turned = (self.turned + degrees + 180.0).rem_euclid(360.0) - 180.0;
        let now = self.unturned(off) / self.zoom;
        let by = there - now;
        self.middle = [self.middle[0] + by.x, self.middle[1] + by.y];
    }

    /// A way on the screen as one of the document, but as long.
    fn unturned(&self, by: egui::Vec2) -> Vec2 {
        let (sin, cos) = (-self.turned.to_radians()).sin_cos();
        let by = Vec2::new(f64::from(by.x), f64::from(by.y));
        Vec2::new(cos * by.x - sin * by.y, sin * by.x + cos * by.y)
    }

    /// Between the document and the screen, where the canvas is `area`. The document's origin is
    /// on a whole pixel of the screen: squares fit together, edges are sharp.
    pub fn screen(&self, area: Rect, pixels_per_point: f32) -> Screen {
        let pixels = f64::from(pixels_per_point);
        let way = Screen::way_of(self.turned);
        let [x, y] = self.middle.map(|v| v * self.zoom);
        let [middle_x, middle_y] = [way[0] * x - way[1] * y, way[1] * x + way[0] * y];
        let at = |from: f32, size: f32, middle: f64| {
            let half = (f64::from(size) * pixels).ceil() / 2.0;
            let origin = (middle * pixels - half).round();
            (((f64::from(from) * pixels).round() - origin) / pixels) as f32
        };
        Screen {
            origin: pos2(
                at(area.min.x, area.width(), middle_x),
                at(area.min.y, area.height(), middle_y),
            ),
            zoom: self.zoom,
            way,
        }
    }
}

/// Between the screen and a document.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Screen {
    /// The point of the screen where the document's origin is.
    pub origin: Pos2,
    /// Points of the screen to one of the document.
    pub zoom: f64,
    /// Cosine and sine of how far it is turned.
    way: [f64; 2],
}

impl Screen {
    /// Not turned.
    pub fn new(origin: Pos2, zoom: f64) -> Self {
        Screen {
            origin,
            zoom,
            way: [1.0, 0.0],
        }
    }

    fn way_of(degrees: f64) -> [f64; 2] {
        match degrees == 0.0 {
            true => [1.0, 0.0],
            false => {
                let (sin, cos) = degrees.to_radians().sin_cos();
                [cos, sin]
            }
        }
    }

    pub fn point_at(self, p: Pos2) -> Point {
        let by = p - self.origin;
        let (x, y) = (f64::from(by.x) / self.zoom, f64::from(by.y) / self.zoom);
        let [cos, sin] = self.way;
        Point::new(cos * x + sin * y, cos * y - sin * x)
    }

    pub fn place_of(self, p: Point) -> Pos2 {
        let (x, y) = (p.x * self.zoom, p.y * self.zoom);
        let [cos, sin] = self.way;
        self.origin + vec2((cos * x - sin * y) as f32, (sin * x + cos * y) as f32)
    }
}

/// Which of the tools for it is in use, and whether they can be had with a key.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Tools {
    /// The hand.
    pub hand: bool,
    /// The magnifying glass: a click goes a step closer, with Alt farther; dragged to the right
    /// it comes closer.
    pub zoom: bool,
    /// Something is being drawn that goes with the pointer while Space is down: it is no hand.
    pub busy: bool,
}

/// What fingers, wheels, the middle button and Space do over the canvas, and the tools for it.
/// `true`: the pointer is taken, no other tool gets it.
pub fn navigate(
    ui: &Ui,
    response: &egui::Response,
    area: Rect,
    look: &mut Look,
    tools: Tools,
    steps: &Steps,
) -> bool {
    let space = ui.input(|i| i.key_down(egui::Key::Space))
        && !ui.ctx().egui_wants_keyboard_input()
        && !tools.busy;
    // (The key is the hand while it is down.)
    let zooms = tools.zoom && !space;
    let hand = space || tools.hand && response.contains_pointer();
    if zooms {
        magnify(ui, response, area, look, steps);
    }
    let middle = response.dragged_by(egui::PointerButton::Middle);
    if hand {
        ui.ctx().set_cursor_icon(match response.dragged() {
            true => CursorIcon::Grabbing,
            false => CursorIcon::Grab,
        });
    }
    if middle || hand && response.dragged() {
        look.shift(response.drag_delta());
    }
    if let Some(pointer) = response.hover_pos() {
        let (scroll, pinch, alt) =
            ui.input(|i| (i.smooth_scroll_delta, i.zoom_delta(), i.modifiers.alt));
        if pinch != 1.0 {
            look.zoom_to(area, look.zoom * f64::from(pinch), pointer, steps);
        } else if alt && scroll.y != 0.0 {
            let by = f64::from((scroll.y / 200.0).exp());
            look.zoom_to(area, look.zoom * by, pointer, steps);
        } else if scroll != egui::Vec2::ZERO {
            look.shift(scroll);
        }
    }
    hand || middle || zooms
}

fn magnify(ui: &Ui, response: &egui::Response, area: Rect, look: &mut Look, steps: &Steps) {
    let (out, from) = ui.input(|i| (i.modifiers.alt, i.pointer.press_origin()));
    if response.hovered() {
        ui.ctx().set_cursor_icon(match out {
            true => CursorIcon::ZoomOut,
            false => CursorIcon::ZoomIn,
        });
    }
    if response.clicked()
        && let Some(at) = response.interact_pointer_pos()
    {
        look.step(area, !out, at, steps);
    } else if response.dragged_by(egui::PointerButton::Primary)
        && let Some(from) = from
    {
        let by = f64::from(response.drag_delta().x);
        look.zoom_to(area, look.zoom * (by / 100.0).exp(), from, steps);
    }
}

/// As Illustrator and Photoshop say it: two decimals at most.
pub fn percent(zoom: f64) -> String {
    let text = format!("{:.2}", zoom * 100.0);
    text.trim_end_matches('0').trim_end_matches('.').to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    const AREA: Rect = Rect::from_min_max(pos2(100.0, 50.0), pos2(500.0, 350.0));

    #[test]
    fn what_is_under_the_pointer_stays_there() {
        let mut look = Look::fit([0.0, 0.0, 720.0, 520.0], AREA.size(), DRAWING);
        assert_eq!((look.zoom, look.middle), (0.5, [360.0, 260.0]));
        look.turned = 30.0;
        let at = pos2(180.0, 90.0);
        // (On a screen so fine that whole pixels do not matter.)
        let under = |look: &Look| look.screen(AREA, 1000.0).point_at(at);
        let near =
            |a: Point, b: Point, zoom: f64| assert!((a - b).hypot() * zoom < 0.01, "{a} {b}");
        let was = under(&look);
        look.zoom_to(AREA, 3.0, at, DRAWING);
        near(under(&look), was, look.zoom);
        look.step(AREA, true, at, DRAWING);
        assert_eq!(look.zoom, 4.0);
        near(under(&look), was, look.zoom);
        look.turn(AREA, 200.0, at);
        assert_eq!(look.turned, -130.0);
        near(under(&look), was, look.zoom);
        // The document goes with the finger.
        look.shift(vec2(12.0, -7.0));
        let moved = look.screen(AREA, 1000.0).place_of(was);
        assert!((moved - at - vec2(12.0, -7.0)).length() < 0.01, "{moved}");
        look.zoom_to(AREA, 1e9, at, DRAWING);
        assert_eq!(look.zoom, 640.0);
    }

    #[test]
    fn a_place_on_the_screen_is_a_point_and_back() {
        for turned in [0.0, 90.0, -33.0] {
            let look = Look {
                zoom: 2.0,
                middle: [10.0, 20.0],
                turned,
            };
            let screen = look.screen(AREA, 1.0);
            let p = Point::new(13.0, 26.0);
            assert!((screen.point_at(screen.place_of(p)) - p).hypot() < 1e-3);
        }
        // A quarter to the right: what was above is on the right.
        let look = Look {
            zoom: 1.0,
            middle: [0.0, 0.0],
            turned: 90.0,
        };
        let at = look.screen(AREA, 1.0).place_of(Point::new(0.0, -10.0));
        assert!((at - pos2(310.0, 200.0)).length() < 1e-3, "{at}");
        let old: Look = serde_json::from_str(r#"{"zoom":1.0,"middle":[0.0,0.0]}"#).unwrap();
        assert_eq!(old.turned, 0.0);
    }

    #[test]
    fn a_zoom_is_said_with_two_decimals_at_most() {
        assert_eq!([0.0313, 1.0, 1.255].map(percent), ["3.13", "100", "125.5"]);
    }
}
