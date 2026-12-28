//! Audio: decoded sample access ([`AudioSource`]), sample ↔ [`Time`]
//! conversion and waveform data for the timeline ([`Waveform`]).
//!
//! [`FileAudio`] decodes files with symphonia (WAV, AIFF, MP4 / QuickTime /
//! M4A with AAC, MP3, FLAC); [`probe`] lists a file's audio streams without
//! decoding. [`MemoryAudio`] serves generated audio and tests. Native playback uses [`crate::playback`].
//!
//! 705,600,000 flicks per second is divisible by every common sample rate
//! (8 k … 192 kHz, 44.1 k family included), so sample positions convert to
//! [`Time`] exactly.

use std::collections::BTreeMap;
use std::io::{Read, Seek, SeekFrom};

use parking_lot::Mutex;

use crate::meta::AudioInfo;
use crate::source::MediaError;
use crate::time::Time;

/// The footage item whose sound a layer plays: one with sound, and a file.
/// Nothing is cloned or opened.
pub fn layer_footage<'a>(
    stage: &'a bae_model::Stage,
    layer: &bae_model::PrimPath,
) -> Option<bae_model::PrimView<'a>> {
    footage_with_sound(stage, stage.prim(layer)?.value("source")?.as_prim_ref()?)
}

/// The footage item `item` if it has sound, and a file.
pub(crate) fn footage_with_sound<'a>(
    stage: &'a bae_model::Stage,
    item: &bae_model::PrimPath,
) -> Option<bae_model::PrimView<'a>> {
    let asset = stage.prim(item)?;
    let sound = asset.value("has_audio")?.as_bool()? && asset.value("file:original").is_some();
    sound.then_some(asset)
}

/// Where a footage item was imported from. Where it is now, the project's
/// locator knows (`bae-package`): it may be inside the project.
pub fn imported_from(asset: &bae_model::PrimView<'_>) -> Option<std::path::PathBuf> {
    let original = asset.value("file:original")?.as_str()?;
    Some(bae_model::asset::known(original).as_ref().into())
}

/// Decoded audio: interleaved 32-bit float samples in `-1..=1`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct AudioBuffer {
    /// Samples per second.
    pub sample_rate: u32,
    /// Channels per sample frame.
    pub channels: u16,
    /// `frames * channels` interleaved samples.
    pub samples: Vec<f32>,
}

impl AudioBuffer {
    /// Sample frames in the buffer.
    pub fn frames(&self) -> usize {
        self.samples.len() / usize::from(self.channels.max(1))
    }

    /// Duration of the buffer.
    pub fn duration(&self) -> Time {
        sample_to_time(self.frames() as i64, self.sample_rate)
    }
}

/// Start time of sample frame `sample` at `sample_rate`.
pub fn sample_to_time(sample: i64, sample_rate: u32) -> Time {
    let flicks =
        i128::from(sample) * i128::from(Time::FLICKS_PER_SECOND) / i128::from(sample_rate.max(1));
    Time::from_flicks(flicks as i64)
}

/// The sample frame playing at `time` (floor).
pub fn time_to_sample(time: Time, sample_rate: u32) -> i64 {
    (i128::from(time.flicks()) * i128::from(sample_rate))
        .div_euclid(i128::from(Time::FLICKS_PER_SECOND)) as i64
}

/// An audio stream with random access by sample frame.
pub trait AudioSource: Send {
    /// Stream description.
    fn info(&self) -> &AudioInfo;

    /// Decodes up to `count` sample frames starting at sample frame `start`;
    /// fewer at the end of the stream, none past it.
    fn read(&mut self, start: u64, count: u64) -> Result<AudioBuffer, MediaError>;
}

/// Audio held in memory (generated tones, tests, decoded clips).
#[derive(Clone, Debug)]
pub struct MemoryAudio {
    info: AudioInfo,
    samples: Vec<f32>,
}

