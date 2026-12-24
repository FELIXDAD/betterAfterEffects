//! [`MediaLibrary`]: shared, thread-safe access to footage for the renderer
//! (04), the edit timeline (14), thumbnails and the Agent.
//!
//! It opens each file once (per [`OpenOptions`]), maps footage time to frames,
//! decodes into the shared [`FrameCache`], and gives stable content hashes for
//! render caches. All methods take `&self`; different files decode in
//! parallel.
//!
//! A video decoder keeps its read position, and reading on is cheap while a
//! seek decodes again from the preceding keyframe. So a movie gets one
//! decoder per playhead: layers showing the same file at different times
//! (copies starting a second apart) each continue in their own decoder, with
//! its own read-ahead, instead of seeking one decoder back and forth.
//!
//! Every movie decoder holds a pool of decoded pictures, on the GPU when it
//! decodes in hardware (about half a gigabyte for 4K 10-bit HEVC). So the
//! extra and off-screen decoders share a budget ([`DecoderLimits`]), unused ones
//! close (a movie's last one too, after a while), and while GPU memory is
//! over BAE's limit ([`crate::memory`]) idle decoders close and no extra ones
//! open. On Apple's machines the machine's memory is the limit
//! ([`BY_MEMORY`], [`crate::memory::room_for_decoder`]).
//!
//! The compositor's footage `LayerSource` (in `bae-render`, which depends on
//! this crate) is a thin wrapper:
//!
//! ```ignore
//! struct Footage { library: Arc<MediaLibrary>, file: PathBuf, open: OpenOptions,
//!                  request: FrameRequest, size: [u32; 2] }
//! impl LayerSource for Footage {
//!     fn size(&self) -> [u32; 2] { self.size }
//!     fn content_hash(&self, time: Time) -> u64 {
//!         self.library.content_hash(&self.file, &self.open, &self.request, time).unwrap_or(0)
//!     }
//!     fn render(&self, ctx: &mut EncodeContext<'_>, req: &SourceRequest) -> Result<GpuImage, RenderError> {
//!         let frame = self.library.frame_at(&self.file, &self.open, &self.request, req.time, &media_gpu)?;
//!         Ok(GpuImage::from_texture(frame.texture, ImageAlpha::Premultiplied)) // zero copy
//!     }
//! }
//! ```

use std::collections::{HashMap, HashSet, VecDeque};
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU64, Ordering};
use std::sync::{Arc, Weak};
use std::time::{Duration, Instant};

use bae_platform::memory::Pressure;
use parking_lot::Mutex;

mod pace;
use pace::{MAX_DECODES, MAX_READERS, Pace};
mod trail;
use trail::Trail;

use crate::cache::{FrameCache, FrameKey, source_id_for};
use crate::compact::Compact;
use crate::frame::{CpuFrame, FrameRequest, GpuFrame};
use crate::gpu::MediaGpu;
use crate::meta::{MediaInfo, MediaKind};
use crate::sequence::{SequencePlayback, SequenceRead};
use crate::source::{MediaError, MediaFormats, MediaSource, OpenOptions, Picture, frame_at};
use crate::time::Time;

/// Default number of files kept open.
pub const DEFAULT_OPEN_LIMIT: usize = 64;

/// Where a footage file's bytes are: on disk, or embedded in a container
/// such as a `.baez` package (ARCHITECTURE §16 stores media entries
/// uncompressed, so an entry is a byte range of the container).
///
/// Packaging code maps its asset locations to this (for `bae-package`:
/// `AssetLocation::File { path }` → [`MediaLocation::File`];
/// `AssetLocation::Packaged { entry }` with the entry's `offset` / `size` →
/// [`MediaLocation::Embedded`]) and calls [`MediaLibrary::resolve`].
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum MediaLocation {
    /// A file on disk.
    File(PathBuf),
    /// A stored (uncompressed) entry of a container file.
    Embedded {
        /// The container (`.baez`).
        container: PathBuf,
        /// Byte offset of the entry's data.
        offset: u64,
        /// Length in bytes.
        len: u64,
        /// Entry name, `/`-separated (`assets/footage/a.mov`); its directories
        /// are kept so the frames of an image sequence end up side by side.
        name: String,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct SourceKey {
    path: PathBuf,
    options: OpenOptions,
}

/// The identity and timing needed by a render graph. Keeping this does not
/// pin a decoder or reopen an evicted one when computing a frame key.
pub struct SourceInfo {
    id: u64,
    pub info: MediaInfo,
}

impl SourceInfo {
    pub fn content_hash(&self, request: &FrameRequest, time: Time) -> u64 {
        frame_hash(self.id, &self.info, request, time)
    }
}

fn frame_hash(id: u64, info: &MediaInfo, request: &FrameRequest, time: Time) -> u64 {
    let index = clamp_index(info, frame_at(info, time));
    let key = FrameKey::new(id, &FrameRequest { index, ..*request });
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    key.hash(&mut hasher);
    hasher.finish()
}

/// An opened file.
struct OpenFile {
    /// Cache identity: path, size and modification time at open, and the
    /// open options.
    id: u64,
    info: MediaInfo,
    /// Cheap clones share one index. Each member can be read independently.
    sequence: Option<crate::ImageSequenceSource>,
    pace: Mutex<Pace>,
    /// Its decoders: one per playhead for movies, a single one otherwise
    /// (image decoders have no read position).
    sessions: Mutex<Vec<Arc<Session>>>,
    /// The probed source, before any decoder surfaces have been allocated.
    unopened: Mutex<Option<Box<dyn MediaSource>>>,
    /// Deliveries recently requested by different layers of this movie.
    variants: Mutex<Vec<Asked>>,
    /// After its last frame the first one is shown ([`MediaLibrary::looped`]).
    looped: AtomicBool,
    /// The pictures between the playheads of a movie.
    trail: Mutex<Trail>,
}

/// A size (and alpha reading) a movie was asked for ([`OpenFile::observe`]).
struct Asked {
    request: FrameRequest,
    at: Instant,
    /// When the same was asked of another frame before.
    before: Option<Instant>,
}

impl OpenFile {
    /// How many frames it has, where the first one follows the last.
    fn cycle(&self) -> Option<i64> {
        if !self.looped.load(Ordering::Relaxed) {
            return None;
        }
        let count = self.info.video.as_ref()?.frame_count? as i64;
        (count > 1).then_some(count)
    }

    /// Frames from `from` on to `to`: past the end if that is nearer.
    fn step(&self, from: i64, to: i64) -> i64 {
        let step = to - from;
        let Some(count) = self.cycle() else {
            return step;
        };
        let forward = step.rem_euclid(count);
        if forward * 2 > count {
            forward - count
        } else {
            forward
        }
    }

    /// The source time `time`, a pass earlier or later if that is nearer to `to`.
    fn near(&self, time: Time, to: Time, rate: crate::FrameRate) -> Time {
        let Some(count) = self.cycle() else {
            return time;
        };
        let pass = rate.frame_to_time(count);
        match (to - time).0 {
            ahead if ahead * 2 > pass.0 => time + pass,
            ahead if ahead * 2 < -pass.0 => time - pass,
            _ => time,
        }
    }

    /// Whether frame `index` is shown after the one a decoder read last.
    fn follows(&self, read: i64, index: i64) -> bool {
        read != NOT_ASKED && (index == read + 1 || index == 0 && self.cycle() == Some(read + 1))
    }

    /// The frame `index` counts to, which may be past an end; `None` past the
    /// ends of a file that does not start over.
    fn wrapped(&self, index: i64) -> Option<i64> {
        match self.cycle() {
            Some(count) => Some(index.rem_euclid(count)),
            None => (clamp_index(&self.info, index) == index).then_some(index),
        }
    }

    /// Bytes of the texture `request` is delivered in.
    fn frame_bytes(&self, request: &FrameRequest) -> u64 {
        let d = u32::from(request.downscale.max(1));
        self.info.video.as_ref().map_or(0, |v| {
            u64::from(v.width.div_ceil(d))
                .saturating_mul(u64::from(v.height.div_ceil(d)))
                .saturating_mul(crate::compact::pixel_bytes(v, request))
        })
    }

    /// Whether frame `index` is there, or what it is made from.
    fn has(&self, key: &FrameKey, cache: &FrameCache) -> bool {
        cache.contains(key) || self.trail.lock().has(key.index)
    }

    /// Whether another playhead comes to picture `index` ([`Trail::wants`]).
    fn keeps(&self, index: i64) -> bool {
        self.trail.lock().wants(index, |a, b| self.step(a, b))
    }

    /// Whether pictures are kept: the decoder gives some.
    fn keeps_any(&self) -> bool {
        self.trail.lock().bytes() > 0
    }

    /// Bytes a kept picture takes: until there is one, those of 4:2:2.
    fn picture_bytes(&self) -> u64 {
        2 * decoder_cost(&self.info).max(1)
    }

    fn observe(&self, request: FrameRequest) {
        if self.info.kind != MediaKind::Movie {
            return;
        }
        let index = request.index;
        let same = |v: &Asked| FrameRequest { index, ..v.request } == request;
        let mut variants = self.variants.lock();
        let before = variants.iter().filter(|v| same(v)).filter_map(|v| {
            if v.request.index == index {
                v.before
            } else {
                Some(v.at)
            }
        });
        let asked = Asked {
            request,
            at: Instant::now(),
            before: before.max(),
        };
        variants.retain(|v| v.request.index.abs_diff(index) > READ_AHEAD_FRAMES || !same(v));
        // Per-file metadata only. A movie can be shared by many viewers.
        variants.truncate(7);
        variants.insert(0, asked);
    }

    /// Leave the decoder's native picture available until each nearby layer
    /// can recover its requested size and alpha interpretation from the LRU.
    /// This gate applies only to speculative advancement, never to a demand, and
    /// not for a size nobody asks for any more: a viewer at rest near the first
    /// frames held up another one that starts to play there.
    fn can_read_past(&self, index: i64, cache: &FrameCache) -> bool {
        if self.trail.lock().has(index) {
            return true;
        }
        let variants = self.variants.lock();
        // Another size went on to its next frame without it. (Time alone does
        // not tell: a comp can take longer than that for each frame.)
        let left = |v: &Asked| {
            v.at.elapsed() >= RESTED && variants.iter().any(|other| other.before > Some(v.at))
        };
        let near = |v: &&Asked| {
            self.step(v.request.index, index).unsigned_abs() <= READ_AHEAD_FRAMES && !left(v)
        };
        variants.iter().filter(near).all(|v| {
            let request = FrameRequest { index, ..v.request };
            cache.contains(&FrameKey::new(self.id, &request))
        })
    }
}

/// One decoder of a file and where it reads.
struct Session {
    /// The frame last asked of it ([`NOT_ASKED`] before the first), kept
    /// outside the decoder's lock so choosing a decoder never waits for a
    /// decode.
    asked: AtomicI64,
    /// Physical cursor of the last successful read, including speculative reads.
    decoded: AtomicI64,
    prefetching: AtomicBool,
    /// Last use, milliseconds after the library was created.
    used: AtomicU64,
    /// When it opened, in the same time.
    opened: u64,
    /// A read-ahead job runs on it.
    reading_ahead: AtomicBool,
    interrupt: Option<Arc<AtomicBool>>,
    speculative: AtomicI64,
    decoder: Mutex<Box<dyn MediaSource>>,
    /// Its share of [`DecoderLimits::budget`] ([`decoder_cost`]), given back
    /// to `load` when the decoder closes.
    cost: u64,
    load: Arc<AtomicU64>,
}

const NOT_ASKED: i64 = i64::MIN;

impl Session {
    fn new(decoder: Box<dyn MediaSource>, now: u64, load: &Arc<AtomicU64>) -> Arc<Self> {
        let cost = decoder_cost(decoder.info());
        load.fetch_add(cost, Ordering::Relaxed);
        if cost > 0 {
            crate::timing::note(crate::timing::Event::Open);
        }
        Arc::new(Session {
            asked: AtomicI64::new(NOT_ASKED),
            decoded: AtomicI64::new(NOT_ASKED),
            prefetching: AtomicBool::new(false),
            used: AtomicU64::new(now),
            opened: now,
            reading_ahead: AtomicBool::new(false),
            interrupt: decoder.interrupt_handle(),
            speculative: AtomicI64::new(NOT_ASKED),
            decoder: Mutex::new(decoder),
            cost,
            load: load.clone(),
        })
    }

    /// Decoding or reading ahead right now.
    fn busy(&self) -> bool {
        self.reading_ahead.load(Ordering::Relaxed) || self.decoder.is_locked()
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        self.load.fetch_sub(self.cost, Ordering::Relaxed);
    }
}

/// A decoder's share of [`DecoderLimits::budget`]: the samples of a decoded
/// picture, twice that above 8 bits (two bytes per sample); nothing for
/// still images.
fn decoder_cost(info: &MediaInfo) -> u64 {
    match &info.video {
        Some(v) if info.kind == MediaKind::Movie => {
            u64::from(v.width) * u64::from(v.height) * if v.bit_depth > 8 { 2 } else { 1 }
        }
        _ => 0,
    }
}

/// Limits on a library's movie decoders. Each keeps a pool of decoded
/// pictures, on the GPU when it decodes in hardware (DXVA surfaces,
/// VideoToolbox buffer pools): around half a gigabyte for 4K 10-bit HEVC.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DecoderLimits {
    /// Picture samples for off-screen movies and additional playheads.
    /// The first decoder of each visible movie does not compete for these
    /// slots. Hardware admission separately checks available GPU memory.
    pub budget: u64,
    /// A movie's extra decoders close after this long unused (playback
    /// stopped, a layer moved away).
    pub extra_idle: Duration,
    /// A movie's last decoder closes after this long unused (the file stays
    /// known; the next frame opens a decoder again).
    pub idle: Duration,
}

/// Whether the machine's memory limits the decoders of a movie, not
/// [`MAX_SESSIONS`]: on an M4 eight layers of one 4K movie draw ten times as
/// fast with a decoder each. Not measured on Windows yet.
const BY_MEMORY: bool = cfg!(target_vendor = "apple");

impl Default for DecoderLimits {
    /// What five decoders of a 4K 10-bit movie take: its other playheads stay
    /// open. With [`BY_MEMORY`], a quarter of the memory, at most 32 of them.
    fn default() -> Self {
        const UHD10: u64 = 3840 * 2160 * 2;
        let memory = bae_platform::memory::total_bytes().filter(|_| BY_MEMORY);
        let budget = memory.unwrap_or(0) / 4 / BYTES_PER_SAMPLE;
        Self {
            budget: budget.clamp(5 * UHD10, 32 * UHD10),
            extra_idle: Duration::from_secs(30),
            idle: Duration::from_secs(60),
        }
    }
}

/// Memory a decoder takes for each sample of its picture ([`decoder_cost`]):
/// the pictures it refers to, the ones decoded ahead and what the system keeps
/// beside them.
const BYTES_PER_SAMPLE: u64 = 24;
/// What it takes beside that.
const BYTES_PER_DECODER: u64 = 16 << 20;
/// A decoder takes its memory over so long after it opened: until then the
/// system still counts it as free.
const FILLING_MS: u64 = 1000;
/// Decoders kept per movie (with [`BY_MEMORY`], of a small one): playheads
/// beyond this share the least recently used one (seeking it).
const MAX_SESSIONS: usize = if BY_MEMORY { 64 } else { 6 };
/// Decoders unused for this long may close to make room for a new playhead
/// within [`DecoderLimits::budget`] (playing layers ask for frames every few
/// tens of milliseconds and keep theirs).
const EVICT_IDLE_MS: u64 = 1000;
/// While GPU memory is over BAE's limit, decoders unused this long close
/// (not sooner: one that a looping playback comes back to is worth keeping,
/// reopening a 4K decoder costs more than its memory). While the system is
/// short of memory, those unused for [`EVICT_IDLE_MS`] ([`BY_MEMORY`]).
const PRESSURE_IDLE_MS: u64 = 5000;
/// And the pictures of a renderer that drew nothing for this long: all of its frames are
/// in the preview's memory.
const IDLE_UNDER_PRESSURE: Duration = Duration::from_secs(3);
/// A playhead that no decoder continues to takes over (seeks) a decoder of
/// its movie unused for this long instead of opening another: no playhead
/// reads with it any more (a jump, a scrub, playback looping round), and
/// seeking costs less than opening a decoder, which also has to seek.
const REUSE_IDLE_MS: u64 = 250;
/// Read-ahead jobs together fill at most 1 / this of the frame cache, so
/// the frames they decode stay cached until playback takes them (an evicted
/// frame the decoder has passed costs a seek back).
const READ_AHEAD_SHARE: u64 = 2;
/// After the renderer waited for a member, its sequence stays this long
/// twice as far ahead as playing it takes.
const LATE: Duration = Duration::from_secs(1);
/// A scrub's speed is that of about the last so many seconds.
const SPEED_OVER: f64 = 0.1;
/// No request for this long: the playhead rested, the next move starts anew.
const RESTED: Duration = Duration::from_millis(500);
/// Most frames one read-ahead job keeps ahead of its playhead.
const READ_AHEAD_FRAMES: u64 = 8;
/// Largest step between two asked frames that still counts as playing on
/// (playback skipping frames to keep up with the clock): it starts a
/// read-ahead job.
pub(crate) const READ_AHEAD_SKIP: i64 = 8;

/// How often a frame is asked of the shared decoders that gave it up
/// ([`MediaLibrary::whoever_interrupts`]).
const SHARED_TRIES: usize = 3;

/// How far after a decoder's last frame a request still continues in it
/// (reading on through the frames between is cheaper than a seek, which
/// decodes from the preceding keyframe): a second of video, as far as the
/// platform decoders read on instead of seeking, and at least
/// [`READ_AHEAD_SKIP`] frames.
fn continue_window(info: &MediaInfo) -> i64 {
    let rate = info
        .video
        .as_ref()
        .and_then(|v| v.frame_rate)
        .map_or(0.0, |r| r.as_f64());
    (rate.ceil() as i64).max(READ_AHEAD_SKIP)
}

/// Which decoder [`MediaLibrary::session`] may hand out.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Pick {
    /// Only one that continues at the frame (or has not read yet).
    Continuing,
    /// Else the least recently used one (it seeks).
    Any,
    /// Else, for a movie, a new one for this playhead.
    Open,
}

