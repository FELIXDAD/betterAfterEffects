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

use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU64, Ordering};
use std::time::Instant;

use parking_lot::Mutex;

use crate::cache::{FrameCache, FrameKey, source_id_for};
use crate::frame::{CpuFrame, FrameRequest, GpuFrame};
use crate::gpu::MediaGpu;
use crate::meta::{MediaInfo, MediaKind};
use crate::source::{MediaError, MediaFormats, MediaSource, OpenOptions, frame_at};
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

/// An opened file.
struct OpenFile {
    /// Cache identity: path, size and modification time at open, and the
    /// open options.
    id: u64,
    info: MediaInfo,
    /// Its decoders: one per playhead for movies, a single one otherwise
    /// (image decoders have no read position).
    sessions: Mutex<Vec<Arc<Session>>>,
}

/// One decoder of a file and where it reads.
struct Session {
    /// The frame last asked of it ([`NOT_ASKED`] before the first), kept
    /// outside the decoder's lock so choosing a decoder never waits for a
    /// decode.
    asked: AtomicI64,
    /// Last use, milliseconds after the library was created.
    used: AtomicU64,
    /// A read-ahead job runs on it.
    reading_ahead: AtomicBool,
    decoder: Mutex<Box<dyn MediaSource>>,
}

const NOT_ASKED: i64 = i64::MIN;

impl Session {
    fn new(decoder: Box<dyn MediaSource>, now: u64) -> Arc<Self> {
        Arc::new(Session {
            asked: AtomicI64::new(NOT_ASKED),
            used: AtomicU64::new(now),
            reading_ahead: AtomicBool::new(false),
            decoder: Mutex::new(decoder),
        })
    }
}

/// Decoders kept per movie: playheads beyond this share the least recently
/// used one (seeking it).
const MAX_SESSIONS: usize = 6;
/// A movie's extra decoders close after this long unused (playback stopped,
/// a layer moved away).
const SESSION_IDLE_MS: u64 = 3000;
/// Read-ahead jobs together fill at most 1 / this of the frame cache, so
/// the frames they decode stay cached until playback takes them (an evicted
/// frame the decoder has passed costs a seek back).
const READ_AHEAD_SHARE: u64 = 2;
/// Most frames one read-ahead job keeps ahead of its playhead.
const READ_AHEAD_FRAMES: u64 = 8;
/// Largest step between two asked frames that still counts as playing on
/// (playback skipping frames to keep up with the clock): it starts a
/// read-ahead job.
const READ_AHEAD_SKIP: i64 = 8;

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
    slots: HashMap<SourceKey, Slot>,
    tick: u64,
}

