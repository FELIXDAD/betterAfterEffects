//! QuickTime Animation movies: AE 26's "Lossless" and "Lossless with Alpha"
//! output modules (codec `rle `, every frame a key frame). Video is RGB
//! (depth 24) or ARGB (depth 32); sound is little-endian PCM (`lpcm`): 8, 16
//! or 24-bit integer or 32-bit float.
//! Written here rather than by a platform encoder, so Windows and macOS make
//! the same file (neither system has an Animation encoder).
//!
//! Worker threads run-length code the frames; this side writes them to
//! `mdat` in order, interleaved with the sound as it arrives, and appends
//! `moov` (the sample tables) at the end. A `wide` atom before `mdat` leaves
//! room for a 64-bit size, so movies over 4 GiB need no rewrite.
//!
//! Importing reads them here too ([`AnimationSource`]), on both systems.

use std::collections::{HashMap, VecDeque};
use std::fs::File;
use std::io::{BufWriter, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, SyncSender, channel, sync_channel};
use std::time::{Duration, Instant};

use crate::export::{
    EncodeOutput, EncodeSettings, EncodeStats, Encoder, EncoderFormat, VideoCodec,
    check_frame_size, convert_frame_cow, sequence_threads,
};
use crate::pcm::Pcm;
use crate::prores::Wish;
use crate::quicktime::{
    SoundTrack, TimecodeTrack, atom, chunk_offsets, data_header, file_type, mac_time, matrix,
    media_header, media_info, put16, put32, sat32, sound_track, track_header,
};
use crate::source::{check_index, sniff_iso_bmff};
use crate::staging::{Pixels, stride};
use crate::time::timecode_base;
use crate::timing::{self, Stage, Steps};
use crate::{
    AlphaMode, AudioBuffer, ColorInfo, CpuFrame, FrameRate, FrameRequest, MediaError, MediaFormat,
    MediaInfo, MediaKind, MediaSource, PixelAspect, PixelFormat, SampleType, VideoInfo, mp4,
};

/// The Animation movie writer ([`VideoCodec::Animation`]).
#[derive(Debug, Default, Clone, Copy)]
pub struct AnimationFormat;

impl EncoderFormat for AnimationFormat {
    fn id(&self) -> &str {
        "quicktime-animation"
    }

    fn supports(&self, settings: &EncodeSettings) -> bool {
        settings.codec == VideoCodec::Animation
    }

    fn create(&self, settings: &EncodeSettings) -> Result<Box<dyn Encoder>, MediaError> {
        Ok(Box::new(AnimationEncoder::new(settings)?))
    }
}

/// Frame `frame` as one Animation sample: a key frame (every line, no skip
/// codes), each line runs of 2–128 equal pixels and literal spans of up to
/// 127, ARGB when `s` has alpha, else RGB.
pub(crate) fn encode_rle(s: &EncodeSettings, frame: &CpuFrame) -> Vec<u8> {
    let frame = convert_frame_cow(frame, PixelFormat::Rgba8, s.alpha);
    let alpha = s.has_alpha();
    let (width, height) = (frame.width as usize, frame.height as usize);
    let bpp = if alpha { 4 } else { 3 };
    let mut out = Vec::with_capacity(8 + height * (width * bpp + width / 64 + 3));
    // Chunk size (set below), then header 0: the whole frame follows.
    out.extend_from_slice(&[0; 6]);
    let pixel = |out: &mut Vec<u8>, p: &[u8; 4]| {
        if alpha {
            out.extend_from_slice(&[p[3], p[0], p[1], p[2]]);
        } else {
            out.extend_from_slice(&p[..3]);
        }
    };
    for row in frame.data.chunks_exact(width * 4).take(height) {
        let row = row.as_chunks::<4>().0;
        // Skip code 1: start at the first pixel.
        out.push(1);
        let mut x = 0;
        while x < width {
            let mut run = 1;
            while x + run < width && run < 128 && row[x + run] == row[x] {
                run += 1;
            }
            if run >= 2 {
                out.push((run as u8).wrapping_neg());
                pixel(&mut out, &row[x]);
                x += run;
                continue;
            }
            let start = x;
            while x < width && x - start < 127 && !(x + 1 < width && row[x + 1] == row[x]) {
                x += 1;
            }
            out.push((x - start) as u8);
            for p in &row[start..x] {
                pixel(&mut out, p);
            }
        }
        // End of line.
        out.push(0xFF);
    }
    // Skip code 0: no more lines.
    out.push(0);
    let size = out.len() as u32;
    out[..4].copy_from_slice(&size.to_be_bytes());
    out
}

struct Job {
    index: u64,
    frame: CpuFrame,
}

struct Done {
    index: u64,
    sample: Vec<u8>,
    encode: Duration,
}

/// Run-length coding threads.
struct Workers {
    jobs: Option<SyncSender<Job>>,
    done: Receiver<Done>,
    handles: Vec<std::thread::JoinHandle<()>>,
    threads: usize,
}

impl Workers {
    fn new(settings: &EncodeSettings, threads: usize) -> Self {
        let (jobs, receiver) = sync_channel::<Job>(threads);
        let receiver = Arc::new(parking_lot::Mutex::new(receiver));
        let (sender, done) = channel::<Done>();
        let settings = Arc::new(settings.clone());
        let handles = (0..threads)
            .map(|i| {
                let (receiver, sender, settings): (_, Sender<Done>, _) =
                    (receiver.clone(), sender.clone(), settings.clone());
                std::thread::Builder::new()
                    .name(format!("bae-media.animation.{i}"))
                    .spawn(move || {
                        loop {
                            // Hold the lock only while taking a job.
                            let Ok(job) = receiver.lock().recv() else {
                                break;
                            };
                            let started = Instant::now();
                            let done = Done {
                                index: job.index,
                                sample: encode_rle(&settings, &job.frame),
                                encode: started.elapsed(),
                            };
                            if sender.send(done).is_err() {
                                break;
                            }
                        }
                    })
                    .expect("spawn Animation thread")
            })
            .collect();
        Workers {
            jobs: Some(jobs),
            done,
            handles,
            threads,
        }
    }

    fn join(&mut self) {
        self.jobs = None;
        for handle in self.handles.drain(..) {
            let _ = handle.join();
        }
    }
}

/// What goes into `mdat` next, in push order.
enum Pending {
    Video(u64),
    /// PCM bytes and their sample frames.
    Audio(Vec<u8>, u32),
}

/// An Animation movie being written.
pub struct AnimationEncoder {
    settings: EncodeSettings,
    path: PathBuf,
    out: Option<BufWriter<File>>,
    /// Offset of the next byte (the next sample).
    pos: u64,
    /// Offset of the `wide` atom; `mdat`'s header follows it.
    wide_at: u64,
    /// `(offset, size)` of each frame written.
    video: Vec<(u64, u32)>,
    sound: Option<SoundTrack>,
    /// Written after the last frame.
    timecode: Option<TimecodeTrack>,
    workers: Workers,
    queue: VecDeque<Pending>,
    queued_frames: usize,
    ready: HashMap<u64, Vec<u8>>,
    next_index: u64,
    /// The first frame that could not be written: it and later
    /// ones are dropped, earlier ones kept (AE keeps the frames rendered
    /// before a failure).
    failed_at: Option<u64>,
    error: Option<MediaError>,
    stats: EncodeStats,
}