impl MemoryAudio {
    /// Wraps interleaved samples.
    pub fn new(sample_rate: u32, channels: u16, samples: Vec<f32>) -> Self {
        let channels = channels.max(1);
        MemoryAudio {
            info: AudioInfo {
                sample_rate,
                channels,
                frame_count: Some((samples.len() / usize::from(channels)) as u64),
                codec: "pcm_f32".into(),
            },
            samples,
        }
    }
}

impl AudioSource for MemoryAudio {
    fn info(&self) -> &AudioInfo {
        &self.info
    }

    fn read(&mut self, start: u64, count: u64) -> Result<AudioBuffer, MediaError> {
        let channels = usize::from(self.info.channels);
        let frames = self.samples.len() / channels;
        let start = (start as usize).min(frames);
        let end = start.saturating_add(count as usize).min(frames);
        Ok(AudioBuffer {
            sample_rate: self.info.sample_rate,
            channels: self.info.channels,
            samples: self.samples[start * channels..end * channels].to_vec(),
        })
    }
}

/// Standalone audio extensions shared by the importer and native picker.
pub const AUDIO_EXTENSIONS: &[&str] = &[
    "wav", "wave", "aif", "aiff", "aifc", "m4a", "mp3", "flac", "aac", "ogg", "wma", "ac3", "ape",
    "w64", "caf", "dts", "amr", "awb", "oga", "opus",
];

pub fn is_audio_file(path: &std::path::Path) -> bool {
    path.extension()
        .is_some_and(|ext| AUDIO_EXTENSIONS.iter().any(|e| ext.eq_ignore_ascii_case(e)))
}

/// Metadata for a standalone sound asset. Video containers use their picture
/// decoder's metadata, including audio track information.
pub fn file_info(path: &std::path::Path) -> Option<crate::MediaInfo> {
    if !is_audio_file(path) {
        return None;
    }
    let audio = FileAudio::open(path).ok()?;
    Some(crate::MediaInfo {
        path: path.to_owned(),
        kind: crate::MediaKind::Audio,
        format: audio.info().codec.clone(),
        video: None,
        audio: vec![audio.info().clone()],
        timecode: None,
        sequence: None,
    })
}

/// Audio streams of a file (empty when it has none or the container is not
/// supported). Reads headers only.
pub fn probe(path: &std::path::Path) -> Vec<AudioInfo> {
    let Ok(format) = open_format(path) else {
        return Vec::new();
    };
    format
        .tracks()
        .iter()
        .filter_map(|track| {
            let params = track.codec_params.as_ref()?.audio()?;
            Some(stream_info(track, params))
        })
        .enumerate()
        .map(|(i, mut info)| {
            info.frame_count = counted(path, &info).or(info.frame_count);
            // The gapless trim is read for the first audio track only.
            if i == 0
                && let Some(trim) = mp4_trim(path, info.sample_rate)
            {
                info.frame_count = trim.frames(info.frame_count);
            }
            info
        })
        .collect()
}

/// The sample frames of an MP3 file that does not say how long it is. The demuxer guesses
/// from its first packets then, which is far off when the bit rate varies. Counted once for
/// each file.
fn counted(path: &std::path::Path, info: &AudioInfo) -> Option<u64> {
    static KNOWN: Mutex<BTreeMap<u64, u64>> = Mutex::new(BTreeMap::new());
    if info.codec != "mp3" || says_its_length(path)? {
        return None;
    }
    let id = crate::source_id_for(path);
    if let Some(&known) = KNOWN.lock().get(&id) {
        return Some(known);
    }
    let mut format = open_format(path).ok()?;
    let time_base = format.tracks().first()?.time_base;
    let mut length = 0;
    while let Ok(Some(packet)) = format.next_packet() {
        length += packet.dur.get() as i64;
    }
    let length = frames_from_ts(length, time_base, info.sample_rate) as u64;
    (length > 0).then(|| *KNOWN.lock().entry(id).or_insert(length))
}

