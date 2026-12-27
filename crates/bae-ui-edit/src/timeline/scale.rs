//! Times and rows of a timeline on the screen.

use bae_edit::Timeline;
use bae_edit::query::TrackKind;
use bae_model::Time;
use egui::Rect;

use crate::session::View;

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

/// How high a track is at first, with the line between it and the next.
pub(crate) const ROW: f32 = 41.0;
/// Between the picture and the sound.
pub(crate) const MIDDLE: f32 = 5.0;
/// No track is less or more.
const LOW: f32 = 16.0;
const HIGH: f32 = 600.0;

/// A track on the screen.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Row {
    pub track: usize,
    /// 0 with the pictures, 1 with the sounds.
    pub half: usize,
    pub rect: Rect,
}

/// Where the tracks are on the screen: from the middle up V1, V2, the captions, from there
/// down A1, A2, the mix. Each half is scrolled by itself.
#[derive(Clone, Debug)]
pub(crate) struct Rows {
    pub halves: [Rect; 2],
    /// How high all the tracks of each are.
    pub tall: [f32; 2],
    /// The last one: it is no track.
    pub mix: Rect,
    all: Vec<Row>,
}

impl Rows {
    pub fn of(t: &Timeline, view: &View, area: Rect) -> Self {
        let middle = area.top() + (area.height() - MIDDLE).max(0.0) * view.split;
        let halves = [
            area.with_max_y(middle),
            area.with_min_y((middle + MIDDLE).min(area.bottom())),
        ];
        let mut tall = [0.0_f32; 2];
        let mut add = |half: usize, high: f32| {
            let at = tall[half];
            tall[half] += high;
            let top = match half {
                0 => halves[0].bottom() + view.down[0] - at - high,
                _ => halves[1].top() - view.down[1] + at,
            };
            Rect::from_x_y_ranges(area.x_range(), top..=top + high)
        };
        let mut all = Vec::new();
        let kinds = [
            (0, TrackKind::Video),
            (0, TrackKind::Caption),
            (1, TrackKind::Audio),
            (1, TrackKind::Submix),
        ];
        for (half, kind) in kinds {
            let own = t.tracks.iter().enumerate();
            for (track, own) in own.filter(|(_, t)| t.info.kind == kind) {
                let high = view.high.get(&own.info.path).copied().unwrap_or(ROW);
                let rect = add(half, (high * view.zoom[half]).clamp(LOW, HIGH));
                all.push(Row { track, half, rect });
            }
        }
        let mix = add(1, ROW);
        Rows {
            halves,
            tall,
            mix,
            all,
        }
    }

    /// Those that are to be seen.
    pub fn seen(&self) -> impl Iterator<Item = &Row> {
        let there = |r: &&Row| r.rect.intersects(self.halves[r.half]);
        self.all.iter().filter(there)
    }

    pub fn at(&self, y: f32) -> Option<&Row> {
        let there = |r: &&Row| {
            let half = self.halves[r.half].y_range();
            r.rect.y_range().contains(y) && half.contains(y)
        };
        self.all.iter().find(there)
    }

    pub fn of_track(&self, track: usize) -> Option<&Row> {
        self.all.iter().find(|r| r.track == track)
    }

    /// The one nearest to `y` of those that `is` wants.
    pub fn nearest(&self, y: f32, is: impl Fn(&Row) -> bool) -> Option<&Row> {
        let far = |r: &&Row| (r.rect.y_range().clamp(y) - y).abs();
        let all = self.all.iter().filter(|r| is(r));
        all.min_by(|a, b| far(a).total_cmp(&far(b)))
    }

    /// How far each half can be scrolled.
    pub fn over(&self) -> [f32; 2] {
        [0, 1].map(|half| (self.tall[half] - self.halves[half].height()).max(0.0))
    }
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
