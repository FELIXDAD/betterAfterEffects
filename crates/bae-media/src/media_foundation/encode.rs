use std::ptr;
use std::sync::OnceLock;

use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::CoTaskMemFree;
use windows::core::{GUID, Interface};

use super::platform::{Platform, timestamp, write_error};
use crate::export::convert_frame_cow;
use crate::{
    AlphaMode, CpuFrame, EncodeOutput, EncodeSettings, Encoder, EncoderFormat, MediaError,
    PixelFormat, VideoCodec,
};

fn subtype(codec: VideoCodec) -> Option<GUID> {
    match codec {
        VideoCodec::H264 => Some(MFVideoFormat_H264),
        VideoCodec::Hevc => Some(MFVideoFormat_HEVC),
        _ => None,
    }
}

fn has_encoder(codec: VideoCodec) -> Result<bool, MediaError> {
    let platform = Platform::new()?;
    let output = MFT_REGISTER_TYPE_INFO {
        guidMajorType: MFMediaType_Video,
        guidSubtype: subtype(codec).unwrap(),
    };
    let mut flags = MFT_ENUM_FLAG_HARDWARE | MFT_ENUM_FLAG_SORTANDFILTER;
    if codec == VideoCodec::H264 {
        flags |= MFT_ENUM_FLAG_SYNCMFT | MFT_ENUM_FLAG_ASYNCMFT;
    }
    let mut list = ptr::null_mut();
    let mut count = 0;
    // SAFETY: MFTEnumEx transfers an array of count owned COM references.
    unsafe {
        (platform.enumerate)(
            MFT_CATEGORY_VIDEO_ENCODER,
            flags,
            ptr::null(),
            &output,
            &mut list,
            &mut count,
        )
        .ok()?;
        if !list.is_null() {
            ptr::drop_in_place(ptr::slice_from_raw_parts_mut(list, count as usize));
            CoTaskMemFree(Some(list.cast()));
        }
    }
    Ok(count != 0)
}

fn availability(codec: VideoCodec) -> Option<&'static OnceLock<bool>> {
    static H264: OnceLock<bool> = OnceLock::new();
    static HEVC: OnceLock<bool> = OnceLock::new();
    match codec {
        VideoCodec::H264 => Some(&H264),
        VideoCodec::Hevc => Some(&HEVC),
        _ => None,
    }
}

/// Last enumeration result. UI readers never wait for Media Foundation.
pub fn cached_encoder_availability(codec: VideoCodec) -> Option<bool> {
    availability(codec)?.get().copied()
}

/// System H.264 encoder or hardware HEVC encoder, cached for the format menu.
pub fn encoder_available(codec: VideoCodec) -> bool {
    availability(codec)
        .is_some_and(|cache| *cache.get_or_init(|| has_encoder(codec).unwrap_or(false)))
}

/// H.264 and HEVC via the Media Foundation Sink Writer, with optional QuickTime muxing.
#[derive(Debug, Default, Clone, Copy)]
pub struct MfWriterFormat;

impl EncoderFormat for MfWriterFormat {
    fn id(&self) -> &str {
        "mediafoundation"
    }
    fn supports(&self, settings: &EncodeSettings) -> bool {
        encoder_available(settings.codec)
            && settings.path.extension().is_some_and(|ext| {
                ext.eq_ignore_ascii_case("mp4")
                    || ext.eq_ignore_ascii_case("m4v")
                    || ext.eq_ignore_ascii_case("mov")
            })
    }
    fn create(&self, settings: &EncodeSettings) -> Result<Box<dyn Encoder>, MediaError> {
        if settings
            .path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("mov"))
        {
            return crate::quicktime::encode(settings, self);
        }
        let input = if settings.bit_depth > 8 {
            VideoInput::P010
        } else {
            VideoInput::Bgra
        };
        Ok(Box::new(Writer::new(settings, input)?))
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum VideoInput {
    Bgra,
    LimitedNv12,
    /// Limited range 10-bit 4:2:0, converted from the renderer's half
    /// floats; the input of HEVC Main 10.
    P010,
}

pub(super) struct Writer {
    writer: IMFSinkWriter,
    stream: u32,
    audio_stream: Option<u32>,
    audio_frames: i64,
    settings: EncodeSettings,
    video_input: VideoInput,
    frames: u64,
    platform: Platform,
}

// SAFETY: the free-threaded Sink Writer is used serially; Platform maintains the MTA.
unsafe impl Send for Writer {}

fn pack(a: u32, b: u32) -> u64 {
    (u64::from(a) << 32) | u64::from(b)
}

impl Writer {
    pub(super) fn new(
        settings: &EncodeSettings,
        video_input: VideoInput,
    ) -> Result<Self, MediaError> {
        Self::after_trial(settings, video_input, |settings| {
            try_held_rate(settings, video_input, &std::env::temp_dir())
        })
    }