impl AnimationEncoder {
    /// Creates the file (and its directory) and starts the coding threads.
    pub fn new(settings: &EncodeSettings) -> Result<Self, MediaError> {
        settings.validate()?;
        if settings.codec != VideoCodec::Animation {
            return Err(MediaError::Unsupported(format!(
                "{:?} is not an Animation movie",
                settings.codec
            )));
        }
        let path = settings.path.clone();
        if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
            std::fs::create_dir_all(dir).map_err(|e| MediaError::write(dir, e))?;
        }
        let file = File::create(&path).map_err(|e| MediaError::write(&path, e))?;
        let mut out = BufWriter::with_capacity(1 << 20, file);
        let mut header = Vec::with_capacity(36);
        file_type(&mut header);
        let wide_at = header.len() as u64;
        data_header(&mut header, 0);
        out.write_all(&header)
            .map_err(|e| MediaError::write(&path, e))?;
        let frame_bytes = u64::from(settings.width) * u64::from(settings.height) * 4;
        let threads = sequence_threads(settings.threads, frame_bytes);
        let sound = settings.audio.as_ref().map(|a| SoundTrack {
            rate: a.sample_rate,
            channels: a.channels,
            pcm: Pcm::from_codec(&a.codec).unwrap_or(Pcm::Int24),
            chunks: Vec::new(),
        });
        Ok(AnimationEncoder {
            settings: settings.clone(),
            path,
            out: Some(out),
            pos: header.len() as u64,
            wide_at,
            video: Vec::new(),
            sound,
            timecode: None,
            workers: Workers::new(settings, threads),
            queue: VecDeque::new(),
            queued_frames: 0,
            ready: HashMap::new(),
            next_index: 0,
            failed_at: None,
            error: None,
            stats: EncodeStats {
                threads,
                ..EncodeStats::default()
            },
        })
    }

    /// Frames waiting for coding before a push blocks.
    fn max_queued(&self) -> usize {
        2 * self.workers.threads + 2
    }

    fn fail(&mut self, index: u64, error: MediaError) {
        self.failed_at = Some(self.failed_at.map_or(index, |f| f.min(index)));
        self.error.get_or_insert(error);
    }

    fn take_done(&mut self, done: Done) {
        self.stats.encode += done.encode;
        self.ready.insert(done.index, done.sample);
    }

    fn write(&mut self, bytes: &[u8]) -> Result<u64, MediaError> {
        let at = self.pos;
        let started = Instant::now();
        let out = self.out.as_mut().expect("open until finish");
        out.write_all(bytes)
            .map_err(|e| MediaError::write(&self.path, e))?;
        self.stats.write += started.elapsed();
        self.stats.bytes += bytes.len() as u64;
        self.pos += bytes.len() as u64;
        Ok(at)
    }

    /// Writes what is ready, in order; then waits for coded frames until
    /// at most `keep` frames are queued.
    fn drain(&mut self, keep: usize) {
        loop {
            while let Ok(done) = self.workers.done.try_recv() {
                self.take_done(done);
            }
            while let Some(front) = self.queue.front() {
                match *front {
                    Pending::Video(index) => {
                        if self.failed_at.is_some_and(|f| index >= f) {
                            // Dropped: nothing after a failed frame is written.
                            self.ready.remove(&index);
                        } else if let Some(sample) = self.ready.remove(&index) {
                            match u32::try_from(sample.len()) {
                                Ok(size) => match self.write(&sample) {
                                    Ok(at) => self.video.push((at, size)),
                                    Err(e) => self.fail(index, e),
                                },
                                Err(_) => self.fail(
                                    index,
                                    MediaError::Unsupported("Animation frame over 4 GiB".into()),
                                ),
                            }
                        } else {
                            break;
                        }
                        self.queued_frames -= 1;
                    }
                    Pending::Audio(..) => {
                        let Some(Pending::Audio(bytes, frames)) = self.queue.pop_front() else {
                            unreachable!()
                        };
                        if self.failed_at.is_none() {
                            match self.write(&bytes) {
                                Ok(at) => {
                                    if let Some(sound) = &mut self.sound {
                                        sound.chunks.push((at, frames));
                                    }
                                }
                                Err(e) => self.fail(self.next_index, e),
                            }
                        }
                        continue;
                    }
                }
                self.queue.pop_front();
            }
            if self.queued_frames <= keep {
                return;
            }
            match self.workers.done.recv() {
                Ok(done) => self.take_done(done),
                Err(_) => {
                    // The threads are gone: nothing more arrives.
                    let index = self.video.len() as u64;
                    self.fail(
                        index,
                        MediaError::Unsupported("Animation threads stopped".into()),
                    );
                }
            }
        }
    }

    /// `moov`: the movie and track headers and sample tables.
    fn movie_atom(&self) -> Vec<u8> {
        let (timescale, delta) = video_timescale(self.settings.frame_rate);
        let frames = self.video.len() as u64;
        let video_duration = frames * u64::from(delta);
        let sound_duration = self.sound.as_ref().map_or(0, |s| {
            s.frames() * u64::from(timescale) / u64::from(s.rate.max(1))
        });
        let now = mac_time();
        let mut m = Vec::new();
        atom(&mut m, b"moov", |m| {
            atom(m, b"mvhd", |b| {
                put32(b, 0);
                put32(b, now);
                put32(b, now);
                put32(b, timescale);
                put32(b, sat32(video_duration.max(sound_duration)));
                put32(b, 0x0001_0000);
                put16(b, 0x0100);
                b.extend_from_slice(&[0; 10]);
                matrix(b);
                b.extend_from_slice(&[0; 24]);
                put32(b, 4);
            });
            self.video_track(m, timescale, delta, video_duration, now);
            if let Some(sound) = &self.sound {
                sound_track(m, sound, sound_duration, now);
            }
            if let Some(timecode) = &self.timecode {
                timecode.track(m, TIMECODE_ID, (timescale, delta), video_duration, now);
            }
        });
        m
    }

    fn video_track(&self, m: &mut Vec<u8>, timescale: u32, delta: u32, duration: u64, now: u32) {
        let s = &self.settings;
        let aspect = f64::from(s.pixel_aspect.num) / f64::from(s.pixel_aspect.den.max(1));
        let display_width = f64::from(s.width) * aspect;
        atom(m, b"trak", |t| {
            track_header(
                t,
                1,
                duration,
                now,
                false,
                display_width,
                f64::from(s.height),
            );
            if self.timecode.is_some() {
                atom(t, b"tref", |r| atom(r, b"tmcd", |b| put32(b, TIMECODE_ID)));
            }
            atom(t, b"mdia", |d| {
                media_header(d, timescale, duration, now);
                media_info(d, true, |b| {
                    atom(b, b"stsd", |d| {
                        put32(d, 0);
                        put32(d, 1);
                        self.rle_entry(d);
                    });
                    let count = self.video.len() as u64;
                    atom(b, b"stts", |d| {
                        put32(d, 0);
                        if count == 0 {
                            put32(d, 0);
                        } else {
                            put32(d, 1);
                            put32(d, sat32(count));
                            put32(d, delta);
                        }
                    });
                    // One frame per chunk.
                    atom(b, b"stsc", |d| {
                        put32(d, 0);
                        put32(d, 1);
                        put32(d, 1);
                        put32(d, 1);
                        put32(d, 1);
                    });
                    atom(b, b"stsz", |d| {
                        put32(d, 0);
                        put32(d, 0);
                        put32(d, sat32(count));
                        for &(_, size) in &self.video {
                            put32(d, size);
                        }
                    });
                    chunk_offsets(b, self.video.iter().map(|&(at, _)| at));
                });
            });
        });
    }

    /// The `rle ` image description.
    fn rle_entry(&self, d: &mut Vec<u8>) {
        let s = &self.settings;
        atom(d, b"rle ", |e| {
            e.extend_from_slice(&[0; 6]);
            put16(e, 1);
            put16(e, 0);
            put16(e, 0);
            put32(e, 0);
            // Temporal and spatial quality: lossless.
            put32(e, 0);
            put32(e, 0x400);
            put16(e, u16::try_from(s.width).unwrap_or(u16::MAX));
            put16(e, u16::try_from(s.height).unwrap_or(u16::MAX));
            put32(e, 72 << 16);
            put32(e, 72 << 16);
            put32(e, 0);
            put16(e, 1);
            let mut name = [0u8; 32];
            name[0] = 9;
            name[1..10].copy_from_slice(b"Animation");
            e.extend_from_slice(&name);
            put16(e, if s.has_alpha() { 32 } else { 24 });
            put16(e, 0xFFFF);
            if !s.pixel_aspect.is_square() {
                atom(e, b"pasp", |p| {
                    put32(p, s.pixel_aspect.num);
                    put32(p, s.pixel_aspect.den);
                });
            }
        });
    }
}

/// The timecode track's id, after the picture's and the sound's.
const TIMECODE_ID: u32 = 3;

/// The video track's time scale and frame duration: whole rates in
/// thousandths (30 fps = 30000 / 1000), NTSC ones as given (30000 / 1001).
fn video_timescale(rate: FrameRate) -> (u32, u32) {
    let (num, den) = (rate.num.max(1), rate.den.max(1));
    let scale = if den == 1 { 1000 } else { 1 };
    match (num.checked_mul(scale), den.checked_mul(scale)) {
        (Some(n), Some(d)) => (n, d),
        _ => (num, den),
    }
}

impl Encoder for AnimationEncoder {
    fn settings(&self) -> &EncodeSettings {
        &self.settings
    }

    fn push_frame(&mut self, frame: &CpuFrame) -> Result<(), MediaError> {
        self.push_frame_owned(frame.clone())
    }

    fn push_frame_owned(&mut self, frame: CpuFrame) -> Result<(), MediaError> {
        if let Some(error) = self.error.take() {
            return Err(error);
        }
        check_frame_size(&self.settings, &frame)?;
        let index = self.next_index;
        self.next_index += 1;
        let sent = self
            .workers
            .jobs
            .as_ref()
            .is_some_and(|jobs| jobs.send(Job { index, frame }).is_ok());
        if !sent {
            return Err(MediaError::Unsupported("Animation threads stopped".into()));
        }
        self.queue.push_back(Pending::Video(index));
        self.queued_frames += 1;
        self.drain(self.max_queued());
        match self.error.take() {
            Some(error) => Err(error),
            None => Ok(()),
        }
    }

    fn push_audio(&mut self, audio: &AudioBuffer) -> Result<(), MediaError> {
        let Some(sound) = &self.sound else {
            return Err(MediaError::Unsupported(
                "this movie has no sound track".into(),
            ));
        };
        let (bytes, frames) = sound.encode(audio)?;
        if frames > 0 {
            self.queue.push_back(Pending::Audio(bytes, frames));
            self.drain(self.max_queued());
        }
        match self.error.take() {
            Some(error) => Err(error),
            None => Ok(()),
        }
    }

    fn frames_written(&self) -> u64 {
        self.video.len() as u64
    }

    fn input_format(&self) -> Option<(PixelFormat, AlphaMode)> {
        Some((PixelFormat::Rgba8, self.settings.alpha))
    }

