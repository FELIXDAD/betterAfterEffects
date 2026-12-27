//! Sound the system decodes (AVFoundation, Media Foundation): what BAE's own
//! reader cannot, or only by half. That is AAC with spectral band replication
//! (HE-AAC, what low bit rates use: its core has half the sample rate, and is
//! mono with parametric stereo), AAC with more than two channels or in another
//! profile, and whatever else the system plays.

use std::path::Path;

#[cfg(target_vendor = "apple")]
use crate::apple::sound::Decoder;
#[cfg(windows)]
use crate::media_foundation::sound::Decoder;
use crate::{AudioInfo, MediaError};

/// Sample frames decoded before the ones a seek is for: with band replication a
/// packet of AAC is 2048, and what parametric stereo needs comes only every few.
const PREROLL: u64 = 65_536;

/// What a stream of AAC (`.aac`, without a container that says so) has in front of
/// its sound, in sample frames, as AE 26.2.1 has it: one packet; with band
/// replication (`sbr`) the encoder's and the decoder's delay.
pub(crate) fn aac_stream_lead(sbr: bool) -> i64 {
    if sbr { ENCODER_DELAY + SBR_DELAY } else { 1024 }
}

/// The delay of the common encoders.
pub(crate) const ENCODER_DELAY: i64 = 2112;
/// The delay of band replication in the decoder.
pub(crate) const SBR_DELAY: i64 = 962;

/// Sound as it comes out of a decoder, interleaved.
pub(crate) struct Block {
    /// The sample frame it starts at. Before 0: what the encoder put in front.
    pub start: i64,
    pub samples: Vec<f32>,
}

/// The first sound track of a file, from the system's decoder: random access by
/// sample frame, as [`crate::FileAudio`] has it.
pub(crate) struct SystemSound {
    decoder: Decoder,
    pub(crate) info: AudioInfo,
    window: Vec<f32>,
    start: u64,
    at_end: bool,
}

impl SystemSound {
    /// `core`: the sample rate of the AAC in it, if BAE's own reader found that.
    pub(crate) fn open(path: &Path, core: Option<u32>) -> Result<Self, MediaError> {
        let (decoder, info, first) = Decoder::open(path, core)?;
        if info.sample_rate == 0 || info.channels == 0 {
            return Err(MediaError::decode(
                path,
                "audio stream without rate or channels",
            ));
        }
        let mut sound = Self {
            decoder,
            info,
            window: Vec::new(),
            start: 0,
            at_end: false,
        };
        sound.take(first);
        Ok(sound)
    }

    fn channels(&self) -> usize {
        usize::from(self.info.channels)
    }

    fn end(&self) -> u64 {
        self.start + (self.window.len() / self.channels()) as u64
    }

    /// Puts `block` where it belongs: after what the window has.
    fn take(&mut self, mut block: Block) {
        let channels = self.channels();
        let drop = |samples: &mut Vec<f32>, frames: i64| {
            let samples_of = (frames.max(0) as usize).saturating_mul(channels);
            samples.drain(..samples_of.min(samples.len()));
        };
        if self.window.is_empty() {
            drop(&mut block.samples, -block.start);
            // (Where it begins later there is nothing before it.)
            let gap = (block.start.max(0) as u64).saturating_sub(self.start);
            if gap <= u64::from(self.info.sample_rate) {
                self.window.resize(gap as usize * channels, 0.0);
            } else {
                self.start += gap;
            }
            self.start = self.start.min(block.start.max(0) as u64);
        }
        self.window.append(&mut block.samples);
    }

    pub(crate) fn read_window(&mut self, start: u64, count: u64) -> Result<&[f32], MediaError> {
        let channels = self.channels();
        let known = self.info.frame_count.unwrap_or(u64::MAX);
        if start >= known {
            return Ok(&[]);
        }
        let end = start.saturating_add(count).min(known);
        let ahead = u64::from(self.info.sample_rate) * 2;
        if start < self.start || start > self.end() + ahead {
            self.decoder.seek(start.saturating_sub(PREROLL))?;
            self.window.clear();
            self.at_end = false;
            self.start = start.saturating_sub(PREROLL);
        }
        while self.end() < end && !self.at_end {
            match self.decoder.next()? {
                Some(block) => self.take(block),
                None => self.at_end = true,
            }
            // (A decoder can begin far before what it is asked for.)
            if self.end() < start {
                (self.start, self.window) = (self.end(), Vec::new());
            }
        }
        let skip = start.min(self.end()).saturating_sub(self.start);
        self.window.drain(..skip as usize * channels);
        self.start += skip;
        let frames = end.min(self.end()).saturating_sub(self.start);
        Ok(&self.window[..frames as usize * channels])
    }
}

/// Neither system: nothing more is decoded.
#[cfg(not(any(windows, target_vendor = "apple")))]
struct Decoder;

#[cfg(not(any(windows, target_vendor = "apple")))]
impl Decoder {
    fn open(_: &Path, _: Option<u32>) -> Result<(Self, AudioInfo, Block), MediaError> {
        Err(MediaError::DecoderComponentRequired)
    }
    fn seek(&mut self, _: u64) -> Result<(), MediaError> {
        Ok(())
    }
    fn next(&mut self) -> Result<Option<Block>, MediaError> {
        Ok(None)
    }
}
