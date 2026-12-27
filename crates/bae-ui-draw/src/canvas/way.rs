//! A line that is drawn by hand over the canvas, while the button is down.

use bae_ui_panels::view::Screen;
use bae_vector::kurbo::Point;
use egui::{Event, Key, Ui};

#[derive(Debug, Default)]
pub struct Way {
    /// In the drawing.
    points: Vec<Point>,
}

/// What came of a frame.
#[derive(Debug, PartialEq)]
pub enum Goes {
    Nowhere,
    /// The button is down.
    On,
    /// It was let go of.
    Done(Vec<Point>),
}

impl Way {
    pub fn is_busy(&self) -> bool {
        !self.points.is_empty()
    }

    pub fn stop(&mut self) {
        self.points.clear();
    }

    pub fn points(&self) -> &[Point] {
        &self.points
    }

    /// One frame of the pointer over the canvas. Escape lets go of it, and nothing comes of it.
    pub fn follow(&mut self, ui: &Ui, response: &egui::Response, screen: Screen) -> Goes {
        let (pressed, down, at, escape, way) = ui.input(|i| {
            let p = &i.pointer;
            // (All places it was at since the last frame, not only the last one.)
            let way = i.events.iter().filter_map(|e| match e {
                Event::PointerMoved(at) => Some(*at),
                _ => None,
            });
            (
                p.primary_pressed(),
                p.primary_down(),
                p.interact_pos(),
                i.key_pressed(Key::Escape),
                way.collect::<Vec<_>>(),
            )
        });
        if escape {
            self.stop();
            return Goes::Nowhere;
        }
        if !self.is_busy() {
            let here = at.filter(|_| pressed && response.contains_pointer());
            self.points.extend(here.map(|at| screen.point_at(at)));
            return match here {
                Some(_) => Goes::On,
                None => Goes::Nowhere,
            };
        }
        for at in way.into_iter().chain(at).map(|at| screen.point_at(at)) {
            if self.points.last() != Some(&at) {
                self.points.push(at);
            }
        }
        match down {
            true => Goes::On,
            false => Goes::Done(std::mem::take(&mut self.points)),
        }
    }
}
