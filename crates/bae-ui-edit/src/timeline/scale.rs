//! Times and rows of a timeline on the screen.

use bae_edit::Timeline;
use bae_edit::query::TrackKind;
use bae_model::Time;
use egui::Rect;

/// Where times are: from `from` at the left edge of `area` on, `scale` points a second.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Scale {
    pub area: Rect,
    pub from: Time,
    pub scale: f64,
}

impl Scale {
    pub fn x(&self, t: Time) -> f32 {
        let seconds = (t - self.from).0 as f64 / Time::FLICKS_PER_SECOND as f64;
        self.area.left() + (seconds * self.scale) as f32
    }

    pub fn time(&self, x: f32) -> Time {
        self.from + self.long(x - self.area.left())
    }

    pub fn long(&self, points: f32) -> Time {
        Time((f64::from(points) / self.scale * Time::FLICKS_PER_SECOND as f64).round() as i64)
    }

    pub fn until(&self) -> Time {
        self.time(self.area.right())
    }
}

pub(crate) const ROW: f32 = 40.0;
/// Between the picture and the sound.
const MIDDLE: f32 = 6.0;

/// The rows from the top: captions, V3, V2, V1, then A1, A2.
pub(crate) fn rows(t: &Timeline) -> Vec<(usize, f32)> {
    let of = |kind: TrackKind| {
        let all = t.tracks.iter().enumerate();
        all.filter(move |(_, t)| t.info.kind == kind)
            .map(|(i, _)| i)
    };
    let mut y = 0.0;
    let mut out = Vec::new();
    let mut add = |i: usize, y: &mut f32| {
        out.push((i, *y));
        *y += ROW;
    };
    for kind in [TrackKind::Caption, TrackKind::Video] {
        let up: Vec<usize> = of(kind).collect();
        up.into_iter().rev().for_each(|i| add(i, &mut y));
    }
    y += MIDDLE;
    of(TrackKind::Audio).for_each(|i| add(i, &mut y));
    out
}

/// A step of the ruler, in frames, that is at least `least` points wide, and how many
/// smaller ones are in it.
pub(crate) fn step(frame: f64, second: i64, least: f64) -> (i64, i64) {
    let nice = [1, 2, 5, 10].map(|n| (n, 1));
    let of_seconds = [1, 2, 5, 10, 15, 30, 60, 120, 300, 600, 1800, 3600].map(|n| (n * second, 5));
    let all = nice
        .into_iter()
        .filter(|(n, _)| *n < second)
        .chain(of_seconds);
    let mut all = all.filter(|(n, _)| *n as f64 * frame >= least);
    all.next().unwrap_or((7200 * second, 4))
}