    fn finish(mut self: Box<Self>) -> Result<EncodeOutput, MediaError> {
        self.drain(0);
        self.workers.join();
        let rate = self.settings.frame_rate;
        let start = self.settings.start_timecode;
        if let Some(start) = start.filter(|_| timecode_base(rate) <= u32::from(u8::MAX)) {
            let mut track = TimecodeTrack { start, rate, at: 0 };
            // A failure here shows again with the header.
            if let Ok(at) = self.write(&track.sample()) {
                track.at = at;
                self.timecode = Some(track);
            }
        }
        let moov = self.movie_atom();
        let written = self.write(&moov).and_then(|_| {
            let path = self.path.clone();
            let io = |e| MediaError::write(&path, e);
            let out = self.out.take().expect("open until finish");
            let mut file = out.into_inner().map_err(|e| io(e.into_error()))?;
            let data = self.wide_at + 16;
            let mdat = self.pos - moov.len() as u64 - data;
            let mut header = Vec::with_capacity(16);
            data_header(&mut header, mdat);
            file.seek(SeekFrom::Start(self.wide_at)).map_err(io)?;
            file.write_all(&header).map_err(io)?;
            file.flush().map_err(io)
        });
        if let Some(error) = self.error.take() {
            return Err(error);
        }
        written?;
        Ok(EncodeOutput {
            files: vec![self.path.clone()],
            frames: self.video.len() as u64,
            stats: self.stats,
        })
    }

    fn abort(mut self: Box<Self>) {
        self.workers.join();
        self.out = None;
        let _ = std::fs::remove_file(&self.path);
    }
}

impl Drop for AnimationEncoder {
    fn drop(&mut self) {
        self.workers.join();
    }
}

// ---- reading -----------------------------------------------------------------

/// The codecs this reader decodes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Codec {
    /// Animation (`rle `).
    Rle,
    /// PNG (`png `): every sample a PNG file.
    Png,
    /// Apple ProRes (`apco` … `ap4x`): [`crate::prores`].
    ProRes,
}

impl Codec {
    fn of(fourcc: &[u8]) -> Option<Self> {
        Some(match fourcc {
            b"rle " => Codec::Rle,
            b"png " => Codec::Png,
            b"apco" | b"apcs" | b"apcn" | b"apch" | b"ap4h" | b"ap4x" => Codec::ProRes,
            _ => return None,
        })
    }

    /// Read here on this system: ProRes only where there is no system
    /// decoder (Windows); macOS decodes it with VideoToolbox.
    fn here(self) -> bool {
        self != Codec::ProRes || cfg!(windows)
    }
}

/// The first video track this reader decodes, of a movie atom body: the
/// track, its image description (from the entry's size field on) and codec.
fn animation_track(moov: &[u8]) -> Option<(&[u8], &[u8], Codec)> {
    mp4::children(moov)
        .filter(|(k, _)| k == b"trak")
        .find_map(|(_, trak)| {
            let stsd = mp4::find_path(trak, &[b"mdia", b"minf", b"stbl", b"stsd"])?;
            let entry = stsd.get(8..)?;
            Some((trak, entry, Codec::of(entry.get(4..8)?)?))
        })
}

impl MediaFormat for AnimationFormat {
    fn id(&self) -> &str {
        "quicktime-animation"
    }

    fn extensions(&self) -> &[&str] {
        &["mov", "qt"]
    }

    fn sniff(&self, header: &[u8]) -> bool {
        sniff_iso_bmff(header)
    }

    /// Only movies with an Animation or PNG track, or ProRes on Windows; the
    /// system readers open the rest (Media Foundation decodes none of them).
    fn accepts(&self, path: &Path) -> bool {
        mp4::read_moov(path)
            .is_some_and(|moov| animation_track(&moov).is_some_and(|(_, _, codec)| codec.here()))
    }

    fn is_image(&self) -> bool {
        false
    }

    fn open(&self, path: &Path) -> Result<Box<dyn MediaSource>, MediaError> {
        Ok(Box::new(AnimationSource::open(path)?))
    }

    /// Before AVFoundation / Media Foundation, which open the file but have
    /// no Animation decoder (and on Windows no PNG one).
    fn priority(&self) -> i32 {
        1
    }
}

/// A QuickTime Animation movie opened for import (neither macOS nor Windows
/// decodes `rle `): random access to any frame, decoding from its key frame
/// (every frame of AE's and BAE's files), forward from the last frame when
/// that is closer. RGBA 8 bit, straight alpha for depth 32. The sound is read
/// by [`FileAudio`](crate::FileAudio) like any movie's.
///
/// QuickTime PNG movies (`png `, every sample a PNG file) read here too: RGBA
/// 8 or 16 bit as the PNGs are, straight alpha unless AE's `ALFA` label says
/// premultiplied. So do ProRes movies on Windows ([`crate::prores`]): RGBA 16
/// bit, alpha as for PNG.
pub struct AnimationSource {
    info: MediaInfo,
    display: crate::orientation::Display,
    file: File,
    /// (offset, size) of every frame's sample.
    samples: Vec<(u64, u32)>,
    /// Key frames (0-based, ascending); `None`: every frame.
    sync: Option<Vec<usize>>,
    depth: u16,
    codec: Codec,
    /// The picture of frame `decoded`.
    image: Vec<[u8; 4]>,
    decoded: Option<usize>,
    /// The bytes read last, and the frame they are.
    sample: Vec<u8>,
    held: Option<usize>,
    coming: Coming,
}

/// The frames after the one that is decoded, being read meanwhile, while the movie plays
/// forward: from a network drive that takes as long as decoding does.
#[derive(Default)]
struct Coming {
    reads: VecDeque<(usize, std::thread::JoinHandle<Read>)>,
    /// The frame asked for last.
    last: Option<usize>,
    /// What reads that are done leave for others.
    spare: Vec<(File, Vec<u8>)>,
}

type Read = (File, Result<Vec<u8>, MediaError>);

impl Coming {
    /// Frames read ahead at most.
    const FRAMES: usize = 2;

    /// The bytes of frame `index`, if they are here or on their way.
    fn take(&mut self, index: usize) -> Option<Vec<u8>> {
        while let Some((frame, read)) = self.reads.pop_front() {
            if frame == index {
                let (file, bytes) = read.join().ok()?;
                self.spare.push((file, Vec::new()));
                return bytes.ok();
            }
        }
        None
    }

    /// Frame `index` of `samples` is decoded now; `buffer` is of no more use.
    fn go_on(&mut self, path: &Path, samples: &[(u64, u32)], index: usize, buffer: Vec<u8>) {
        let plays = self
            .last
            .replace(index)
            .is_some_and(|last| last + 1 == index);
        if let Some((_, spare)) = self.spare.iter_mut().find(|(_, spare)| spare.is_empty()) {
            *spare = buffer;
        }
        if !plays {
            return;
        }
        let from = self.reads.back().map_or(index, |(frame, _)| *frame) + 1;
        let to = samples.len().min(index + 1 + Self::FRAMES);
        for (frame, &(at, size)) in samples.iter().enumerate().take(to).skip(from) {
            let (file, buffer) = match self.spare.pop() {
                Some((file, buffer)) => (Ok(file), buffer),
                None => (File::open(path), Vec::new()),
            };
            let (Ok(mut file), path) = (file, path.to_owned()) else {
                return;
            };
            let read = std::thread::Builder::new().name("bae-media-read".into());
            let read = read.spawn(move || {
                let bytes = read_sample(&mut file, &path, at, size, buffer);
                (file, bytes)
            });
            let Ok(read) = read else { return };
            self.reads.push_back((frame, read));
        }
    }
}