/// Whether the first frame of an MP3 file is one that has the length (Xing, Info, VBRI).
fn says_its_length(path: &std::path::Path) -> Option<bool> {
    let file = PastTags::open(std::fs::File::open(path).ok()?).ok()?;
    let mut first = Vec::new();
    file.take(256).read_to_end(&mut first).ok()?;
    let names = [b"Xing", b"Info", b"VBRI"];
    Some(
        first
            .windows(4)
            .any(|w| names.iter().any(|name| w == *name)),
    )
}

/// Encoder delay / padding of MP4-family files (symphonia does not apply it).
fn mp4_trim(path: &std::path::Path, sample_rate: u32) -> Option<crate::mp4::AudioTrim> {
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    // (Or one by another name: sound saved from the web is often an M4A called
    // MP3.)
    let is = matches!(ext.as_str(), "mp4" | "m4a" | "m4v" | "mov" | "3gp" | "qt")
        || starts_with(path).is_some_and(|b| b[4..8] == *b"ftyp");
    is.then(|| crate::mp4::audio_trim(path, sample_rate))
        .flatten()
}

/// The first bytes of a file.
fn starts_with(path: &std::path::Path) -> Option<[u8; 10]> {
    let mut bytes = [0; 10];
    std::fs::File::open(path)
        .ok()?
        .read_exact(&mut bytes)
        .ok()?;
    Some(bytes)
}

/// A file from behind its ID3v2 tags on. The demuxer takes a tag for junk and
/// looks for the first frame no further than 1 MiB, less than many a cover
/// has: such a file could not be opened (#2555).
struct PastTags {
    file: std::fs::File,
    from: u64,
}

impl PastTags {
    fn open(mut file: std::fs::File) -> std::io::Result<Self> {
        let mut from = 0;
        let mut head = [0; 10];
        loop {
            file.seek(SeekFrom::Start(from))?;
            // "ID3", the version, flags, and the length in four times 7 bits.
            if file.read_exact(&mut head).is_err()
                || !head.starts_with(b"ID3")
                || head[6..].iter().any(|b| *b > 127)
            {
                break;
            }
            let length = head[6..].iter().fold(0, |n, b| n << 7 | u64::from(*b));
            // (Version 4 may have a footer as long as the header.)
            let footer = if head[5] & 0x10 != 0 { 10 } else { 0 };
            from += 10 + length + footer;
        }
        // (A tag longer than its file is none.)
        if from >= file.metadata()?.len() {
            from = 0;
        }
        file.seek(SeekFrom::Start(from))?;
        Ok(Self { file, from })
    }
}

impl Read for PastTags {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        self.file.read(buf)
    }
}

impl Seek for PastTags {
    fn seek(&mut self, to: SeekFrom) -> std::io::Result<u64> {
        let to = match to {
            SeekFrom::Start(at) => SeekFrom::Start(at.saturating_add(self.from)),
            to => to,
        };
        let at = self.file.seek(to)?;
        at.checked_sub(self.from)
            .ok_or_else(|| std::io::ErrorKind::InvalidInput.into())
    }
}

impl symphonia::core::io::MediaSource for PastTags {
    fn is_seekable(&self) -> bool {
        true
    }
    fn byte_len(&self) -> Option<u64> {
        Some(self.file.metadata().ok()?.len() - self.from)
    }
}

fn open_format(
    path: &std::path::Path,
) -> Result<Box<dyn symphonia::core::formats::FormatReader>, MediaError> {
    use symphonia::core::formats::FormatOptions;
    use symphonia::core::formats::probe::Hint;
    use symphonia::core::io::MediaSourceStream;
    use symphonia::core::meta::MetadataOptions;

    // APE embeds the original RIFF header before the compressed packets.
    // Symphonia otherwise probes that header and reads the packets as PCM.
    if path
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("ape"))
    {
        return Err(MediaError::DecoderComponentRequired);
    }
    let file = std::fs::File::open(path).map_err(|e| MediaError::io(path, e))?;
    let iso = path
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|ext| {
            ["mov", "mp4", "m4v", "qt"]
                .iter()
                .any(|x| x.eq_ignore_ascii_case(ext))
        });
    let input: Box<dyn symphonia::core::io::MediaSource> = if iso {
        Box::new(crate::mp4::AudioTracks::open(file).map_err(|e| MediaError::io(path, e))?)
    } else {
        Box::new(PastTags::open(file).map_err(|e| MediaError::io(path, e))?)
    };
    let stream = MediaSourceStream::new(input, Default::default());
    let mut hint = Hint::new();
    if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
        hint.with_extension(ext);
    }
    symphonia::default::get_probe()
        .probe(
            &hint,
            stream,
            FormatOptions::default(),
            MetadataOptions::default(),
        )
        .map_err(|e| MediaError::decode(path, e))
}