struct Slot {
    file: Arc<OpenFile>,
    last_used: u64,
}

#[derive(Default)]
struct Sources {
    pending: std::collections::HashSet<SourceKey>,
    slots: HashMap<SourceKey, Slot>,
    tick: u64,
}

/// One render submission. Jobs hold the opened sequence index, never a
/// decoder lock or a second cache of textures.
#[derive(Clone)]
struct FrameJob {
    file: Arc<OpenFile>,
    source: SourceKey,
    source_time: Time,
    request: FrameRequest,
    gpu: Arc<MediaGpu>,
    // Taken from the queue only after this job reserves its full output.
    pixels: Vec<u8>,
}

impl FrameJob {
    fn key(&self) -> FrameKey {
        FrameKey::new(self.file.id, &self.request)
    }

    fn output_bytes(&self) -> u64 {
        self.file.frame_bytes(&self.request)
    }

    /// Bytes of a still picture as it is decoded.
    fn picture_bytes(&self) -> Option<u64> {
        let still = self.file.info.kind == MediaKind::Still;
        let v = self.file.info.video.as_ref().filter(|_| still)?;
        let pixel = if v.bit_depth <= 8 { 4 } else { 8 };
        Some(u64::from(v.width) * u64::from(v.height) * pixel)
    }

    // A compressed frame is charged from the first read until upload.
    // Large members can still stream without growing the read queue.
    fn read_limit(&self) -> u64 {
        if self.file.sequence.is_none() {
            return 0;
        }
        let stride = match self.file.info.format.as_str() {
            "jpeg" => 2,
            "exr" => 8,
            _ => return 0,
        };
        self.file.info.video.as_ref().map_or(0, |v| {
            (u64::from(v.width) * u64::from(v.height)).saturating_mul(stride)
        })
    }

    /// How many decode at a time: half the cores, the others draw and copy.
    /// A large EXR takes several by itself.
    fn most_decodes(&self) -> usize {
        let cores = std::thread::available_parallelism().map_or(4, usize::from);
        match self.file.info.format.as_str() {
            "exr" => 4,
            _ => cores.div_ceil(2).clamp(2, MAX_DECODES),
        }
    }

    /// Include the full-resolution CPU frame and EXR block scratch space.
    fn working_bytes(&self) -> u64 {
        let mut bytes = self.output_bytes();
        if self.file.sequence.is_some()
            && let Some(v) = &self.file.info.video
        {
            let stride = if self.file.info.format == "exr" {
                16
            } else {
                4
            };
            bytes = bytes
                .saturating_add((u64::from(v.width) * u64::from(v.height)).saturating_mul(stride));
        }
        bytes
    }

    fn decode(
        &mut self,
        library: &MediaLibrary,
        input: Option<SequenceRead>,
    ) -> Result<(), MediaError> {
        if library.cache.contains(&self.key()) {
            return Ok(());
        }
        if let Some(sequence) = &self.file.sequence {
            let start = Instant::now();
            let frame = sequence.frame_gpu(&self.request, &self.gpu, input, &mut self.pixels)?;
            self.file.pace.lock().decoded(start.elapsed());
            // A scrub, relink or reversal may have overtaken this read.
            let state = library.queue.state.lock();
            if state.wanted.contains(&self.key()) {
                library.cache.insert(self.key(), frame, true);
            }
        } else {
            // Only a real, visible request goes through movie admission.
            // Each movie keeps its own cursor, quota and sequential read-ahead.
            library.decode_playback(
                &self.source.path,
                &self.source.options,
                self.file.clone(),
                self.request,
                false,
                &self.gpu,
            )?;
        }
        Ok(())
    }
}

/// One queue per media library. Replacement is cheap: each frame describes
/// all current needs again. In-flight requests common to both survive.
#[derive(Default)]
struct DecodeQueue {
    state: Mutex<QueueState>,
    changed: parking_lot::Condvar,
    /// Tests: called on the thread that reads, before (`false`) and after a
    /// read whose end the queue does not know of yet.
    #[cfg(test)]
    around_read: Mutex<Option<AroundRead>>,
}

#[cfg(test)]
type AroundRead = Arc<dyn Fn(FrameKey, bool) + Send + Sync>;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Stage {
    Read,
    Decode,
}

#[derive(Default)]
struct QueueState {
    /// All movies needed by the current graph, even when their frames
    /// are already cached or there is no room for a speculative job.
    visible_movies: HashSet<u64>,
    previous: Vec<FrameKey>,
    times: HashMap<FrameKey, (Time, Time)>,
    /// When the last batch came.
    batch: Option<Instant>,
    /// Members a second the playhead passed at the last batch, by sequence.
    speeds: HashMap<u64, f64>,
    /// Sequences whose visible member was not decoded in time, and when.
    late: HashMap<u64, Instant>,
    wanted: HashSet<FrameKey>,
    pending: VecDeque<FrameJob>,
    ready: VecDeque<(FrameJob, SequenceRead)>,
    running: HashSet<FrameKey>,
    failures: HashMap<FrameKey, MediaError>,
    workers: usize,
    readers: usize,
    /// Reads hold compressed bytes only. Decode slots cover output and
    /// scratch later, and only for frames close enough to present.
    read_limits: HashMap<u64, usize>,
    reading: HashSet<FrameKey>,
    decoding: HashSet<FrameKey>,
    buffered: u64,
    read_budget: u64,
    working_bytes: u64,
    budget: u64,
    spare_pixels: Vec<Vec<u8>>,
}

/// `step`: how many frames it is from one to another.
fn play_step(previous: &[FrameKey], key: FrameKey, step: impl Fn(i64, i64) -> i64) -> Option<i64> {
    previous
        .iter()
        .filter(|p| p.source == key.source && p.variant == key.variant)
        .map(|p| step(p.index, key.index))
        .min_by_key(|s| s.abs())
        .filter(|s| (1..=READ_AHEAD_SKIP).contains(&s.abs()))
}

impl QueueState {
    fn schedule(&mut self, job: FrameJob, cache: &FrameCache) {
        let key = job.key();
        if self.wanted.insert(key)
            && !self.running.contains(&key)
            && !self.failures.contains_key(&key)
            && !cache.contains(&key)
        {
            self.pending.push_back(job);
        }
    }

    fn replace(
        &mut self,
        jobs: Vec<FrameJob>,
        cache: &FrameCache,
        playback: Option<&SequencePlayback>,
    ) {
        self.budget = cache.stats().budget;
        self.visible_movies.clear();
        self.visible_movies.extend(
            jobs.iter()
                .filter(|j| j.file.info.kind == MediaKind::Movie)
                .map(|j| j.file.id),
        );
        self.pending.clear();
        self.wanted.clear();
        self.decoding.clear();
        self.read_limits.clear();
        let ram = crate::memory::preview_ram();
        let free = if ram.budget() == 0 {
            self.budget
        } else {
            ram.budget().saturating_sub(ram.bytes())
        };
        // Keep room to start the largest decode even when all readers finish together.
        let largest = jobs.iter().map(FrameJob::working_bytes).max().unwrap_or(0);
        self.read_budget = free
            .min(self.budget / 2)
            .min(self.budget.saturating_sub(largest));
        let now = Instant::now();
        let since = self.batch.replace(now).map_or(RESTED, |last| now - last);
        let speeds = std::mem::take(&mut self.speeds);
        self.late.retain(|_, at| now - *at < LATE);
        let pressure = crate::memory::under_pressure();
        let previous = std::mem::take(&mut self.previous);
        let times = std::mem::take(&mut self.times);
        let mut streams = Vec::new();
        let mut remaining = self.budget;
        // Demand first across all layers. Then one frame per stream per
        // round, so a long sequence cannot take the whole budget.
        for job in jobs {
            let key = job.key();
            let bytes = job.output_bytes();
            if self.wanted.contains(&key) || bytes > remaining || !cache.takes(&key, bytes) {
                // A result that cannot stay in the cache would be decoded
                // twice. Leave it for the request that uses it immediately.
                continue;
            }
            remaining -= job.output_bytes();
            self.decoding.insert(key);
            if job.file.sequence.is_some() && !pressure && job.working_bytes() <= self.budget {
                let rate = job
                    .file
                    .info
                    .video
                    .as_ref()
                    .and_then(|v| v.frame_rate)
                    .unwrap_or(crate::FrameRate::FPS_30);
                let plan = if let Some(clock) = playback {
                    let prior = previous
                        .iter()
                        .filter(|k| k.source == key.source && k.variant == key.variant)
                        .min_by_key(|k| k.index.abs_diff(key.index))
                        .and_then(|p| times.get(p).copied())
                        .map(|(at, then)| (at, job.file.near(then, job.source_time, rate)));
                    self.times.insert(key, (clock.at, job.source_time));
                    // After a rest the first move says nothing about the speed.
                    if let Some((_, then)) = prior.filter(|_| since < RESTED) {
                        let moved = rate.time_to_frame(job.source_time) - rate.time_to_frame(then);
                        let since = since.as_secs_f64().max(0.001);
                        let speed = moved.abs() as f64 / since;
                        let before = speeds.get(&key.source).copied().unwrap_or(speed);
                        // Requests come closer together than the pointer
                        // moves: a short time says little.
                        let weight = 1. - (-since / SPEED_OVER).exp();
                        self.speeds
                            .insert(key.source, before + (speed - before) * weight);
                    }
                    pace::planned(clock, prior, job.source_time, rate)
                } else {
                    // Non-interactive renders have no preview clock.
                    let step = play_step(&previous, key, |from, to| job.file.step(from, to));
                    step.map_or_else(Default::default, |step| pace::Plan {
                        fps: rate.as_f64().min(240.),
                        members: (1..=SequencePlayback::AHEAD as i64)
                            .map(|n| key.index.saturating_add(n * step))
                            .collect(),
                        step: 0,
                    })
                };
                if !plan.members.is_empty() {
                    if !cache.contains(&key) {
                        self.late.insert(key.source, now);
                    }
                    let pace = job.file.pace.lock();
                    let ((slots, read, decode), all) = if plan.fps > 0. {
                        let late = self.late.contains_key(&key.source);
                        let window = pace.window(now, plan.fps, late, self.read_budget);
                        (window, false)
                    } else {
                        let speed = self.speeds.get(&key.source).copied().unwrap_or(0.);
                        pace.scrub_window(now, speed, plan.step, self.read_budget)
                    };
                    drop(pace);
                    let decode = decode.min(job.most_decodes());
                    let distance = if job.read_limit() != 0 {
                        self.read_limits.insert(key.source, slots);
                        read
                    } else {
                        decode
                    };
                    let all = all && job.read_limit() != 0;
                    let indices = plan.reads(key.index, distance, decode, all);
                    streams.push((job.clone(), indices, decode));
                }
            }
            self.previous.push(key);
            self.schedule(job, cache);
        }
        remaining = remaining.min(self.budget / READ_AHEAD_SHARE);
        let horizon = streams.iter().map(|s| s.1.len()).max().unwrap_or(0);
        for distance in 0..horizon {
            for (job, indices, decode) in &streams {
                let Some(&index) = indices.get(distance) else {
                    continue;
                };
                let Some(index) = job.file.wrapped(index) else {
                    continue;
                };
                let mut next = job.clone();
                next.request.index = index;
                let key = next.key();
                if distance < *decode
                    && next.output_bytes() <= remaining
                    && self.decoding.insert(key)
                {
                    remaining -= next.output_bytes();
                }
                if self.decoding.contains(&key) || (job.read_limit() != 0 && self.read_budget > 0) {
                    self.schedule(next, cache);
                }
            }
        }
        self.failures.retain(|k, _| self.wanted.contains(k));
        self.discard_stale_reads();
        self.trim_pixels();
    }

    /// The full-resolution EXR output belongs to the job through upload.
    /// Between frames it may use only the unused part of the same budget.
    fn trim_pixels(&mut self) {
        let mut left = self.free();
        if self.wanted.is_empty() || crate::memory::under_pressure() {
            left = 0;
        }
        self.spare_pixels.retain(|pixels| {
            let bytes = pixels.capacity() as u64;
            if bytes > left {
                return false;
            }
            left -= bytes;
            true
        });
    }

    fn discard_stale_reads(&mut self) {
        self.ready.retain(|(job, input)| {
            let key = job.key();
            if self.wanted.contains(&key) {
                return true;
            }
            self.running.remove(&key);
            self.buffered -= input.buffered();
            false
        });
    }

    /// With no new batches, unconsumed read-ahead must not keep the
    /// buffers (and sleeping worker threads) alive after playback stops.
    fn retire_idle(&mut self) -> bool {
        if self.running.len() != self.ready.len()
            || self
                .pending
                .iter()
                .any(|job| self.previous.contains(&job.key()))
            || self
                .ready
                .iter()
                .any(|(job, _)| self.previous.contains(&job.key()))
        {
            return false;
        }
        self.pending.clear();
        self.wanted.retain(|k| self.previous.contains(k));
        self.discard_stale_reads();
        self.spare_pixels.clear();
        true
    }

    fn free(&self) -> u64 {
        self.budget
            .saturating_sub(self.working_bytes)
            .saturating_sub(self.buffered)
    }

    fn reserve(&mut self, bytes: u64) -> bool {
        if bytes
            > self
                .read_budget
                .saturating_sub(self.buffered)
                .min(self.free())
        {
            return false;
        }
        self.buffered += bytes;
        self.trim_pixels();
        true
    }

    fn take(&mut self, stage: Stage) -> Option<(FrameJob, Option<SequenceRead>)> {
        let staged = |job: &FrameJob| {
            self.readers > 0 && job.read_limit() > 0 && job.working_bytes() <= self.budget
        };
        if stage == Stage::Read {
            let now = Instant::now();
            let i = self.pending.iter().position(|j| {
                if !staged(j) {
                    return false;
                }
                if self.previous.contains(&j.key()) {
                    return true;
                }
                let slots = self.read_limits.get(&j.file.id).copied().unwrap_or(1);
                // Found out since the last batch that the link is full.
                let slots = j.file.pace.lock().allowed(now, slots);
                self.reading
                    .iter()
                    .filter(|k| k.source == j.file.id)
                    .count()
                    < slots
                    && self.buffered < self.read_budget
            })?;
            let job = self.pending.remove(i)?;
            self.running.insert(job.key());
            self.reading.insert(job.key());
            return Some((job, None));
        }
        // After a budget cut a single visible job must still make progress.
        let fits = |j: &FrameJob| {
            self.decoding.contains(&j.key())
                && (j.working_bytes() <= self.free()
                    || (self.working_bytes == 0 && self.previous.contains(&j.key())))
        };
        let direct = self.pending.iter().position(|j| !staged(j) && fits(j));
        let visible = |j: &FrameJob| self.previous.contains(&j.key());
        let ready = self
            .ready
            .iter()
            .position(|(j, _)| visible(j) && fits(j))
            .or_else(|| {
                if direct.is_some_and(|i| visible(&self.pending[i])) {
                    None
                } else {
                    self.ready.iter().position(|(j, _)| fits(j))
                }
            });
        let (mut job, input) = if let Some(i) = ready {
            let (j, bytes) = self.ready.remove(i)?;
            (j, Some(bytes))
        } else {
            (self.pending.remove(direct?)?, None)
        };
        self.working_bytes += job.working_bytes();
        if job.file.sequence.is_some()
            && job.file.info.format == "exr"
            && let Some(v) = &job.file.info.video
            && let Some(index) = self
                .spare_pixels
                .iter()
                .position(|p| p.capacity() as u64 == u64::from(v.width) * u64::from(v.height) * 8)
        {
            job.pixels = self.spare_pixels.swap_remove(index);
        }
        self.trim_pixels();
        self.running.insert(job.key());
        Some((job, input))
    }

    fn finish(&mut self, key: FrameKey, bytes: u64, result: Result<(), MediaError>) {
        self.working_bytes -= bytes;
        self.running.remove(&key);
        // (Given up says nothing about the file: who waits reads it.)
        if let Err(error) = result
            && !matches!(error, MediaError::Canceled)
            && self.wanted.contains(&key)
        {
            self.failures.insert(key, error);
        }
    }
}

/// Keep the worker and its completion path alive on unwind builds. Release
/// builds abort on panic, so malformed input must still return normal errors.
fn guarded_decode<T>(
    path: &Path,
    decode: impl FnOnce() -> Result<T, MediaError>,
) -> Result<T, MediaError> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(decode))
        .unwrap_or_else(|_| Err(MediaError::decode(path, "frame decoder panicked")))
}

