//! Sound decoded by Media Foundation, for [`crate::system_sound`].
//!
//! It is only ever read forwards, from the start, and its samples are counted: the
//! times it comes with say little. In an MP4 they count from where the file says that
//! its sound begins, but are 0 for all of what is before that; in a stream without a
//! table of its packets they are guessed from the bit rate, and so is where a jump
//! (`IMFSourceReader::SetCurrentPosition`) lands. Decoding a minute takes a fraction of
//! a second, and what is heard again and again is soon read from the PCM kept of it
//! ([`crate::conform`]).

use std::path::{Path, PathBuf};

use windows::Win32::Media::MediaFoundation::*;

use super::platform::Platform;
use crate::system_sound::{Block, SBR_DELAY, aac_stream_lead};
use crate::{AudioInfo, MediaError};

const AUDIO: u32 = MF_SOURCE_READER_FIRST_AUDIO_STREAM.0 as u32;
const VIDEO: u32 = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;
/// Media Foundation says how long a file is in 100 ns.
const SECOND: i64 = 10_000_000;

pub(crate) struct Decoder {
    // (Dropped before the platform it needs.)
    reader: IMFSourceReader,
    _platform: Platform,
    path: PathBuf,
    format: Format,
    core: Option<u32>,
    /// Where the sound that comes next begins.
    at: i64,
    /// Decoded already.
    first: Option<Block>,
}

// SAFETY: used through `&mut self` alone; the reader is a free-threaded object
// in the multithreaded apartment the platform holds.
unsafe impl Send for Decoder {}

#[derive(Clone, Copy, PartialEq)]
struct Format {
    rate: u32,
    channels: u32,
    /// 32-bit floats, or 16-bit integers.
    float: bool,
}

impl Format {
    fn of(reader: &IMFSourceReader) -> windows::core::Result<Self> {
        // SAFETY: queries of the type the reader puts out.
        unsafe {
            let ty = reader.GetCurrentMediaType(AUDIO)?;
            Ok(Self {
                rate: ty.GetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND)?,
                channels: ty.GetUINT32(&MF_MT_AUDIO_NUM_CHANNELS)?,
                float: ty.GetGUID(&MF_MT_SUBTYPE)? == MFAudioFormat_Float,
            })
        }
    }
}

/// Asks for PCM: floats or, from a decoder that has none, 16 bits; two channels
/// of a file that has more (nothing here has more), if the decoder mixes them.
fn choose(platform: &Platform, reader: &IMFSourceReader) -> windows::core::Result<()> {
    // SAFETY: media types made for this reader.
    unsafe {
        let native = reader.GetNativeMediaType(AUDIO, 0)?;
        let many = native
            .GetUINT32(&MF_MT_AUDIO_NUM_CHANNELS)
            .is_ok_and(|n| n > 2);
        let mut last = Ok(());
        for (mixed, subtype) in [
            (true, &MFAudioFormat_Float),
            (true, &MFAudioFormat_PCM),
            (false, &MFAudioFormat_Float),
            (false, &MFAudioFormat_PCM),
        ] {
            if mixed && !many {
                continue;
            }
            let ty = platform.stream_type(&MFMediaType_Audio, subtype)?;
            if mixed {
                ty.SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, 2)?;
            }
            if *subtype == MFAudioFormat_PCM {
                ty.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 16)?;
            }
            last = reader.SetCurrentMediaType(AUDIO, None, &ty);
            if last.is_ok() {
                break;
            }
        }
        last
    }
}

/// Whether an AAC track says in its header that there is band replication.
fn says_sbr(reader: &IMFSourceReader) -> bool {
    let header = || {
        // SAFETY: queries of the track's type; the buffer has the size that is said.
        unsafe {
            let ty = reader.GetNativeMediaType(AUDIO, 0).ok()?;
            if ty.GetGUID(&MF_MT_SUBTYPE).ok()? != MFAudioFormat_AAC {
                return None;
            }
            let mut data = vec![0; ty.GetBlobSize(&MF_MT_USER_DATA).ok()? as usize];
            ty.GetBlob(&MF_MT_USER_DATA, &mut data, None).ok()?;
            Some(data)
        }
    };
    // Behind 12 bytes of Media Foundation's own: 5 bits of object type.
    let kind = header().and_then(|data| Some(data.get(12)? >> 3));
    matches!(kind, Some(5 | 29))
}

/// How much later the sound begins than the picture (before it: negative), in 100 ns, by the
/// times of their first samples, which a reader of its own takes as they are in the file.
/// `None` without a picture.
fn after_the_picture(platform: &Platform, path: &Path) -> Option<i64> {
    let reader = platform
        .open_reader(path, &platform.attributes().ok()?)
        .ok()?;
    let first = |stream: u32| {
        loop {
            let (mut flags, mut time, mut sample) = (0, 0, None);
            // SAFETY: valid out parameters.
            unsafe {
                let out = (
                    Some(&raw mut flags),
                    Some(&raw mut time),
                    Some(&raw mut sample),
                );
                reader
                    .ReadSample(stream, 0, None, out.0, out.1, out.2)
                    .ok()?;
            }
            if sample.is_some() {
                return Some(time);
            }
            if flags & (MF_SOURCE_READERF_ENDOFSTREAM.0 | MF_SOURCE_READERF_ERROR.0) as u32 != 0 {
                return None;
            }
        }
    };
    // SAFETY: the reader keeps what it is given.
    unsafe {
        let every = MF_SOURCE_READER_ALL_STREAMS.0 as u32;
        reader.SetStreamSelection(every, false).ok()?;
        reader.SetStreamSelection(VIDEO, true).ok()?;
        reader.SetStreamSelection(AUDIO, true).ok()?;
    }
    let picture = first(VIDEO)?;
    Some(first(AUDIO)? - picture)
}