fn stream_info(
    track: &symphonia::core::formats::Track,
    params: &symphonia::core::codecs::audio::AudioCodecParameters,
) -> AudioInfo {
    let sample_rate = params.sample_rate.unwrap_or(0);
    let codec = symphonia::default::get_codecs()
        .get_audio_decoder(params.codec)
        .map_or("unknown", |d| d.codec.info.short_name)
        .to_owned();
    AudioInfo {
        sample_rate,
        channels: params.channels.as_ref().map_or(0, |c| c.count()) as u16,
        frame_count: track
            .num_frames
            .map(|n| frames_from_ts(n as i64, track.time_base, sample_rate).max(0) as u64),
        codec,
    }
}

/// Track time-base units → sample frames.
fn frames_from_ts(ts: i64, time_base: Option<symphonia::core::units::TimeBase>, rate: u32) -> i64 {
    match time_base {
        Some(tb) if !(tb.numer.get() == 1 && tb.denom.get() == rate) => {
            (i128::from(ts) * i128::from(rate) * i128::from(tb.numer.get())
                / i128::from(tb.denom.get())) as i64
        }
        _ => ts,
    }
}

/// Sample frames → track time-base units.
fn ts_from_frames(
    frames: i64,
    time_base: Option<symphonia::core::units::TimeBase>,
    rate: u32,
) -> i64 {
    match time_base {
        Some(tb) if !(tb.numer.get() == 1 && tb.denom.get() == rate) => {
            (i128::from(frames) * i128::from(tb.denom.get())
                / (i128::from(rate.max(1)) * i128::from(tb.numer.get()))) as i64
        }
        _ => frames,
    }
}

/// Native audio stays on the in-process path. The system's decoder reads what
/// the native reader rejects or has only half of, and the optional component
/// what neither reads.
pub struct FileAudio {
    backend: Reader,
}

enum Reader {
    Native(Box<NativeAudio>),
    System(Box<crate::system_sound::SystemSound>),
    Component(Box<crate::component::Sound>),
}

impl FileAudio {
    /// Opens the first audio stream, retaining a streaming decoder for seeks.
    pub fn open(path: &std::path::Path) -> Result<Self, MediaError> {
        let native = match NativeAudio::open(path) {
            Ok(reader) if !reader.may_be_half() && !reader.searched => {
                let backend = Reader::Native(Box::new(reader));
                return Ok(Self { backend });
            }
            Err(error @ MediaError::Io { .. }) => return Err(error),
            native => native,
        };
        let core = native.as_ref().ok().filter(|reader| !reader.searched);
        let core = core.map(NativeAudio::core_rate);
        let backend = match crate::system_sound::SystemSound::open(path, core) {
            Ok(reader) => Reader::System(Box::new(reader)),
            Err(system) => {
                tracing::debug!(%system, path = %path.display(), "no system decoder for this sound");
                let component = (crate::component::installed() && crate::component::supports(path))
                    .then(|| crate::component::Sound::open(path));
                match (component, native) {
                    (Some(Ok(reader)), _) => Reader::Component(Box::new(reader)),
                    (_, Ok(reader)) => Reader::Native(Box::new(reader)),
                    (Some(Err(error)), _) | (None, Err(error)) => return Err(error),
                }
            }
        };
        Ok(Self { backend })
    }
    pub(crate) fn read_window(&mut self, start: u64, count: u64) -> Result<&[f32], MediaError> {
        match &mut self.backend {
            Reader::Native(reader) => reader.read_window(start, count),
            Reader::System(reader) => reader.read_window(start, count),
            Reader::Component(reader) => reader.read_window(start, count),
        }
    }
}
impl std::fmt::Debug for FileAudio {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FileAudio")
            .field("info", self.info())
            .finish_non_exhaustive()
    }
}