impl DecodeQueue {
    fn submit(
        self: &Arc<Self>,
        library: &Arc<MediaLibrary>,
        jobs: Vec<FrameJob>,
        playback: Option<&SequencePlayback>,
    ) {
        let cache = &library.cache;
        let uploading = jobs.first().map_or(0, |job| job.gpu.uploads().0);
        let room = crate::memory::room_for_pictures(cache.stats().bytes, uploading);
        let others = cache.needs(jobs.iter().map(|j| (j.key(), j.output_bytes())), room);
        let others = jobs.iter().filter(|j| others.contains(&j.key()));
        let others = others.filter_map(|j| Some((j.file.id, j.picture_bytes()?)));
        crate::pictures::needs(others.collect());
        let mut state = self.state.lock();
        state.replace(jobs, &library.cache, playback);
        // Reuse workers across layers. Hardware decoders separately
        // reserve their surfaces when the actual stream format is known.
        let cores = std::thread::available_parallelism().map_or(2, usize::from);
        let limit = state
            .decoding
            .len()
            .min(state.running.len() + state.pending.len())
            .min(cores.clamp(2, MAX_DECODES));
        let reads = state
            .pending
            .iter()
            .filter(|j| j.read_limit() > 0 && j.working_bytes() <= state.budget)
            .count()
            + state.reading.len();
        // A seek can supersede a slow open. Give the visible request
        // a reader without waiting for the old handle to return.
        let stale = state
            .reading
            .iter()
            .filter(|k| !state.wanted.contains(k))
            .count();
        let slots = state
            .read_limits
            .values()
            .sum::<usize>()
            .max(state.previous.len())
            .saturating_add(stale)
            .min(MAX_READERS);
        self.start(library, Stage::Decode, &mut state.workers, limit);
        if state.workers > 0 {
            self.start(library, Stage::Read, &mut state.readers, reads.min(slots));
        }
        self.changed.notify_all();
    }

    fn start(
        self: &Arc<Self>,
        library: &Arc<MediaLibrary>,
        stage: Stage,
        count: &mut usize,
        limit: usize,
    ) {
        while *count < limit {
            let queue = self.clone();
            let library = Arc::downgrade(library);
            if std::thread::Builder::new()
                .name(
                    match stage {
                        Stage::Read => "bae-media-read",
                        Stage::Decode => "bae-media-decode",
                    }
                    .into(),
                )
                .spawn(move || queue.run(library, stage))
                .is_err()
            {
                break;
            }
            *count += 1;
        }
    }

    fn run(&self, library: Weak<MediaLibrary>, stage: Stage) {
        let mut state = self.state.lock();
        loop {
            if let Some((mut job, input)) = state.take(stage) {
                let key = job.key();
                // Compare throughput at the concurrency actually reached,
                // even if many requested frames were cache hits.
                let concurrent = if stage == Stage::Read {
                    state
                        .reading
                        .iter()
                        .filter(|k| k.source == key.source)
                        .count()
                } else {
                    0
                };
                drop(state);
                let path = job.source.path.clone();
                let mut compressed = input.as_ref().map_or(0, SequenceRead::buffered);
                let work = if stage == Stage::Decode {
                    job.working_bytes()
                } else {
                    0
                };
                #[cfg(test)]
                let around_read = self.around_read.lock().clone();
                #[cfg(test)]
                if let Some(call) = around_read.as_ref().filter(|_| stage == Stage::Read) {
                    call(key, false);
                }
                let began = Instant::now();
                let result = guarded_decode(&path, || {
                    let library = library.upgrade().ok_or(MediaError::Canceled)?;
                    match stage {
                        Stage::Read => job
                            .file
                            .sequence
                            .as_ref()
                            .expect("sequence read")
                            .read_member(
                                job.request.index,
                                |bytes| {
                                    if bytes > job.read_limit() || !self.state.lock().reserve(bytes)
                                    {
                                        return false;
                                    }
                                    compressed = bytes;
                                    true
                                },
                                || self.state.lock().wanted.contains(&key),
                            )
                            .map(Some),
                        Stage::Decode => job.decode(&library, input).map(|()| None),
                    }
                });
                #[cfg(test)]
                if let Some(call) = around_read.as_ref().filter(|_| stage == Stage::Read) {
                    call(key, true);
                }
                state = self.state.lock();
                state.reading.remove(&key);
                // One nobody waits for any more took its share of the link too.
                let bytes = match &result {
                    Ok(Some(input)) if input.buffered() > 0 => Some(input.buffered()),
                    Err(MediaError::Canceled) => Some(0),
                    _ => None,
                };
                if let Some(bytes) = bytes.filter(|_| stage == Stage::Read) {
                    let mut pace = job.file.pace.lock();
                    pace.read(Instant::now(), began.elapsed(), bytes, concurrent);
                }
                match result {
                    Ok(Some(input)) if state.wanted.contains(&key) => {
                        state.ready.push_back((job, input))
                    }
                    // Given up, and wanted again before this got here: it was
                    // still running then, so nothing else reads it.
                    Err(MediaError::Canceled)
                        if stage == Stage::Read
                            && state.wanted.contains(&key)
                            && library.strong_count() > 0 =>
                    {
                        state.buffered -= compressed;
                        state.running.remove(&key);
                        state.pending.push_front(job);
                    }
                    other => {
                        state.buffered -= compressed;
                        state.finish(key, work, other.map(drop));
                        if !job.pixels.is_empty() && state.wanted.contains(&key) {
                            state.spare_pixels.push(job.pixels);
                            state.trim_pixels();
                        }
                    }
                }
                self.changed.notify_all();
            } else if self
                .changed
                .wait_for(&mut state, Duration::from_secs(2))
                .timed_out()
                && state.retire_idle()
            {
                match stage {
                    Stage::Read => state.readers -= 1,
                    Stage::Decode => state.workers -= 1,
                }
                return;
            }
        }
    }

    /// Whether the picture drawn last has the movie `id`.
    fn shows(&self, id: u64) -> bool {
        self.state.lock().visible_movies.contains(&id)
    }

    fn wait(&self, key: FrameKey) -> Result<bool, MediaError> {
        let mut waited = false;
        let mut state = self.state.lock();
        while state.workers > 0
            && state.wanted.contains(&key)
            && (state.running.contains(&key) || state.pending.iter().any(|j| j.key() == key))
        {
            waited = true;
            self.changed.wait(&mut state);
        }
        match state.failures.remove(&key) {
            Some(error) => Err(error),
            None => Ok(waited),
        }
    }

    fn remove(&self, id: u64) {
        let mut state = self.state.lock();
        state.visible_movies.remove(&id);
        state.times.retain(|k, _| k.source != id);
        state.pending.retain(|j| j.file.id != id);
        state.wanted.retain(|k| k.source != id);
        state.discard_stale_reads();
        state.failures.retain(|k, _| k.source != id);
        self.changed.notify_all();
    }
}

/// Pictures to have ready before their frame is drawn
/// ([`MediaLibrary::prepare_pictures`]).
#[derive(Default)]
struct Ahead {
    /// What shows at a later time each, the nearest first.
    sets: VecDeque<Vec<(PathBuf, OpenOptions, FrameRequest)>>,
    /// The still pictures of the set before, with their bytes.
    before: Vec<(FrameKey, u64)>,
    running: bool,
    /// Playback went elsewhere so many times ([`MediaLibrary::forget_ahead`]).
    turns: u64,
}

/// Opened footage shared by everyone who draws frames.
pub struct MediaLibrary {
    queue: Arc<DecodeQueue>,
    ahead: Mutex<Ahead>,
    formats: MediaFormats,
    cache: Arc<FrameCache>,
    open_limit: usize,
    sources: Arc<Mutex<Sources>>,
    limits: DecoderLimits,
    /// Budget used by the open movie decoders ([`Session::cost`]).
    load: Arc<AtomicU64>,
    /// Memory for the pictures between playheads ([`Trail`]), and what they
    /// take.
    pictures: Mutex<PictureRoom>,
    kept: Arc<AtomicU64>,
    /// The thread closing idle decoders runs ([`Self::start_janitor`]).
    janitor: AtomicBool,
    /// Held while a file opens (a file asked for by several threads at once
    /// opens once).
    opening: [Mutex<()>; 4],
    /// Serializes admission across all movies; decoding runs outside it.
    admission: Mutex<()>,
    /// The cache's budget under GPU memory pressure.
    scale: Arc<CacheScale>,
    /// Bumped by every invalidation and mixed into new source ids, so frames
    /// and content hashes of a re-opened file never match the old ones (a
    /// sequence frame can change without its first file changing).
    generation: std::sync::atomic::AtomicU64,
    /// Where embedded entries are extracted ([`Self::resolve`]).
    extract_dir: PathBuf,
    extract_lock: Mutex<()>,
    /// Zero of [`Session::used`].
    created: Instant,
    /// When idle decoders were last closed ([`Self::now`]).
    swept: AtomicU64,
    /// Files that failed to open, with why ([`Self::open_error`]).
    failed: Mutex<HashMap<PathBuf, String>>,
}

impl std::fmt::Debug for MediaLibrary {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MediaLibrary")
            .field("formats", &self.formats)
            .field("open", &self.sources.lock().slots.len())
            .field("cache", &self.cache)
            .finish()
    }
}

impl MediaLibrary {
    /// A library opening files with `formats` and caching frames in `cache`.
    pub fn new(formats: MediaFormats, cache: Arc<FrameCache>) -> Self {
        crate::memory::watch();
        let kept = Arc::new(AtomicU64::new(0));
        MediaLibrary {
            queue: Default::default(),
            ahead: Default::default(),
            scale: CacheScale::new(&cache, &kept),
            formats,
            cache,
            open_limit: DEFAULT_OPEN_LIMIT,
            sources: Arc::new(Mutex::new(Sources::default())),
            limits: DecoderLimits::default(),
            load: Arc::new(AtomicU64::new(0)),
            pictures: Mutex::default(),
            kept,
            janitor: AtomicBool::new(false),
            opening: Default::default(),
            admission: Mutex::new(()),
            generation: std::sync::atomic::AtomicU64::new(0),
            extract_dir: std::env::temp_dir().join("bae-media-extract"),
            extract_lock: Mutex::new(()),
            created: Instant::now(),
            swept: AtomicU64::new(0),
            failed: Mutex::new(HashMap::new()),
        }
    }

    /// Why `path` could not be opened or a frame of it decoded the last time
    /// it was tried (a codec the system lacks, a damaged file); `None` once
    /// it opens, or after [`Self::invalidate`].
    pub fn open_error(&self, path: &Path) -> Option<String> {
        self.failed.lock().get(path).cloned()
    }

    fn failed(&self, path: &Path, error: &MediaError) {
        if matches!(error, MediaError::Canceled) {
            return;
        }
        self.failed
            .lock()
            .insert(path.to_owned(), error.to_string());
    }

    /// Extracts embedded media under `dir` (e.g. the project's `cache/`
    /// directory) instead of the system temporary directory.
    pub fn with_extract_dir(mut self, dir: impl Into<PathBuf>) -> Self {
        self.extract_dir = dir.into();
        self
    }

    /// A file path for `location`: the path itself for files; for embedded
    /// entries a copy extracted on first use (system decoders such as
    /// AVFoundation need a file) and reused while the container is unchanged.
    /// For an image sequence, resolve every frame's entry, then open the
    /// first frame's path as a sequence.
    pub fn resolve(&self, location: &MediaLocation) -> Result<PathBuf, MediaError> {
        let (container, offset, len, name) = match location {
            MediaLocation::File(path) => return Ok(path.clone()),
            MediaLocation::Embedded {
                container,
                offset,
                len,
                name,
            } => (container, *offset, *len, name),
        };
        // One directory per container version, entry directories mirrored.
        let dest = safe_join(
            &self
                .extract_dir
                .join(format!("{:016x}", source_id_for(container))),
            name,
        )
        .ok_or_else(|| MediaError::Unsupported(format!("embedded entry name {name:?}")))?;
        let _guard = self.extract_lock.lock();
        if std::fs::metadata(&dest).is_ok_and(|m| m.is_file() && m.len() == len) {
            return Ok(dest);
        }
        extract_range(container, offset, len, &dest)?;
        Ok(dest)
    }

    /// Changes how many files stay open (least recently used are closed).
    pub fn with_open_limit(mut self, limit: usize) -> Self {
        self.open_limit = limit.max(1);
        self
    }

    /// Changes the limits on movie decoders.
    pub fn with_decoder_limits(mut self, limits: DecoderLimits) -> Self {
        self.limits = limits;
        self
    }

    /// Open movie decoders and their total picture samples, including visible movies.
    pub fn decoders(&self) -> (usize, u64) {
        let count = self
            .files()
            .iter()
            .map(|f| f.sessions.lock().iter().filter(|s| s.cost > 0).count())
            .sum();
        (count, self.load.load(Ordering::Relaxed))
    }

    /// The open files, without holding the library's lock afterwards.
    fn files(&self) -> Vec<Arc<OpenFile>> {
        files_of(&self.sources)
    }

    /// Starts the thread that closes idle movie decoders when nobody asks the
    /// library for frames (playback stopped, the app left alone), and gives
    /// GPU memory back when the platform runs short. It ends with the library.
    fn start_janitor(&self) {
        if self.janitor.swap(true, Ordering::Relaxed) {
            return;
        }
        let janitor = Janitor {
            queue: self.queue.clone(),
            sources: Arc::downgrade(&self.sources),
            cache: self.cache.clone(),
            scale: self.scale.clone(),
            load: self.load.clone(),
            limits: self.limits,
            created: self.created,
        };
        let spawned = std::thread::Builder::new()
            .name("bae-media-decoders".into())
            .spawn(move || janitor.run());
        if spawned.is_err() {
            self.janitor.store(false, Ordering::Relaxed);
        }
    }

    /// Only the first playhead of a visible file is essential. A cached
    /// picture can disappear before its next use, so the complete graph
    /// (not just the cache misses) determines which files are visible.
    fn admit(&self, file: &OpenFile, required: bool) -> bool {
        let room = || match BY_MEMORY {
            true => self.has_room(decoder_cost(&file.info)),
            false => !crate::memory::under_pressure(),
        };
        if !required && !room() {
            return false;
        }
        let visible = self.queue.state.lock().visible_movies.clone();
        if required && visible.contains(&file.id) {
            return true;
        }
        let cost = decoder_cost(&file.info);
        loop {
            let files = self.files();
            let reserved: u64 = files
                .iter()
                .filter(|f| visible.contains(&f.id) && !f.sessions.lock().is_empty())
                .map(|f| decoder_cost(&f.info))
                .sum();
            let load = self.load.load(Ordering::Relaxed).saturating_sub(reserved);
            if load + cost <= self.limits.budget || load == 0 {
                return true;
            }
            let idle_ms = if required { 0 } else { EVICT_IDLE_MS };
            if let Some((file, candidate)) =
                least_recently_used(&files, self.now(), idle_ms, &visible)
            {
                // A concurrent request could have acquired it after selection.
                let mut sessions = file.sessions.lock();
                if sessions.len() > 1 || !visible.contains(&file.id) {
                    sessions.retain(|s| !Arc::ptr_eq(s, &candidate) || Arc::strong_count(s) != 2);
                }
            } else if required {
                // Readers finish without taking the admission lock.
                std::thread::sleep(Duration::from_millis(2));
            } else {
                return false;
            }
        }
    }

    /// Whether the machine has memory for another extra decoder of `cost`.
    fn has_room(&self, cost: u64) -> bool {
        let bytes = |count: u64, cost: u64| count * BYTES_PER_DECODER + cost * BYTES_PER_SAMPLE;
        let now = self.now();
        let (mut extra, mut filling) = (bytes(1, cost), bytes(1, cost));
        for file in self.files() {
            let sessions = file.sessions.lock();
            for (i, s) in sessions.iter().enumerate().filter(|(_, s)| s.cost > 0) {
                if i > 0 {
                    extra += bytes(1, s.cost);
                }
                if now.saturating_sub(s.opened) < FILLING_MS {
                    filling += bytes(1, s.cost);
                }
            }
        }
        crate::memory::room_for_decoder(extra, filling)
    }

    /// The frame cache.
    pub fn cache(&self) -> &Arc<FrameCache> {
        &self.cache
    }

