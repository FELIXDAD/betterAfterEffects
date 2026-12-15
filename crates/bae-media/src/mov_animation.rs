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
use crate::source::{check_index, sniff_iso_bmff};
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

struct SoundTrack {
    rate: u32,
    channels: u16,
    pcm: Pcm,
    /// `(offset, sample frames)` of each chunk.
    chunks: Vec<(u64, u32)>,
}

impl SoundTrack {
    fn bytes_per_frame(&self) -> u32 {
        u32::from(self.pcm.bytes()) * u32::from(self.channels)
    }

    fn frames(&self) -> u64 {
        self.chunks.iter().map(|&(_, n)| u64::from(n)).sum()
    }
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
        atom(&mut header, b"ftyp", |b| {
            b.extend_from_slice(b"qt  ");
            put32(b, 0x0000_0200);
            b.extend_from_slice(b"qt  ");
        });
        let wide_at = header.len() as u64;
        atom(&mut header, b"wide", |_| {});
        // `mdat`'s size is set by `finish`.
        put32(&mut header, 8);
        header.extend_from_slice(b"mdat");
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
                put32(b, if self.sound.is_some() { 3 } else { 2 });
            });
            self.video_track(m, timescale, delta, video_duration, now);
            if let Some(sound) = &self.sound {
                sound_track(m, sound, sound_duration, now);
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
            atom(t, b"mdia", |d| {
                media_header(d, timescale, duration, now);
                handler(d, b"mhlr", b"vide", "VideoHandler");
                atom(d, b"minf", |i| {
                    atom(i, b"vmhd", |b| {
                        put32(b, 1);
                        put16(b, 0x40);
                        for _ in 0..3 {
                            put16(b, 0x8000);
                        }
                    });
                    handler(i, b"dhlr", b"alis", "DataHandler");
                    data_info(i);
                    atom(i, b"stbl", |b| {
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

fn sound_track(m: &mut Vec<u8>, sound: &SoundTrack, duration: u64, now: u32) {
    let frames = sound.frames();
    atom(m, b"trak", |t| {
        track_header(t, 2, duration, now, true, 0.0, 0.0);
        atom(t, b"mdia", |d| {
            media_header(d, sound.rate, frames, now);
            handler(d, b"mhlr", b"soun", "SoundHandler");
            atom(d, b"minf", |i| {
                atom(i, b"smhd", |b| {
                    put32(b, 0);
                    put16(b, 0);
                    put16(b, 0);
                });
                handler(i, b"dhlr", b"alis", "DataHandler");
                data_info(i);
                atom(i, b"stbl", |b| {
                    atom(b, b"stsd", |d| {
                        put32(d, 0);
                        put32(d, 1);
                        lpcm_entry(d, sound);
                    });
                    atom(b, b"stts", |d| {
                        put32(d, 0);
                        put32(d, u32::from(frames > 0));
                        if frames > 0 {
                            put32(d, sat32(frames));
                            put32(d, 1);
                        }
                    });
                    // Runs of chunks with the same frame count.
                    let mut runs: Vec<(u32, u32)> = Vec::new();
                    for (i, &(_, n)) in sound.chunks.iter().enumerate() {
                        if runs.last().is_none_or(|&(_, last)| last != n) {
                            runs.push((i as u32 + 1, n));
                        }
                    }
                    atom(b, b"stsc", |d| {
                        put32(d, 0);
                        put32(d, runs.len() as u32);
                        for &(first, n) in &runs {
                            put32(d, first);
                            put32(d, n);
                            put32(d, 1);
                        }
                    });
                    atom(b, b"stsz", |d| {
                        put32(d, 0);
                        put32(d, sound.bytes_per_frame());
                        put32(d, sat32(frames));
                    });
                    chunk_offsets(b, sound.chunks.iter().map(|&(at, _)| at));
                });
            });
        });
    });
}

/// Version 2 `lpcm` sound description: packed, little-endian, signed integer
/// or float samples.
fn lpcm_entry(d: &mut Vec<u8>, sound: &SoundTrack) {
    atom(d, b"lpcm", |e| {
        e.extend_from_slice(&[0; 6]);
        put16(e, 1);
        put16(e, 2);
        put16(e, 0);
        put32(e, 0);
        put16(e, 3);
        put16(e, 16);
        put16(e, 0xFFFE);
        put16(e, 0);
        put32(e, 0x0001_0000);
        put32(e, 72);
        e.extend_from_slice(&f64::from(sound.rate).to_bits().to_be_bytes());
        put32(e, u32::from(sound.channels));
        put32(e, 0x7F00_0000);
        put32(e, u32::from(sound.pcm.bits()));
        // kAudioFormatFlagIsFloat or kAudioFormatFlagIsSignedInteger, with
        // kAudioFormatFlagIsPacked.
        put32(e, if sound.pcm.is_float() { 0x1 } else { 0x4 } | 0x8);
        put32(e, sound.bytes_per_frame());
        put32(e, 1);
        atom(e, b"chan", |c| {
            put32(c, 0);
            // kAudioChannelLayoutTag_Mono / _Stereo.
            put32(
                c,
                if sound.channels == 1 {
                    (100 << 16) | 1
                } else {
                    (101 << 16) | 2
                },
            );
            put32(c, 0);
            put32(c, 0);
        });
    });
}

fn track_header(
    t: &mut Vec<u8>,
    id: u32,
    duration: u64,
    now: u32,
    sound: bool,
    width: f64,
    height: f64,
) {
    atom(t, b"tkhd", |b| {
        // Enabled, in movie.
        put32(b, 0x3);
        put32(b, now);
        put32(b, now);
        put32(b, id);
        put32(b, 0);
        put32(b, sat32(duration));
        b.extend_from_slice(&[0; 8]);
        put16(b, 0);
        put16(b, 0);
        put16(b, if sound { 0x0100 } else { 0 });
        put16(b, 0);
        matrix(b);
        put32(b, (width * 65536.0).round() as u32);
        put32(b, (height * 65536.0).round() as u32);
    });
}

fn media_header(d: &mut Vec<u8>, timescale: u32, duration: u64, now: u32) {
    atom(d, b"mdhd", |b| {
        put32(b, 0);
        put32(b, now);
        put32(b, now);
        put32(b, timescale);
        put32(b, sat32(duration));
        // Macintosh language code 0 (English), normal quality.
        put16(b, 0);
        put16(b, 0);
    });
}

fn handler(d: &mut Vec<u8>, kind: &[u8; 4], subtype: &[u8; 4], name: &str) {
    atom(d, b"hdlr", |b| {
        put32(b, 0);
        b.extend_from_slice(kind);
        b.extend_from_slice(subtype);
        b.extend_from_slice(&[0; 12]);
        // A Pascal string.
        b.push(name.len() as u8);
        b.extend_from_slice(name.as_bytes());
    });
}

/// The samples are in this file.
fn data_info(i: &mut Vec<u8>) {
    atom(i, b"dinf", |d| {
        atom(d, b"dref", |r| {
            put32(r, 0);
            put32(r, 1);
            atom(r, b"alis", |a| put32(a, 1));
        });
    });
}

/// `stco`, or `co64` once an offset passes 4 GiB.
fn chunk_offsets(b: &mut Vec<u8>, offsets: impl Iterator<Item = u64> + Clone) {
    let wide = offsets.clone().any(|at| at > u64::from(u32::MAX));
    let count = offsets.clone().count();
    atom(b, if wide { b"co64" } else { b"stco" }, |d| {
        put32(d, 0);
        put32(d, sat32(count as u64));
        for at in offsets {
            if wide {
                d.extend_from_slice(&at.to_be_bytes());
            } else {
                put32(d, at as u32);
            }
        }
    });
}

fn matrix(b: &mut Vec<u8>) {
    for v in [0x0001_0000, 0, 0, 0, 0x0001_0000, 0, 0, 0, 0x4000_0000u32] {
        put32(b, v);
    }
}

fn atom(out: &mut Vec<u8>, kind: &[u8; 4], body: impl FnOnce(&mut Vec<u8>)) {
    let start = out.len();
    out.extend_from_slice(&[0; 4]);
    out.extend_from_slice(kind);
    body(out);
    let size = (out.len() - start) as u32;
    out[start..start + 4].copy_from_slice(&size.to_be_bytes());
}

fn put16(b: &mut Vec<u8>, v: u16) {
    b.extend_from_slice(&v.to_be_bytes());
}

fn put32(b: &mut Vec<u8>, v: u32) {
    b.extend_from_slice(&v.to_be_bytes());
}

fn sat32(v: u64) -> u32 {
    u32::try_from(v).unwrap_or(u32::MAX)
}

/// Seconds since 1904 (QuickTime's epoch).
fn mac_time() -> u32 {
    let unix = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs();
    (unix + 2_082_844_800) as u32
}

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
        let pcm = sound.pcm;
        if audio.sample_rate != sound.rate
            || audio.channels != sound.channels
            || !audio
                .samples
                .len()
                .is_multiple_of(usize::from(sound.channels.max(1)))
        {
            return Err(MediaError::Unsupported(
                "audio buffer does not match the movie".into(),
            ));
        }
        let frames = u32::try_from(audio.frames())
            .map_err(|_| MediaError::Unsupported("audio buffer too long".into()))?;
        if frames > 0 {
            let mut bytes = Vec::new();
            pcm.write(&audio.samples, &mut bytes);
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
        let moov = self.movie_atom();
        let written = self.write(&moov).and_then(|_| {
            let path = self.path.clone();
            let io = |e| MediaError::write(&path, e);
            let out = self.out.take().expect("open until finish");
            let mut file = out.into_inner().map_err(|e| io(e.into_error()))?;
            let data = self.wide_at + 16;
            let mdat = self.pos - moov.len() as u64 - data;
            match u32::try_from(8 + mdat) {
                Ok(size) => {
                    file.seek(SeekFrom::Start(self.wide_at + 8)).map_err(io)?;
                    file.write_all(&size.to_be_bytes()).map_err(io)?;
                }
                Err(_) => {
                    // `wide` + `mdat` become one 64-bit `mdat` header.
                    let mut header = Vec::with_capacity(16);
                    put32(&mut header, 1);
                    header.extend_from_slice(b"mdat");
                    header.extend_from_slice(&(16 + mdat).to_be_bytes());
                    file.seek(SeekFrom::Start(self.wide_at)).map_err(io)?;
                    file.write_all(&header).map_err(io)?;
                }
            }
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
    sample: Vec<u8>,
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
                at += u64::from(size);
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
        let (frames, ticks) = deltas
            .iter()
            .fold((0, 0), |(n, t), &(c, d)| (n + c, t + c * d));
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
        let mut file = File::open(path).map_err(|e| MediaError::io(path, e))?;
        // PNG and ProRes: the first frame's header says the depth and
        // whether there is alpha (and ProRes the colour).
        let mut color = ColorInfo::srgb();
        let (has_alpha, bits) = match codec {
            Codec::Rle => (depth == 32, 8),
            Codec::Png | Codec::ProRes => {
                let &(at, size) = samples.first().ok_or_else(|| bad("no frames"))?;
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
            info,
            file,
            samples,
            sync,
            depth,
            codec,
            image: Vec::new(),
            decoded: None,
            sample: Vec::new(),
        })
    }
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

impl MediaSource for AnimationSource {
    fn info(&self) -> &MediaInfo {
        &self.info
    }

    fn decode_cpu(&mut self, request: &FrameRequest) -> Result<CpuFrame, MediaError> {
        use std::io::Read;
        check_index(&self.info, request.index)?;
        let video = self
            .info
            .video
            .as_ref()
            .expect("Animation movies have a picture");
        let (width, height) = (video.width as usize, video.height as usize);
        let index = request.index as usize;
        if self.codec == Codec::ProRes {
            let (at, size) = self.samples[index];
            let buf = std::mem::take(&mut self.sample);
            let sample = read_sample(&mut self.file, &self.info.path, at, size, buf)?;
            let mut data = vec![0; width * height * 8];
            let threads = std::thread::available_parallelism().map_or(4, |n| n.get());
            let decoded = crate::prores::decode(&sample, &mut data, 1, threads);
            self.sample = sample;
            decoded.map_err(|e| MediaError::decode(&self.info.path, e))?;
            return Ok(CpuFrame {
                width: width as u32,
                height: height as u32,
                format: PixelFormat::Rgba16,
                data,
                pixel_aspect: video.pixel_aspect,
                alpha: video.alpha,
                color: video.color.clone(),
            });
        }
        if self.codec == Codec::Png {
            let (at, size) = self.samples[index];
            let buf = std::mem::take(&mut self.sample);
            let sample = read_sample(&mut self.file, &self.info.path, at, size, buf)?;
            let decoded =
                crate::still::decode_png_from(std::io::Cursor::new(&sample), &self.info.path);
            self.sample = sample;
            let (width, height, format, data) = decoded?;
            return Ok(CpuFrame {
                width,
                height,
                format,
                data,
                pixel_aspect: video.pixel_aspect,
                alpha: video.alpha,
                color: video.color.clone(),
            });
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
            let path = &self.info.path;
            for &(at, size) in &self.samples[from..=index] {
                self.sample.resize(size as usize, 0);
                self.file
                    .seek(SeekFrom::Start(at))
                    .and_then(|_| self.file.read_exact(&mut self.sample))
                    .map_err(|e| MediaError::io(path, e))?;
                decode_rle(&self.sample, width, height, self.depth, &mut self.image)
                    .ok_or_else(|| MediaError::decode(path, "broken Animation frame"))?;
            }
            self.decoded = Some(index);
        }
        Ok(CpuFrame {
            width: width as u32,
            height: height as u32,
            format: PixelFormat::Rgba8,
            data: self.image.as_flattened().to_vec(),
            pixel_aspect: video.pixel_aspect,
            alpha: video.alpha,
            color: video.color.clone(),
        })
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
        fn boxed(kind: &[u8; 4], body: &[u8]) -> Vec<u8> {
            [
                &(body.len() as u32 + 8).to_be_bytes(),
                kind.as_slice(),
                body,
            ]
            .concat()
        }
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
        let ftyp = boxed(b"ftyp", b"qt  \0\0\0\0qt  ");
        let mdat = boxed(b"mdat", &pngs.concat());
        let mut entry = vec![0_u8; 86];
        entry[..4].copy_from_slice(&86_u32.to_be_bytes());
        entry[4..8].copy_from_slice(b"png ");
        entry[32..34].copy_from_slice(&2_u16.to_be_bytes());
        entry[34..36].copy_from_slice(&1_u16.to_be_bytes());
        entry[82..84].copy_from_slice(&32_u16.to_be_bytes());
        let full = |rest: &[u8]| [&[0_u8; 4][..], rest].concat();
        let words = |w: &[u32]| w.iter().flat_map(|v| v.to_be_bytes()).collect::<Vec<u8>>();
        let n = pngs.len() as u32;
        let stbl = [
            boxed(b"stsd", &full(&[&1_u32.to_be_bytes()[..], &entry].concat())),
            boxed(b"stts", &full(&words(&[1, n, 1]))),
            boxed(b"stsc", &full(&words(&[1, 1, n, 1]))),
            boxed(
                b"stsz",
                &full(
                    &[
                        words(&[0, n]),
                        words(&pngs.iter().map(|p| p.len() as u32).collect::<Vec<_>>()),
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
}