impl AudioSource for FileAudio {
    fn info(&self) -> &AudioInfo {
        match &self.backend {
            Reader::Native(reader) => &reader.info,
            Reader::System(reader) => &reader.info,
            Reader::Component(reader) => &reader.info,
        }
    }
    fn read(&mut self, start: u64, count: u64) -> Result<AudioBuffer, MediaError> {
        Ok(AudioBuffer {
            sample_rate: self.info().sample_rate,
            channels: self.info().channels,
            samples: self.read_window(start, count)?.to_vec(),
        })
    }
}

/// An audio file decoded with symphonia: the first audio stream, random
/// access by sample frame. Reading forward continues decoding; a jump back or
/// far ahead seeks (sample accurate).
struct NativeAudio {
    path: std::path::PathBuf,
    info: AudioInfo,
    format: Box<dyn symphonia::core::formats::FormatReader>,
    decoder: Box<dyn symphonia::core::codecs::audio::AudioDecoder>,
    track_id: u32,
    time_base: Option<symphonia::core::units::TimeBase>,
    /// Decoded samples (interleaved) starting at sample frame `start`.
    window: Vec<f32>,
    start: u64,
    /// No packets left.
    at_end: bool,
    /// Encoder delay to drop (decoded frame `priming` is frame `delay`).
    priming: u64,
    /// A movie of a kind Symphonia does not know (a transport stream), in which it searched for
    /// a bare stream of AAC or MP3 and found one with the container's own bytes in it: only for
    /// when nobody else can read it.
    searched: bool,
    /// Silence before the sound, which begins later than the picture.
    delay: u64,
}

impl std::fmt::Debug for NativeAudio {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("NativeAudio")
            .field("path", &self.path)
            .field("info", &self.info)
            .finish_non_exhaustive()
    }
}

/// How far ahead (in seconds) reading continues instead of seeking.
const READ_AHEAD_SECONDS: u64 = 2;
/// Sample frames decoded before the ones a seek is for: eight packets of AAC,
/// seven of MP3.
const PREROLL: u64 = 8192;
/// Sample frames in a packet of AAC.
const AAC_PACKET: u64 = 1024;

impl NativeAudio {
    /// Opens the first audio stream of `path`.
    pub fn open(path: &std::path::Path) -> Result<Self, MediaError> {
        use symphonia::core::codecs::audio::AudioDecoderOptions;
        use symphonia::core::formats::TrackType;

        let format = open_format(path)?;
        let track = format
            .default_track(TrackType::Audio)
            .ok_or_else(|| MediaError::decode(path, "no audio stream"))?;
        let params = track
            .codec_params
            .as_ref()
            .and_then(|p| p.audio())
            .ok_or_else(|| MediaError::decode(path, "no audio parameters"))?;
        let info = stream_info(track, params);
        if info.sample_rate == 0 || info.channels == 0 {
            return Err(MediaError::decode(
                path,
                "audio stream without rate or channels",
            ));
        }
        let decoder = symphonia::default::get_codecs()
            .make_audio_decoder(params, &AudioDecoderOptions::default())
            .map_err(|e| MediaError::decode(path, e))?;
        let (track_id, time_base) = (track.id, track.time_base);
        let mut info = info;
        info.frame_count = counted(path, &info).or(info.frame_count);
        // A stream of AAC says nothing of it: its first packet is only there to
        // begin with (AE leaves it out too).
        let kind = format.format_info().short_name;
        let stream = kind == "aac";
        let searched = matches!(kind, "aac" | "mp1" | "mp2" | "mp3") && !is_audio_file(path);
        let trim = mp4_trim(path, info.sample_rate).unwrap_or(crate::mp4::AudioTrim {
            priming: if stream { AAC_PACKET } else { 0 },
            ..Default::default()
        });
        info.frame_count = trim.frames(info.frame_count);
        Ok(NativeAudio {
            path: path.to_owned(),
            info,
            format,
            decoder,
            searched,
            track_id,
            time_base,
            window: Vec::new(),
            start: 0,
            at_end: false,
            priming: trim.priming,
            delay: trim.delay,
        })
    }