/// Opened footage shared by everyone who draws frames.
pub struct MediaLibrary {
    formats: MediaFormats,
    cache: Arc<FrameCache>,
    open_limit: usize,
    sources: Mutex<Sources>,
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
    /// A library opening files with `formats` and caching frames in `cache`
    /// (usually the app's `Arc<FrameCache>` resource from
    /// [`MediaModule`](crate::MediaModule)).
    pub fn new(formats: MediaFormats, cache: Arc<FrameCache>) -> Self {
        MediaLibrary {
            formats,
            cache,
            open_limit: DEFAULT_OPEN_LIMIT,
            sources: Mutex::new(Sources::default()),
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

    /// The frame cache.
    pub fn cache(&self) -> &Arc<FrameCache> {
        &self.cache
    }

    fn file(&self, path: &Path, options: &OpenOptions) -> Result<Arc<OpenFile>, MediaError> {
        let key = SourceKey {
            path: path.to_owned(),
            options: *options,
        };
        {
            let mut sources = self.sources.lock();
            let now = self.now();
            if now.saturating_sub(self.swept.load(Ordering::Relaxed)) >= SWEEP_MS {
                self.swept.store(now, Ordering::Relaxed);
                for slot in sources.slots.values() {
                    close_idle(&mut slot.file.sessions.lock(), now);
                }
            }
            sources.tick += 1;
            let tick = sources.tick;
            if let Some(slot) = sources.slots.get_mut(&key) {
                slot.last_used = tick;
                return Ok(slot.file.clone());
            }
        }
        // Open outside the lock: probing a movie can take milliseconds.
        let source = match self.formats.open(path, options) {
            Ok(source) => source,
            Err(error) => {
                self.failed(path, &error);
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
        self.generation
            .load(std::sync::atomic::Ordering::Relaxed)
            .hash(&mut hasher);
        let opened = Arc::new(OpenFile {
            id: hasher.finish(),
            info: source.info().clone(),
            sessions: Mutex::new(vec![Session::new(source, self.now())]),
        });
        let mut sources = self.sources.lock();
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
    /// a new one, else the least recently used (it seeks). `None` only for
    /// [`Pick::Continuing`].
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
        {
            let mut sessions = file.sessions.lock();
            close_idle(&mut sessions, now);
            // Rank: frames to read on (0 = the same frame); a decoder that has
            // not read yet comes after every continuing one.
            let continuing = sessions
                .iter()
                .filter_map(|s| match s.asked.load(Ordering::Relaxed) {
                    NOT_ASKED => Some((window + 1, s)),
                    asked => (0..=window)
                        .contains(&(index - asked))
                        .then_some((index - asked, s)),
                })
                .min_by_key(|(rank, _)| *rank);
            if let Some((_, s)) = continuing {
                return Ok(Some(take(s)));
            }
            if pick == Pick::Continuing {
                return Ok(None);
            }
            if pick == Pick::Any || !movie || sessions.len() >= MAX_SESSIONS {
                let s = sessions
                    .iter()
                    .min_by_key(|s| s.used.load(Ordering::Relaxed))
                    .expect("an open file has a decoder");
                return Ok(Some(take(s)));
            }
        }
        // A new playhead: its own decoder (opened outside the lock).
        let session = Session::new(self.formats.open(path, options)?, now);
        session.asked.store(index, Ordering::Relaxed);
        file.sessions.lock().push(session.clone());
        Ok(Some((session, NOT_ASKED)))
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
        let index = clamp_index(&file.info, frame_at(&file.info, time));
        let key = FrameKey::new(file.id, &FrameRequest { index, ..*request });
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        key.hash(&mut hasher);
        Ok(hasher.finish())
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
        let file = self.file(path, options)?;
        let index = clamp_index(&file.info, frame_at(&file.info, time));
        let request = FrameRequest { index, ..*request };
        let key = FrameKey::new(file.id, &request);
        if let Some(frame) = self.cache.get(&key) {
            return Ok(frame);
        }
        let (session, _) = self
            .session(&file, path, options, index, Pick::Open)?
            .expect("opens a decoder");
        decode(&session, &self.cache, key, &request, gpu).inspect_err(|e| self.failed(path, e))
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
        let file = self.file(path, options)?;
        let index = clamp_index(&file.info, frame_at(&file.info, time));
        let request = FrameRequest { index, ..*request };
        let key = FrameKey::new(file.id, &request);
        let cached = self.cache.get(&key);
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
            None => decode(&session, &self.cache, key, &request, gpu)
                .inspect_err(|e| self.failed(path, e))?,
        };
        // Forward playback, also when it skips frames to keep up with the
        // clock (the decoder reads on through those).
        let forward = asked != NOT_ASKED && (1..=READ_AHEAD_SKIP).contains(&(index - asked));
        if forward
            && file.info.kind == MediaKind::Movie
            && !session.reading_ahead.swap(true, Ordering::Relaxed)
        {
            let video = file.info.video.as_ref();
            let bytes = video.map_or(1, |v| u64::from(v.width) * u64::from(v.height) * 8);
            // The playheads' jobs share part of the cache.
            let playheads = file.sessions.lock().len() as u64;
            let share = self.cache.stats().budget / READ_AHEAD_SHARE;
            let count = (share / (bytes * playheads).max(1)).clamp(1, READ_AHEAD_FRAMES) as i64;
            let last = video
                .and_then(|v| v.frame_count)
                .map_or(i64::MAX, |n| n as i64 - 1);
            let (job, cache, gpu, id) = (session.clone(), self.cache.clone(), gpu.clone(), file.id);
            let spawned = std::thread::Builder::new()
                .name("bae-media-read-ahead".into())
                .spawn(move || read_ahead(&job, &cache, &gpu, id, request, index, count, last));
            if spawned.is_err() {
                session.reading_ahead.store(false, Ordering::Relaxed);
            }
        }
        Ok(frame)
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
        let Ok(file) = self.file(path, options) else {
            return;
        };
        if file.info.kind != MediaKind::Movie {
            return;
        }
        let index = clamp_index(&file.info, frame_at(&file.info, time));
        if self
            .cache
            .contains(&FrameKey::new(file.id, &FrameRequest { index, ..*request }))
        {
            return;
        }
        let (library, path, options, request, gpu) = (
            self.clone(),
            path.to_owned(),
            *options,
            *request,
            gpu.clone(),
        );
        let _ = std::thread::Builder::new()
            .name("bae-media-prefetch".into())
            .spawn(move || {
                let _ = library.frame_at_ahead(&path, &options, &request, time, &gpu);
            });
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
        let file = self.file(path, options)?;
        let (session, _) = self
            .session(&file, path, options, request.index, Pick::Any)?
            .expect("a file has a decoder");
        session.decoder.lock().decode_cpu(request)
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
            self.cache.remove_source(slot.file.id);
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

fn clamp_index(info: &MediaInfo, index: i64) -> i64 {
    match info.video.as_ref().and_then(|v| v.frame_count) {
        Some(count) if count > 0 => index.clamp(0, count as i64 - 1),
        _ => index.max(0),
    }
}

/// How often [`MediaLibrary`] closes idle decoders of every file.
const SWEEP_MS: u64 = 1000;

/// Closes the extra decoders of a file nobody used for [`SESSION_IDLE_MS`]
/// (keeping the most recently used one).
fn close_idle(sessions: &mut Vec<Arc<Session>>, now: u64) {
    if sessions.len() < 2 {
        return;
    }
    let newest = sessions
        .iter()
        .map(|s| s.used.load(Ordering::Relaxed))
        .max()
        .unwrap_or(now);
    sessions.retain(|s| {
        let used = s.used.load(Ordering::Relaxed);
        used == newest
            || now.saturating_sub(used) < SESSION_IDLE_MS
            || s.reading_ahead.load(Ordering::Relaxed)
    });
}

/// Frame `request` of `key` from the cache, else decoded by `session`.
fn decode(
    session: &Session,
    cache: &FrameCache,
    key: FrameKey,
    request: &FrameRequest,
    gpu: &MediaGpu,
) -> Result<GpuFrame, MediaError> {
    let mut decoder = session.decoder.lock();
    // Its read-ahead job may have decoded the frame while this waited (not
    // a second miss in the statistics when it has not).
    if cache.contains(&key)
        && let Some(frame) = cache.get(&key)
    {
        return Ok(frame);
    }
    let frame = decoder.decode_gpu(request, gpu)?;
    cache.insert(key, frame.clone());
    Ok(frame)
}

/// Decodes the `count` frames after `from` (not past `last`) into `cache`,
/// one at a time under the decoder's lock, while its playhead stays near them.
#[allow(clippy::too_many_arguments)]
fn read_ahead(
    session: &Session,
    cache: &FrameCache,
    gpu: &MediaGpu,
    id: u64,
    request: FrameRequest,
    from: i64,
    count: i64,
    last: i64,
) {
    for index in (from + 1)..=(from + count).min(last) {
        // Playback moved away (a seek, a loop): stop.
        let asked = session.asked.load(Ordering::Relaxed);
        if asked == NOT_ASKED || index <= asked || index > asked + count + 1 {
            break;
        }
        let request = FrameRequest { index, ..request };
        let key = FrameKey::new(id, &request);
        if cache.contains(&key) {
            continue;
        }
        if decode(session, cache, key, &request, gpu).is_err() {
            break;
        }
    }
    session.reading_ahead.store(false, Ordering::Relaxed);
}

#[cfg(test)]
mod tests {
    use super::*;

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