impl AnimationSource {
    pub fn open(path: &Path) -> Result<Self, MediaError> {
        let bad = |m: &str| MediaError::decode(path, m);
        let moov = mp4::read_moov(path).ok_or_else(|| bad("no movie atom"))?;
        let (trak, entry, codec) =
            animation_track(&moov).ok_or_else(|| bad("no Animation track"))?;
        let field = |at: usize| {
            entry
                .get(at..at + 2)
                .map(|b| u16::from_be_bytes([b[0], b[1]]))
        };
        let (Some(width), Some(height), Some(depth)) = (field(32), field(34), field(82)) else {
            return Err(bad("short image description"));
        };
        crate::still::check_dimensions(path, width.into(), height.into())?;
        if codec == Codec::Rle && !matches!(depth, 24 | 32) {
            return Err(MediaError::Unsupported(format!("Animation depth {depth}")));
        }
        let stbl = mp4::find_path(trak, &[b"mdia", b"minf", b"stbl"])
            .ok_or_else(|| bad("no sample table"))?;
        let table = |kind: &[u8; 4]| mp4::find(stbl, kind);
        let be32 = mp4::be_u32;
        let stsz = table(b"stsz").ok_or_else(|| bad("no sample sizes"))?;
        let fixed = be32(stsz, 4).ok_or_else(|| bad("short stsz"))?;
        let count = be32(stsz, 8).ok_or_else(|| bad("short stsz"))? as usize;
        let mut file = File::open(path).map_err(|e| MediaError::io(path, e))?;
        // A damaged table can claim billions of samples of one size.
        let length = file.metadata().map_err(|e| MediaError::io(path, e))?.len();
        if (count as u64).saturating_mul(u64::from(fixed.max(1))) > length {
            return Err(bad("more frames than the file holds"));
        }
        // Chunk offsets, and the samples per chunk (stsc runs).
        let offsets: Vec<u64> = if let Some(co) = table(b"stco") {
            (0..be32(co, 4).unwrap_or(0) as usize)
                .map_while(|i| be32(co, 8 + 4 * i).map(u64::from))
                .collect()
        } else {
            let co = table(b"co64").ok_or_else(|| bad("no chunk offsets"))?;
            (0..be32(co, 4).unwrap_or(0) as usize)
                .map_while(|i| mp4::be_u64(co, 8 + 8 * i))
                .collect()
        };
        let stsc = table(b"stsc").ok_or_else(|| bad("no sample-to-chunk table"))?;
        let runs: Vec<(usize, usize)> = (0..be32(stsc, 4).unwrap_or(0) as usize)
            .map_while(|i| {
                Some((
                    be32(stsc, 8 + 12 * i)? as usize,
                    be32(stsc, 12 + 12 * i)? as usize,
                ))
            })
            .collect();
        let mut samples = Vec::with_capacity(count.min(1 << 20));
        'chunks: for (chunk, &offset) in offsets.iter().enumerate() {
            let per_chunk = runs
                .iter()
                .rev()
                .find(|&&(first, _)| first <= chunk + 1)
                .map_or(1, |&(_, n)| n);
            let mut at = offset;
            for _ in 0..per_chunk {
                if samples.len() == count {
                    break 'chunks;
                }
                let size = if fixed != 0 {
                    Some(fixed)
                } else {
                    be32(stsz, 12 + 4 * samples.len())
                };
                let size = size.ok_or_else(|| bad("short stsz"))?;
                samples.push((at, size));
                at = at.saturating_add(size.into());
            }
        }
        if samples.len() < count {
            return Err(bad("sample tables do not cover every frame"));
        }
        let sync = table(b"stss").map(|stss| {
            (0..be32(stss, 4).unwrap_or(0) as usize)
                .map_while(|i| be32(stss, 8 + 4 * i))
                .filter_map(|n| (n as usize).checked_sub(1))
                .collect()
        });
        // The rate: the frame duration when the time scale can express it,
        // else the average (29.97 fps in a 600 time scale).
        let timescale = mp4::find_path(trak, &[b"mdia", b"mdhd"])
            .and_then(mp4::mvhd_timescale)
            .filter(|&t| t > 0)
            .ok_or_else(|| bad("no media time scale"))?;
        let stts = table(b"stts").ok_or_else(|| bad("no sample times"))?;
        let deltas: Vec<(u64, u64)> = (0..be32(stts, 4).unwrap_or(0) as usize)
            .map_while(|i| {
                Some((
                    u64::from(be32(stts, 8 + 8 * i)?),
                    u64::from(be32(stts, 12 + 8 * i)?),
                ))
            })
            .collect();
        let (frames, ticks) = deltas.iter().fold((0, 0_u64), |(n, t), &(c, d)| {
            (n + c, t.saturating_add(c.saturating_mul(d)))
        });
        let average = (ticks > 0)
            .then(|| {
                crate::time::frame_rate_from_f64(
                    frames as f64 * f64::from(timescale) / ticks as f64,
                )
            })
            .flatten();
        let exact = deltas.first().filter(|&&(_, d)| d > 0).and_then(|&(_, d)| {
            let g = gcd(u64::from(timescale), d);
            Some(FrameRate::new(
                u32::try_from(u64::from(timescale) / g).ok()?,
                u32::try_from(d / g).ok()?,
            ))
        });
        let rate = match (exact, average) {
            (Some(e), Some(a)) if (e.as_f64() - a.as_f64()).abs() > 0.01 => a,
            (e, a) => e.or(a).ok_or_else(|| bad("no frame rate"))?,
        };
        // Pixel aspect ('pasp' after the 86-byte image description).
        let pixel_aspect = entry
            .get(
                86..usize::try_from(be32(entry, 0).unwrap_or(0))
                    .unwrap_or(0)
                    .min(entry.len()),
            )
            .and_then(|ext| mp4::find(ext, b"pasp"))
            .and_then(|p| Some(PixelAspect::new(be32(p, 0)?, be32(p, 4)?)))
            .unwrap_or(PixelAspect::SQUARE);
        // PNG and ProRes: the first frame's header says the depth and
        // whether there is alpha (and ProRes the colour).
        let mut color = ColorInfo::srgb();
        let (has_alpha, bits) = match codec {
            Codec::Rle => (depth == 32, 8),
            Codec::Png | Codec::ProRes => {
                let &(at, size) = samples.first().ok_or_else(|| bad("no frames"))?;
                // (A frame can have 20 MB, and a project a hundred movies on a server.)
                let size = match codec {
                    Codec::ProRes => size.min(1 << 10),
                    _ => size,
                };
                let sample = read_sample(&mut file, path, at, size, Vec::new())?;
                if codec == Codec::Png {
                    let info = png::Decoder::new(std::io::Cursor::new(&sample))
                        .read_info()
                        .map_err(|e| MediaError::decode(path, e))?
                        .info()
                        .clone();
                    let alpha = info.color_type.samples() % 2 == 0 || info.trns.is_some();
                    (
                        alpha,
                        if info.bit_depth == png::BitDepth::Sixteen {
                            16
                        } else {
                            8
                        },
                    )
                } else {
                    let header = crate::prores::header(&sample).map_err(bad)?;
                    let code = |c: u8| if c == 0 || c == 2 { 1 } else { c };
                    color = ColorInfo::from_cicp(
                        code(header.primaries),
                        code(header.transfer),
                        0,
                        true,
                    );
                    color.matrix = crate::MatrixCoefficients::Identity;
                    (header.alpha != 0, if header.chroma444 { 12 } else { 10 })
                }
            }
        };
        let (alpha, matte) = match mp4::adobe_alpha(&moov) {
            Some(label) if has_alpha => label,
            _ if has_alpha => (AlphaMode::Straight, [0; 3]),
            _ => (AlphaMode::Opaque, [0; 3]),
        };
        let video = VideoInfo {
            width: u32::from(width),
            height: u32::from(height),
            pixel_aspect,
            frame_rate: Some(rate),
            frame_count: Some(count as u64),
            bit_depth: bits,
            sample_type: SampleType::UInt,
            color,
            alpha,
            alpha_unlabeled: false,
            matte,
            codec: match codec {
                Codec::Rle => "animation".into(),
                Codec::Png => "png".into(),
                // The names macOS's reader gives them.
                Codec::ProRes => match entry.get(4..8).unwrap_or_default() {
                    b"apco" => "prores422proxy",
                    b"apcs" => "prores422lt",
                    b"apcn" => "prores422",
                    b"apch" => "prores422hq",
                    b"ap4h" => "prores4444",
                    _ => "prores4444xq",
                }
                .into(),
            },
        };
        let info = MediaInfo {
            path: path.to_owned(),
            kind: MediaKind::Movie,
            format: "quicktime-animation".into(),
            video: Some(video),
            audio: crate::audio::probe(path),
            timecode: None,
            sequence: None,
        };
        Ok(AnimationSource {
            display: crate::orientation::Display::new(
                &info,
                mp4::orientation(&moov).unwrap_or_default(),
            ),
            info,
            file,
            samples,
            sync,
            depth,
            codec,
            image: Vec::new(),
            decoded: None,
            sample: Vec::new(),
            held: None,
            coming: Coming::default(),
        })
    }
}

#[cfg(test)]
thread_local! {
    /// Frames this thread read from a file.
    static READS: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}

/// Reads the `size` bytes at `at` into `buf`.
fn read_sample(
    file: &mut File,
    path: &Path,
    at: u64,
    size: u32,
    mut buf: Vec<u8>,
) -> Result<Vec<u8>, MediaError> {
    use std::io::Read;
    #[cfg(test)]
    READS.set(READS.get() + 1);
    // Before the memory is taken: a damaged table can claim 4 GB.
    let length = file.metadata().map_err(|e| MediaError::io(path, e))?.len();
    if at.saturating_add(size.into()) > length {
        return Err(MediaError::decode(path, "the frame is not in the file"));
    }
    buf.resize(size as usize, 0);
    file.seek(SeekFrom::Start(at))
        .and_then(|_| file.read_exact(&mut buf))
        .map_err(|e| MediaError::io(path, e))?;
    Ok(buf)
}

/// The key frame to decode `index` from.
fn key_frame(sync: Option<&[usize]>, index: usize) -> usize {
    sync.map_or(index, |sync| {
        sync.partition_point(|&k| k <= index)
            .checked_sub(1)
            .map_or(0, |i| sync[i])
    })
}

fn gcd(mut a: u64, mut b: u64) -> u64 {
    while b != 0 {
        (a, b) = (b, a % b);
    }
    a
}

impl AnimationSource {
    /// Has the bytes of frame `index` in `sample`. Read once, however many ways
    /// of decoding it are tried: from a network drive that takes longer than
    /// all the rest.
    fn read(&mut self, index: usize) -> Result<(), MediaError> {
        if self.held.take() != Some(index) {
            let (at, size) = self.samples[index];
            let mut buf = std::mem::take(&mut self.sample);
            let started = Instant::now();
            self.sample = match self.coming.take(index) {
                Some(bytes) => bytes,
                None => {
                    let buf = std::mem::take(&mut buf);
                    read_sample(&mut self.file, &self.info.path, at, size, buf)?
                }
            };
            Steps::note(|steps| steps.read += started.elapsed());
            (self.coming).go_on(&self.info.path, &self.samples, index, buf);
        }
        self.held = Some(index);
        Ok(())
    }