impl Decoder {
    pub(crate) fn open(
        path: &Path,
        core: Option<u32>,
    ) -> Result<(Self, AudioInfo, Block), MediaError> {
        let platform = Platform::new()?;
        let attrs = platform.attributes()?;
        let reader = platform.open_reader(path, &attrs)?;
        // SAFETY: the reader keeps what it is given.
        let duration = unsafe {
            reader.SetStreamSelection(MF_SOURCE_READER_ALL_STREAMS.0 as u32, false)?;
            reader.SetStreamSelection(AUDIO, true)?;
            choose(&platform, &reader)?;
            let duration = reader
                .GetPresentationAttribute(MF_SOURCE_READER_MEDIASOURCE.0 as u32, &MF_PD_DURATION)
                .and_then(|d| i64::try_from(&d));
            duration.ok().filter(|d| *d > 0)
        };
        let format = Format::of(&reader)?;
        let mut decoder = Self {
            reader,
            _platform: platform,
            path: path.to_owned(),
            format,
            core,
            at: 0,
            first: None,
        };
        // (The first sound says the rate and the channels: the file may only
        // know those of the core.)
        let mut first = decoder
            .next()?
            .ok_or_else(|| MediaError::decode(path, "no sound"))?;
        let Format { rate, channels, .. } = decoder.format;
        let sbr = core.map_or_else(|| says_sbr(&decoder.reader), |core| core * 2 == rate);
        let trim = crate::mp4::audio_trim(path, rate);
        // How many sample frames come before the first one that counts.
        let movie = crate::mp4::read_moov(path).is_some();
        let lead = if movie {
            // (The delay of band replication is not in what the file says; AE and
            // macOS leave it out.)
            let encoder = trim.map_or(0, |trim| trim.priming as i64);
            encoder + if sbr { SBR_DELAY } else { 0 }
        } else if core.is_some() {
            aac_stream_lead(sbr)
        } else {
            0
        };
        // (What an MP4 or QuickTime file says of it is in `trim`.)
        let late = match movie {
            true => trim.map_or(0, |trim| trim.delay as i64),
            false => {
                let late = after_the_picture(&decoder._platform, path).unwrap_or(0);
                (i128::from(late) * i128::from(rate) / i128::from(SECOND)) as i64
            }
        };
        first.start += late - lead;
        decoder.at += late - lead;
        let info = AudioInfo {
            sample_rate: rate,
            channels: channels as u16,
            frame_count: trim.and_then(|t| t.frames(None)).or_else(|| {
                // (Of a transport stream it is a guess, which can be too short: the sound of a
                // movie ends where the decoder ends.)
                if !movie && !crate::audio::is_audio_file(path) {
                    return None;
                }
                // (Of all of the file: without what it has before the picture.)
                let whole = i128::from(duration?) * i128::from(rate) / i128::from(SECOND);
                Some((whole as u64).saturating_sub((lead - late.min(0)) as u64))
            }),
            codec: "system".into(),
        };
        Ok((decoder, info, first))
    }

    /// Goes on somewhere before `frame`, or at it.
    pub(crate) fn seek(&mut self, frame: u64) -> Result<(), MediaError> {
        if (frame as i64) < self.at {
            let (again, _, first) = Self::open(&self.path, self.core)?;
            *self = again;
            self.first = Some(first);
        }
        Ok(())
    }

    pub(crate) fn next(&mut self) -> Result<Option<Block>, MediaError> {
        if let Some(first) = self.first.take() {
            return Ok(Some(first));
        }
        loop {
            let (mut flags, mut sample) = (0, None);
            // SAFETY: valid out parameters.
            unsafe {
                self.reader.ReadSample(
                    AUDIO,
                    0,
                    None,
                    Some(&mut flags),
                    None,
                    Some(&mut sample),
                )?;
            }
            let has = |flag: MF_SOURCE_READER_FLAG| flags & flag.0 as u32 != 0;
            if has(MF_SOURCE_READERF_ERROR) {
                return Err(MediaError::decode(
                    &self.path,
                    "the sound could not be read",
                ));
            }
            if has(MF_SOURCE_READERF_CURRENTMEDIATYPECHANGED) {
                self.format = Format::of(&self.reader)?;
            }
            if let Some(sample) = sample {
                let samples = self.samples(&sample)?;
                let start = self.at;
                self.at += (samples.len() / self.format.channels.max(1) as usize) as i64;
                return Ok(Some(Block { start, samples }));
            }
            if has(MF_SOURCE_READERF_ENDOFSTREAM) {
                return Ok(None);
            }
        }
    }

    fn samples(&self, sample: &IMFSample) -> Result<Vec<f32>, MediaError> {
        // SAFETY: the buffer is locked while its bytes are read; they need not
        // be aligned.
        unsafe {
            let buffer = sample.ConvertToContiguousBuffer()?;
            let (mut data, mut length) = (std::ptr::null_mut(), 0);
            buffer.Lock(&mut data, None, Some(&mut length))?;
            let bytes = match length {
                0 => &[],
                _ => std::slice::from_raw_parts(data, length as usize),
            };
            let samples = if self.format.float {
                let floats = bytes.as_chunks().0.iter();
                floats.map(|b| f32::from_le_bytes(*b)).collect()
            } else {
                let whole = bytes.as_chunks().0.iter();
                whole
                    .map(|b| f32::from(i16::from_le_bytes(*b)) / 32768.0)
                    .collect()
            };
            buffer.Unlock()?;
            Ok(samples)
        }
    }
}