    fn after_trial(
        settings: &EncodeSettings,
        video_input: VideoInput,
        trial: impl FnOnce(&EncodeSettings) -> Result<(), MediaError>,
    ) -> Result<Self, MediaError> {
        // AE's Bitrate Encoding ▸ CBR: not found out in the middle of an export.
        if settings.constant_bit_rate
            && settings.bit_rate.is_some()
            && let Err(error) = trial(settings)
        {
            tracing::warn!(
                "{:?}: this encoder fails at a constant bit rate ({error}), variable instead",
                settings.codec
            );
            let settings = EncodeSettings {
                constant_bit_rate: false,
                ..settings.clone()
            };
            return Self::open(&settings, video_input);
        }
        Self::open(settings, video_input)
    }

    fn open(settings: &EncodeSettings, video_input: VideoInput) -> Result<Self, MediaError> {
        settings.validate()?;
        let subtype = subtype(settings.codec)
            .ok_or_else(|| MediaError::Unsupported(format!("{:?}", settings.codec)))?;
        let ten_bit = settings.bit_depth == 10 && settings.codec == VideoCodec::Hevc;
        if settings.has_alpha()
            || !(settings.bit_depth == 8 || ten_bit)
            || ten_bit != (video_input == VideoInput::P010)
        {
            return Err(MediaError::Unsupported(
                "Media Foundation output requires opaque 8-bit video or 10-bit HEVC".into(),
            ));
        }
        let platform = Platform::new()?;
        let attrs = platform.attributes()?;
        let output = platform.video_type(&subtype)?;
        let (input_subtype, stride, input_range) = match video_input {
            VideoInput::Bgra => (
                MFVideoFormat_RGB32,
                settings.width * 4,
                MFNominalRange_0_255,
            ),
            VideoInput::LimitedNv12 => (MFVideoFormat_NV12, settings.width, MFNominalRange_16_235),
            VideoInput::P010 => (
                MFVideoFormat_P010,
                settings.width * 2,
                MFNominalRange_16_235,
            ),
        };
        let input = platform.video_type(&input_subtype)?;
        // SAFETY: MF media types and attributes remain live through negotiation.
        unsafe {
            attrs.SetUINT32(&MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS, 1)?;
            attrs.SetGUID(&MF_TRANSCODE_CONTAINERTYPE, &MFTranscodeContainerType_MPEG4)?;
            for ty in [&input, &output] {
                ty.SetUINT64(&MF_MT_FRAME_SIZE, pack(settings.width, settings.height))?;
                ty.SetUINT64(
                    &MF_MT_FRAME_RATE,
                    pack(settings.frame_rate.num, settings.frame_rate.den),
                )?;
                ty.SetUINT64(
                    &MF_MT_PIXEL_ASPECT_RATIO,
                    pack(settings.pixel_aspect.num, settings.pixel_aspect.den),
                )?;
                ty.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)?;
            }
            input.SetUINT32(&MF_MT_DEFAULT_STRIDE, stride)?;
            super::color::write(&output, &settings.color)?;
            super::color::write(&input, &settings.color)?;
            input.SetUINT32(&MF_MT_VIDEO_NOMINAL_RANGE, input_range.0 as u32)?;
            output.SetUINT32(&MF_MT_VIDEO_NOMINAL_RANGE, MFNominalRange_16_235.0 as u32)?;
            if ten_bit {
                output.SetUINT32(
                    &MF_MT_MPEG2_PROFILE,
                    eAVEncH265VProfile_Main_420_10.0 as u32,
                )?;
            }
            let bit_rate: u32 = settings
                .bit_rate
                .unwrap_or(16_000_000)
                .try_into()
                .map_err(|_| MediaError::Unsupported("MP4 bitrate exceeds UINT32".into()))?;
            output.SetUINT32(&MF_MT_AVG_BITRATE, bit_rate)?;
            let params = platform.attributes()?;
            if let Some(interval) = settings.effective_keyframe_interval() {
                // Hardware encoders read the codec API value, Microsoft's
                // software encoder the media type's.
                params.SetUINT32(&CODECAPI_AVEncMPVGOPSize, interval)?;
                output.SetUINT32(&MF_MT_MAX_KEYFRAME_SPACING, interval)?;
            }
            if let Some(q) = settings.quality {
                params.SetUINT32(
                    &CODECAPI_AVEncCommonQuality,
                    (100.0 * q.clamp(0.0, 1.0)).round() as u32,
                )?;
            }
            if let Some(dir) = settings.path.parent().filter(|p| !p.as_os_str().is_empty()) {
                std::fs::create_dir_all(dir).map_err(|e| MediaError::io(dir, e))?;
            }
            let open = |constant: bool| -> Result<_, MediaError> {
                let writer: IMFSinkWriter = platform
                    .open_url(&CLSID_MFSinkWriter, &settings.path, &attrs)
                    .map_err(|e| write_error(&settings.path, e))?;
                let start = || -> windows::core::Result<(u32, Option<u32>)> {
                    let stream = writer.AddStream(&output)?;
                    writer.SetInputMediaType(stream, &input, &params)?;
                    if constant {
                        hold_rate(&writer, stream, bit_rate)?;
                    }
                    let audio = settings
                        .audio
                        .as_ref()
                        .map(|settings| add_audio(&platform, &writer, settings))
                        .transpose()?;
                    writer.BeginWriting()?;
                    Ok((stream, audio))
                };
                match start() {
                    Ok((stream, audio)) => Ok((writer, stream, audio)),
                    Err(error) => {
                        drop(writer);
                        let _ = std::fs::remove_file(&settings.path);
                        Err(write_error(&settings.path, error))
                    }
                }
            };
            // AE's Bitrate Encoding ▸ CBR.
            let mut constant = settings.constant_bit_rate && settings.bit_rate.is_some();
            let opened = match open(constant) {
                Err(error) if constant => {
                    // An encoder without it still writes the movie.
                    tracing::warn!(
                        "{:?}: no constant bit rate here ({error}), variable instead",
                        settings.codec
                    );
                    constant = false;
                    open(false)
                }
                opened => opened,
            };
            let (writer, stream, audio_stream) = opened?;
            Ok(Self {
                writer,
                stream,
                audio_stream,
                audio_frames: 0,
                settings: EncodeSettings {
                    // What the encoder took.
                    constant_bit_rate: constant,
                    ..settings.clone()
                },
                video_input,
                frames: 0,
                platform,
            })
        }
    }
}