    /// A ProRes frame, decoded right into the memory it is uploaded from.
    fn prores_frame(
        &mut self,
        request: &FrameRequest,
        gpu: &crate::MediaGpu,
    ) -> Result<crate::GpuFrame, MediaError> {
        check_index(&self.info, request.index)?;
        self.read(request.index as usize)?;
        let bad = |e| MediaError::decode(&self.info.path, e);
        let header = crate::prores::header(&self.sample).map_err(bad)?;
        let mut video = self.info.video.clone().expect("a movie has a picture");
        let orientation = self.display.orientation;
        let (covers, means) = crate::gpu::alpha_in(request, video.alpha);
        // At Half, Quarter and so on: decoded at half the size, a quarter of the pixels to
        // convert and to upload. (Never for a frame in full size.)
        let half = means
            && request.downscale > 1
            && request.downscale.is_multiple_of(2)
            && orientation == Default::default()
            && crate::prores::has_half(&header);
        let same_size =
            (header.width, header.height) == (video.width as usize, video.height as usize);
        let threads = std::thread::available_parallelism().map_or(4, |n| n.get());
        if header.interlace == 0 && header.alpha == 0 && same_size && !half {
            // The graphics card converts the colours.
            let strides = crate::prores::planes(&header).map(|row| stride(row as u32) as usize);
            let bytes = strides.iter().sum::<usize>() * header.height;
            let pixels = Pixels::new(gpu, bytes as u64)?;
            {
                let mut out = pixels.bytes(bytes)?;
                timing::time(Stage::Decode, || {
                    crate::prores::decode_planes(&self.sample, out.slice(..), strides, threads)
                })
                .map_err(bad)?;
            }
            video.color.matrix = header.matrix;
            video.color.range = crate::ColorRange::Limited;
            let sub = [if header.chroma444 { 1 } else { 2 }, 1];
            return gpu.upload_pixel_planes(pixels, &video, sub, orientation, request);
        }
        let d = if half { 2 } else { 1 };
        let (width, height) = (video.width / d, video.height / d);
        let row = stride(width * 8) as usize;
        let bytes = row * height as usize;
        let pixels = Pixels::new(gpu, bytes as u64)?;
        {
            let mut out = pixels.bytes(bytes)?;
            let wish = Wish { covers, half };
            timing::time(Stage::Decode, || {
                crate::prores::decode(&self.sample, out.slice(..), row, threads, wish)
            })
            .map_err(bad)?;
        }
        let request = FrameRequest {
            downscale: request.downscale / d as u8,
            ..*request
        };
        gpu.upload_pixels(pixels, [width, height], &video, orientation, &request)
    }
}

impl MediaSource for AnimationSource {
    fn info(&self) -> &MediaInfo {
        self.display.info(&self.info)
    }

    fn decode_gpu(
        &mut self,
        request: &FrameRequest,
        gpu: &crate::MediaGpu,
    ) -> Result<crate::GpuFrame, MediaError> {
        if self.codec != Codec::ProRes {
            return gpu.upload(&self.decode_cpu(request)?, request);
        }
        if crate::share::whole_frames() {
            return gpu.upload(&self.decode_cpu(request)?, request);
        }
        self.prores_frame(request, gpu)
    }

    fn decode_cpu(&mut self, request: &FrameRequest) -> Result<CpuFrame, MediaError> {
        check_index(&self.info, request.index)?;
        let video = self.info.video.clone();
        let video = video.expect("Animation movies have a picture");
        let (width, height) = (video.width as usize, video.height as usize);
        let index = request.index as usize;
        if self.codec == Codec::ProRes {
            self.read(index)?;
            let mut data = vec![0; width * height * 8];
            let threads = std::thread::available_parallelism().map_or(4, |n| n.get());
            timing::time(Stage::Decode, || {
                let (sample, row, wish) = (&self.sample, width * 8, Wish::default());
                crate::prores::decode(sample, &mut *data, row, threads, wish)
            })
            .map_err(|e| MediaError::decode(&self.info.path, e))?;
            return Ok(self.display.orientation.frame(CpuFrame {
                width: width as u32,
                height: height as u32,
                format: PixelFormat::Rgba16,
                data,
                pixel_aspect: video.pixel_aspect,
                alpha: video.alpha,
                color: video.color,
            }));
        }
        if self.codec == Codec::Png {
            self.read(index)?;
            let sample = std::io::Cursor::new(&self.sample);
            let (width, height, format, data) =
                crate::still::decode_png_from(sample, &self.info.path)?;
            return Ok(self.display.orientation.frame(CpuFrame {
                width,
                height,
                format,
                data,
                pixel_aspect: video.pixel_aspect,
                alpha: video.alpha,
                color: video.color,
            }));
        }
        if self.decoded != Some(index) {
            let key = key_frame(self.sync.as_deref(), index);
            let from = match self.decoded {
                Some(d) if (key..index).contains(&d) => d + 1,
                _ => {
                    self.image.clear();
                    self.image.resize(width * height, [0, 0, 0, 255]);
                    key
                }
            };
            self.decoded = None;
            for frame in from..=index {
                self.read(frame)?;
                decode_rle(&self.sample, width, height, self.depth, &mut self.image)
                    .ok_or_else(|| MediaError::decode(&self.info.path, "broken Animation frame"))?;
            }
            self.decoded = Some(index);
        }
        Ok(self.display.orientation.frame(CpuFrame {
            width: width as u32,
            height: height as u32,
            format: PixelFormat::Rgba8,
            data: self.image.as_flattened().to_vec(),
            pixel_aspect: video.pixel_aspect,
            alpha: video.alpha,
            color: video.color,
        }))
    }

    fn sync_frames(&mut self) -> Option<Vec<i64>> {
        Some(match &self.sync {
            Some(sync) => sync.iter().map(|&k| k as i64).collect(),
            None => (0..self.samples.len() as i64).collect(),
        })
    }
}

