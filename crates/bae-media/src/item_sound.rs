//! The sound of a footage item: that of its file, over and over if the item
//! loops (Interpret Footage), or later when the file is only the part of it that
//! a packaged project uses.

use bae_model::PrimView;
use bae_model::asset::{AssetFile, Passes};

use crate::audio::sample_to_time;
use crate::time::Time;
use crate::{AudioInfo, AudioSource, FileAudio, MediaError};

/// What an item makes of its file's sound.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ItemSound {
    /// It plays more than once.
    passes: Option<Passes>,
    /// The file starts at this time of a pass ([`AssetFile::trim_start`]).
    file_start: Time,
}

/// A file's sound as it is read.
pub(crate) trait Samples {
    fn info(&self) -> &AudioInfo;
    /// `count` sample frames from `start` on, interleaved; fewer at the end.
    fn read_window(&mut self, start: u64, count: u64) -> Result<&[f32], MediaError>;
}

impl Samples for FileAudio {
    fn info(&self) -> &AudioInfo {
        AudioSource::info(self)
    }
    fn read_window(&mut self, start: u64, count: u64) -> Result<&[f32], MediaError> {
        FileAudio::read_window(self, start, count)
    }
}

/// The sample frame at `time`, at `rate` a second.
pub(crate) fn sample_at(time: Time, rate: u32) -> u64 {
    let second = i128::from(Time::FLICKS_PER_SECOND);
    let at = i128::from(time.0) * i128::from(rate);
    ((at + second / 2) / second).max(0) as u64
}

impl ItemSound {
    pub fn of(item: &PrimView<'_>) -> Self {
        ItemSound {
            passes: Passes::of(item),
            file_start: AssetFile::from_prim(item)
                .and_then(|file| file.trim_start)
                .unwrap_or(Time::ZERO),
        }
    }

    /// The times of the file that are heard between the item's times `a` and
    /// `b`: of an item that loops, on both sides of a seam.
    pub fn times(self, a: Time, b: Time) -> [(Time, Time); 2] {
        let none = (Time::ZERO, Time::ZERO);
        let ranges = match self.passes {
            None => [(a, b), none],
            Some(passes) => {
                let ((first, from), (last, to)) = (passes.at(a), passes.at(b));
                let whole = passes.start(1);
                match last - first {
                    0 => [(from, to), none],
                    1 => [(from, whole), (Time::ZERO, to)],
                    _ => [(Time::ZERO, whole), none],
                }
            }
        };
        ranges.map(|(a, b)| (a - self.file_start, b - self.file_start))
    }

    /// `count` sample frames of the item from its sample `start` on, as `file`
    /// has them, interleaved; fewer at the end. One pass follows the other
    /// without a gap; where the file has nothing (it starts later, or is shorter
    /// than its picture) it is silent. `joined` holds what is not one piece.
    pub(crate) fn read<'a>(
        self,
        file: &'a mut impl Samples,
        joined: &'a mut Vec<f32>,
        start: u64,
        count: u64,
    ) -> Result<&'a [f32], MediaError> {
        let (rate, channels) = (file.info().sample_rate, usize::from(file.info().channels));
        let known = file.info().frame_count.unwrap_or(u64::MAX);
        let skipped = sample_at(self.file_start, rate);
        // The pass at `start`, and where passes start.
        let first = |pass| match self.passes {
            Some(passes) => sample_at(passes.start(pass), rate),
            None if pass == 0 => 0,
            None => u64::MAX,
        };
        let passes = self.passes.map_or(1, Passes::count);
        let time = sample_to_time(start as i64, rate);
        let mut pass = self.passes.map_or(0, |passes| passes.at(time).0);
        // (Seams are not always at a sample.)
        while pass > 0 && first(pass) > start {
            pass -= 1;
        }
        while pass < passes && first(pass + 1) <= start {
            pass += 1;
        }
        let end = start.saturating_add(count).min(first(passes));
        if start >= end {
            return Ok(&[]);
        }
        let from = start - first(pass);
        if end <= first(pass + 1) && from >= skipped {
            return match from - skipped {
                from if from < known => file.read_window(from, end - start),
                _ => Ok(&[]),
            };
        }
        joined.clear();
        let mut at = start;
        while at < end {
            let next = first(pass + 1).min(end);
            // Silent until the file starts.
            let heard = (first(pass) + skipped).clamp(at, next);
            joined.resize((heard - start) as usize * channels, 0.0);
            let from = heard - first(pass);
            if heard < next && from - skipped < known {
                joined.extend_from_slice(file.read_window(from - skipped, next - heard)?);
            }
            joined.resize((next - start) as usize * channels, 0.0);
            (at, pass) = (next, pass + 1);
        }
        Ok(joined)
    }
}