    fn channels(&self) -> usize {
        usize::from(self.info.channels)
    }

    /// Whether this can be the core of HE-AAC: half the sample rate, without the
    /// high notes and, with parametric stereo, one channel (#2555). Files do not
    /// always say so; no core is faster than 24 kHz. (A file that says it in its
    /// header is rejected.)
    fn may_be_half(&self) -> bool {
        self.info.codec == "aac" && self.core_rate() <= 24_000
    }

    /// The sample rate of what is decoded: a file with HE-AAC can say another one.
    fn core_rate(&self) -> u32 {
        let rate = self.decoder.codec_params().sample_rate;
        rate.unwrap_or(self.info.sample_rate)
    }

    /// End of the decoded window, in sample frames.
    fn window_end(&self) -> u64 {
        self.start + (self.window.len() / self.channels()) as u64
    }

    fn seek(&mut self, frame: u64) -> Result<(), MediaError> {
        use symphonia::core::formats::{SeekMode, SeekTo};
        use symphonia::core::units::Timestamp;

        // A compressed packet needs those before it: what is decoded first is
        // not right yet, and nobody hears it.
        let wanted = frame;
        let frame = match self.info.codec.starts_with("pcm") {
            true => frame,
            false => frame.saturating_sub(PREROLL),
        };
        // In the silence before it the sound is read from its beginning.
        let decoded = match wanted < self.delay {
            true => 0,
            false => frame.saturating_sub(self.delay) + self.priming,
        };
        let ts = ts_from_frames(decoded as i64, self.time_base, self.info.sample_rate);
        let seeked = self
            .format
            .seek(
                SeekMode::Accurate,
                SeekTo::Timestamp {
                    ts: Timestamp::new(ts),
                    track_id: self.track_id,
                },
            )
            .map_err(|e| MediaError::decode(&self.path, e))?;
        self.decoder.reset();
        self.window.clear();
        let sought = seeked.actual_ts.get();
        self.start = match wanted < self.delay {
            true => wanted,
            false => self
                .placed(frames_from_ts(
                    sought,
                    self.time_base,
                    self.info.sample_rate,
                ))
                .max(self.delay as i64) as u64,
        };
        self.at_end = false;
        Ok(())
    }

    /// The frame of the source that the decoded frame `frame` is.
    fn placed(&self, frame: i64) -> i64 {
        frame - self.priming as i64 + self.delay as i64
    }

    /// Decodes the next packet of the stream into the window.
    fn decode_next(&mut self) -> Result<(), MediaError> {
        let silence = self.delay.saturating_sub(self.window_end());
        if silence > 0 {
            let samples = silence.min(PREROLL) as usize * self.channels();
            self.window.resize(self.window.len() + samples, 0.0);
            return Ok(());
        }
        loop {
            let packet = match self.format.next_packet() {
                Ok(Some(packet)) => packet,
                Ok(None) => {
                    self.at_end = true;
                    return Ok(());
                }
                Err(e) => return Err(MediaError::decode(&self.path, e)),
            };
            if packet.track_id != self.track_id {
                continue;
            }
            // (The decoder leaves out what the packet has before the sound.)
            let from = packet.pts.get() + packet.trim_start.get() as i64;
            let pts = self.placed(frames_from_ts(from, self.time_base, self.info.sample_rate));
            let decoded = match self.decoder.decode(&packet) {
                Ok(decoded) => decoded,
                // A corrupt packet: skip it, like players do.
                Err(symphonia::core::errors::Error::DecodeError(_)) => continue,
                Err(e) => return Err(MediaError::decode(&self.path, e)),
            };
            let mut samples = vec![0.0_f32; decoded.samples_interleaved()];
            decoded.copy_to_slice_interleaved(&mut samples);
            // Frames before the first are encoder delay.
            let first = self.delay as i64;
            if self.window.is_empty() || self.window_end() == self.delay {
                if pts < first {
                    let skip = ((first - pts) as usize * self.channels()).min(samples.len());
                    samples.drain(..skip);
                    if samples.is_empty() {
                        continue;
                    }
                }
                // The packet's time stamp positions the window (after a seek
                // the first packet may start before the requested frame).
                if self.window.is_empty() {
                    self.start = pts.max(first) as u64;
                }
            }
            self.window.extend_from_slice(&samples);
            return Ok(());
        }
    }
}