/// How many pictures an encoder is tried with: more than it holds back.
const TRIED: usize = 24;

/// Writes a few pictures at a constant bit rate, half of them even and half full of grain, to a
/// file below `parent` that is not kept. An encoder can take the setting and fail once it has to
/// do it, in the middle of somebody's export.
fn try_held_rate(
    settings: &EncodeSettings,
    input: VideoInput,
    parent: &std::path::Path,
) -> Result<(), MediaError> {
    let Ok(dir) = tempfile::tempdir_in(parent) else {
        return Ok(());
    };
    let tried = write_trial(settings, input, dir.path().join("trial.mp4"));
    remove(dir);
    tried
}

/// Removes the folder of a trial, whatever came of it. Its writer is closed by now, but whoever
/// looks at new files (a virus scanner) may hold the movie a moment longer.
fn remove(dir: tempfile::TempDir) {
    for _ in 0..50 {
        if std::fs::remove_dir_all(dir.path()).is_ok() || !dir.path().exists() {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    tracing::warn!("{}: not removed", dir.path().display());
}

fn write_trial(
    settings: &EncodeSettings,
    input: VideoInput,
    path: std::path::PathBuf,
) -> Result<(), MediaError> {
    let started = std::time::Instant::now();
    let trial = EncodeSettings {
        path: path.clone(),
        audio: None,
        ..settings.clone()
    };
    let mut writer = Writer::open(&trial, input)?;
    if !writer.settings.constant_bit_rate {
        // It says so itself, and will again.
        return Ok(());
    }
    let pixels = settings.width as usize * settings.height as usize;
    let bytes = match input {
        VideoInput::Bgra => pixels * 4,
        VideoInput::LimitedNv12 => pixels * 3 / 2,
        VideoInput::P010 => pixels * 3,
    };
    let even = vec![0x60; bytes];
    let mut seed = 0x9e37_79b9_7f4a_7c15_u64;
    let mut grain = Vec::with_capacity(bytes + 8);
    while grain.len() < bytes {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        // (Around the same grey, within what video levels have.)
        grain.extend(((seed & 0x3f3f_3f3f_3f3f_3f3f) | 0x4040_4040_4040_4040).to_le_bytes());
    }
    grain.truncate(bytes);
    for index in 0..TRIED {
        writer.write_video(if index < TRIED / 2 { &even } else { &grain })?;
    }
    Box::new(writer).finish()?;
    let written = crate::mp4::read_moov(&path)
        .and_then(|moov| Some(crate::mp4::video_sample_sizes(&moov)?.len()));
    match written {
        Some(TRIED) => {
            tracing::debug!(
                "{:?} {}x{}: a constant bit rate tried in {:?}",
                settings.codec,
                settings.width,
                settings.height,
                started.elapsed()
            );
            Ok(())
        }
        written => Err(MediaError::Unsupported(format!(
            "{} of {TRIED} pictures at a constant bit rate",
            written.unwrap_or(0)
        ))),
    }
}

/// Has the encoder of `stream` hold the rate of `bit_rate` bits per second. What the Sink
/// Writer hands on with an input type comes after the encoder's media types are set, and that
/// is too late for the kind of rate control: it takes that with its next types.
fn hold_rate(writer: &IMFSinkWriter, stream: u32, bit_rate: u32) -> windows::core::Result<()> {
    let writer: IMFSinkWriterEx = writer.cast()?;
    // SAFETY: live COM objects of a stream nothing was written to yet; the out pointers and
    // the values outlive their calls.
    unsafe {
        let transform = |index| {
            let (mut category, mut transform) = (GUID::zeroed(), None);
            writer
                .GetTransformForStream(stream, index, Some(&mut category), &mut transform)
                .ok()?;
            Some((category, transform))
        };
        let encoder = (0..)
            .map_while(transform)
            .find_map(|(category, transform)| {
                transform.filter(|_| category == MFT_CATEGORY_VIDEO_ENCODER)
            })
            .ok_or(MF_E_UNSUPPORTED_SERVICE)?;
        let codec: ICodecAPI = encoder.cast()?;
        let constant = eAVEncCommonRateControlMode_CBR.0 as u32;
        codec.SetValue(&CODECAPI_AVEncCommonRateControlMode, &constant.into())?;
        codec.SetValue(&CODECAPI_AVEncCommonMeanBitRate, &bit_rate.into())?;
        // How far it may run ahead: a second, in bytes. (Some have a length of their own.)
        let _ = codec.SetValue(&CODECAPI_AVEncCommonBufferSize, &(bit_rate / 8).into());
        let output = encoder.GetOutputCurrentType(0)?;
        let input = encoder.GetInputCurrentType(0)?;
        encoder.SetOutputType(0, &output, 0)?;
        encoder.SetInputType(0, &input, 0)?;
        match u32::try_from(&codec.GetValue(&CODECAPI_AVEncCommonRateControlMode)?)? == constant {
            true => Ok(()),
            false => Err(MF_E_UNSUPPORTED_SERVICE.into()),
        }
    }
}

fn add_audio(
    platform: &Platform,
    writer: &IMFSinkWriter,
    settings: &crate::export::AudioEncodeSettings,
) -> windows::core::Result<u32> {
    let pcm = platform.stream_type(&MFMediaType_Audio, &MFAudioFormat_PCM)?;
    let aac = platform.stream_type(&MFMediaType_Audio, &MFAudioFormat_AAC)?;
    let channels = u32::from(settings.channels);
    // SAFETY: both live media types describe the stream supplied to this writer.
    unsafe {
        for ty in [&pcm, &aac] {
            ty.SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, channels)?;
            ty.SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, settings.sample_rate)?;
            ty.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 16)?;
        }
        pcm.SetUINT32(&MF_MT_AUDIO_BLOCK_ALIGNMENT, channels * 2)?;
        pcm.SetUINT32(
            &MF_MT_AUDIO_AVG_BYTES_PER_SECOND,
            settings.sample_rate * channels * 2,
        )?;
        aac.SetUINT32(&MF_MT_AUDIO_AVG_BYTES_PER_SECOND, 24_000)?;
        let stream = writer.AddStream(&aac)?;
        writer.SetInputMediaType(stream, &pcm, None)?;
        Ok(stream)
    }
}

