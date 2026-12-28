//! Where a film goes from one shot to the next: its frames are read one after the other, small,
//! and one that has other colours and is laid out in another way than the frames before it begins
//! a new shot.

use std::collections::VecDeque;

use crate::{FrameRequest, MediaError, MediaSource};

/// The frames from `first` to `last` at which a new shot begins. `goes_on` is told how many of
/// them were looked at; `None`: it said no.
pub fn cuts(
    source: &mut dyn MediaSource,
    (first, last): (i64, i64),
    mut goes_on: impl FnMut(usize) -> bool,
) -> Result<Option<Vec<i64>>, MediaError> {
    let mut detector = CutDetector::new();
    let mut cuts = Vec::new();
    for (n, i) in (first..=last).enumerate() {
        if !goes_on(n) {
            return Ok(None);
        }
        let request = FrameRequest {
            downscale: 4,
            ..FrameRequest::new(i).straight()
        };
        let frame = source.decode_cpu(&request)?;
        let sig = Signature::of(frame.width, frame.height, |x, y| frame.pixel_f32(x, y));
        if detector.push(sig) {
            cuts.push(i);
        }
    }
    Ok(Some(cuts))
}

const BINS: usize = 4;
const GRID: usize = 4;

/// What a frame looks like, coarsely: its colour histogram (4 bins per
/// channel) and the mean colour of a 4×4 grid of cells.
#[derive(Clone, Debug, PartialEq)]
struct Signature {
    histogram: [f32; BINS * BINS * BINS],
    cells: [[f32; 3]; GRID * GRID],
}

impl Signature {
    /// Samples a 48×48 grid of `pixel` (straight RGBA, 0–1).
    fn of(width: u32, height: u32, pixel: impl Fn(u32, u32) -> [f32; 4]) -> Signature {
        const STEPS: u64 = 48;
        let mut histogram = [0.0; BINS * BINS * BINS];
        let mut cells = [[0.0f32; 3]; GRID * GRID];
        let mut counts = [0u32; GRID * GRID];
        let (sx, sy) = (STEPS.min(u64::from(width)), STEPS.min(u64::from(height)));
        let bin = |v: f32| ((v.clamp(0.0, 1.0) * BINS as f32) as usize).min(BINS - 1);
        for j in 0..sy {
            let y = ((2 * j + 1) * u64::from(height) / (2 * sy)) as u32;
            for i in 0..sx {
                let x = ((2 * i + 1) * u64::from(width) / (2 * sx)) as u32;
                let p = pixel(x, y);
                histogram[(bin(p[0]) * BINS + bin(p[1])) * BINS + bin(p[2])] += 1.0;
                let cell = (j * GRID as u64 / sy) as usize * GRID + (i * GRID as u64 / sx) as usize;
                for c in 0..3 {
                    cells[cell][c] += p[c].clamp(0.0, 1.0);
                }
                counts[cell] += 1;
            }
        }
        let samples = (sx * sy).max(1) as f32;
        histogram.iter_mut().for_each(|h| *h /= samples);
        for (cell, n) in cells.iter_mut().zip(counts) {
            cell.iter_mut().for_each(|c| *c /= n.max(1) as f32);
        }
        Signature { histogram, cells }
    }

    /// How different two frames look: 0 (the same) to 1.
    fn distance(&self, other: &Signature) -> f32 {
        let histogram = 0.5
            * self
                .histogram
                .iter()
                .zip(&other.histogram)
                .map(|(a, b)| (a - b).abs())
                .sum::<f32>();
        let layout = self
            .cells
            .iter()
            .zip(&other.cells)
            .map(|(a, b)| (0..3).map(|c| (a[c] - b[c]).abs()).fold(0.0, f32::max))
            .sum::<f32>()
            / (GRID * GRID) as f32;
        0.5 * (histogram + layout)
    }
}

/// Finds hard cuts in a run of frames: a frame that differs from the one
/// before by far more than the recent frames differed from each other.
struct CutDetector {
    previous: Option<Signature>,
    recent: VecDeque<f32>,
    since_cut: usize,
}

impl CutDetector {
    /// Below this nothing is a cut.
    const THRESHOLD: f32 = 0.25;
    /// How many recent changes the motion level is taken from.
    const RECENT: usize = 10;
    /// Frames after a cut in which no other cut is found (flashes).
    const MIN_GAP: usize = 2;

    fn new() -> Self {
        CutDetector {
            previous: None,
            recent: VecDeque::new(),
            since_cut: Self::MIN_GAP,
        }
    }

    /// Feeds the next frame; `true` when a new shot starts at it.
    fn push(&mut self, frame: Signature) -> bool {
        let Some(previous) = self.previous.replace(frame) else {
            return false;
        };
        let d = previous.distance(self.previous.as_ref().expect("just set"));
        let motion = if self.recent.is_empty() {
            0.0
        } else {
            self.recent.iter().sum::<f32>() / self.recent.len() as f32
        };
        self.since_cut += 1;
        let cut =
            d >= Self::THRESHOLD && d >= 2.5 * motion + 0.02 && self.since_cut > Self::MIN_GAP;
        if cut {
            self.since_cut = 0;
        } else {
            if self.recent.len() == Self::RECENT {
                self.recent.pop_front();
            }
            // A flash back to the shot must not hide the next cut.
            self.recent.push_back(d.min(Self::THRESHOLD));
        }
        cut
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A frame of shot `shot` at `t` (moving slowly): shots differ in colour
    /// and layout, motion within a shot is small.
    fn frame(shot: u32, t: f32) -> Signature {
        let base = [
            [0.8, 0.2, 0.1],
            [0.1, 0.5, 0.9],
            [0.3, 0.3, 0.3],
            [0.9, 0.9, 0.2],
        ];
        let c = base[shot as usize % base.len()];
        Signature::of(64, 36, |x, y| {
            let g = (x as f32 / 64.0 + t * 0.01) % 1.0;
            let v = (y as f32 / 36.0) * 0.3;
            [
                c[0] * (0.7 + 0.3 * g),
                c[1] + v * 0.2,
                c[2] * (1.0 - v),
                1.0,
            ]
        })
    }

    /// Cuts are found where the shot changes, not within a shot; a one-frame
    /// flash yields one cut.
    #[test]
    fn finds_hard_cuts() {
        let shots = [0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 2, 2, 3, 0, 0, 0];
        let mut detector = CutDetector::new();
        let cuts: Vec<usize> = shots
            .iter()
            .enumerate()
            .filter(|&(i, &s)| detector.push(frame(s, i as f32)))
            .map(|(i, _)| i)
            .collect();
        assert_eq!(cuts, [5, 9, 15]);
    }
}
