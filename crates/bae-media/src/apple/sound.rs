//! Sound decoded by AVFoundation, for [`crate::system_sound`].

use std::path::{Path, PathBuf};

use objc2::AllocAnyThread as _;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2_av_foundation::{
    AVAssetReader, AVAssetReaderStatus, AVAssetReaderTrackOutput, AVAssetTrack, AVMediaTypeAudio,
    AVMediaTypeVideo, AVURLAsset, AVURLAssetPreferPreciseDurationAndTimingKey,
};
use objc2_avf_audio::{
    AVFormatIDKey, AVLinearPCMBitDepthKey, AVLinearPCMIsBigEndianKey, AVLinearPCMIsFloatKey,
    AVLinearPCMIsNonInterleaved, AVNumberOfChannelsKey,
};
use objc2_core_audio_types::{AudioStreamBasicDescription, kAudioFormatLinearPCM};
use objc2_core_media::{
    CMAudioFormatDescriptionGetStreamBasicDescription, CMFormatDescription, CMSampleBuffer, CMTime,
    CMTimeFlags, CMTimeRange,
};
use objc2_foundation::{NSDictionary, NSNumber, NSString, NSURL};

use super::{platform_error, reader_error};
use crate::system_sound::{Block, ENCODER_DELAY, SBR_DELAY, aac_stream_lead};
use crate::{AudioInfo, MediaError};

type Settings = Retained<NSDictionary<NSString, AnyObject>>;

pub(crate) struct Decoder {
    path: PathBuf,
    asset: Retained<AVURLAsset>,
    track: Retained<AVAssetTrack>,
    settings: Settings,
    reader: Retained<AVAssetReader>,
    output: Retained<AVAssetReaderTrackOutput>,
    rate: u32,
    channels: usize,
    /// How much later sound is than its time says: a stream of AAC comes without
    /// all of what is in front of it, and AE leaves out less. Earlier (negative) in a
    /// movie whose picture begins later than the movie: the source begins with it.
    late: i64,
}

// SAFETY: used through `&mut self` alone, by one thread at a time; the objects
// have no ties to the thread they were made on.
unsafe impl Send for Decoder {}

/// What a sound format says of itself.
fn described(format: &CMFormatDescription) -> Option<AudioStreamBasicDescription> {
    // SAFETY: null, or a description that lives as long as `format`.
    unsafe { CMAudioFormatDescriptionGetStreamBasicDescription(format).as_ref() }.copied()
}

/// Interleaved floats at the file's own rate; `channels`, if not its own.
fn settings(channels: Option<u32>) -> Settings {
    let number = |n: u32| NSNumber::new_u32(n);
    let flag = |on: bool| NSNumber::new_bool(on);
    // SAFETY: constants of AVFAudio.
    unsafe {
        let mut entries = vec![
            (AVFormatIDKey, number(kAudioFormatLinearPCM)),
            (AVLinearPCMBitDepthKey, number(32)),
            (AVLinearPCMIsFloatKey, flag(true)),
            (AVLinearPCMIsBigEndianKey, flag(false)),
            (AVLinearPCMIsNonInterleaved, flag(false)),
        ];
        entries.extend(channels.map(|n| (AVNumberOfChannelsKey, number(n))));
        let keys: Vec<&NSString> = entries.iter().map(|(k, _)| k.expect("AVFAudio")).collect();
        let values: Vec<&AnyObject> = entries.iter().map(|(_, v)| v.as_ref()).collect();
        NSDictionary::from_slices(&keys, &values)
    }
}

/// A reader of `track` from `from` on that has begun.
fn begin(
    asset: &AVURLAsset,
    track: &AVAssetTrack,
    settings: &Settings,
    from: CMTime,
) -> Result<(Retained<AVAssetReader>, Retained<AVAssetReaderTrackOutput>), MediaError> {
    // SAFETY: plain AVFoundation calls with valid arguments.
    unsafe {
        let reader = AVAssetReader::assetReaderWithAsset_error(asset)
            .map_err(|e| platform_error(e.localizedDescription().to_string()))?;
        let output = AVAssetReaderTrackOutput::initWithTrack_outputSettings(
            AVAssetReaderTrackOutput::alloc(),
            track,
            Some(settings),
        );
        output.setAlwaysCopiesSampleData(false);
        if !reader.canAddOutput(&output) {
            return Err(platform_error("cannot read the sound"));
        }
        reader.addOutput(&output);
        reader.setTimeRange(CMTimeRange {
            start: from,
            duration: objc2_core_media::kCMTimePositiveInfinity,
        });
        if !reader.startReading() {
            return Err(reader_error(&reader));
        }
        Ok((reader, output))
    }
}

fn at(frame: u64, rate: u32) -> CMTime {
    CMTime {
        value: frame as i64,
        timescale: rate as i32,
        flags: CMTimeFlags::Valid,
        epoch: 0,
    }
}