impl Encoder for Writer {
    fn settings(&self) -> &EncodeSettings {
        &self.settings
    }
    fn frames_written(&self) -> u64 {
        self.frames
    }
    fn input_format(&self) -> Option<(PixelFormat, AlphaMode)> {
        let format = if self.video_input == VideoInput::P010 {
            PixelFormat::Rgba16Float
        } else {
            PixelFormat::Bgra8
        };
        Some((format, AlphaMode::Opaque))
    }
    fn push_frame(&mut self, frame: &CpuFrame) -> Result<(), MediaError> {
        if (frame.width, frame.height) != (self.settings.width, self.settings.height)
            || frame.data.len() != frame.expected_len()
        {
            return Err(MediaError::Unsupported(
                "invalid video input frame dimensions or length".into(),
            ));
        }
        if self.video_input == VideoInput::P010 {
            let frame = convert_frame_cow(frame, PixelFormat::Rgba16Float, AlphaMode::Opaque);
            let data = crate::yuv::p010_from_rgba_half(&frame, &self.settings.color);
            return self.write_video(&data);
        }
        let frame = convert_frame_cow(frame, PixelFormat::Bgra8, AlphaMode::Opaque);
        self.write_video(&frame.data)
    }

    fn push_audio(&mut self, pcm: &crate::AudioBuffer) -> Result<(), MediaError> {
        let (Some(stream), Some(settings)) = (self.audio_stream, &self.settings.audio) else {
            return Err(MediaError::Unsupported("no audio stream".into()));
        };
        settings.validate_input(pcm)?;
        if pcm.frames() == 0 {
            return Ok(());
        }
        let bytes: Vec<u8> = pcm
            .samples
            .iter()
            .flat_map(|v| ((v.clamp(-1.0, 1.0) * 32768.0).round() as i16).to_le_bytes())
            .collect();
        let at =
            |sample: i64| ((i128::from(sample) * 10_000_000) / i128::from(pcm.sample_rate)) as i64;
        let end = self.audio_frames + pcm.frames() as i64;
        self.write_sample(
            stream,
            &bytes,
            at(self.audio_frames),
            at(end) - at(self.audio_frames),
        )?;
        self.audio_frames = end;
        Ok(())
    }

