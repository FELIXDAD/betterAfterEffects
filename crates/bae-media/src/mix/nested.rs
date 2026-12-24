//! The sound of a composition inside another: its mix, read like a file.

use bae_model::Time;

use super::AudioMix;
use crate::MediaError;
use crate::audio::time_to_sample;

pub(super) struct Nested {
    pub mix: AudioMix,
    duration: Time,
    /// Rendered so far from sample frame `first` on, at `rate`: what a
    /// layer reads again (its filter reaches back) is not rendered twice,
    /// and effects hear one unbroken sound.
    rate: u32,
    first: u64,
    data: Vec<f32>,
    block: Vec<[f32; 2]>,
}

impl Nested {
    pub fn duration(&self) -> Time {
        self.duration
    }

    pub fn new(mix: AudioMix, duration: Time) -> Self {
        Self {
            mix,
            duration,
            rate: 0,
            first: 0,
            data: Vec::new(),
            block: Vec::new(),
        }
    }

    /// Interleaved stereo from sample frame `start` on, none past the
    /// composition's end.
    pub fn read(&mut self, start: u64, count: u64, rate: u32) -> Result<&[f32], MediaError> {
        let length = time_to_sample(self.duration, rate).max(0) as u64;
        let end = start.saturating_add(count).min(length);
        if start >= end {
            return Ok(&[]);
        }
        let have = self.first + self.data.len() as u64 / 2;
        if rate != self.rate || start < self.first || start > have {
            self.rate = rate;
            self.data.clear();
        } else {
            self.data.drain(..(start - self.first) as usize * 2);
        }
        self.first = start;
        let have = start + self.data.len() as u64 / 2;
        if have < end {
            self.block.resize((end - have) as usize, [0.0; 2]);
            self.mix.render(have as i64, rate, &mut self.block)?;
            self.data.extend(self.block.iter().flatten());
        }
        Ok(&self.data[..(end - start) as usize * 2])
    }
}