impl NativeAudio {
    /// Borrow decoded PCM from the streaming window until the next read.
    pub(crate) fn read_window(&mut self, start: u64, count: u64) -> Result<&[f32], MediaError> {
        let channels = self.channels();
        let known = self.info.frame_count.unwrap_or(u64::MAX);
        // (Demuxers refuse to go there.)
        if start >= known {
            return Ok(&[]);
        }
        // Encoder padding past the valid length is not audio.
        let end = start.saturating_add(count).min(known);
        let ahead = u64::from(self.info.sample_rate) * READ_AHEAD_SECONDS;
        if start < self.start || start > self.window_end() + ahead {
            self.seek(start)?;
        }
        while self.window_end() < end && !self.at_end {
            self.decode_next()?;
        }
        // Drop what lies before `start` to keep the window small.
        if start > self.start {
            let drop = ((start - self.start) as usize * channels).min(self.window.len());
            self.window.drain(..drop);
            self.start += (drop / channels) as u64;
        }
        let from = ((start.saturating_sub(self.start)) as usize * channels).min(self.window.len());
        let to = ((end.saturating_sub(self.start)) as usize * channels).min(self.window.len());
        Ok(&self.window[from..to])
    }
}

/// Min/max peaks for drawing a waveform: one `[min, max]` pair per bucket per
/// channel. Build a fine level once with [`Waveform::from_source`] and derive
/// coarser zoom levels with [`Waveform::downsample`].
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Waveform {
    /// Sample rate of the source.
    pub sample_rate: u32,
    /// Sample frames summarized by one bucket.
    pub frames_per_bucket: u32,
    /// Channels.
    pub channels: u16,
    /// `buckets * channels` pairs, interleaved by channel.
    pub peaks: Vec<[f32; 2]>,
}

impl Waveform {
    /// Reads the whole source in chunks and summarizes `frames_per_bucket`
    /// sample frames per bucket (e.g. 256 at 48 kHz ≈ 5.3 ms).
    pub fn from_source(
        source: &mut dyn AudioSource,
        frames_per_bucket: u32,
    ) -> Result<Self, MediaError> {
        let frames_per_bucket = frames_per_bucket.max(1);
        let info = source.info().clone();
        let channels = usize::from(info.channels.max(1));
        let chunk = u64::from(frames_per_bucket) * 1024;
        let mut peaks = Vec::new();
        let mut bucket = vec![[f32::INFINITY, f32::NEG_INFINITY]; channels];
        let mut in_bucket = 0_u32;
        let mut position = 0_u64;
        loop {
            let buffer = source.read(position, chunk)?;
            let frames = buffer.frames();
            if frames == 0 {
                break;
            }
            for frame in buffer.samples.chunks_exact(channels) {
                for (peak, &sample) in bucket.iter_mut().zip(frame) {
                    peak[0] = peak[0].min(sample);
                    peak[1] = peak[1].max(sample);
                }
                in_bucket += 1;
                if in_bucket == frames_per_bucket {
                    peaks.extend_from_slice(&bucket);
                    bucket.fill([f32::INFINITY, f32::NEG_INFINITY]);
                    in_bucket = 0;
                }
            }
            position += frames as u64;
        }
        if in_bucket > 0 {
            peaks.extend_from_slice(&bucket);
        }
        Ok(Waveform {
            sample_rate: info.sample_rate,
            frames_per_bucket,
            channels: channels as u16,
            peaks,
        })
    }