    fn finish(self: Box<Self>) -> Result<EncodeOutput, MediaError> {
        // SAFETY: all frames have been submitted to this synchronous sink.
        if let Err(error) = unsafe { self.writer.Finalize() } {
            let error = write_error(&self.settings.path, error);
            self.abort();
            return Err(error);
        }
        Ok(EncodeOutput {
            files: vec![self.settings.path.clone()],
            frames: self.frames,
            stats: crate::EncodeStats {
                threads: 1,
                bytes: std::fs::metadata(&self.settings.path)
                    .map_err(|e| MediaError::io(&self.settings.path, e))?
                    .len(),
                ..Default::default()
            },
        })
    }
    fn abort(self: Box<Self>) {
        let path = self.settings.path.clone();
        drop(self);
        let _ = std::fs::remove_file(path);
    }
}

impl Writer {
    /// Writes a tightly packed frame in the negotiated input type.
    pub(super) fn write_video(&mut self, data: &[u8]) -> Result<(), MediaError> {
        let rate = self.settings.frame_rate;
        let pts = timestamp(self.frames as i64, rate);
        self.write_sample(
            self.stream,
            data,
            pts,
            timestamp(self.frames as i64 + 1, rate) - pts,
        )?;
        self.frames += 1;
        Ok(())
    }