    fn file(&self, path: &Path, options: &OpenOptions) -> Result<Arc<OpenFile>, MediaError> {
        let key = SourceKey {
            path: path.to_owned(),
            options: *options,
        };
        let now = self.now();
        self.scale.apply(&self.cache);
        if now.saturating_sub(self.swept.load(Ordering::Relaxed)) >= SWEEP_MS {
            self.swept.store(now, Ordering::Relaxed);
            let visible = self.queue.state.lock().visible_movies.clone();
            drop(sweep(&self.files(), &visible, now, &self.limits));
        }
        let open = || {
            let mut sources = self.sources.lock();
            sources.tick += 1;
            let tick = sources.tick;
            sources.slots.get_mut(&key).map(|slot| {
                slot.last_used = tick;
                slot.file.clone()
            })
        };
        if let Some(file) = open() {
            return Ok(file);
        }
        // One thread opens it; the others wait and take that.
        // Unrelated paths can open concurrently. Equal keys always use the same lock.
        let mut lane = std::collections::hash_map::DefaultHasher::new();
        key.hash(&mut lane);
        let _opening = self.opening[lane.finish() as usize % self.opening.len()].lock();
        if let Some(file) = open() {
            return Ok(file);
        }
        // Open outside the sources lock: probing a movie can take milliseconds.
        let generation = self.generation.load(Ordering::Acquire);
        let (source, sequence) = match self.formats.open_for_library(path, options) {
            Ok(source) => source,
            Err(error) => {
                if self.generation.load(Ordering::Acquire) == generation {
                    self.failed(path, &error);
                }
                return Err(error);
            }
        };
        {
            let mut failed = self.failed.lock();
            if !failed.is_empty() {
                failed.remove(path);
            }
        }
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        source_id_for(path).hash(&mut hasher);
        options.hash(&mut hasher);
        generation.hash(&mut hasher);
        let movie = source.info().kind == MediaKind::Movie;
        let info = source.info().clone();
        let (sessions, unopened) = if movie {
            (Vec::new(), Some(source))
        } else {
            (vec![Session::new(source, now, &self.load)], None)
        };
        let opened = Arc::new(OpenFile {
            id: hasher.finish(),
            info,
            sequence,
            pace: Mutex::default(),
            sessions: Mutex::new(sessions),
            unopened: Mutex::new(unopened),
            variants: Mutex::default(),
            looped: AtomicBool::new(false),
            trail: Mutex::new(Trail::new(&self.kept)),
        });
        self.start_janitor();
        let mut sources = self.sources.lock();
        if self.generation.load(Ordering::Acquire) != generation {
            // A relink or a disk change superseded this open.
            return Ok(opened);
        }
        sources.tick += 1;
        let tick = sources.tick;
        // Another thread may have opened it meanwhile; keep the first.
        let slot = sources.slots.entry(key).or_insert(Slot {
            file: opened,
            last_used: tick,
        });
        slot.last_used = tick;
        let file = slot.file.clone();
        while sources.slots.len() > self.open_limit {
            let Some(oldest) = sources
                .slots
                .iter()
                .min_by_key(|(_, slot)| slot.last_used)
                .map(|(key, _)| key.clone())
            else {
                break;
            };
            sources.slots.remove(&oldest);
        }
        Ok(file)
    }

    /// Milliseconds since the library was created.
    fn now(&self) -> u64 {
        self.created.elapsed().as_millis() as u64
    }

    /// The decoder to read frame `index` of `file` with, and the frame it was
    /// last asked for: the decoder whose last frame is at or shortly before
    /// `index` (it reads on instead of seeking), else one that has not read
    /// yet, else (see [`Pick`]) for a movie with fewer than [`MAX_SESSIONS`]
    /// a new one if the decoder budget has room, else the least recently
    /// used (it seeks). A movie whose decoders all closed gets a new one.
    /// `None` only for [`Pick::Continuing`].
    fn session(
        &self,
        file: &OpenFile,
        path: &Path,
        options: &OpenOptions,
        index: i64,
        pick: Pick,
    ) -> Result<Option<(Arc<Session>, i64)>, MediaError> {
        let now = self.now();
        let movie = file.info.kind == MediaKind::Movie;
        let window = continue_window(&file.info);
        let take = |s: &Arc<Session>| {
            s.used.store(now, Ordering::Relaxed);
            (s.clone(), s.asked.swap(index, Ordering::Relaxed))
        };
        // The decoder to use, or for a new one the decoder to share if the
        // budget has no room.
        enum Found {
            Use((Arc<Session>, i64)),
            Nothing,
            Open(Option<Arc<Session>>),
        }
        let select = |close: bool| {
            // Before the sessions: nothing takes the queue's lock with them.
            let visible = close && self.queue.shows(file.id);
            let mut sessions = file.sessions.lock();
            let closed = if close {
                close_idle(&mut sessions, movie, visible, now, &self.limits)
            } else {
                Vec::new()
            };
            // Rank: frames to read on (0 = the same frame); a decoder that has
            // not read yet comes after every continuing one.
            let continuing = sessions
                .iter()
                .filter_map(|s| match s.asked.load(Ordering::Relaxed) {
                    NOT_ASKED => Some((window + 1, s)),
                    asked => {
                        let step = file.step(asked, index);
                        (0..=window).contains(&step).then_some((step, s))
                    }
                })
                .min_by_key(|(rank, _)| *rank);
            let oldest = sessions
                .iter()
                .min_by_key(|s| s.used.load(Ordering::Relaxed))
                .cloned();
            let found = match (continuing, oldest) {
                (Some((_, s)), _) => Found::Use(take(s)),
                _ if pick == Pick::Continuing => Found::Nothing,
                // A forward jump on a single idle MF playhead can seek on
                // its warm decoder. Keep distinct readers for concurrent
                // work and for a second playhead returning to earlier time.
                #[cfg(windows)]
                (None, Some(s))
                    if file.info.format == "mediafoundation"
                        && sessions.len() == 1
                        && index > s.asked.load(Ordering::Relaxed)
                        && s.decoded.load(Ordering::Relaxed) == s.asked.load(Ordering::Relaxed)
                        && !s.busy()
                        && !s.prefetching.load(Ordering::Relaxed) =>
                {
                    Found::Use(take(&s))
                }
                (None, Some(s))
                    if pick == Pick::Any
                        || !movie
                        || sessions.len() >= MAX_SESSIONS
                        || now.saturating_sub(s.used.load(Ordering::Relaxed)) >= REUSE_IDLE_MS =>
                {
                    Found::Use(take(&s))
                }
                (None, oldest) => Found::Open(oldest),
            };
            (found, closed)
        };
        let (found, closed) = select(true);
        drop(closed);
        if let Found::Use(taken) = found {
            return Ok(Some(taken));
        }
        if let Found::Nothing = found {
            return Ok(None);
        }
        // One request at a time opens a decoder of this file; the one before
        // may just have opened the decoder this one continues in.
        drop(found);
        let _admission = self.admission.lock();
        let shared = match select(false).0 {
            Found::Use(taken) => return Ok(Some(taken)),
            Found::Nothing => return Ok(None),
            Found::Open(shared) => shared,
        };
        if !self.admit(file, shared.is_none()) {
            return Ok(shared.as_ref().map(take));
        }
        let decoder = match file.unopened.lock().take() {
            Some(source) => source,
            None => self.formats.open_for_library(path, options)?.0,
        };
        let session = Session::new(decoder, self.now(), &self.load);
        session.asked.store(index, Ordering::Relaxed);
        file.sessions.lock().push(session.clone());
        Ok(Some((session, NOT_ASKED)))
    }

    /// Source identity and timing for a synchronous render.
    pub fn source_info(
        &self,
        path: &Path,
        options: &OpenOptions,
    ) -> Result<SourceInfo, MediaError> {
        let file = self.file(path, options)?;
        Ok(SourceInfo {
            id: file.id,
            info: file.info.clone(),
        })
    }

    /// Preview graph construction uses only already-open files. Missing
    /// descriptors start bounded background opens. A later graph visit picks
    /// up the result, so a seek never queues the rest of an obsolete scene.
    pub fn preview_info(
        self: &Arc<Self>,
        path: &Path,
        options: &OpenOptions,
    ) -> Result<Option<SourceInfo>, String> {
        let key = SourceKey {
            path: path.to_owned(),
            options: *options,
        };
        {
            let mut sources = self.sources.lock();
            if let Some(slot) = sources.slots.get(&key) {
                return Ok(Some(SourceInfo {
                    id: slot.file.id,
                    info: slot.file.info.clone(),
                }));
            }
            if let Some(why) = self.open_error(path) {
                return Err(why);
            }
            if sources.pending.len() >= self.opening.len() || !sources.pending.insert(key.clone()) {
                return Ok(None);
            }
        }
        let library = self.clone();
        let job = key.clone();
        if let Err(e) = std::thread::Builder::new()
            .name("bae-media-open".into())
            .spawn(move || {
                let _ = library.file(&job.path, &job.options);
                library.sources.lock().pending.remove(&job);
                bae_gpu::warm_up::request_redraw();
            })
        {
            self.sources.lock().pending.remove(&key);
            return Err(e.to_string());
        }
        Ok(None)
    }

    /// Metadata of a file (opening it if needed).
    pub fn info(&self, path: &Path, options: &OpenOptions) -> Result<MediaInfo, MediaError> {
        Ok(self.file(path, options)?.info.clone())
    }

    /// The frame index shown at footage time `time`, held at the first / last
    /// frame outside the footage (AE holds the end frames when time remapping
    /// runs past them; the layer's in / out points limit normal playback).
    pub fn frame_index(
        &self,
        path: &Path,
        options: &OpenOptions,
        time: Time,
    ) -> Result<i64, MediaError> {
        let file = self.file(path, options)?;
        Ok(clamp_index(&file.info, frame_at(&file.info, time)))
    }

    /// A content hash for render caches: equal hashes mean identical pixels
    /// (same file version, options, delivery and frame).
    pub fn content_hash(
        &self,
        path: &Path,
        options: &OpenOptions,
        request: &FrameRequest,
        time: Time,
    ) -> Result<u64, MediaError> {
        let file = self.file(path, options)?;
        Ok(frame_hash(file.id, &file.info, request, time))
    }

    /// Ask idle decoders before picking a playhead to move or opening one.
    /// Drop the session list lock before submitting a conversion.
    #[cfg(windows)]
    fn preroll_frame(
        &self,
        file: &OpenFile,
        key: FrameKey,
        request: &FrameRequest,
        gpu: &MediaGpu,
    ) -> Option<GpuFrame> {
        if file.info.kind == MediaKind::Movie {
            let sessions = file.sessions.lock().clone();
            for session in sessions {
                if let Some(mut decoder) = session.decoder.try_lock()
                    && let Some(frame) = decoder.preroll_frame(request, gpu)
                {
                    session.used.store(self.now(), Ordering::Relaxed);
                    self.cache.insert(key, frame.clone(), true);
                    return Some(frame);
                }
            }
        }
        None
    }

    /// What `read` gets from the decoders everybody shares. They give a frame
    /// up ([`MediaError::Canceled`]) when somebody else needs them or the file
    /// is opened anew, which says nothing about the file: then it is read
    /// again, and at last `alone`, from a decoder nobody else has.
    fn whoever_interrupts<T>(
        &self,
        path: &Path,
        options: &OpenOptions,
        mut read: impl FnMut() -> Result<T, MediaError>,
        alone: impl FnOnce(&mut dyn MediaSource) -> Result<T, MediaError>,
    ) -> Result<T, MediaError> {
        for _ in 0..SHARED_TRIES {
            match read() {
                Err(MediaError::Canceled) => {
                    tracing::debug!("{}: interrupted, read again", path.display());
                }
                result => return result,
            }
        }
        let (mut source, _) = self.formats.open_for_library(path, options)?;
        alone(source.as_mut())
    }

    /// The GPU frame shown at footage time `time` (see [`Self::frame_index`]),
    /// from the cache or decoded. `request.index` is ignored.
    pub fn frame_at(
        &self,
        path: &Path,
        options: &OpenOptions,
        request: &FrameRequest,
        time: Time,
        gpu: &MediaGpu,
    ) -> Result<GpuFrame, MediaError> {
        self.whoever_interrupts(
            path,
            options,
            || self.shared_frame_at(path, options, request, time, gpu),
            |source| shown_at(source, request, time, gpu),
        )
    }

    fn shared_frame_at(
        &self,
        path: &Path,
        options: &OpenOptions,
        request: &FrameRequest,
        time: Time,
        gpu: &MediaGpu,
    ) -> Result<GpuFrame, MediaError> {
        let file = self.file(path, options)?;
        let index = clamp_index(&file.info, frame_at(&file.info, time));
        let request = FrameRequest { index, ..*request };
        file.observe(request);
        let key = FrameKey::new(file.id, &request);
        if let Some(frame) = self.cache.get(&key) {
            return Ok(frame);
        }
        #[cfg(windows)]
        if let Some(frame) = self.preroll_frame(&file, key, &request, gpu) {
            return Ok(frame);
        }
        let (session, _) = self
            .session(&file, path, options, index, Pick::Open)?
            .expect("opens a decoder");
        decode(&session, &file, &self.cache, key, &request, gpu)
            .inspect_err(|e| self.failed(path, e))
    }

    /// A layer shows frame `index` of `file`: its picture, if it is kept, and
    /// whether this playhead needs no decoder where there are any.
    fn show(&self, file: &OpenFile, index: i64) -> (bool, Option<Arc<dyn Picture>>) {
        let now = self.now();
        let kept = self.kept.load(Ordering::Relaxed);
        let given = self.scale.most_given();
        let allowed = self.pictures.lock().allowed(now, kept, given);
        let mut trail = file.trail.lock();
        let others = kept.saturating_sub(trail.bytes());
        let size = trail.size().unwrap_or_else(|| file.picture_bytes());
        let room = allowed.saturating_sub(others) / size;
        let (served, dropped) = trail.show(index, now, room as i64, |a, b| file.step(a, b));
        let picture = trail.get(index);
        drop(trail);
        drop(dropped);
        (served, picture)
    }

    /// Submit all visible sources of the same render before drawing the
    /// first one. Only frames actually used by the graph may start a movie
    /// decoder. Image sequences can also read ahead in either direction.
    /// Playback supplies the next times in render order, or an empty
    /// schedule while scrubbing. Other callers have no preview clock.
    pub fn prepare_frame(
        self: &Arc<Self>,
        gpu: &Arc<MediaGpu>,
        requests: impl IntoIterator<Item = (PathBuf, OpenOptions, FrameRequest, Time)>,
        playback: Option<&SequencePlayback>,
    ) {
        let jobs = {
            let sources = self.sources.lock();
            requests
                .into_iter()
                .filter_map(|(path, options, mut request, time)| {
                    let source = SourceKey { path, options };
                    let file = sources.slots.get(&source)?.file.clone();
                    request.index = clamp_index(&file.info, frame_at(&file.info, time));
                    file.observe(request);
                    Some(FrameJob {
                        file,
                        source,
                        source_time: time,
                        request,
                        gpu: gpu.clone(),
                        pixels: Vec::new(),
                    })
                })
                .collect()
        };
        self.queue.submit(self, jobs, playback);
    }

    /// `pictures` show within a second of playback: opens their files and decodes the
    /// still ones, in the background, so that the frame a shot of many begins with does
    /// not wait for them. Those of the last two calls stay until they are shown.
    pub fn prepare_pictures(
        self: &Arc<Self>,
        gpu: &Arc<MediaGpu>,
        pictures: Vec<(PathBuf, OpenOptions, FrameRequest)>,
    ) {
        let mut ahead = self.ahead.lock();
        ahead.sets.push_back(pictures);
        if ahead.sets.len() > 2 {
            ahead.sets.pop_front();
        }
        if ahead.running {
            return;
        }
        let (library, gpu) = (Arc::downgrade(self), gpu.clone());
        let spawned = std::thread::Builder::new()
            .name("bae-pictures-ahead".into())
            .spawn(move || {
                while let Some(library) = library.upgrade() {
                    let (set, turns) = {
                        let mut ahead = library.ahead.lock();
                        let set = ahead.sets.pop_front();
                        ahead.running = set.is_some();
                        (set, ahead.turns)
                    };
                    let Some(set) = set else {
                        return;
                    };
                    library.have_ready(&gpu, set, turns);
                }
            });
        ahead.running = spawned.is_ok();
    }

    /// Playback stopped or jumped: what it was about to show gives its room back at once.
    pub fn forget_ahead(&self) {
        let mut ahead = self.ahead.lock();
        ahead.turns += 1;
        if !ahead.sets.is_empty() || !ahead.before.is_empty() {
            ahead.sets.clear();
            ahead.before.clear();
            self.cache.forget_ahead();
        }
    }

    fn have_ready(
        &self,
        gpu: &MediaGpu,
        set: Vec<(PathBuf, OpenOptions, FrameRequest)>,
        turns: u64,
    ) {
        // (An error comes again with the frame itself.)
        let pictures: Vec<_> = (set.into_iter())
            .filter_map(|(path, options, request)| {
                let file = self.file(&path, &options).ok()?;
                let still = file.info.kind == MediaKind::Still;
                let request = FrameRequest {
                    index: 0,
                    ..request
                };
                let key = FrameKey::new(file.id, &request);
                still.then_some((path, options, request, file, key))
            })
            .collect();
        let sizes: Vec<_> = (pictures.iter())
            .map(|(.., request, file, key)| (*key, file.frame_bytes(request)))
            .collect();
        let room = crate::memory::room_for_pictures(self.cache.stats().bytes, gpu.uploads().0);
        let others = {
            let mut ahead = self.ahead.lock();
            if ahead.turns != turns {
                return;
            }
            let before = std::mem::replace(&mut ahead.before, sizes.clone());
            (self.cache).needs_ahead(before.into_iter().chain(sizes), room)
        };
        let next = std::sync::atomic::AtomicUsize::new(0);
        let decode = || {
            while let Some((path, options, request, file, key)) =
                pictures.get(next.fetch_add(1, Ordering::Relaxed))
            {
                if self.ahead.lock().turns != turns {
                    return;
                }
                if others.contains(key) || self.cache.contains(key) {
                    continue;
                }
                if let Ok(Some((session, _))) = self.session(file, path, options, 0, Pick::Any) {
                    let _ = decode(&session, file, &self.cache, *key, request, gpu);
                }
            }
        };
        // The frames that play meanwhile need the processor, too.
        let cores = std::thread::available_parallelism().map_or(1, usize::from);
        std::thread::scope(|s| {
            for _ in 1..(cores / 4).clamp(1, 4) {
                s.spawn(decode);
            }
            decode();
        });
    }