    /// Number of buckets.
    pub fn buckets(&self) -> usize {
        self.peaks.len() / usize::from(self.channels.max(1))
    }

    /// Peak of `channel` in bucket `bucket`.
    pub fn peak(&self, bucket: usize, channel: u16) -> Option<[f32; 2]> {
        self.peaks
            .get(bucket * usize::from(self.channels) + usize::from(channel))
            .copied()
    }

    /// A coarser level combining `factor` buckets into one.
    pub fn downsample(&self, factor: u32) -> Waveform {
        let factor = factor.max(1) as usize;
        let channels = usize::from(self.channels.max(1));
        let mut peaks = Vec::with_capacity(self.peaks.len() / factor + channels);
        for group in self.peaks.chunks(factor * channels) {
            for c in 0..channels {
                let mut peak = [f32::INFINITY, f32::NEG_INFINITY];
                for bucket in group.chunks_exact(channels) {
                    peak[0] = peak[0].min(bucket[c][0]);
                    peak[1] = peak[1].max(bucket[c][1]);
                }
                peaks.push(peak);
            }
        }
        Waveform {
            sample_rate: self.sample_rate,
            frames_per_bucket: self.frames_per_bucket * factor as u32,
            channels: self.channels,
            peaks,
        }
    }

    /// The buckets covering `[start, end)` of source time (for drawing a
    /// visible part of a clip).
    pub fn bucket_range(&self, start: Time, end: Time) -> std::ops::Range<usize> {
        let per = i64::from(self.frames_per_bucket.max(1));
        let first = (time_to_sample(start, self.sample_rate).max(0) / per) as usize;
        let last = (time_to_sample(end, self.sample_rate).max(0) + per - 1) / per;
        first.min(self.buckets())..(last as usize).min(self.buckets())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sample_time_is_exact() {
        for rate in [8_000_u32, 44_100, 48_000, 96_000, 192_000] {
            for sample in [0_i64, 1, 12_345, 10 * i64::from(rate)] {
                assert_eq!(time_to_sample(sample_to_time(sample, rate), rate), sample);
            }
            assert_eq!(
                sample_to_time(i64::from(rate), rate),
                Time::from_flicks(Time::FLICKS_PER_SECOND)
            );
        }
    }

    #[test]
    fn memory_source_reads_ranges() {
        let mut audio = MemoryAudio::new(48_000, 2, (0..20).map(|i| i as f32).collect());
        assert_eq!(audio.info().frame_count, Some(10));
        let buffer = audio.read(8, 5).unwrap();
        assert_eq!(buffer.samples, [16.0, 17.0, 18.0, 19.0]);
        assert_eq!(buffer.frames(), 2);
        assert!(audio.read(10, 5).unwrap().samples.is_empty());
    }

    #[test]
    fn waveform_peaks_and_levels() {
        // Stereo: left ramps up, right is a square wave.
        let frames = 1000;
        let samples: Vec<f32> = (0..frames)
            .flat_map(|i| {
                let left = i as f32 / frames as f32;
                let right = if i % 2 == 0 { 0.5 } else { -0.5 };
                [left, right]
            })
            .collect();
        let mut audio = MemoryAudio::new(1000, 2, samples);
        let wave = Waveform::from_source(&mut audio, 100).unwrap();
        assert_eq!(wave.buckets(), 10);
        assert_eq!(wave.peak(3, 0), Some([0.3, 0.399]));
        assert_eq!(wave.peak(3, 1), Some([-0.5, 0.5]));
        let coarse = wave.downsample(4);
        assert_eq!((coarse.buckets(), coarse.frames_per_bucket), (3, 400));
        assert_eq!(coarse.peak(2, 0), Some([0.8, 0.999]));
        // 0.25 s .. 0.55 s at 100 frames per bucket → buckets 2..6.
        let range = wave.bucket_range(Time::from_seconds(0.25), Time::from_seconds(0.55));
        assert_eq!(range, 2..6);
    }
}