    fn write_sample(
        &self,
        stream: u32,
        data: &[u8],
        pts: i64,
        duration: i64,
    ) -> Result<(), MediaError> {
        let len = u32::try_from(data.len())
            .map_err(|_| MediaError::Unsupported("sample exceeds UINT32".into()))?;
        // SAFETY: the allocated and locked buffer has exactly len writable bytes;
        // the sample owns it while the asynchronous encoder consumes the frame.
        unsafe {
            let mut buffer = None;
            (self.platform.buffer)(len, &mut buffer).ok()?;
            let buffer = buffer.unwrap();
            let mut dest = ptr::null_mut();
            buffer.Lock(&mut dest, None, None)?;
            ptr::copy_nonoverlapping(data.as_ptr(), dest, len as usize);
            buffer.Unlock()?;
            buffer.SetCurrentLength(len)?;
            let mut sample = None;
            (self.platform.sample)(&mut sample).ok()?;
            let sample = sample.unwrap();
            sample.AddBuffer(&buffer)?;
            sample.SetSampleTime(pts)?;
            sample.SetSampleDuration(duration)?;
            self.writer
                .WriteSample(stream, &sample)
                .map_err(|e| write_error(&self.settings.path, e))?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `None`: no such encoder here.
    fn held(path: std::path::PathBuf, width: u32, height: u32) -> Option<EncodeSettings> {
        if !encoder_available(VideoCodec::H264) {
            eprintln!("SKIP: no H.264 encoder");
            return None;
        }
        let rate = crate::FrameRate::FPS_30;
        let mut settings = EncodeSettings::new(path, VideoCodec::H264, width, height, rate);
        settings.bit_rate = Some(16_000_000);
        settings.constant_bit_rate = true;
        Some(settings)
    }

    #[test]
    fn an_encoder_that_fails_at_a_constant_bit_rate_writes_the_movie_without() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("movie.mp4");
        let Some(mut settings) = held(path.clone(), 640, 360) else {
            return;
        };
        let fails = |_: &EncodeSettings| Err(MediaError::Unsupported("in the middle".into()));
        let mut writer = Writer::after_trial(&settings, VideoInput::Bgra, fails).unwrap();
        assert!(!writer.settings.constant_bit_rate, "it is told");
        for _ in 0..10 {
            writer.write_video(&vec![0x60; 640 * 360 * 4]).unwrap();
        }
        assert_eq!(Box::new(writer).finish().unwrap().frames, 10);
        let moov = crate::mp4::read_moov(&path).unwrap();
        assert_eq!(crate::mp4::video_sample_sizes(&moov).unwrap().len(), 10);
        // Nothing is tried for a movie that has not asked for it.
        settings.constant_bit_rate = false;
        let tried = |_: &EncodeSettings| panic!("tried");
        let writer = Writer::after_trial(&settings, VideoInput::Bgra, tried).unwrap();
        Box::new(writer).abort();
    }

    #[test]
    fn a_trial_leaves_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let left = || std::fs::read_dir(dir.path()).unwrap().count();
        for (width, height) in [(640, 360), (3840, 2160)] {
            let Some(settings) = held(dir.path().join("movie.mp4"), width, height) else {
                return;
            };
            let started = std::time::Instant::now();
            let tried = try_held_rate(&settings, VideoInput::Bgra, dir.path());
            println!(
                "SHOW {width}x{height}: {tried:?} in {:?}",
                started.elapsed()
            );
            assert_eq!(left(), 0);
        }
        // One that ends in the middle.
        let trial = tempfile::tempdir_in(dir.path()).unwrap();
        let settings = held(trial.path().join("trial.mp4"), 640, 360).unwrap();
        let mut writer = Writer::open(&settings, VideoInput::Bgra).unwrap();
        for _ in 0..5 {
            writer.write_video(&vec![0x60; 640 * 360 * 4]).unwrap();
        }
        drop(writer);
        assert_eq!(left(), 1);
        remove(trial);
        assert_eq!(left(), 0);
    }
}