impl Decoder {
    pub(crate) fn open(
        path: &Path,
        core: Option<u32>,
    ) -> Result<(Self, AudioInfo, Block), MediaError> {
        let text = path
            .to_str()
            .ok_or_else(|| MediaError::decode(path, "path is not valid UTF-8"))?;
        if !path.is_file() {
            let missing = std::io::Error::new(std::io::ErrorKind::NotFound, "no such file");
            return Err(MediaError::io(path, missing));
        }
        // SAFETY: plain AVFoundation calls with valid arguments.
        let (asset, track, format, length) = unsafe {
            let url = NSURL::fileURLWithPath(&NSString::from_str(text));
            // (Times counted, not guessed from the bit rate.)
            let precise = NSNumber::new_bool(true);
            let options = NSDictionary::<NSString, AnyObject>::from_slices(
                &[AVURLAssetPreferPreciseDurationAndTimingKey],
                &[AsRef::<AnyObject>::as_ref(&*precise)],
            );
            let asset = AVURLAsset::URLAssetWithURL_options(&url, Some(&options));
            let sound = AVMediaTypeAudio.ok_or_else(|| platform_error("no AVMediaTypeAudio"))?;
            #[allow(deprecated)]
            let track = asset
                .tracksWithMediaType(sound)
                .firstObject()
                .ok_or_else(|| MediaError::decode(path, "no audio stream"))?;
            let formats = track.formatDescriptions();
            // (An array of CMFormatDescription, which `formats` keeps.)
            let format = formats.firstObject().and_then(|f: Retained<AnyObject>| {
                described(&*Retained::as_ptr(&f).cast::<CMFormatDescription>())
            });
            let length = track.timeRange().duration;
            (asset, track, format, length)
        };
        // More than two channels are mixed down to two: nothing here has more.
        let many = format.is_some_and(|f| f.mChannelsPerFrame > 2);
        let settings = settings(many.then_some(2));
        let (reader, output) = begin(&asset, &track, &settings, at(0, 1))?;
        let mut decoder = Self {
            path: path.to_owned(),
            asset,
            track,
            settings,
            reader,
            output,
            rate: 0,
            channels: 0,
            late: 0,
        };
        // What comes out says the rate and the channels: the file may only know
        // those of the core.
        let sample = decoder
            .sample()?
            .ok_or_else(|| MediaError::decode(path, "no sound"))?;
        // SAFETY: a sample of sound.
        let format = unsafe { sample.format_description() }
            .and_then(|f| described(&f))
            .ok_or_else(|| MediaError::decode(path, "sound without a format"))?;
        decoder.rate = format.mSampleRate as u32;
        decoder.channels = format.mChannelsPerFrame as usize;
        let sbr = core.map(|core| core * 2 == decoder.rate);
        if let Some(sbr) = sbr.filter(|_| crate::mp4::read_moov(path).is_none()) {
            let whole = match sbr {
                true => 2 * ENCODER_DELAY + SBR_DELAY,
                false => ENCODER_DELAY,
            };
            decoder.late = whole - aac_stream_lead(sbr);
        }
        // SAFETY: plain AVFoundation calls.
        let picture = unsafe {
            #[allow(deprecated)]
            AVMediaTypeVideo.and_then(|kind| decoder.asset.tracksWithMediaType(kind).firstObject())
        };
        let begins = picture.and_then(|track| super::first_shown(&track));
        let begins = begins.unwrap_or(0).max(0) as f64 / crate::Time::FLICKS_PER_SECOND as f64;
        decoder.late -= (begins * f64::from(decoder.rate)).round() as i64;
        let late = decoder.late;
        let first = decoder.block(&sample)?;
        let info = AudioInfo {
            sample_rate: decoder.rate,
            channels: decoder.channels as u16,
            // SAFETY: arithmetic on a time.
            frame_count: match unsafe { length.seconds() } {
                s if s.is_finite() && s > 0.0 => {
                    Some(((s * format.mSampleRate).round() as u64).saturating_add_signed(late))
                }
                _ => None,
            },
            codec: "system".into(),
        };
        Ok((decoder, info, first))
    }

    pub(crate) fn seek(&mut self, frame: u64) -> Result<(), MediaError> {
        // SAFETY: cancelling is always allowed.
        unsafe { self.reader.cancelReading() };
        let from = at(frame.saturating_add_signed(-self.late), self.rate);
        (self.reader, self.output) = begin(&self.asset, &self.track, &self.settings, from)?;
        Ok(())
    }

    fn sample(&mut self) -> Result<Option<Retained<CMSampleBuffer>>, MediaError> {
        loop {
            // SAFETY: the reader has begun.
            unsafe {
                let Some(sample) = self.output.copyNextSampleBuffer() else {
                    return match self.reader.status() {
                        AVAssetReaderStatus::Failed => Err(reader_error(&self.reader)),
                        _ => Ok(None),
                    };
                };
                // (Markers have no sound.)
                if sample.num_samples() > 0 {
                    return Ok(Some(sample));
                }
            }
        }
    }

    fn block(&self, sample: &CMSampleBuffer) -> Result<Block, MediaError> {
        let failed = || MediaError::decode(&self.path, "sound without samples");
        // SAFETY: the buffer has `length` bytes, which are floats as asked for.
        unsafe {
            let data = sample.data_buffer().ok_or_else(failed)?;
            let mut samples = vec![0.0_f32; data.data_length() / 4];
            if let Some(first) = std::ptr::NonNull::new(samples.as_mut_ptr().cast())
                && !samples.is_empty()
                && data.copy_data_bytes(0, samples.len() * 4, first) != 0
            {
                return Err(failed());
            }
            let time = sample.presentation_time_stamp().seconds();
            Ok(Block {
                start: (time * f64::from(self.rate)).round() as i64 + self.late,
                samples,
            })
        }
    }

    pub(crate) fn next(&mut self) -> Result<Option<Block>, MediaError> {
        let sample = self.sample()?;
        sample.map(|s| self.block(&s)).transpose()
    }
}
