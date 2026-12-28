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
#[cfg(any(windows, target_vendor = "apple"))]
pub(crate) fn aac_stream_lead(sbr: bool) -> i64 {
    if sbr { ENCODER_DELAY + SBR_DELAY } else { 1024 }
}

/// The delay of the common encoders.
#[cfg(any(windows, target_vendor = "apple"))]
pub(crate) const ENCODER_DELAY: i64 = 2112;
/// The delay of band replication in the decoder.
#[cfg(any(windows, target_vendor = "apple"))]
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
    /// Decoded, and its place in the window not reached yet.
    next: Option<Block>,
    /// What comes next goes on where the window ends.
    placed: bool,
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
        Ok(Self {
            decoder,
            info,
            window: Vec::new(),
            start: 0,
            next: Some(first),
            placed: false,
            at_end: false,
        })
    }

    fn channels(&self) -> usize {
        usize::from(self.info.channels)
    }

    fn end(&self) -> u64 {
        self.start + (self.window.len() / self.channels()) as u64
    }

    /// Puts `block` where it belongs: after what the window has. The first one, and that after a
    /// jump, may begin later: until then there is silence, as before the sound of a movie that
    /// begins with its picture. Then it waits.
    fn take(&mut self, mut block: Block) {
        let channels = self.channels();
        let begins = block.start.max(0) as u64;
        let silence = begins.saturating_sub(self.end());
        if !self.placed && silence > 0 {
            let samples = silence.min(PREROLL) as usize * channels;
            self.window.resize(self.window.len() + samples, 0.0);
            self.next = Some(block);
            return;
        }
        if self.window.is_empty() && !self.placed {
            let before = (-block.start).max(0) as usize;
            let before = before.saturating_mul(channels).min(block.samples.len());
            block.samples.drain(..before);
            self.start = self.start.min(begins);
            // (One that is over before the first frame says nothing of the next.)
            self.placed = !block.samples.is_empty();
        } else {
            self.placed = true;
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
            (self.next, self.placed) = (None, false);
            self.at_end = false;
            self.start = start.saturating_sub(PREROLL);
        }
        while self.end() < end && !self.at_end {
            let block = match self.next.take() {
                Some(block) => Some(block),
                None => self.decoder.next()?,
            };
            match block {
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
    fn seek(&self, _: u64) -> Result<(), MediaError> {
        Ok(())
    }
    fn next(&self) -> Result<Option<Block>, MediaError> {
        Ok(None)
    }
}
