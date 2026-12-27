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
/// The same of a caption track (PR-TIMELINE-009).
pub(crate) const CAPTION: f32 = 24.0;
/// Between the picture and the sound, and between the captions and the picture.
pub(crate) const MIDDLE: f32 = 5.0;
/// No more of the height is the captions'.
const CAPTIONS: f32 = 0.4;
/// No track is less or more, and how high all are when all are made larger (measured,
/// PR-TIMELINE-042 to 044).
pub(crate) const LOW: f32 = 17.0;
pub(crate) const HIGH: f32 = 476.0;
pub(crate) const LARGE: f32 = 65.0;

/// A track on the screen.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Row {
    pub track: usize,
    /// 0 with the pictures, 1 with the sounds.
    pub half: usize,
    /// Of captions: over the pictures' and not scrolled with them.
    pub caption: bool,
    pub rect: Rect,
}

/// How high a track is at first, and whether it gets higher with the others of its half.
pub(crate) fn usual(caption: bool) -> f32 {
    if caption { CAPTION } else { ROW }
}

/// Where the tracks are on the screen: from the middle up V1, V2, from there down A1, A2, the
/// mix. Each half is scrolled by itself. The captions stay right below the ruler.
#[derive(Clone, Debug)]
pub(crate) struct Rows {
    pub halves: [Rect; 2],
    /// Of the captions; as high as nothing where there are none.
    pub over: Rect,
    /// How high all the tracks of each are.
    pub tall: [f32; 2],
    /// The last one: it is no track.
    pub mix: Rect,
    all: Vec<Row>,
}

impl Rows {
    pub fn of(t: &Timeline, view: &View, area: Rect) -> Self {
        let captions = t.tracks.iter().enumerate();
        let captions = captions.filter(|(_, t)| t.info.kind == TrackKind::Caption);
        let captions = captions.map(|(track, t)| {
            let high = view.high.get(&t.info.path).copied();
            (track, high.unwrap_or(CAPTION).clamp(LOW, HIGH))
        });
        let captions: Vec<(usize, f32)> = captions.collect();
        let high = captions.iter().map(|c| c.1).sum::<f32>();
        let over = area.with_max_y(area.top() + high.min(area.height() * CAPTIONS));
        let top = match captions.is_empty() {
            true => area.top(),
            false => (over.bottom() + MIDDLE).min(area.bottom()),
        };
        let middle = area.top() + (area.height() - MIDDLE).max(0.0) * view.split;
        let middle = middle.max(top);
        let halves = [
            area.with_min_y(top).with_max_y(middle),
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
        let mut bottom = over.bottom();
        for (track, high) in captions {
            let rect = Rect::from_x_y_ranges(area.x_range(), bottom - high..=bottom);
            bottom -= high;
            all.push(Row {
                track,
                half: 0,
                caption: true,
                rect,
            });
        }
        let kinds = [
            (0, TrackKind::Video),
            (1, TrackKind::Audio),
            (1, TrackKind::Submix),
        ];
        for (half, kind) in kinds {
            let own = t.tracks.iter().enumerate();
            for (track, own) in own.filter(|(_, t)| t.info.kind == kind) {
                let high = view.high.get(&own.info.path).copied().unwrap_or(ROW);
                let rect = add(half, (high * view.zoom[half]).clamp(LOW, HIGH));
                all.push(Row {
                    track,
                    half,
                    caption: false,
                    rect,
                });
            }
        }
        let mix = add(1, ROW);
        Rows {
            halves,
            over,
            tall,
            mix,
            all,
        }
    }

    /// What of the panel a row is in: it is not to be seen outside of it.
    pub fn around(&self, row: &Row) -> Rect {
        match row.caption {
            true => self.over,
            false => self.halves[row.half],
        }
    }

    /// Between the captions and the pictures.
    pub fn band(&self) -> Option<Rect> {
        let band = self.over.with_min_y(self.over.bottom());
        let band = band.with_max_y(self.halves[0].top());
        self.all.iter().any(|r| r.caption).then_some(band)
    }

    /// Those that are to be seen.
    pub fn seen(&self) -> impl Iterator<Item = &Row> {
        let there = |r: &&Row| r.rect.intersects(self.around(r));
        self.all.iter().filter(there)
    }

    pub fn at(&self, y: f32) -> Option<&Row> {
        let there = |r: &&Row| {
            let around = self.around(r).y_range();
            r.rect.y_range().contains(y) && around.contains(y)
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

    /// The half where `y` is beyond all of its tracks.
    pub fn beyond(&self, y: f32) -> Option<usize> {
        let half = (0..2).find(|h| self.halves[*h].y_range().contains(y))?;
        let own = self.all.iter().filter(|r| r.half == half && !r.caption);
        let own = own.map(|r| r.rect);
        let last = own.reduce(|a, b| a.union(b))?;
        let off = if half == 0 {
            last.top() - y
        } else {
            y - last.bottom()
        };
        (off > 4.0).then_some(half)
    }

    /// How far each half can be scrolled.
    pub fn over(&self) -> [f32; 2] {
        [0, 1].map(|half| (self.tall[half] - self.halves[half].height()).max(0.0))
    }
}