    /// [`Self::frame_at`] for playback: when the frames are asked for in
    /// order (each a little after the last), a background job decodes the
    /// next ones into the cache meanwhile (continuous decoding, no seeks),
    /// so playback finds them ready instead of waiting for the decoder.
    /// Every playhead of a movie gets its own decoder and job.
    pub fn frame_at_ahead(
        &self,
        path: &Path,
        options: &OpenOptions,
        request: &FrameRequest,
        time: Time,
        gpu: &Arc<MediaGpu>,
    ) -> Result<GpuFrame, MediaError> {
        self.whoever_interrupts(
            path,
            options,
            || self.shared_frame_at_ahead(path, options, request, time, false, gpu),
            |source| shown_at(source, request, time, gpu),
        )
    }

    /// [`Self::frame_at_ahead`] of a frame that plays, which one frame alone
    /// does not show: the next ones are decoded from the first one on.
    pub fn frame_playing(
        &self,
        path: &Path,
        options: &OpenOptions,
        request: &FrameRequest,
        time: Time,
        gpu: &Arc<MediaGpu>,
    ) -> Result<GpuFrame, MediaError> {
        self.whoever_interrupts(
            path,
            options,
            || self.shared_frame_at_ahead(path, options, request, time, true, gpu),
            |source| shown_at(source, request, time, gpu),
        )
    }

    fn shared_frame_at_ahead(
        &self,
        path: &Path,
        options: &OpenOptions,
        request: &FrameRequest,
        time: Time,
        plays: bool,
        gpu: &Arc<MediaGpu>,
    ) -> Result<GpuFrame, MediaError> {
        let file = self.file(path, options)?;
        let index = clamp_index(&file.info, frame_at(&file.info, time));
        let request = FrameRequest { index, ..*request };
        file.observe(request);
        let key = FrameKey::new(file.id, &request);
        let started = Instant::now();
        if !self.cache.contains(&key)
            && self.queue.wait(key).inspect_err(|e| self.failed(path, e))?
        {
            crate::timing::waited(started.elapsed());
        }
        self.decode_playback(path, options, file, request, plays, gpu)
    }

    fn decode_playback(
        &self,
        path: &Path,
        options: &OpenOptions,
        file: Arc<OpenFile>,
        request: FrameRequest,
        plays: bool,
        gpu: &Arc<MediaGpu>,
    ) -> Result<GpuFrame, MediaError> {
        let index = request.index;
        let key = FrameKey::new(file.id, &request);
        let mut cached = self.cache.get(&key);
        if file.info.kind == MediaKind::Movie {
            let (served, picture) = self.show(&file, index);
            if let Some(picture) = picture {
                if cached.is_none() {
                    let frame = picture.frame(&request, gpu)?;
                    self.cache.insert(key, frame.clone(), true);
                    cached = Some(frame);
                }
                if served {
                    return Ok(cached.expect("just made"));
                }
            }
        }
        #[cfg(windows)]
        if cached.is_none()
            && let Some(frame) = self.preroll_frame(&file, key, &request, gpu)
        {
            return Ok(frame);
        }
        // A cached frame no decoder continues to (another playhead's) needs
        // no decoder of its own.
        let pick = if cached.is_some() {
            Pick::Continuing
        } else {
            Pick::Open
        };
        let Some((session, asked)) = self.session(&file, path, options, index, pick)? else {
            return Ok(cached.expect("cached"));
        };
        let frame = match cached {
            Some(frame) => frame,
            None => {
                let started = Instant::now();
                let frame = decode(&session, &file, &self.cache, key, &request, gpu)
                    .inspect_err(|e| self.failed(path, e))?;
                crate::timing::waited(started.elapsed());
                frame
            }
        };
        // Forward playback, also when it skips frames to keep up with the
        // clock (the decoder reads on through those).
        let forward =
            asked != NOT_ASKED && (1..=READ_AHEAD_SKIP).contains(&file.step(asked, index));
        if forward || plays {
            self.read_on(session, file, request, gpu);
        }
        Ok(frame)
    }

    /// Decodes the frames after `request` in the background, one job for each
    /// decoder.
    fn read_on(
        &self,
        session: Arc<Session>,
        file: Arc<OpenFile>,
        request: FrameRequest,
        gpu: &Arc<MediaGpu>,
    ) {
        if file.info.kind == MediaKind::Movie
            && !session.reading_ahead.swap(true, Ordering::Relaxed)
        {
            let video = file.info.video.as_ref();
            // Working-format bytes of a delivered (possibly downscaled) frame.
            let d = u32::from(request.downscale.max(1));
            let bytes = video.map_or(1, |v| {
                u64::from(v.width.div_ceil(d)) * u64::from(v.height.div_ceil(d)) * 8
            });
            // The playheads' jobs share part of the cache.
            // Weight by the global decoder quota, including other movies.
            let stats = self.cache.stats();
            let share =
                (stats.budget / READ_AHEAD_SHARE).min(stats.budget.saturating_sub(stats.needed));
            let allowance = share.saturating_mul(session.cost)
                / self.load.load(Ordering::Relaxed).max(session.cost).max(1);
            let index = request.index;
            let count = if file.keeps_any() && file.keeps(index + 1) {
                READ_AHEAD_FRAMES as i64
            } else {
                (allowance / bytes).min(READ_AHEAD_FRAMES) as i64
            };
            if count == 0 {
                session.reading_ahead.store(false, Ordering::Relaxed);
                return;
            }
            let (job, cache, gpu) = (session.clone(), self.cache.clone(), gpu.clone());
            let spawned = std::thread::Builder::new()
                .name("bae-media-read-ahead".into())
                .spawn(move || read_ahead(&job, &cache, &gpu, &file, request, index, count));
            if spawned.is_err() {
                session.reading_ahead.store(false, Ordering::Relaxed);
            }
        }
    }

    /// `path` is footage that loops: from here on, reading ahead goes on with
    /// its first frames after the last one, on the same decoder. (It only makes
    /// a frame ready sooner: another layer may show the file once.) Nothing
    /// happens for a file that is not open.
    pub fn looped(&self, path: &Path, options: &OpenOptions) {
        let key = SourceKey {
            path: path.to_owned(),
            options: *options,
        };
        if let Some(slot) = self.sources.lock().slots.get(&key) {
            slot.file.looped.store(true, Ordering::Relaxed);
        }
    }

    /// Starts decoding the frame [`Self::frame_at_ahead`] will be asked for
    /// (on the decoder of its playhead, in the background), so the frames of
    /// several layers decode in parallel instead of one after another when
    /// the renderer asks for them. Nothing happens for a cached frame.
    pub fn prefetch(
        self: &Arc<Self>,
        path: &Path,
        options: &OpenOptions,
        request: &FrameRequest,
        time: Time,
        gpu: &Arc<MediaGpu>,
    ) {
        let key = SourceKey {
            path: path.to_owned(),
            options: *options,
        };
        let Some(file) = self.sources.lock().slots.get(&key).map(|s| s.file.clone()) else {
            return;
        };
        if file.info.kind != MediaKind::Movie {
            return;
        }
        let index = clamp_index(&file.info, frame_at(&file.info, time));
        let request = FrameRequest { index, ..*request };
        file.observe(request);
        let key = FrameKey::new(file.id, &request);
        if file.has(&key, &self.cache) {
            return;
        }
        // A speculative graph visit may already be obsolete by the time it
        // runs. Only overlap the next physical read of an existing decoder.
        // Opening, evicting and seeking require an actual render request.
        let session = file.sessions.lock().iter().find_map(|s| {
            (file.follows(s.decoded.load(Ordering::Relaxed), index)
                && !s.prefetching.swap(true, Ordering::Relaxed))
            .then(|| s.clone())
        });
        let Some(session) = session else { return };
        let (cache, gpu, job) = (self.cache.clone(), gpu.clone(), session.clone());
        let spawned = std::thread::Builder::new()
            .name("bae-media-prefetch".into())
            .spawn(move || {
                try_next(&job, &file, &cache, key, &request, &gpu);
                job.prefetching.store(false, Ordering::Relaxed);
            });
        if spawned.is_err() {
            session.prefetching.store(false, Ordering::Relaxed);
        }
    }

    /// Whether [`Self::frame_at_ahead`] finds the frame decoded: the caller
    /// waits neither for a decoder nor for the file.
    pub fn is_decoded(
        &self,
        path: &Path,
        options: &OpenOptions,
        request: &FrameRequest,
        time: Time,
    ) -> bool {
        let key = SourceKey {
            path: path.to_owned(),
            options: *options,
        };
        let Some(file) = self.sources.lock().slots.get(&key).map(|s| s.file.clone()) else {
            return false;
        };
        let index = clamp_index(&file.info, frame_at(&file.info, time));
        let request = FrameRequest { index, ..*request };
        self.cache.contains(&FrameKey::new(file.id, &request))
    }

    /// Where the picture `source` has anything ([`CpuFrame::ink`]; `None`: nobody looked),
    /// and its size. `None`: it was not decoded yet.
    pub fn picture_ink(
        &self,
        source: &SourceInfo,
        request: &FrameRequest,
    ) -> Option<(Option<[u32; 4]>, [u32; 2])> {
        self.cache.ink(&FrameKey::new(source.id, request))
    }

    /// Bytes of a frame that is decoded only to be drawn with: the cache neither has it
    /// nor will keep it ([`FrameCache::needs`]).
    pub fn loose_bytes(
        &self,
        path: &Path,
        options: &OpenOptions,
        request: &FrameRequest,
        time: Time,
    ) -> u64 {
        let key = SourceKey {
            path: path.to_owned(),
            options: *options,
        };
        let Some(file) = self.sources.lock().slots.get(&key).map(|s| s.file.clone()) else {
            return 0;
        };
        let index = clamp_index(&file.info, frame_at(&file.info, time));
        let request = FrameRequest { index, ..*request };
        let bytes = file.frame_bytes(&request);
        let key = FrameKey::new(file.id, &request);
        if self.cache.takes(&key, bytes) || self.cache.contains(&key) {
            return 0;
        }
        bytes
    }

    /// Look up the already decoded channel metadata for exactly this source frame.
    pub fn cached_channels(
        &self,
        path: &Path,
        options: &OpenOptions,
        request: &FrameRequest,
        time: Time,
    ) -> Option<Arc<bae_gpu::channels::ChannelInfo>> {
        let key = SourceKey {
            path: path.to_owned(),
            options: *options,
        };
        let file = self.sources.lock().slots.get(&key)?.file.clone();
        let index = clamp_index(&file.info, frame_at(&file.info, time));
        let frame = self
            .cache
            .get(&FrameKey::new(file.id, &FrameRequest { index, ..*request }))?;
        Some(frame.channels?.info.clone())
    }

    /// Frame `request.index` decoded to the CPU (thumbnails, packaging, Agent
    /// previews without a GPU). Not cached.
    pub fn frame_cpu(
        &self,
        path: &Path,
        options: &OpenOptions,
        request: &FrameRequest,
    ) -> Result<CpuFrame, MediaError> {
        self.whoever_interrupts(
            path,
            options,
            || self.shared_frame_cpu(path, options, request),
            |source| source.decode_cpu(request),
        )
    }

    fn shared_frame_cpu(
        &self,
        path: &Path,
        options: &OpenOptions,
        request: &FrameRequest,
    ) -> Result<CpuFrame, MediaError> {
        let file = self.file(path, options)?;
        let (session, _) = self
            .session(&file, path, options, request.index, Pick::Any)?
            .expect("a file has a decoder");
        let result = session.decoder.lock().decode_cpu(request);
        session.decoded.store(
            if result.is_ok() {
                request.index
            } else {
                NOT_ASKED
            },
            Ordering::Relaxed,
        );
        result
    }

    /// Decoders open for `path` (one per playhead of a movie).
    pub fn decoder_count(&self, path: &Path, options: &OpenOptions) -> usize {
        let key = SourceKey {
            path: path.to_owned(),
            options: *options,
        };
        let file = self.sources.lock().slots.get(&key).map(|s| s.file.clone());
        file.map_or(0, |f| f.sessions.lock().len())
    }

    /// Forgets a file (it changed on disk or was relinked): closes every
    /// source using it — including image sequences it is a frame of — and drops
    /// their cached frames. The next request reopens them with new content
    /// hashes.
    pub fn invalidate(&self, path: &Path) {
        self.failed.lock().remove(path);
        self.generation
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let removed: Vec<Slot> = {
            let mut sources = self.sources.lock();
            let keys: Vec<SourceKey> = sources
                .slots
                .keys()
                .filter(|key| key.path == path || same_sequence(key, path))
                .cloned()
                .collect();
            keys.iter()
                .filter_map(|key| sources.slots.remove(key))
                .collect()
        };
        for slot in removed {
            self.queue.remove(slot.file.id);
            for session in slot.file.sessions.lock().iter() {
                if let Some(flag) = &session.interrupt {
                    flag.store(true, Ordering::Relaxed);
                }
            }
            self.cache.remove_source(slot.file.id);
            crate::pictures::remove(slot.file.id);
        }
    }

    /// Number of open files.
    pub fn open_count(&self) -> usize {
        self.sources.lock().slots.len()
    }
}

/// `base` joined with the `/`-separated `name`, refusing anything that could
/// leave `base` (`..`, absolute or drive-prefixed segments): package contents
/// are untrusted.
fn safe_join(base: &Path, name: &str) -> Option<PathBuf> {
    let mut out = base.to_owned();
    let mut any = false;
    for segment in name.split(['/', '\\']) {
        match segment {
            "" | "." => {}
            ".." => return None,
            s if s.contains(':') => return None,
            s => {
                out.push(s);
                any = true;
            }
        }
    }
    any.then_some(out)
}

/// Copies `len` bytes at `offset` of `container` to `dest` (atomically, via a
/// temporary file in the same directory).
fn extract_range(container: &Path, offset: u64, len: u64, dest: &Path) -> Result<(), MediaError> {
    use std::io::{Read, Seek, SeekFrom};

    let dir = dest.parent().expect("joined paths have a parent");
    std::fs::create_dir_all(dir).map_err(|e| MediaError::io(dir, e))?;
    let mut input = std::fs::File::open(container).map_err(|e| MediaError::io(container, e))?;
    let total = input
        .metadata()
        .map_err(|e| MediaError::io(container, e))?
        .len();
    if offset.checked_add(len).is_none_or(|end| end > total) {
        return Err(MediaError::decode(
            container,
            "embedded entry outside the container",
        ));
    }
    input
        .seek(SeekFrom::Start(offset))
        .map_err(|e| MediaError::io(container, e))?;
    let tmp = dir.join(format!(
        ".{}.part-{}",
        dest.file_name()
            .map(|n| n.to_string_lossy())
            .unwrap_or_default(),
        std::process::id()
    ));
    let mut output = std::fs::File::create(&tmp).map_err(|e| MediaError::io(&tmp, e))?;
    let copied =
        std::io::copy(&mut input.take(len), &mut output).map_err(|e| MediaError::io(&tmp, e))?;
    drop(output);
    if copied != len {
        let _ = std::fs::remove_file(&tmp);
        return Err(MediaError::decode(container, "embedded entry is truncated"));
    }
    std::fs::rename(&tmp, dest).map_err(|e| MediaError::io(dest, e))
}

/// Whether `path` is a frame of the sequence opened under `key`.
fn same_sequence(key: &SourceKey, path: &Path) -> bool {
    use crate::sequence::parse_numbered_name;
    if key.options.sequence == crate::source::SequenceMode::Alphabetical {
        return key.path.parent() == path.parent()
            && key
                .path
                .extension()
                .zip(path.extension())
                .is_some_and(|(a, b)| a.eq_ignore_ascii_case(b));
    }
    if key.options.sequence != crate::source::SequenceMode::Sequence
        || key.path.parent() != path.parent()
    {
        return false;
    }
    let name = |p: &Path| {
        p.file_name()
            .and_then(|n| n.to_str())
            .and_then(parse_numbered_name)
    };
    match (name(&key.path), name(path)) {
        (Some(a), Some(b)) => a.prefix == b.prefix && a.suffix.eq_ignore_ascii_case(&b.suffix),
        _ => false,
    }
}

/// The frame `source` shows at `time`.
fn shown_at(
    source: &mut dyn MediaSource,
    request: &FrameRequest,
    time: Time,
    gpu: &MediaGpu,
) -> Result<GpuFrame, MediaError> {
    let index = clamp_index(source.info(), frame_at(source.info(), time));
    source.decode_gpu(&FrameRequest { index, ..*request }, gpu)
}

fn clamp_index(info: &MediaInfo, index: i64) -> i64 {
    match info.video.as_ref().and_then(|v| v.frame_count) {
        Some(count) if count > 0 => index.clamp(0, count as i64 - 1),
        _ => index.max(0),
    }
}

/// How often [`MediaLibrary`] closes idle decoders of every file.
const SWEEP_MS: u64 = 1000;

