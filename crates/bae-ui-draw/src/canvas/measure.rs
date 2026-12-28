//! The measure tool: how far it is from where the button went down to the pointer, how far across
//! and down, and at which angle. The Info panel says it, too.
// Covers in part: `ai:tool/Adobe Measure Tool`: said at the pointer, too, and the Info panel is not opened by it; nothing is snapped to, not compared with Illustrator in a window yet

use bae_ui_panels::view::Screen;
use bae_vector::kurbo::Point;
use egui::{Align2, Color32, CursorIcon, FontId, Stroke, Ui, vec2};

use super::guides::told;
use super::select::along;
use crate::state::DrawState;

#[derive(Debug, Default)]
pub struct Measure {
    from: Option<Point>,
    /// The last one is seen until another one begins.
    ends: Option<[Point; 2]>,
}

/// What was measured: how far, across, down, and the angle, against the clock.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Measured {
    pub far: f64,
    pub by: [f64; 2],
    pub angle: f64,
}

impl Measured {
    fn of([a, b]: [Point; 2]) -> Self {
        let by = b - a;
        // (No "-0".)
        let angle = -by.atan2().to_degrees() + 0.0;
        Measured {
            far: by.hypot(),
            by: [by.x, by.y],
            angle,
        }
    }
}

impl Measure {
    pub fn is_busy(&self) -> bool {
        self.from.is_some()
    }

    pub fn stop(&mut self, state: &mut DrawState) {
        *self = Measure::default();
        state.measured = None;
    }

    /// One frame of the pointer over the canvas.
    pub fn pointer(
        &mut self,
        ui: &Ui,
        response: &egui::Response,
        screen: Screen,
        units: &str,
        state: &mut DrawState,
    ) {
        if response.hovered() {
            ui.ctx().set_cursor_icon(CursorIcon::Crosshair);
        }
        let (pressed, down, at, shift) = ui.input(|i| {
            let p = &i.pointer;
            let at = p.interact_pos();
            (p.primary_pressed(), p.primary_down(), at, i.modifiers.shift)
        });
        let at = at.map(|at| screen.point_at(at));
        if pressed && response.contains_pointer() {
            self.from = at;
        }
        if let (Some(from), Some(to)) = (self.from, at) {
            let to = match shift {
                true => from + along(to - from, 45.0),
                false => to,
            };
            self.ends = Some([from, to]);
            state.measured = Some(Measured::of([from, to]));
            if !down {
                self.from = None;
            }
        }
        let Some(ends) = self.ends else { return };
        let is = Measured::of(ends);
        let [a, b] = ends.map(|p| screen.place_of(p));
        let p = ui.painter().with_clip_rect(response.rect);
        p.line_segment([a, b], Stroke::new(3.0, Color32::from_white_alpha(160)));
        p.line_segment([a, b], Stroke::new(1.0, Color32::BLACK));
        for end in [a, b] {
            p.circle(end, 2.5, Color32::WHITE, Stroke::new(1.0, Color32::BLACK));
        }
        let all = [("D", is.far), ("W", is.by[0].abs()), ("H", is.by[1].abs())];
        let text = format!("{}\n∠: {:.2}°", told(&all, units), is.angle);
        let font = FontId::proportional(11.0);
        let text = p.layout_no_wrap(text, font, Color32::WHITE);
        let place = Align2::LEFT_TOP.anchor_size(b + vec2(14.0, 14.0), text.size());
        p.rect_filled(place.expand(4.0), 2.0, Color32::from_black_alpha(200));
        p.galley(place.min, text, Color32::WHITE);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn angles_go_up() {
        let is = Measured::of([Point::new(10.0, 10.0), Point::new(40.0, -30.0)]);
        assert_eq!((is.far, is.by), (50.0, [30.0, -40.0]));
        assert!((is.angle - 53.13).abs() < 0.01, "{}", is.angle);
        let flat = Measured::of([Point::ZERO, Point::new(5.0, 0.0)]);
        assert_eq!(format!("{}", flat.angle), "0");
    }
}
