//! How a monitor shows its picture: how large and which part of it, how fine, which channel, and
//! what is around and over it. Each monitor has its own; the lines of its menus and of the View
//! menu that begin with `monitor.` change it.

use egui::Vec2;
use serde_json::{Value, json};

/// In percent; 0: as large as fits.
pub(crate) const ZOOMS: [u32; 11] = [0, 10, 25, 50, 75, 100, 150, 200, 400, 800, 1600];

/// What `monitor.show` turns on and off.
pub(crate) const SAFE: u32 = 1;
pub(crate) const OVERLAYS: u32 = 2;
pub(crate) const RULERS: u32 = 4;
pub(crate) const GUIDES: u32 = 8;
pub(crate) const LOCKED: u32 = 16;
pub(crate) const SNAP: u32 = 32;
/// What is transparent is seen as such, not black.
pub(crate) const CLEAR: u32 = 64;

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Show {
    /// One of [`ZOOMS`].
    pub zoom: u32,
    /// From the middle of the picture to what is in the middle of the monitor, in pixels of the
    /// sequence. Only where it is larger than its room.
    pub off: Vec2,
    /// Every how many pixels one is drawn, while it plays and while it stands still.
    pub played: u32,
    pub paused: u32,
    /// [`SAFE`] and the others.
    pub parts: u32,
    /// 0 all of it, 1 red, 2 green, 3 blue, 4 what is transparent.
    pub channel: u32,
}

impl Default for Show {
    fn default() -> Self {
        Show {
            zoom: 0,
            off: Vec2::ZERO,
            played: 1,
            paused: 1,
            parts: GUIDES,
            channel: 0,
        }
    }
}

/// What a line of a menu turns to.
pub(crate) fn to(params: &Value) -> u32 {
    params["to"].as_u64().unwrap_or(0) as u32
}

impl Show {
    /// Every how many pixels one is drawn now.
    pub fn step(&self, plays: bool) -> u32 {
        if plays { self.played } else { self.paused }
    }

    pub fn has(&self, part: u32) -> bool {
        self.parts & part != 0
    }

    /// How it is, where `to` is only asked for. `None`: it is something that is done, not one
    /// that is on or off.
    pub fn is(&self, what: &str, to: u32) -> Option<bool> {
        Some(match what {
            "monitor.zoom" => self.zoom == to,
            "monitor.show" => self.has(to),
            "monitor.channel" => self.channel == to,
            "monitor.paused" => self.paused == to,
            "monitor.step" => self.played == to,
            _ => return None,
        })
    }

    /// `false`: it is nothing of this.
    pub fn set(&mut self, what: &str, to: u32) -> bool {
        match what {
            "monitor.zoom" => self.zoom_to(to),
            "monitor.show" => self.parts ^= to,
            "monitor.channel" => self.channel = to.min(4),
            "monitor.paused" => self.paused = to.clamp(1, 16),
            "monitor.step" => self.played = to.clamp(1, 16),
            _ => return false,
        }
        true
    }

    pub fn zoom_to(&mut self, to: u32) {
        self.zoom = if ZOOMS.contains(&to) { to } else { 0 };
        if self.zoom == 0 {
            self.off = Vec2::ZERO;
        }
    }

    /// The next larger one or the next smaller one. `now`: what it is where it fits.
    pub fn next_zoom(&self, now: f32, larger: bool) -> u32 {
        let all = ZOOMS[1..].iter().copied();
        let now = if self.zoom == 0 {
            now
        } else {
            self.zoom as f32
        };
        let to = match larger {
            true => { all }.find(|z| *z as f32 > now * 1.001),
            false => { all }.rev().find(|z| (*z as f32) < now * 0.999),
        };
        to.unwrap_or(match larger {
            true => ZOOMS[ZOOMS.len() - 1],
            false => ZOOMS[1],
        })
    }

    /// Moves what is seen so that no more of its surroundings is seen than has to be. `size`: of
    /// the picture as it is on the screen; `scale`: points a pixel has.
    pub fn settle(&mut self, size: Vec2, room: Vec2, scale: f32) {
        let most = ((size - room) / 2.0).max(Vec2::ZERO) / scale.max(1e-6);
        self.off = self.off.clamp(-most, most);
    }

    pub fn saved(&self) -> Value {
        json!({"parts": self.parts, "played": self.played, "paused": self.paused})
    }

    /// `saved`: what [`Show::saved`] gave. (Before there was only `shows`.)
    pub fn restore(&mut self, saved: Option<&Value>) {
        let number = |key: &str| Some(saved?.get("show")?.get(key)?.as_u64()? as u32);
        let first = || Some(saved?.get("shows")?.as_u64()? as u32 | GUIDES);
        if let Some(parts) = number("parts").or_else(first) {
            self.parts = parts;
        }
        for (key, own) in [("played", &mut self.played), ("paused", &mut self.paused)] {
            *own = number(key).map_or(*own, |n| n.clamp(1, 16));
        }
    }
}

#[cfg(test)]
mod tests {
    use egui::vec2;

    use super::*;

    #[test]
    fn larger_and_smaller() {
        let mut show = Show::default();
        // It fits at 37 %.
        assert_eq!(show.next_zoom(37.0, true), 50);
        assert_eq!(show.next_zoom(37.0, false), 25);
        show.zoom_to(1600);
        assert_eq!(show.next_zoom(37.0, true), 1600);
        assert_eq!(show.next_zoom(37.0, false), 800);
        // Wider than its room by 200 points, less high: to the left and to the right only.
        show.off = vec2(500.0, 30.0);
        show.settle(vec2(600.0, 100.0), vec2(400.0, 300.0), 2.0);
        assert_eq!(show.off, vec2(50.0, 0.0));
        show.zoom_to(0);
        assert_eq!(show.off, Vec2::ZERO);
    }

    #[test]
    fn it_is_kept() {
        let mut show = Show::default();
        assert!(show.set("monitor.show", RULERS) && show.set("monitor.step", 4));
        assert!(!show.set("monitor.guides", 0));
        assert_eq!(show.is("monitor.show", RULERS), Some(true));
        let saved = json!({ "show": show.saved() });
        let mut other = Show::default();
        other.restore(Some(&saved));
        assert_eq!(other, show);
        // From before.
        let mut old = Show::default();
        old.restore(Some(&json!({"shows": 1})));
        assert!(old.has(SAFE) && old.has(GUIDES) && !old.has(RULERS));
    }
}