/// Applies one Animation sample to `image` (lines it does not change keep
/// the previous frame). `None` for a malformed sample.
fn decode_rle(
    sample: &[u8],
    width: usize,
    height: usize,
    depth: u16,
    image: &mut [[u8; 4]],
) -> Option<()> {
    if sample.len() < 8 {
        // No change.
        return Some(());
    }
    let byte = |at: usize| sample.get(at).copied();
    let word = |at: usize| Some(usize::from(u16::from_be_bytes([byte(at)?, byte(at + 1)?])));
    let (mut at, first, lines) = if word(4)? & 8 != 0 {
        (14, word(6)?, word(10)?)
    } else {
        (6, 0, height)
    };
    let bpp = usize::from(depth / 8);
    let pixel = |at: usize| -> Option<[u8; 4]> {
        let p = sample.get(at..at + bpp)?;
        Some(if depth == 32 {
            [p[1], p[2], p[3], p[0]]
        } else {
            [p[0], p[1], p[2], 255]
        })
    };
    for y in first..(first + lines).min(height) {
        let row = &mut image[y * width..(y + 1) * width];
        let mut x = usize::from(byte(at)?).checked_sub(1)?;
        at += 1;
        loop {
            let code = byte(at)? as i8;
            at += 1;
            match code {
                -1 => break,
                0 => {
                    x += usize::from(byte(at)?).checked_sub(1)?;
                    at += 1;
                }
                n if n < 0 => {
                    let p = pixel(at)?;
                    at += bpp;
                    let n = usize::from(n.unsigned_abs());
                    row.get_mut(x..x + n)?.fill(p);
                    x += n;
                }
                n => {
                    for _ in 0..n {
                        *row.get_mut(x)? = pixel(at)?;
                        at += bpp;
                        x += 1;
                    }
                }
            }
        }
    }
    Some(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::export::AudioEncodeSettings;

    /// `BAE_BENCH_VIDEO=<ProRes movie> cargo test --release -p bae-media --lib
    /// prores_speed -- --ignored --nocapture`: decoding on one thread and on
    /// all. With `BAE_BENCH_OUT=<file>` the first run keeps the last frame
    /// there and later ones say how far theirs is from it.
    #[test]
    #[ignore = "measurement: BAE_BENCH_VIDEO"]
    fn prores_speed() {
        let path = std::path::PathBuf::from(std::env::var_os("BAE_BENCH_VIDEO").unwrap());
        let mut source = AnimationSource::open(&path).unwrap();
        let video = source.info().video.clone().unwrap();
        let mut data = vec![0; video.width as usize * video.height as usize * 8];
        let frames = source.samples.len().min(20);
        let all = std::thread::available_parallelism().map_or(4, |n| n.get());
        for threads in [1, all] {
            let mut took = std::time::Duration::ZERO;
            for index in 0..frames {
                let (at, size) = source.samples[index];
                let sample = read_sample(&mut source.file, &path, at, size, Vec::new()).unwrap();
                let start = std::time::Instant::now();
                let row = video.width as usize * 8;
                crate::prores::decode(&sample, &mut data[..], row, threads, Wish::default())
                    .unwrap();
                took += start.elapsed();
            }
            println!(
                "{}x{} {}: {:.1} ms a frame on {threads} threads",
                video.width,
                video.height,
                video.codec,
                took.as_secs_f64() * 1e3 / frames as f64
            );
        }
        // As the viewer gets them: read, decoded, uploaded and converted.
        if let Some(ctx) = bae_gpu::testing::shared_context() {
            let gpu = crate::MediaGpu::new(ctx.clone());
            for downscale in [1, 2, 2, 1] {
                let start = std::time::Instant::now();
                for index in 0..frames {
                    let request = FrameRequest {
                        downscale,
                        ..FrameRequest::new(index as i64)
                    };
                    drop(source.decode_gpu(&request, &gpu).unwrap());
                }
                let wait = bae_gpu::wgpu::PollType::wait_indefinitely();
                ctx.device().poll(wait).unwrap();
                let ms = start.elapsed().as_secs_f64() * 1e3 / frames as f64;
                println!("{ms:.1} ms a frame on the GPU, at 1/{downscale}");
            }
        }
        let Some(kept) = std::env::var_os("BAE_BENCH_OUT") else {
            return;
        };
        let Ok(kept) = std::fs::read(&kept) else {
            return std::fs::write(kept, &data).unwrap();
        };
        let value = |b: &[u8; 2]| i32::from(u16::from_ne_bytes(*b));
        let pairs = kept.as_chunks::<2>().0.iter().zip(data.as_chunks::<2>().0);
        let far = pairs.map(|(a, b)| (value(a) - value(b)).abs()).max();
        println!("at most {} of 65535 from the picture kept", far.unwrap());
    }

    /// Every atom's children, by type.
    fn children(data: &[u8]) -> Vec<([u8; 4], &[u8])> {
        let mut out = Vec::new();
        let mut at = 0;
        while at + 8 <= data.len() {
            let mut size = u32::from_be_bytes(data[at..at + 4].try_into().unwrap()) as usize;
            let kind: [u8; 4] = data[at + 4..at + 8].try_into().unwrap();
            let mut header = 8;
            if size == 1 {
                size = u64::from_be_bytes(data[at + 8..at + 16].try_into().unwrap()) as usize;
                header = 16;
            }
            out.push((kind, &data[at + header..at + size]));
            at += size;
        }
        out
    }

    fn find<'a>(data: &'a [u8], path: &[&[u8; 4]]) -> &'a [u8] {
        let mut data = data;
        for kind in path {
            data = children(data)
                .into_iter()
                .find(|(k, _)| k == *kind)
                .unwrap_or_else(|| panic!("{}", String::from_utf8_lossy(*kind)))
                .1;
        }
        data
    }

    fn be16(b: &[u8], at: usize) -> usize {
        usize::from(u16::from_be_bytes([b[at], b[at + 1]]))
    }

    /// Reads an Animation sample the way QuickTime decoders do (optional
    /// partial-frame header, per line a skip code then run / literal codes
    /// until -1) into RGBA.
    fn decode(sample: &[u8], width: usize, height: usize, depth: u16) -> Vec<[u8; 4]> {
        assert_eq!(
            u32::from_be_bytes(sample[..4].try_into().unwrap()) as usize,
            sample.len()
        );
        let mut image = vec![[0u8; 4]; width * height];
        let (mut at, first, lines) = if be16(sample, 4) & 8 != 0 {
            (14, be16(sample, 6), be16(sample, 10))
        } else {
            (6, 0, height)
        };
        let bpp = usize::from(depth / 8);
        let read = |at: usize| -> [u8; 4] {
            let p = &sample[at..at + bpp];
            if depth == 32 {
                [p[1], p[2], p[3], p[0]]
            } else {
                [p[0], p[1], p[2], 255]
            }
        };
        for y in first..first + lines {
            let mut x = usize::from(sample[at]) - 1;
            at += 1;
            loop {
                let code = sample[at] as i8;
                at += 1;
                match code {
                    -1 => break,
                    0 => {
                        x += usize::from(sample[at]) - 1;
                        at += 1;
                    }
                    n if n < 0 => {
                        let p = read(at);
                        at += bpp;
                        for _ in 0..n.unsigned_abs() {
                            image[y * width + x] = p;
                            x += 1;
                        }
                    }
                    n => {
                        for _ in 0..n {
                            image[y * width + x] = read(at);
                            at += bpp;
                            x += 1;
                        }
                    }
                }
            }
            assert_eq!(x, width, "line {y} covers the width");
        }
        assert_eq!(sample[at], 0, "frame ends with skip code 0");
        assert_eq!(at + 1, sample.len());
        image
    }

    fn frame(width: u32, height: u32, pixels: &[[u8; 4]], alpha: AlphaMode) -> CpuFrame {
        CpuFrame {
            width,
            height,
            format: PixelFormat::Rgba8,
            data: pixels.concat(),
            pixel_aspect: crate::PixelAspect::SQUARE,
            alpha,
            color: crate::ColorInfo::srgb(),
        }
    }

    #[test]
    fn run_length_coding_round_trips_runs_literals_and_alpha() {
        // Rows: one long run (over 128), noise (literals over 127), pairs,
        // single pixels between runs.
        let width = 300usize;
        let mut pixels = Vec::new();
        pixels.extend(std::iter::repeat_n([10, 20, 30, 255], width));
        let mut seed = 7u32;
        for _ in 0..width {
            seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            let [a, b, c, d] = seed.to_le_bytes();
            pixels.push([a, b, c, d | 1]);
        }
        for x in 0..width {
            pixels.push([(x / 2) as u8, 0, 0, 200]);
        }
        for x in 0..width {
            let v = if x % 5 == 0 { 255 } else { 0 };
            pixels.push([v, v, 0, 255]);
        }
        let height = (pixels.len() / width) as u32;
        for alpha in [AlphaMode::Straight, AlphaMode::Opaque] {
            let mut s = EncodeSettings::new(
                "a.mov",
                VideoCodec::Animation,
                width as u32,
                height,
                FrameRate::FPS_24,
            );
            s.alpha = alpha;
            let opaque: Vec<[u8; 4]> = pixels.iter().map(|&[r, g, b, _]| [r, g, b, 255]).collect();
            let input = if alpha.has_alpha() { &pixels } else { &opaque };
            let sample = encode_rle(&s, &frame(width as u32, height, input, alpha));
            let depth = if alpha.has_alpha() { 32 } else { 24 };
            assert_eq!(&decode(&sample, width, height as usize, depth), input);
        }
        // A one-pixel-wide frame.
        let s = EncodeSettings::new("a.mov", VideoCodec::Animation, 1, 2, FrameRate::FPS_24);
        let tiny = [[1, 2, 3, 255], [4, 5, 6, 255]];
        let sample = encode_rle(&s, &frame(1, 2, &tiny, AlphaMode::Opaque));
        assert_eq!(decode(&sample, 1, 2, 24), tiny);
    }

    #[test]
    fn writes_animation_samples_and_pcm_sound_in_quicktime_atoms() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("lossless.mov");
        let mut settings =
            EncodeSettings::new(&path, VideoCodec::Animation, 6, 4, FrameRate::FPS_29_97)
                .with_alpha(AlphaMode::Straight);
        settings.audio = Some(AudioEncodeSettings {
            codec: "pcm_s24le".into(),
            ..AudioEncodeSettings::aac_stereo()
        });
        settings.threads = Some(3);
        let mut encoder = AnimationFormat.create(&settings).unwrap();
        assert_eq!(
            encoder.input_format(),
            Some((PixelFormat::Rgba8, AlphaMode::Straight))
        );
        for i in 0..5u8 {
            encoder
                .push_audio(&AudioBuffer {
                    sample_rate: 48_000,
                    channels: 2,
                    samples: vec![0.5; 2 * 1601],
                })
                .unwrap();
            let pixels = vec![[i * 40, 0, 0, 128]; 24];
            encoder
                .push_frame(&frame(6, 4, &pixels, AlphaMode::Straight))
                .unwrap();
        }
        let output = encoder.finish().unwrap();
        assert_eq!(output.frames, 5);
        let data = std::fs::read(&path).unwrap();
        let top: Vec<[u8; 4]> = children(&data).iter().map(|(k, _)| *k).collect();
        assert_eq!(top, [*b"ftyp", *b"wide", *b"mdat", *b"moov"]);
        let traks: Vec<&[u8]> = children(find(&data, &[b"moov"]))
            .into_iter()
            .filter(|(k, _)| k == b"trak")
            .map(|(_, d)| d)
            .collect();
        assert_eq!(traks.len(), 2);
        let video = find(traks[0], &[b"mdia", b"minf", b"stbl"]);
        let entry = &find(video, &[b"stsd"])[8..];
        assert_eq!(&entry[4..8], b"rle ");
        // Depth 32: ARGB.
        assert_eq!(&entry[8 + 74..8 + 76], &32u16.to_be_bytes());
        let stsz = find(video, &[b"stsz"]);
        assert_eq!(&stsz[8..12], &5u32.to_be_bytes());
        let offsets = find(video, &[b"stco"]);
        let last = u32::from_be_bytes(offsets[8 + 16..8 + 20].try_into().unwrap()) as usize;
        let size = u32::from_be_bytes(stsz[12 + 16..12 + 20].try_into().unwrap()) as usize;
        assert_eq!(
            decode(&data[last..last + size], 6, 4, 32),
            vec![[160, 0, 0, 128]; 24]
        );
        let sound = find(traks[1], &[b"mdia", b"minf", b"stbl"]);
        assert_eq!(&find(sound, &[b"stsd"])[12..16], b"lpcm");
        let sizes = find(sound, &[b"stsz"]);
        assert_eq!(&sizes[4..8], &6u32.to_be_bytes());
        assert_eq!(&sizes[8..12], &(5 * 1601u32).to_be_bytes());
        // 0.5 as 24-bit little-endian PCM, first in the first sound chunk,
        // which comes before the first frame.
        let chunk = u32::from_be_bytes(find(sound, &[b"stco"])[8..12].try_into().unwrap());
        let at = chunk as usize;
        assert_eq!(&data[at..at + 3], &4_194_304i32.to_le_bytes()[..3]);
        let first = u32::from_be_bytes(offsets[8..12].try_into().unwrap());
        assert!(chunk < first);
    }

    #[test]
    fn frames_decode_from_their_key_frame() {
        assert_eq!(key_frame(None, 7), 7);
        let sync = [0, 5, 10];
        assert_eq!(key_frame(Some(&sync), 4), 0);
        assert_eq!(key_frame(Some(&sync), 5), 5);
        assert_eq!(key_frame(Some(&sync), 12), 10);
        // Other writers' files: frame 1 only repaints two pixels of line 1
        // (QuickTime's partial update); frames 0 and 2 are key frames.
        let settings = EncodeSettings::new("a.mov", VideoCodec::Animation, 4, 3, FrameRate::FPS_24)
            .with_alpha(AlphaMode::Straight);
        let key = |p: [u8; 4]| encode_rle(&settings, &frame(4, 3, &[p; 12], AlphaMode::Straight));
        let mut partial = vec![0, 0, 0, 0, 0, 8, 0, 1, 0, 0, 0, 1, 0, 0];
        partial.extend_from_slice(&[1, 0xFE, 255, 9, 8, 7, 0xFF, 0]);
        let samples = [key([1, 2, 3, 255]), partial, key([4, 5, 6, 0])];
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("partial.mov");
        std::fs::write(&path, samples.concat()).unwrap();
        let mut at = 0;
        let mut source = AnimationSource {
            display: Default::default(),
            info: MediaInfo {
                path: path.clone(),
                kind: MediaKind::Movie,
                format: "quicktime-animation".into(),
                video: Some(VideoInfo {
                    width: 4,
                    height: 3,
                    pixel_aspect: PixelAspect::SQUARE,
                    frame_rate: Some(FrameRate::FPS_24),
                    frame_count: Some(3),
                    bit_depth: 8,
                    sample_type: SampleType::UInt,
                    color: ColorInfo::srgb(),
                    alpha: AlphaMode::Straight,
                    alpha_unlabeled: false,
                    matte: [0; 3],
                    codec: "animation".into(),
                }),
                audio: Vec::new(),
                timecode: None,
                sequence: None,
            },
            file: File::open(&path).unwrap(),
            samples: samples
                .iter()
                .map(|s| {
                    at += s.len() as u64;
                    (at - s.len() as u64, s.len() as u32)
                })
                .collect(),
            sync: Some(vec![0, 2]),
            depth: 32,
            codec: Codec::Rle,
            image: Vec::new(),
            decoded: None,
            sample: Vec::new(),
            held: None,
            coming: Coming::default(),
        };
        let mut pixels = |f: i64| {
            let data = source.decode_cpu(&FrameRequest::new(f)).unwrap().data;
            data.as_chunks::<4>().0.to_vec()
        };
        let mut one = vec![[1, 2, 3, 255]; 12];
        one[4..6].fill([9, 8, 7, 255]);
        assert_eq!(pixels(2), [[4, 5, 6, 0]; 12]);
        assert_eq!(pixels(1), one, "decoded from frame 0");
        assert_eq!(pixels(0), [[1, 2, 3, 255]; 12]);
        assert_eq!(pixels(1), one, "continued from frame 0");
    }

    #[test]
    fn whole_and_ntsc_rates_get_exact_time_scales() {
        assert_eq!(video_timescale(FrameRate::new(30, 1)), (30_000, 1000));
        assert_eq!(
            video_timescale(FrameRate::new(24_000, 1001)),
            (24_000, 1001)
        );
        assert_eq!(
            video_timescale(FrameRate::new(30_000, 1001)),
            (30_000, 1001)
        );
    }

    /// A QuickTime PNG movie of `frames` (2×1 RGBA, 24 fps), optionally with
    /// AE's `ALFA` label.
    fn png_movie(path: &Path, frames: &[[[u8; 4]; 2]], alfa: Option<[u8; 10]>) {
        let pngs: Vec<Vec<u8>> = frames
            .iter()
            .map(|pixels| {
                let mut out = Vec::new();
                let mut encoder = png::Encoder::new(&mut out, 2, 1);
                encoder.set_color(png::ColorType::Rgba);
                let mut writer = encoder.write_header().unwrap();
                writer.write_image_data(pixels.as_flattened()).unwrap();
                writer.finish().unwrap();
                out
            })
            .collect();
        quicktime(path, b"png ", [2, 1], &pngs, alfa);
    }

    /// A QuickTime movie of `samples` (24 fps), encoded with `codec`.
    fn quicktime(
        path: &Path,
        codec: &[u8; 4],
        size: [u16; 2],
        samples: &[Vec<u8>],
        alfa: Option<[u8; 10]>,
    ) {
        fn boxed(kind: &[u8; 4], body: &[u8]) -> Vec<u8> {
            [
                &(body.len() as u32 + 8).to_be_bytes(),
                kind.as_slice(),
                body,
            ]
            .concat()
        }
        let ftyp = boxed(b"ftyp", b"qt  \0\0\0\0qt  ");
        let mdat = boxed(b"mdat", &samples.concat());
        let mut entry = vec![0_u8; 86];
        entry[..4].copy_from_slice(&86_u32.to_be_bytes());
        entry[4..8].copy_from_slice(codec);
        entry[32..34].copy_from_slice(&size[0].to_be_bytes());
        entry[34..36].copy_from_slice(&size[1].to_be_bytes());
        entry[82..84].copy_from_slice(&32_u16.to_be_bytes());
        let full = |rest: &[u8]| [&[0_u8; 4][..], rest].concat();
        let words = |w: &[u32]| w.iter().flat_map(|v| v.to_be_bytes()).collect::<Vec<u8>>();
        let n = samples.len() as u32;
        let stbl = [
            boxed(b"stsd", &full(&[&1_u32.to_be_bytes()[..], &entry].concat())),
            boxed(b"stts", &full(&words(&[1, n, 1]))),
            boxed(b"stsc", &full(&words(&[1, 1, n, 1]))),
            boxed(
                b"stsz",
                &full(
                    &[
                        words(&[0, n]),
                        words(&samples.iter().map(|p| p.len() as u32).collect::<Vec<_>>()),
                    ]
                    .concat(),
                ),
            ),
            boxed(b"stco", &full(&words(&[1, (ftyp.len() + 8) as u32]))),
        ]
        .concat();
        let mut mdhd = vec![0_u8; 24];
        mdhd[12..16].copy_from_slice(&24_u32.to_be_bytes());
        let mdia = [
            boxed(b"mdhd", &mdhd),
            boxed(b"minf", &boxed(b"stbl", &stbl)),
        ]
        .concat();
        let mut moov = boxed(b"trak", &boxed(b"mdia", &mdia));
        if let Some(alfa) = alfa {
            moov.extend(boxed(b"udta", &boxed(b"ALFA", &alfa)));
        }
        std::fs::write(path, [ftyp, mdat, boxed(b"moov", &moov)].concat()).unwrap();
    }

    /// QuickTime PNG movies (Media Foundation decodes none): each sample's
    /// pixels as stored, straight alpha, or AE's `ALFA` label.
    #[test]
    fn png_movies_read_with_their_alpha() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("png.mov");
        let frames = [
            [[255, 0, 0, 128], [0, 0, 255, 255]],
            [[0, 255, 0, 64], [10, 20, 30, 0]],
        ];
        png_movie(&path, &frames, None);
        let formats = crate::MediaFormats::builtin();
        let mut source = formats.open(&path, &Default::default()).unwrap();
        let video = source.info().video.clone().unwrap();
        assert_eq!(
            (
                video.codec.as_str(),
                video.alpha,
                video.frame_count,
                video.width
            ),
            ("png", AlphaMode::Straight, Some(2), 2)
        );
        let frame = source.decode_cpu(&FrameRequest::new(1)).unwrap();
        assert_eq!(frame.format, PixelFormat::Rgba8);
        assert_eq!(frame.data, frames[1].as_flattened());
        // AE's label: premultiplied, matted with white.
        png_movie(&path, &frames, Some([1, 1, 0, 0, 0, 1, 255, 255, 255, 1]));
        let video = formats
            .open(&path, &Default::default())
            .unwrap()
            .info()
            .video
            .clone()
            .unwrap();
        assert_eq!(
            (video.alpha, video.matte),
            (AlphaMode::Premultiplied, [255; 3])
        );
    }

    /// ProRes 4444 with alpha is not converted on the GPU: known once the frame
    /// is read, which happens once all the same.
    #[test]
    fn a_frame_is_read_from_the_file_once() {
        let Some(gpu) = bae_gpu::testing::shared_context() else {
            return;
        };
        let gpu = crate::MediaGpu::new(gpu);
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("prores.mov");
        let frame = crate::prores::red_frame().to_vec();
        quicktime(&path, b"ap4h", [16, 16], &[frame.clone(), frame], None);
        let mut source = AnimationSource::open(&path).unwrap();
        let video = source.info().video.clone().unwrap();
        assert_eq!(
            (video.codec.as_str(), video.alpha),
            ("prores4444", AlphaMode::Straight)
        );
        READS.set(0);
        for (reads, index) in [(1, 0), (2, 1), (3, 0)] {
            source.decode_gpu(&FrameRequest::new(index), &gpu).unwrap();
            assert_eq!(READS.get(), reads);
        }
    }

    /// While a movie plays the next frames are read ahead; it is the same picture, and
    /// jumping about gets the right one, too.
    #[test]
    fn frames_read_ahead_are_the_right_ones() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("prores.mov");
        // As long as its number, which is at its end, too.
        let frames: Vec<Vec<u8>> = (0..9)
            .map(|i| {
                let mut frame = crate::prores::red_frame().to_vec();
                frame.extend(vec![i as u8; i * 10]);
                let size = (frame.len() as u32).to_be_bytes();
                frame[..4].copy_from_slice(&size);
                frame
            })
            .collect();
        quicktime(&path, b"ap4h", [16, 16], &frames, None);
        let mut source = AnimationSource::open(&path).unwrap();
        READS.set(0);
        for index in [0, 1, 2, 3, 4, 2, 3, 7, 8, 0, 1, 1, 2] {
            source.read(index).unwrap();
            assert_eq!(source.sample, frames[index], "{index}");
        }
        // Only where it jumped, and the frame after that.
        assert_eq!(READS.get(), 8);
    }

    /// ProRes 4444 with alpha at Half and Quarter is decoded at half its size: the same
    /// picture as all of it made smaller, at the edges of the alpha, too.
    #[test]
    fn half_a_prores_frame_looks_like_the_whole_one_made_smaller() {
        let Some(gpu) = bae_gpu::testing::shared_context() else {
            return;
        };
        let gpu = crate::MediaGpu::new(gpu);
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/fixtures/prores4444-alpha.mov"
        );
        let mut source = AnimationSource::open(Path::new(path)).unwrap();
        let whole = source.decode_cpu(&FrameRequest::new(0)).unwrap();
        let alphas = [
            None,
            Some(AlphaMode::Ignore),
            Some(AlphaMode::Premultiplied),
        ];
        let requests = [1, 2, 3, 4, 6].into_iter().flat_map(|downscale| {
            alphas.map(|alpha_override| FrameRequest {
                downscale,
                alpha_override,
                ..FrameRequest::new(0)
            })
        });
        let kinds = [
            |r: FrameRequest| r,
            |r: FrameRequest| r.straight(),
            |r: FrameRequest| FrameRequest {
                invert_alpha: true,
                ..r
            },
        ];
        for (request, kind) in requests.flat_map(|r| kinds.iter().map(move |k| (r, k))) {
            let request = kind(request);
            let made = source.decode_gpu(&request, &gpu).unwrap();
            let expected = gpu.upload(&whole, &request).unwrap();
            let [made, expected] = [made, expected].map(|frame| {
                assert_eq!(frame.width(), 160_u32.div_ceil(request.downscale.into()));
                let frame = gpu.read_back(&frame).unwrap();
                let half = |b: &[u8; 2]| half::f16::from_ne_bytes(*b).to_f32();
                frame
                    .data
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .map(half)
                    .collect::<Vec<_>>()
            });
            assert_eq!(made.len(), expected.len());
            let apart = made.iter().zip(&expected).map(|(a, b)| (a - b).abs());
            let most = apart.fold(0.0, f32::max) * 255.0;
            let halved = request.downscale.is_multiple_of(2);
            assert!(
                most < if halved { 1.0 } else { 1e-3 },
                "{most} at {request:?}"
            );
        }
    }

    /// One without alpha is converted on the graphics card, from planes whose rows are
    /// longer than the picture there.
    #[test]
    fn prores_without_alpha_is_the_same_from_its_planes() {
        let Some(gpu) = bae_gpu::testing::shared_context() else {
            return;
        };
        let gpu = crate::MediaGpu::new(gpu);
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/prores422.mov");
        let mut source = AnimationSource::open(Path::new(path)).unwrap();
        let whole = source.decode_cpu(&FrameRequest::new(0)).unwrap();
        for downscale in [1, 2, 3] {
            let request = FrameRequest {
                downscale,
                ..FrameRequest::new(0)
            };
            let made = source.decode_gpu(&request, &gpu).unwrap();
            assert_eq!(made.alpha, AlphaMode::Opaque);
            let expected = gpu.upload(&whole, &request).unwrap();
            let [made, expected] = [made, expected].map(|frame| {
                assert_eq!(frame.width(), 150_u32.div_ceil(downscale.into()));
                let frame = gpu.read_back(&frame).unwrap();
                let half = |b: &[u8; 2]| half::f16::from_ne_bytes(*b).to_f32();
                frame
                    .data
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .map(half)
                    .collect::<Vec<_>>()
            });
            let apart = made.iter().zip(&expected).map(|(a, b)| (a - b).abs());
            let mean = apart.sum::<f32>() / made.len() as f32 * 255.0;
            // (Made smaller, it takes the chroma in the middle of the pixels.)
            let most = if downscale == 1 { 0.2 } else { 1.0 };
            assert!(mean < most, "{mean} at 1/{downscale}");
        }
    }

    /// QuickTime movies start with the composition's timecode, whoever writes
    /// them: one sample in a track the picture refers to.
    #[test]
    fn movies_carry_their_start_timecode() {
        use crate::time::Timecode;
        let dir = tempfile::tempdir().unwrap();
        let codecs = [
            VideoCodec::Animation,
            #[cfg(target_vendor = "apple")]
            VideoCodec::ProRes(crate::ProResProfile::Standard),
            #[cfg(all(target_vendor = "apple", target_arch = "aarch64"))]
            VideoCodec::H264,
        ];
        for codec in codecs {
            for (rate, frame, drop_frame, frames) in [
                (FrameRate::FPS_25, 90_000, false, 5_u32),
                (FrameRate::FPS_29_97, 107_892, true, 1),
            ] {
                let path = dir.path().join("t.mov");
                let mut settings = EncodeSettings::new(&path, codec, 64, 64, rate);
                settings.start_timecode =
                    Some(Timecode::from_frame_number(frame, rate, drop_frame));
                // Stopped before the end the first time.
                settings.frames = Some(u64::from(frames * frames - frames + 1));
                let mut encoder = crate::MediaEncoders::builtin().create(&settings).unwrap();
                for _ in 0..frames {
                    encoder
                        .push_frame_owned(CpuFrame {
                            width: 64,
                            height: 64,
                            format: PixelFormat::Rgba8,
                            data: vec![200; 64 * 64 * 4],
                            alpha: AlphaMode::Opaque,
                            color: ColorInfo::srgb(),
                            pixel_aspect: PixelAspect::SQUARE,
                        })
                        .unwrap();
                }
                encoder.finish().unwrap();
                let bytes = std::fs::read(&path).unwrap();
                let moov = mp4::find(&bytes, b"moov").unwrap();
                let tracks: Vec<&[u8]> = mp4::children(moov)
                    .filter(|(kind, _)| kind == b"trak")
                    .map(|(_, trak)| trak)
                    .collect();
                let entry = |trak| {
                    let table = mp4::find_path(trak, &[b"mdia", b"minf", b"stbl"]).unwrap();
                    (table, mp4::find(table, b"stsd").unwrap())
                };
                let timecode = tracks
                    .iter()
                    .find(|t| &entry(t).1[12..16] == b"tmcd")
                    .unwrap_or_else(|| panic!("{codec:?}: no timecode track"));
                let (table, stsd) = entry(timecode);
                let be = |b: &[u8], at| mp4::be_u32(b, at).unwrap();
                assert_eq!(be(stsd, 28) & 1, u32::from(drop_frame), "{codec:?} flags");
                assert_eq!(be(stsd, 32) / be(stsd, 36), rate.num / rate.den);
                assert_eq!(u32::from(stsd[40]), timecode_base(rate));
                let at = be(mp4::find(table, b"stco").unwrap(), 8) as usize;
                assert_eq!(be(&bytes, at), frame as u32, "{codec:?}");
                // It lasts as long as the picture, which refers to it.
                let scale = be(mp4::find(moov, b"mvhd").unwrap(), 12);
                let duration =
                    |trak| f64::from(be(mp4::find(trak, b"tkhd").unwrap(), 20)) / f64::from(scale);
                let video = tracks
                    .iter()
                    .find(|t| mp4::find_path(t, &[b"tref", b"tmcd"]).is_some())
                    .unwrap();
                let id = |trak| be(mp4::find(trak, b"tkhd").unwrap(), 12);
                let reference = mp4::find_path(video, &[b"tref", b"tmcd"]).unwrap();
                assert_eq!(be(reference, 0), id(timecode));
                let seconds = f64::from(frames) / rate.as_f64();
                for trak in [video, timecode] {
                    let long = duration(trak);
                    assert!((long - seconds).abs() < 1e-3, "{codec:?}: {long} s");
                }
            }
        }
    }

    /// Lengths a damaged file only claims are not believed: no memory is
    /// taken for billions of samples, 4 GB of one, or a huge picture.
    #[test]
    fn claimed_lengths_are_checked_against_the_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("good.mov");
        let settings = EncodeSettings::new(&path, VideoCodec::Animation, 32, 16, FrameRate::FPS_25);
        let mut encoder = AnimationFormat.create(&settings).unwrap();
        for _ in 0..3 {
            encoder
                .push_frame_owned(CpuFrame {
                    width: 32,
                    height: 16,
                    format: PixelFormat::Rgba8,
                    data: vec![9; 32 * 16 * 4],
                    alpha: AlphaMode::Opaque,
                    color: ColorInfo::srgb(),
                    pixel_aspect: PixelAspect::SQUARE,
                })
                .unwrap();
        }
        encoder.finish().unwrap();
        let good = std::fs::read(&path).unwrap();
        let find = |kind: &[u8; 4]| good.windows(4).rposition(|w| w == kind).unwrap() + 4;
        let (sizes, entry) = (find(b"stsz"), find(b"rle "));
        let changed = |changes: &[(usize, &[u8])]| {
            let mut bytes = good.clone();
            for (at, new) in changes {
                bytes[*at..at + new.len()].copy_from_slice(new);
            }
            let path = dir.path().join("damaged.mov");
            std::fs::write(&path, &bytes).unwrap();
            AnimationSource::open(&path)
                .and_then(|mut s| s.decode_cpu(&FrameRequest::new(0)))
                .map(|_| ())
        };
        assert!(changed(&[]).is_ok());
        let most = u32::MAX.to_be_bytes();
        // Every sample one byte, four billion of them, all in one chunk.
        let one = 1_u32.to_be_bytes();
        let runs = find(b"stsc") + 12;
        let billions: &[(usize, &[u8])] = &[(sizes + 4, &one), (sizes + 8, &most), (runs, &most)];
        assert!(changed(billions).is_err());
        // The first sample 4 GB.
        assert!(changed(&[(sizes + 12, &most)]).is_err());
        // 65535 x 65535 pixels.
        assert!(changed(&[(entry + 24, &most)]).is_err());
    }
}