/// Takes out the decoders of a movie nobody used for a while: extra ones
/// after [`DecoderLimits::extra_idle`], the most recently used one after
/// [`DecoderLimits::idle`]. Decoders at work stay. Drop the returned ones
/// outside the lock (closing a decoder takes time).
fn close_idle(
    sessions: &mut Vec<Arc<Session>>,
    movie: bool,
    visible: bool,
    now: u64,
    limits: &DecoderLimits,
) -> Vec<Arc<Session>> {
    if !movie || sessions.is_empty() {
        return Vec::new();
    }
    let newest = sessions
        .iter()
        .map(|s| s.used.load(Ordering::Relaxed))
        .max()
        .unwrap_or(now);
    let (extra, last) = (
        limits.extra_idle.as_millis() as u64,
        limits.idle.as_millis() as u64,
    );
    let mut closed = Vec::new();
    sessions.retain(|s| {
        let used = s.used.load(Ordering::Relaxed);
        let mut limit = if used == newest { last } else { extra };
        // Component decoders keep GPU surfaces as well as an asynchronous
        // frame queue. Release them soon after playback goes idle, but for
        // the movies on screen: ten 4K ones took 1.3 s to open again when
        // the user pressed Space.
        if s.interrupt.is_some() && !(visible && used == newest) {
            limit = limit.min(2_000);
        }
        let keep = now.saturating_sub(used) < limit || s.busy();
        if !keep {
            closed.push(s.clone());
        }
        keep
    });
    closed
}

/// The open files of `sources` (its lock is not held afterwards).
fn files_of(sources: &Mutex<Sources>) -> Vec<Arc<OpenFile>> {
    sources
        .lock()
        .slots
        .values()
        .map(|slot| slot.file.clone())
        .collect()
}

/// [`close_idle`] on every file.
fn sweep(
    files: &[Arc<OpenFile>],
    visible: &HashSet<u64>,
    now: u64,
    limits: &DecoderLimits,
) -> Vec<Arc<Session>> {
    files
        .iter()
        .flat_map(|f| {
            let movie = f.info.kind == MediaKind::Movie;
            let visible = visible.contains(&f.id);
            let mut limits = *limits;
            // Its playheads need them no more: the pictures get the memory.
            if f.keeps_any() {
                limits.extra_idle = limits.extra_idle.min(Duration::from_millis(EVICT_IDLE_MS));
            }
            close_idle(&mut f.sessions.lock(), movie, visible, now, &limits)
        })
        .collect()
}

/// The least recently used movie decoder of `files` that is not at work and
/// was unused for at least `idle_ms`; with [`BY_MEMORY`], those of movies not
/// on screen first.
fn least_recently_used(
    files: &[Arc<OpenFile>],
    now: u64,
    idle_ms: u64,
    visible: &HashSet<u64>,
) -> Option<(Arc<OpenFile>, Arc<Session>)> {
    files
        .iter()
        .filter_map(|f| {
            let sessions = f.sessions.lock();
            if sessions.len() == 1 && visible.contains(&f.id) {
                return None;
            }
            sessions
                .iter()
                .filter(|s| {
                    s.cost > 0
                        && Arc::strong_count(s) == 1
                        && !s.busy()
                        && now.saturating_sub(s.used.load(Ordering::Relaxed)) >= idle_ms
                })
                .min_by_key(|s| s.used.load(Ordering::Relaxed))
                .map(|s| {
                    let shown = BY_MEMORY && visible.contains(&f.id);
                    let order = (shown, s.used.load(Ordering::Relaxed));
                    (order, f.clone(), s.clone())
                })
        })
        .min_by_key(|(order, ..)| *order)
        .map(|(_, f, s)| (f, s))
}

/// How much memory the pictures between playheads may take ([`Trail`]). It
/// follows the memory that is free ([`crate::memory::room_for_trails`]), but
/// grows only by a lot and a while after it shrank: a playhead that is given
/// its pictures and loses them again has to seek.
#[derive(Default)]
struct PictureRoom {
    allowed: u64,
    checked: Option<u64>,
    shrunk: Option<u64>,
}

impl PictureRoom {
    fn allowed(&mut self, now: u64, held: u64, given: u64) -> u64 {
        const EVERY_MS: u64 = 500;
        const GROWS_AFTER_MS: u64 = 5000;
        if self.checked.is_none_or(|at| now - at >= EVERY_MS) {
            self.checked = Some(now);
            let room = crate::memory::room_for_trails(held, given);
            if room < self.allowed {
                self.allowed = room;
                self.shrunk = Some(now);
            } else if room / 5 * 4 >= self.allowed
                && self.shrunk.is_none_or(|at| now - at >= GROWS_AFTER_MS)
            {
                self.allowed = room;
            }
        }
        self.allowed
    }
}

/// A frame cache's own budget, applied times [`crate::memory::cache_scale`]
/// less what it gives up for pictures between playheads ([`Trail`]).
struct CacheScale {
    base: u64,
    applied: AtomicU64,
    /// [`MediaLibrary::kept`].
    kept: Arc<AtomicU64>,
}

impl CacheScale {
    fn new(cache: &FrameCache, kept: &Arc<AtomicU64>) -> Arc<Self> {
        let base = cache.stats().budget;
        Arc::new(CacheScale {
            base,
            applied: AtomicU64::new(base),
            kept: kept.clone(),
        })
    }

    /// Most the cache gives up for pictures: half, they are a fifth of its
    /// frames.
    fn most_given(&self) -> u64 {
        crate::memory::scaled(self.base) / 2
    }

    fn apply(&self, cache: &FrameCache) {
        let given = self.kept.load(Ordering::Relaxed).min(self.most_given());
        let budget = crate::memory::scaled(self.base) - given;
        if self.applied.swap(budget, Ordering::Relaxed) != budget {
            cache.set_budget(budget);
        }
        if crate::memory::under_pressure() {
            cache.release(IDLE_UNDER_PRESSURE);
        }
    }
}

/// What the janitor thread needs of its library.
struct Janitor {
    queue: Arc<DecodeQueue>,
    sources: Weak<Mutex<Sources>>,
    cache: Arc<FrameCache>,
    scale: Arc<CacheScale>,
    load: Arc<AtomicU64>,
    limits: DecoderLimits,
    created: Instant,
}

impl Janitor {
    /// Every [`SWEEP_MS`] until the library is gone: closes idle decoders;
    /// while GPU memory is over the limit (or, with [`BY_MEMORY`], the system is
    /// short of memory), also decoders unused for a moment, and the cache keeps
    /// its budget times [`crate::memory::cache_scale`].
    /// Logs when the number of open movie decoders changes.
    fn run(self) {
        let mut reported = (0, false);
        // Decoding counters and cache hits / misses at the last sweep.
        let mut last = (crate::timing::totals(), (0, 0));
        loop {
            std::thread::sleep(Duration::from_millis(SWEEP_MS));
            let Some(sources) = self.sources.upgrade() else {
                return;
            };
            let files = files_of(&sources);
            drop(sources);
            let now = self.created.elapsed().as_millis() as u64;
            let visible = self.queue.state.lock().visible_movies.clone();
            let mut closed = sweep(&files, &visible, now, &self.limits);
            self.scale.apply(&self.cache);
            let low = crate::memory::under_pressure();
            let system = match BY_MEMORY {
                true => crate::memory::system_pressure(),
                false => Pressure::Normal,
            };
            let idle = match system {
                Pressure::Critical => Some(0),
                Pressure::Warning => Some(EVICT_IDLE_MS),
                Pressure::Normal => low.then_some(PRESSURE_IDLE_MS),
            };
            // The pictures a movie at rest keeps go like its extra decoders.
            let rest = match idle {
                Some(_) => EVICT_IDLE_MS,
                None => self.limits.extra_idle.as_millis() as u64,
            };
            for file in &files {
                let mut trail = file.trail.lock();
                if trail.bytes() > 0 && now.saturating_sub(trail.last()) >= rest {
                    let dropped = trail.clear();
                    drop(trail);
                    drop(dropped);
                }
            }
            if let Some(idle) = idle {
                while let Some((file, session)) = least_recently_used(&files, now, idle, &visible) {
                    file.sessions.lock().retain(|s| !Arc::ptr_eq(s, &session));
                    closed.push(session);
                }
            }
            drop(closed);
            let memory = crate::memory::gpu_memory();
            let count: usize = files
                .iter()
                .map(|f| f.sessions.lock().iter().filter(|s| s.cost > 0).count())
                .sum();
            drop(files);
            let totals = crate::timing::totals();
            let stats = self.cache.stats();
            let period = totals.since(&last.0);
            // Decoding is counted for the process; reported by the library
            // whose cache saw requests.
            if tracing::enabled!(tracing::Level::DEBUG)
                && (stats.hits, stats.misses) != last.1
                && (period.stages[0].count > 0 || period.waits.count > 0)
            {
                let ms = |t: crate::timing::StageTime| t.mean().as_secs_f64() * 1e3;
                let [decode, readback, upload, convert] = period.stages;
                tracing::debug!(
                    "media, last {SWEEP_MS} ms: {} frames decoded ({} more passed on the way, {} seeks, {} decoders opened); per frame decode {:.1} ms, readback {:.1} ms, upload {:.1} ms, convert {:.1} ms; {} frames waited for, {:.1} ms each; cache {} hits, {} misses; {count} movie decoders open",
                    decode.count,
                    period.passed,
                    period.seeks,
                    period.opened,
                    ms(decode),
                    ms(readback),
                    ms(upload),
                    ms(convert),
                    period.waits.count,
                    ms(period.waits),
                    stats.hits.saturating_sub(last.1.0),
                    stats.misses.saturating_sub(last.1.1),
                );
            }
            last = (totals, (stats.hits, stats.misses));
            if (count, low) != reported {
                reported = (count, low);
                let stats = self.cache.stats();
                let load = self.load.load(Ordering::Relaxed);
                let rendered = crate::memory::rendered();
                tracing::info!(
                    "media: {count} movie decoders open ({} Mi samples), {} of {} MiB of decoded frames cached, {} of {} MiB of rendered frames{}",
                    load >> 20,
                    stats.bytes >> 20,
                    stats.budget >> 20,
                    rendered.bytes() >> 20,
                    rendered.budget() >> 20,
                    memory.map_or_else(String::new, |m| format!(
                        ", GPU memory {} of {} MiB (BAE's limit {} MiB)",
                        m.used >> 20,
                        m.budget >> 20,
                        m.limit() >> 20
                    )),
                );
            }
        }
    }
}

/// Frame `request` of `key` from the cache, else decoded by `session`.
fn decode(
    session: &Session,
    file: &OpenFile,
    cache: &FrameCache,
    key: FrameKey,
    request: &FrameRequest,
    gpu: &MediaGpu,
) -> Result<GpuFrame, MediaError> {
    // Only preempt a speculative read for a distant seek. A nearby
    // request can consume the same queue, including its in-flight picture.
    let speculative = session.speculative.load(Ordering::Acquire);
    if speculative != NOT_ASKED
        && speculative.abs_diff(request.index) > READ_AHEAD_SKIP as u64
        && let Some(flag) = &session.interrupt
    {
        flag.store(true, Ordering::Relaxed);
    }
    let mut decoder = session.decoder.lock();
    // Its read-ahead job may have decoded the frame while this waited (not
    // a second miss in the statistics when it has not).
    if cache.contains(&key)
        && let Some(frame) = cache.get(&key)
    {
        return Ok(frame);
    }
    let decoder = decoder.as_mut();
    let kept = keep(session, file, decoder, request.index, gpu)?;
    let picture = kept.or_else(|| file.trail.lock().get(request.index));
    if let Some(picture) = picture {
        let frame = picture.frame(request, gpu)?;
        cache.insert(key, frame.clone(), true);
        return Ok(frame);
    }
    decode_locked(session, decoder, cache, key, request, gpu)
}

/// Decodes picture `index` for the other playheads that come to it. `None`:
/// they do not, or it is there, or the decoder has none to keep.
fn keep(
    session: &Session,
    file: &OpenFile,
    decoder: &mut dyn MediaSource,
    index: i64,
    gpu: &MediaGpu,
) -> Result<Option<Arc<dyn Picture>>, MediaError> {
    if !file.keeps(index) || file.trail.lock().has(index) {
        return Ok(None);
    }
    let read = session.decoded.swap(NOT_ASKED, Ordering::Relaxed);
    let picture = decoder.picture(index, gpu)?;
    let read = if picture.is_some() { index } else { read };
    session.decoded.store(read, Ordering::Relaxed);
    if let Some(picture) = &picture {
        file.trail.lock().keep(index, picture.clone());
    }
    Ok(picture)
}

/// Background reads never queue on a busy decoder or reposition it. Recheck
/// the cursor under the lock after a demand may have moved it.
fn try_next(
    session: &Session,
    file: &OpenFile,
    cache: &FrameCache,
    key: FrameKey,
    request: &FrameRequest,
    gpu: &MediaGpu,
) -> bool {
    let Some(mut decoder) = session.decoder.try_lock() else {
        return false;
    };
    let cursor = session.decoded.load(Ordering::Relaxed);
    if !file.follows(cursor, request.index) || !file.can_read_past(cursor, cache) {
        return false;
    }
    if file.has(&key, cache) {
        return true;
    }
    session.speculative.store(request.index, Ordering::Release);
    let decoder = decoder.as_mut();
    let ok = match keep(session, file, decoder, request.index, gpu) {
        Ok(None) => decode_locked(session, decoder, cache, key, request, gpu).is_ok(),
        kept => kept.is_ok(),
    };
    session.speculative.store(NOT_ASKED, Ordering::Release);
    ok
}

/// The still picture `request` asks for, from memory ([`crate::pictures`]) or its file;
/// `None` where only [`MediaSource::decode_gpu`] reads it.
fn picture(
    decoder: &mut dyn MediaSource,
    key: &FrameKey,
    request: &FrameRequest,
) -> Option<Result<Arc<Compact>, MediaError>> {
    if let Some(picture) = crate::pictures::get(key) {
        return Some(Ok(picture));
    }
    let picture = decoder.decode_picture()?;
    let picture = picture.map(|frame| Arc::new(Compact::of(frame, request)));
    if let Ok(picture) = &picture {
        crate::pictures::keep(key, picture);
    }
    Some(picture)
}

fn decode_locked(
    session: &Session,
    decoder: &mut dyn MediaSource,
    cache: &FrameCache,
    key: FrameKey,
    request: &FrameRequest,
    gpu: &MediaGpu,
) -> Result<GpuFrame, MediaError> {
    session.decoded.store(NOT_ASKED, Ordering::Relaxed);
    let still = decoder.info().kind == MediaKind::Still;
    let frame = match still.then(|| picture(decoder, &key, request)).flatten() {
        Some(picture) => gpu.upload_compact(&*picture?, request)?,
        None => decoder.decode_gpu(request, gpu)?,
    };
    session.decoded.store(request.index, Ordering::Relaxed);
    cache.insert(key, frame.clone(), !still);
    Ok(frame)
}

/// Decodes the `count` frames after `from` (not past the last one, unless the
/// first follows it) into `cache`, one at a time under the decoder's lock, while
/// its playhead stays near them.
fn read_ahead(
    session: &Session,
    cache: &FrameCache,
    gpu: &MediaGpu,
    file: &OpenFile,
    request: FrameRequest,
    from: i64,
    count: i64,
) {
    for index in (from + 1)..=(from + count) {
        let Some(index) = file.wrapped(index) else {
            break;
        };
        // Playback moved away (a seek, a loop): stop.
        let asked = session.asked.load(Ordering::Relaxed);
        if asked == NOT_ASKED || !(1..=count + 1).contains(&file.step(asked, index)) {
            break;
        }
        let request = FrameRequest { index, ..request };
        let key = FrameKey::new(file.id, &request);
        if file.has(&key, cache) {
            continue;
        }
        if !try_next(session, file, cache, key, &request, gpu) {
            break;
        }
    }
    session.reading_ahead.store(false, Ordering::Relaxed);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A movie two viewers show at different sizes.
    #[cfg(any(target_vendor = "apple", target_os = "windows"))]
    struct TwoSizes {
        library: MediaLibrary,
        path: PathBuf,
        file: Arc<OpenFile>,
        gpu: Arc<MediaGpu>,
    }

    #[cfg(any(target_vendor = "apple", target_os = "windows"))]
    impl TwoSizes {
        const FULL: u8 = 1;
        const SMALL: u8 = 2;

        fn new() -> Option<Self> {
            let gpu = Arc::new(MediaGpu::new(bae_gpu::testing::shared_context()?));
            let cache = Arc::new(FrameCache::new(1 << 26));
            let library = MediaLibrary::new(MediaFormats::builtin(), cache);
            let path = Path::new(env!("CARGO_MANIFEST_DIR"));
            let path = path.join("tests/fixtures/h264-192x128.mp4");
            let file = library.file(&path, &OpenOptions::default()).unwrap();
            Some(Self {
                library,
                path,
                file,
                gpu,
            })
        }

        /// A second goes by.
        fn a_second_later(&self) {
            const SECOND: Duration = Duration::from_secs(1);
            for v in self.file.variants.lock().iter_mut() {
                v.at -= SECOND;
                v.before = v.before.map(|t| t - SECOND);
            }
        }

        /// Asks for a frame. Returns the one the decoder read last, once it
        /// has stopped reading ahead.
        fn ask(&self, downscale: u8, index: i64, plays: bool) -> i64 {
            let request = FrameRequest {
                downscale,
                ..FrameRequest::new(index)
            };
            let time = crate::FrameRate::FPS_29_97.frame_to_time(index);
            let (library, path, open) = (&self.library, &self.path, OpenOptions::default());
            match plays {
                true => library.frame_playing(path, &open, &request, time, &self.gpu),
                false => library.frame_at_ahead(path, &open, &request, time, &self.gpu),
            }
            .unwrap();
            let sessions = self.file.sessions.lock().clone();
            assert_eq!(sessions.len(), 1);
            while sessions[0].reading_ahead.load(Ordering::Relaxed) {
                std::thread::sleep(Duration::from_millis(1));
            }
            let _decoder = sessions[0].decoder.lock();
            sessions[0].decoded.load(Ordering::Relaxed)
        }
    }

    /// Two layers show a movie at different sizes in a comp that takes a
    /// second for each layer: the decoder stays at the frame both need until
    /// the second one has it.
    #[cfg(any(target_vendor = "apple", target_os = "windows"))]
    #[test]
    fn a_size_asked_for_by_turns_is_waited_for_however_slow_the_frames_are() {
        let Some(movie) = TwoSizes::new() else { return };
        for index in 20..26 {
            for downscale in [TwoSizes::FULL, TwoSizes::SMALL] {
                movie.a_second_later();
                let read = movie.ask(downscale, index, false);
                assert_eq!(read, index, "after 1/{downscale} of frame {index}");
            }
        }
        // The small one is not shown any more: it could still come after the
        // next frame, but not after two.
        movie.a_second_later();
        assert_eq!(movie.ask(TwoSizes::FULL, 26, false), 26);
        movie.a_second_later();
        assert!(movie.ask(TwoSizes::FULL, 27, false) > 27);
    }

    /// A viewer that showed the movie at another size and rests does not hold
    /// the decoder back for one that plays.
    #[cfg(any(target_vendor = "apple", target_os = "windows"))]
    #[test]
    fn reading_ahead_does_not_wait_for_a_size_nobody_asks_for() {
        let Some(movie) = TwoSizes::new() else { return };
        movie.ask(TwoSizes::SMALL, 20, false);
        movie.ask(TwoSizes::FULL, 20, false);
        movie.a_second_later();
        assert!(movie.ask(TwoSizes::FULL, 21, true) > 21);
    }

    /// A frame that plays is enough to read on: no second one has to follow it.
    #[cfg(any(target_vendor = "apple", target_os = "windows"))]
    #[test]
    fn reading_ahead_starts_with_the_first_frame_that_plays() {
        let Some(movie) = TwoSizes::new() else { return };
        assert!(movie.ask(TwoSizes::FULL, 20, true) > 20);
    }

    #[test]
    fn decoder_budget_protects_visible_movies_and_reclaims_inactive_ones() {
        use crate::{
            AlphaMode, ColorInfo, CpuFrame, EncodeSettings, FrameRate, MediaEncoders, PixelAspect,
            PixelFormat, VideoCodec,
        };
        let directory = tempfile::tempdir().unwrap();
        let options = OpenOptions::default();
        let library =
            MediaLibrary::new(MediaFormats::builtin(), Arc::new(FrameCache::new(1 << 20)))
                .with_decoder_limits(DecoderLimits {
                    budget: 16,
                    ..Default::default()
                });
        let mut paths = Vec::new();
        for i in 0..10 {
            let path = directory.path().join(format!("clip-{i}.mov"));
            let settings =
                EncodeSettings::new(&path, VideoCodec::Animation, 4, 4, FrameRate::FPS_30);
            let mut writer = MediaEncoders::builtin().create(&settings).unwrap();
            for j in 0..2 {
                writer
                    .push_frame_owned(CpuFrame {
                        width: 4,
                        height: 4,
                        format: PixelFormat::Rgba8,
                        data: [i, j, 0, 255].repeat(16),
                        pixel_aspect: PixelAspect::SQUARE,
                        alpha: AlphaMode::Opaque,
                        color: ColorInfo::srgb(),
                    })
                    .unwrap();
            }
            writer.finish().unwrap();
            let file = library.file(&path, &options).unwrap();
            library.queue.state.lock().visible_movies.insert(file.id);
            paths.push(path);
        }
        let read = |path: &Path, index| {
            library
                .frame_cpu(path, &options, &FrameRequest::new(index))
                .unwrap()
        };
        for index in 0..2 {
            for path in &paths {
                read(path, index);
            }
            assert_eq!(library.decoders(), (10, 160));
        }
        // Once the graph no longer needs them they share the spare budget.
        library.queue.state.lock().visible_movies.clear();
        let another = directory.path().join("another.mov");
        std::fs::copy(&paths[0], &another).unwrap();
        read(&another, 0);
        assert_eq!(library.decoders(), (1, 16));

        // While memory is short: what is not on screen closes first, then the
        // extra decoders of what is, the least recently used one before others.
        let library =
            MediaLibrary::new(MediaFormats::builtin(), Arc::new(FrameCache::new(1 << 20)));
        let open = |path: &Path, index| {
            let file = library.file(path, &options).unwrap();
            let session = library.session(&file, path, &options, index, Pick::Open);
            std::thread::sleep(Duration::from_millis(2));
            (file.id, Arc::as_ptr(&session.unwrap().unwrap().0))
        };
        let (shown, first) = open(&paths[0], 1);
        let (_, last) = open(&paths[0], 0);
        let (_, hidden) = open(&paths[1], 0);
        assert_ne!(first, last);
        let (files, visible) = (library.files(), HashSet::from([shown]));
        let mut closed = Vec::new();
        while let Some((file, s)) = least_recently_used(&files, library.now(), 0, &visible) {
            file.sessions.lock().retain(|o| !Arc::ptr_eq(o, &s));
            closed.push(Arc::as_ptr(&s));
        }
        let order = match BY_MEMORY {
            true => [hidden, first],
            false => [first, hidden],
        };
        assert_eq!(closed, order);
    }

    #[test]
    fn compressed_bytes_cannot_spend_the_decode_reservation() {
        let mut state = QueueState {
            budget: 1024,
            read_budget: 512,
            working_bytes: 600,
            ..QueueState::default()
        };
        assert!(state.reserve(400));
        assert!(!state.reserve(25));
        assert_eq!(state.free(), 24);
        state.working_bytes = 0;
        assert!(state.reserve(112));
        assert!(!state.reserve(1));
        assert_eq!(state.free(), 512);
    }

    #[test]
    fn spare_pixels_share_the_working_budget_and_drop_on_cancel() {
        let mut state = QueueState {
            budget: 1024,
            working_bytes: 512,
            spare_pixels: vec![vec![0; 512], vec![0; 512]],
            ..QueueState::default()
        };
        state.wanted.insert(FrameKey::new(1, &FrameRequest::new(1)));
        state.trim_pixels();
        assert_eq!(
            state.spare_pixels.len(),
            usize::from(!crate::memory::under_pressure())
        );
        state.wanted.clear();
        state.trim_pixels();
        assert!(state.spare_pixels.is_empty());
    }

    #[test]
    fn a_panicking_job_releases_the_frame_and_reservation() {
        let queue = DecodeQueue::default();
        let key = FrameKey::new(1, &FrameRequest::new(4));
        let mut state = queue.state.lock();
        state.workers = 1;
        state.running.insert(key);
        state.wanted.insert(key);
        state.working_bytes = 4096;
        let result = guarded_decode(Path::new("frame.exr"), || panic!("decoder assertion"));
        state.finish(key, 4096, result);
        assert!(state.running.is_empty());
        assert_eq!(state.working_bytes, 0);
        assert_eq!(state.workers, 1);
        drop(state);
        assert!(matches!(queue.wait(key), Err(MediaError::Decode { .. })));
    }

    #[test]
    fn truncated_jpeg_and_exr_do_not_stop_the_sequence() {
        check_truncated_sequences(None);
    }

    #[test]
    fn playback_queue_continues_after_a_truncated_frame() {
        if let Some(ctx) = bae_gpu::testing::shared_context() {
            check_truncated_sequences(Some(Arc::new(MediaGpu::new(ctx))));
        }
    }

    fn check_truncated_sequences(gpu: Option<Arc<MediaGpu>>) {
        use exr::prelude::{Image, SpecificChannels, Vec2, WritableImage as _, f16};
        let dir = tempfile::tempdir().unwrap();
        let rate = crate::FrameRate::FPS_30;
        let open = OpenOptions::sequence(rate);
        for ext in ["jpg", "exr"] {
            let path = |i| dir.path().join(format!("frame_{i:04}.{ext}"));
            for i in 0..3 {
                if ext == "jpg" {
                    image::save_buffer_with_format(
                        path(i),
                        &[i * 100; 16 * 16 * 3],
                        16,
                        16,
                        image::ExtendedColorType::Rgb8,
                        image::ImageFormat::Jpeg,
                    )
                    .unwrap();
                } else {
                    let channels = SpecificChannels::rgba(move |_: Vec2<usize>| {
                        (
                            f16::from_f32(i as f32 * 100. / 255.),
                            f16::ZERO,
                            f16::ZERO,
                            f16::ONE,
                        )
                    });
                    Image::from_channels((16, 16), channels)
                        .write()
                        .to_file(path(i))
                        .unwrap();
                }
            }
            let broken = std::fs::OpenOptions::new()
                .write(true)
                .open(path(1))
                .unwrap();
            broken
                .set_len(broken.metadata().unwrap().len() / 2)
                .unwrap();
            drop(broken);
            let library = Arc::new(MediaLibrary::new(
                MediaFormats::builtin(),
                Arc::new(FrameCache::new(1 << 20)),
            ));
            let first = path(0);
            library.info(&first, &open).unwrap();
            for index in 0..3 {
                let request = FrameRequest::new(index);
                let result = if let Some(gpu) = &gpu {
                    let time = rate.frame_to_time(index);
                    library.prepare_frame(gpu, [(first.clone(), open, request, time)], None);
                    library
                        .frame_at_ahead(&first, &open, &request, time, gpu)
                        .and_then(|frame| gpu.read_back(&frame))
                } else {
                    library.frame_cpu(&first, &open, &request)
                };
                if index == 1 {
                    assert!(result.is_err(), "{ext} should reject the truncated frame");
                } else {
                    let pixels = result.unwrap();
                    assert!((pixels.pixel_f32(0, 0)[0] - index as f32 * 100. / 255.).abs() < 0.02);
                }
            }
        }
    }

    /// The read-ahead gives a frame up, and the frame is wanted again before
    /// the queue knows of that. An export drew colour bars for it, with
    /// "cancelled" for a reason.
    #[test]
    fn a_frame_given_up_and_wanted_again_is_read() {
        use exr::prelude::{SpecificChannels, Vec2, WritableImage as _, f16};
        let Some(ctx) = bae_gpu::testing::shared_context() else {
            return;
        };
        let gpu = Arc::new(MediaGpu::new(ctx));
        let rate = crate::FrameRate::FPS_30;
        let open = OpenOptions::sequence(rate);
        // Farther away than reading on goes.
        const AWAY: i64 = 2 * READ_AHEAD_SKIP;
        // Not so small that a JPEG's header is more than its pixels: files
        // like that are not read in parts, and never given up.
        const SIZE: u32 = 64;
        for ext in ["jpg", "exr"] {
            let dir = tempfile::tempdir().unwrap();
            let path = |i| dir.path().join(format!("frame_{i:04}.{ext}"));
            for i in 0..=AWAY {
                if ext == "jpg" {
                    let grey = vec![if i == 0 { 200 } else { 0 }; (SIZE * SIZE * 3) as usize];
                    let rgb = image::ExtendedColorType::Rgb8;
                    let format = image::ImageFormat::Jpeg;
                    image::save_buffer_with_format(path(i), &grey, SIZE, SIZE, rgb, format)
                        .unwrap();
                } else {
                    let grey = f16::from_f32(if i == 0 { 200. / 255. } else { 0. });
                    let channels =
                        SpecificChannels::rgba(move |_: Vec2<usize>| (grey, grey, grey, f16::ONE));
                    exr::prelude::Image::from_channels((SIZE as usize, SIZE as usize), channels)
                        .write()
                        .to_file(path(i))
                        .unwrap();
                }
            }
            let first = path(0);
            let library = Arc::new(MediaLibrary::new(
                MediaFormats::builtin(),
                Arc::new(FrameCache::new(1 << 24)),
            ));
            library.info(&first, &open).unwrap();
            let want = {
                let (library, gpu, first) = (Arc::downgrade(&library), gpu.clone(), first.clone());
                move |index| {
                    let request = FrameRequest::new(index);
                    let batch = [(first.clone(), open, request, rate.frame_to_time(index))];
                    library.upgrade().unwrap().prepare_frame(&gpu, batch, None);
                }
            };
            let (tell, told) = std::sync::mpsc::channel();
            let calls = Arc::new(AtomicU64::new(0));
            let (again, count) = (want.clone(), calls.clone());
            *library.queue.around_read.lock() = Some(Arc::new(move |key, read| {
                if key.index != 0 || count.fetch_add(1, Ordering::Relaxed) > 1 {
                    return;
                }
                again(if read { 0 } else { AWAY });
                if read {
                    tell.send(()).unwrap();
                }
            }));
            want(0);
            told.recv().unwrap();
            let request = FrameRequest::new(0);
            let frame = library
                .frame_at_ahead(&first, &open, &request, Time::ZERO, &gpu)
                .unwrap_or_else(|error| panic!("{ext}: {error}"));
            let grey = gpu.read_back(&frame).unwrap().pixel_f32(0, 0)[0];
            assert!((grey - 200. / 255.).abs() < 0.02, "{ext}: {grey}");
            assert!(calls.load(Ordering::Relaxed) > 2, "{ext}: never given up");
            assert_eq!(library.open_error(&first), None);
            let state = library.queue.state.lock();
            assert!(state.failures.is_empty(), "{ext}: {:?}", state.failures);
        }
    }

    /// Layers a third of a second apart show the pictures the first of them
    /// decoded: a frame each, whatever the frame cache has room for.
    #[test]
    fn layers_after_the_first_need_no_decoder() {
        struct Clip(Arc<AtomicU64>);
        struct Source(MediaInfo, Arc<AtomicU64>);
        struct Grey(i64);
        fn grey(index: i64) -> CpuFrame {
            CpuFrame {
                width: 1,
                height: 1,
                format: crate::PixelFormat::Rgba8,
                data: vec![index as u8, 0, 0, 255],
                pixel_aspect: crate::PixelAspect::SQUARE,
                alpha: crate::AlphaMode::Opaque,
                color: crate::ColorInfo::srgb(),
            }
        }
        impl Picture for Grey {
            fn bytes(&self) -> u64 {
                1
            }
            fn frame(&self, r: &FrameRequest, gpu: &MediaGpu) -> Result<GpuFrame, MediaError> {
                gpu.upload(&grey(self.0), r)
            }
        }
        impl MediaSource for Source {
            fn info(&self) -> &MediaInfo {
                &self.0
            }
            fn decode_cpu(&mut self, request: &FrameRequest) -> Result<CpuFrame, MediaError> {
                self.1.fetch_add(1, Ordering::Relaxed);
                Ok(grey(request.index))
            }
            fn picture(
                &mut self,
                index: i64,
                _: &MediaGpu,
            ) -> Result<Option<Arc<dyn Picture>>, MediaError> {
                self.1.fetch_add(1, Ordering::Relaxed);
                Ok(Some(Arc::new(Grey(index))))
            }
        }
        impl crate::source::MediaFormat for Clip {
            fn id(&self) -> &str {
                "clip"
            }
            fn extensions(&self) -> &[&str] {
                &["clip"]
            }
            fn sniff(&self, _: &[u8]) -> bool {
                true
            }
            fn is_image(&self) -> bool {
                false
            }
            fn open(&self, path: &Path) -> Result<Box<dyn MediaSource>, MediaError> {
                Ok(Box::new(Source(clip_info(path, 200), self.0.clone())))
            }
        }
        let Some(ctx) = bae_gpu::testing::shared_context() else {
            return;
        };
        let gpu = Arc::new(MediaGpu::new(ctx));
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.clip");
        std::fs::write(&path, b"clip").unwrap();
        let calls = Arc::new(AtomicU64::new(0));
        let formats = MediaFormats::from_formats([
            Arc::new(Clip(calls.clone())) as Arc<dyn crate::source::MediaFormat>
        ]);
        // Three frames.
        let library = Arc::new(MediaLibrary::new(formats, Arc::new(FrameCache::new(24))));
        let show = |frames: std::ops::Range<i64>, layers: std::ops::Range<i64>| {
            let before = calls.load(Ordering::Relaxed);
            for frame in frames {
                for layer in layers.clone() {
                    let index = frame - layer * 10;
                    let time = crate::FrameRate::FPS_30.frame_to_time(index);
                    let (open, request) = (OpenOptions::default(), FrameRequest::new(0));
                    let got = library
                        .frame_at_ahead(&path, &open, &request, time, &gpu)
                        .unwrap();
                    let red = gpu.read_back(&got).unwrap().pixel_f32(0, 0)[0] * 255.;
                    assert_eq!(red.round() as i64, index, "layer {layer} at {frame}");
                }
            }
            calls.load(Ordering::Relaxed) - before
        };
        show(50..80, 0..4);
        // One each, and what is read ahead.
        let decoded = show(80..120, 0..4);
        assert!((32..=48).contains(&decoded), "{decoded}");
        // The first layer ends: the next one goes on with its decoder.
        let decoded = show(120..160, 1..4);
        assert!((22..=48).contains(&decoded), "{decoded}");
        library.invalidate(&path);
        assert_eq!(library.kept.load(Ordering::Relaxed), 0);
    }

    /// The picture kept for a later layer is the decoder's, to the bit, at full
    /// size and at half.
    #[cfg(target_vendor = "apple")]
    #[test]
    fn a_kept_picture_is_the_one_decoded() {
        let Some(ctx) = bae_gpu::testing::shared_context() else {
            return;
        };
        let gpu = Arc::new(MediaGpu::new(ctx));
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/h264-192x128.mp4");
        let open = OpenOptions::default();
        // Three frames: the later layer finds none of the first one's there.
        let cache = Arc::new(FrameCache::new(3 * 192 * 128 * 8));
        let library = Arc::new(MediaLibrary::new(MediaFormats::builtin(), cache));
        let mut reference = MediaFormats::builtin().open(&path, &open).unwrap();
        let rate = crate::FrameRate::FPS_29_97;
        let mut kept = 0;
        for frame in 10..40 {
            for index in [frame, frame - 8] {
                for downscale in [1, 2] {
                    let request = FrameRequest {
                        downscale,
                        ..FrameRequest::new(index)
                    };
                    let time = rate.frame_to_time(index);
                    kept += (frame > index)
                        .then(|| library.file(&path, &open).unwrap().trail.lock().has(index))
                        .map_or(0, u32::from);
                    let got = library
                        .frame_at_ahead(&path, &open, &request, time, &gpu)
                        .unwrap();
                    let wanted = reference.decode_gpu(&request, &gpu).unwrap();
                    let bits = |frame| gpu.read_back(frame).unwrap().data;
                    assert!(bits(&got) == bits(&wanted), "{index} at 1/{downscale}");
                }
            }
        }
        assert!(kept >= 30, "{kept}");
    }

    fn clip_info(path: &Path, frames: u64) -> MediaInfo {
        MediaInfo {
            path: path.into(),
            kind: MediaKind::Movie,
            format: "clip".into(),
            video: Some(crate::VideoInfo {
                width: 1,
                height: 1,
                pixel_aspect: crate::PixelAspect::SQUARE,
                frame_rate: Some(crate::FrameRate::FPS_30),
                frame_count: Some(frames),
                bit_depth: 8,
                sample_type: crate::SampleType::UInt,
                color: crate::ColorInfo::srgb(),
                alpha: crate::AlphaMode::Opaque,
                alpha_unlabeled: false,
                matte: [0; 3],
                codec: "none".into(),
            }),
            audio: Vec::new(),
            timecode: None,
            sequence: None,
        }
    }

    /// A decoder that is interrupted, whoever by, is asked again; one that
    /// cannot read the file is not.
    #[test]
    fn an_interrupted_decoder_is_not_a_damaged_file() {
        /// Interrupted so many more times, by any of its decoders.
        struct Interrupted(Arc<AtomicU64>, Arc<AtomicU64>, bool);
        struct Source(MediaInfo, Arc<AtomicU64>, Arc<AtomicU64>, bool);
        impl MediaSource for Source {
            fn info(&self) -> &MediaInfo {
                &self.0
            }
            fn decode_cpu(&mut self, _: &FrameRequest) -> Result<CpuFrame, MediaError> {
                self.2.fetch_add(1, Ordering::Relaxed);
                if self.3 {
                    return Err(MediaError::decode(&self.0.path, "damaged"));
                }
                let less = |n: u64| n.checked_sub(1);
                if (self.1)
                    .try_update(Ordering::Relaxed, Ordering::Relaxed, less)
                    .is_ok()
                {
                    return Err(MediaError::Canceled);
                }
                Ok(CpuFrame {
                    width: 1,
                    height: 1,
                    format: crate::PixelFormat::Rgba8,
                    data: vec![255; 4],
                    pixel_aspect: crate::PixelAspect::SQUARE,
                    alpha: crate::AlphaMode::Opaque,
                    color: crate::ColorInfo::srgb(),
                })
            }
        }
        impl crate::source::MediaFormat for Interrupted {
            fn id(&self) -> &str {
                "interrupted"
            }
            fn extensions(&self) -> &[&str] {
                &["clip"]
            }
            fn sniff(&self, _: &[u8]) -> bool {
                true
            }
            fn is_image(&self) -> bool {
                false
            }
            fn open(&self, path: &Path) -> Result<Box<dyn MediaSource>, MediaError> {
                Ok(Box::new(Source(
                    clip_info(path, 1),
                    self.0.clone(),
                    self.1.clone(),
                    self.2,
                )))
            }
        }
        let gpu = bae_gpu::testing::shared_context().map(|ctx| Arc::new(MediaGpu::new(ctx)));
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.clip");
        std::fs::write(&path, b"clip").unwrap();
        let (open, request) = (OpenOptions::default(), FrameRequest::new(0));
        type Read = fn(
            &Arc<MediaLibrary>,
            &Path,
            &OpenOptions,
            &FrameRequest,
            &Option<Arc<MediaGpu>>,
        ) -> Option<Result<(), MediaError>>;
        let ways: [(&str, Read); 3] = [
            ("cpu", |l, p, o, r, _| Some(l.frame_cpu(p, o, r).map(drop))),
            ("at", |l, p, o, r, gpu| {
                Some(l.frame_at(p, o, r, Time::ZERO, gpu.as_ref()?).map(drop))
            }),
            ("ahead", |l, p, o, r, gpu| {
                Some(
                    l.frame_at_ahead(p, o, r, Time::ZERO, gpu.as_ref()?)
                        .map(drop),
                )
            }),
        ];
        for (name, read) in ways {
            let library = |interrupts, damaged| {
                let (left, calls) = (
                    Arc::new(AtomicU64::new(interrupts)),
                    Arc::new(AtomicU64::new(0)),
                );
                let format = Interrupted(left, calls.clone(), damaged);
                let formats = MediaFormats::from_formats([
                    Arc::new(format) as Arc<dyn crate::source::MediaFormat>
                ]);
                let cache = Arc::new(FrameCache::new(1 << 20));
                (Arc::new(MediaLibrary::new(formats, cache)), calls)
            };
            for interrupts in 0..=SHARED_TRIES as u64 {
                let (library, calls) = library(interrupts, false);
                let Some(result) = read(&library, &path, &open, &request, &gpu) else {
                    continue;
                };
                result.unwrap_or_else(|e| panic!("{name}, {interrupts} interrupts: {e}"));
                assert_eq!(calls.load(Ordering::Relaxed), interrupts + 1, "{name}");
                assert_eq!(library.open_error(&path), None);
            }
            let (library, calls) = library(0, true);
            let Some(result) = read(&library, &path, &open, &request, &gpu) else {
                continue;
            };
            assert!(matches!(result, Err(MediaError::Decode { .. })), "{name}");
            assert_eq!(calls.load(Ordering::Relaxed), 1, "{name}");
        }
    }

    /// The same with the real decoder, which looks for interruptions all the
    /// time it reads: nobody sees one, and every picture is the right one.
    #[test]
    #[ignore = "needs the decoder component and BAE_DECODER_SAMPLES (tests/decoder_component.rs)"]
    fn an_interrupted_ffmpeg_still_reads_every_frame() {
        assert!(crate::component::installed());
        #[cfg(windows)]
        crate::media_foundation::set_hardware_decoding(false);
        let samples = std::env::var_os("BAE_DECODER_SAMPLES").expect("BAE_DECODER_SAMPLES");
        let path = PathBuf::from(samples).join("vp9.webm");
        let open = OpenOptions::default();
        let cache = Arc::new(FrameCache::new(1 << 24));
        let library = Arc::new(MediaLibrary::new(MediaFormats::builtin(), cache));
        let mut plain = library.formats.open(&path, &open).unwrap();
        let frames: Vec<_> = (0..plain.info().video.as_ref().unwrap().frame_count.unwrap())
            .map(|i| FrameRequest::new(i as i64))
            .collect();
        let expected: Vec<_> = (frames.iter())
            .map(|request| plain.decode_cpu(request).unwrap().data)
            .collect();
        library.frame_cpu(&path, &open, &frames[0]).unwrap();
        let file = library.file(&path, &open).unwrap();
        assert!(
            file.sessions.lock()[0].interrupt.is_some(),
            "not read by the component"
        );
        let done = Arc::new(AtomicBool::new(false));
        let somebody = {
            let done = done.clone();
            std::thread::spawn(move || {
                while !done.load(Ordering::Relaxed) {
                    for session in file.sessions.lock().iter() {
                        let interrupt = session.interrupt.as_ref().unwrap();
                        interrupt.store(true, Ordering::Relaxed);
                    }
                    std::thread::yield_now();
                }
            })
        };
        let mut interrupted = 0;
        for _ in 0..20 {
            for (request, expected) in frames.iter().zip(&expected).rev() {
                let shared = library.shared_frame_cpu(&path, &open, request);
                interrupted += u32::from(matches!(shared, Err(MediaError::Canceled)));
                let frame = library.frame_cpu(&path, &open, request);
                assert!(frame.unwrap().data == *expected, "frame {}", request.index);
            }
        }
        done.store(true, Ordering::Relaxed);
        somebody.join().unwrap();
        println!("{interrupted} of {} reads interrupted", 20 * frames.len());
        assert!(interrupted > 0);
        assert_eq!(library.open_error(&path), None);
    }

    #[test]
    fn read_member_detaches_from_disk_and_skips_canceled_frames() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("image_0000.jpg");
        image::save_buffer_with_format(
            &path,
            &[120; 32 * 32 * 3],
            32,
            32,
            image::ExtendedColorType::Rgb8,
            image::ImageFormat::Jpeg,
        )
        .unwrap();
        let library =
            MediaLibrary::new(MediaFormats::builtin(), Arc::new(FrameCache::new(1 << 20)));
        let open = OpenOptions::sequence(crate::FrameRate::FPS_30);
        let file = library.file(&path, &open).unwrap();
        let sequence = file.sequence.as_ref().unwrap();
        assert!(matches!(
            sequence.read_member(0, |_| true, || false),
            Err(MediaError::Canceled)
        ));
        let streamed = sequence.read_member(0, |_| false, || true).unwrap();
        let expected = streamed.jpeg(&path).unwrap();
        let buffered = sequence.read_member(0, |_| true, || true).unwrap();
        std::fs::write(&path, b"replaced after reading").unwrap();
        let decoded = buffered.jpeg(&path).unwrap();
        assert_eq!(decoded.data, expected.data);
    }

    #[test]
    fn sequence_step_is_local_to_each_source_and_delivery() {
        let key = |source, index, variant| FrameKey {
            source,
            index,
            variant,
        };
        let previous = [key(1, 8, 0), key(2, 6, 0), key(1, 5, 1), key(1, 35, 0)];
        let ahead = |from, to| to - from;
        assert_eq!(play_step(&previous, key(1, 6, 0), ahead), Some(-2));
        assert_eq!(play_step(&previous, key(1, 6, 1), ahead), Some(1));
        assert_eq!(play_step(&previous, key(1, 36, 0), ahead), Some(1));
        assert_eq!(play_step(&previous, key(1, 8, 0), ahead), None);
        assert_eq!(play_step(&previous, key(1, 22, 0), ahead), None);
        assert_eq!(play_step(&previous, key(3, 8, 0), ahead), None);
    }

    #[test]
    fn sequence_batch_replaces_lookahead_and_respects_the_frame_budget() {
        let Some(ctx) = bae_gpu::testing::shared_context() else {
            return;
        };
        let gpu = Arc::new(MediaGpu::new(ctx));
        let dir = tempfile::tempdir().unwrap();
        for i in 0..6 {
            image::save_buffer_with_format(
                dir.path().join(format!("image_{i:04}.jpg")),
                &[i * 40; 16 * 16 * 3],
                16,
                16,
                image::ExtendedColorType::Rgb8,
                image::ImageFormat::Jpeg,
            )
            .unwrap();
        }
        let path = dir.path().join("image_0000.jpg");
        let rate = crate::FrameRate::FPS_30;
        let options = OpenOptions::sequence(rate);
        let bytes = 16 * 16 * 8;
        let cache = Arc::new(FrameCache::new(bytes * 2));
        let library = Arc::new(MediaLibrary::new(MediaFormats::builtin(), cache.clone()));
        let file = library.file(&path, &options).unwrap();
        let job = |index| FrameJob {
            file: file.clone(),
            source: SourceKey {
                path: path.clone(),
                options,
            },
            request: FrameRequest::new(index),
            source_time: rate.frame_to_time(index),
            gpu: gpu.clone(),
            pixels: Vec::new(),
        };
        let mut state = QueueState::default();
        state.replace(vec![job(1)], &cache, None);
        state.replace(vec![job(2), job(2)], &cache, None);
        assert_eq!(state.pending[0].request.index, 2);
        assert_eq!(
            state.decoding.len(),
            if crate::memory::under_pressure() {
                1
            } else {
                2
            }
        );
        let (active, _) = state.take(Stage::Decode).unwrap();
        assert!(state.take(Stage::Decode).is_none());
        state.replace(vec![job(1)], &cache, None);
        assert!(!state.wanted.contains(&active.key()));
        assert!(state.pending.iter().all(|j| j.request.index <= 1));

        let large = FrameCache::new(1 << 20);
        let mut state = QueueState {
            readers: 1,
            ..QueueState::default()
        };
        state.replace(vec![job(0)], &large, None);
        assert!(state.take(Stage::Decode).is_none());
        let (first, _) = state.take(Stage::Read).unwrap();
        let input = file
            .sequence
            .as_ref()
            .unwrap()
            .read_member(0, |n| state.reserve(n), || true)
            .unwrap();
        state.reading.remove(&first.key());
        state.ready.push_back((first, input));
        assert!(state.buffered > 0);
        assert_eq!(state.working_bytes, 0);
        state.replace(vec![job(5)], &large, None);
        assert!(state.ready.is_empty() && state.running.is_empty());
        assert_eq!(state.buffered, 0);
        assert_eq!(state.working_bytes, 0);

        // Only scheduled members, in presentation order. On reversal,
        // drop stale compressed frames, including on pause.
        let mut clock = SequencePlayback {
            at: rate.frame_to_time(1),
            fps: 240.,
            speed: 1.,
            upcoming: vec![rate.frame_to_time(2)],
        };
        state.replace(vec![job(1)], &large, Some(&clock));
        clock.at = rate.frame_to_time(2);
        state.replace(vec![job(2)], &large, Some(&clock));
        assert!(!state.wanted.contains(&job(3).key()));
        if !crate::memory::under_pressure() {
            assert!(state.wanted.contains(&job(4).key()));
            assert_eq!(state.read_limits[&file.id], 1);
        }
        clock.upcoming.clear();
        clock.fps = 0.;
        clock.at = rate.frame_to_time(4);
        state.replace(vec![job(4)], &large, Some(&clock));
        assert_eq!(state.pending[0].request.index, 4);
        clock.at = rate.frame_to_time(3);
        state.replace(vec![job(3)], &large, Some(&clock));
        assert!(state.pending.iter().all(|j| j.request.index <= 3));
        assert!(!state.retire_idle());
        state.pending.pop_front();
        if let Some((future, _)) = state.take(Stage::Read) {
            let input = file
                .sequence
                .as_ref()
                .unwrap()
                .read_member(future.request.index, |n| state.reserve(n), || true)
                .unwrap();
            state.reading.remove(&future.key());
            state.ready.push_back((future, input));
            assert!(state.buffered > 0);
            assert_eq!(state.working_bytes, 0);
        }
        assert!(state.retire_idle());
        assert!(state.pending.is_empty() && state.ready.is_empty() && state.running.is_empty());
        assert_eq!(state.buffered, 0);

        let request = FrameRequest {
            downscale: 2,
            ..FrameRequest::new(0)
        };
        let at = |i| rate.frame_to_time(i);
        for index in [0, 1, 2, 5, 4, 3] {
            library.prepare_frame(&gpu, [(path.clone(), options, request, at(index))], None);
            let result = library
                .frame_at_ahead(&path, &options, &request, at(index), &gpu)
                .unwrap();
            assert_eq!((result.width(), result.height()), (8, 8));
            let pixels = gpu.read_back(&result).unwrap();
            assert!((pixels.pixel_f32(3, 3)[0] - index as f32 * 40. / 255.).abs() < 0.02);
            assert!(cache.stats().bytes <= cache.stats().budget);
        }
        library.invalidate(&path);
        assert!(library.queue.state.lock().wanted.is_empty());
        assert_eq!(cache.stats().bytes, 0);
    }

    #[test]
    fn safe_join_refuses_escapes() {
        let base = Path::new("/cache/pkg");
        assert_eq!(
            safe_join(base, "assets/footage/a.mov"),
            Some(PathBuf::from("/cache/pkg/assets/footage/a.mov"))
        );
        assert_eq!(
            safe_join(base, "./assets//b.png"),
            Some(PathBuf::from("/cache/pkg/assets/b.png"))
        );
        assert_eq!(safe_join(base, "assets/../../etc/passwd"), None);
        assert_eq!(safe_join(base, "C:\\x.png"), None);
        assert_eq!(safe_join(base, ""), None);
    }

    #[test]
    fn source_keys_include_options() {
        let a = SourceKey {
            path: "a.png".into(),
            options: OpenOptions::default(),
        };
        let b = SourceKey {
            path: "a.png".into(),
            options: OpenOptions::sequence(crate::FrameRate::FPS_24),
        };
        assert_ne!(a, b);
    }
}
