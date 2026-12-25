//! The composition viewer's producer and consumer share only the current
//! request and finished display textures. Rendering never holds the mailbox.
//!
//! Three ordered stages share the same bounded queue. The evaluator can
//! prepare frame N+2 while a second thread builds the graph for N+1 and
//! the render thread encodes N. The UI presents completed frames.

use crate::disk_frames::DiskFrames;
use crate::gpu_preview::{PreviewEffects, PreviewImage, PreviewSources, RenderEngine};
use crate::preview_snapshot::PreviewSnapshot;
use bae_anim::{AttrError, Evaluator, FrameReads};
use bae_app::Resources;
use bae_gpu::{
    GpuContext,
    viewport::{ViewportTextureId, ViewportTextureRegistry},
    wgpu,
};
use bae_model::{FrameRate, PrimPath, Stage, Time, TimeRange};
use bae_render::cache::{FrameCache, FrameKey};
use bae_render::{AnimEvaluator, IRect, OutputTarget, RenderPurpose};
use std::collections::VecDeque;
use std::sync::{Arc, Condvar, Mutex, Weak};
use std::time::{Duration, Instant};

pub(crate) mod idle;
mod kept;
mod lanes;
mod ram;
mod reads;
use kept::Kept;
use lanes::{Coming, Planned, sync_engine, worker};
use ram::RamFrame;
use reads::Reads;

const DEPTH: usize = 3;

/// In a loop longer than RAM holds, only the frames shown this lately go for one
/// that is missing. Those before them play sooner: giving them up as well would
/// soon leave them to be drawn again.
const JUST_SHOWN: i64 = 8;

/// How many frames before it plays one that is missing is drawn again, in a loop
/// of which RAM holds `room` frames and not the other `missing`: so many that all
/// of those are there in time although each takes longer to draw (`pace`) than to
/// show, and a quarter more. At least a quarter of a second, for a frame that
/// takes longer than the others, and one second before the pace is known. With
/// more than half of `room` the next gap would begin before this one is filled.
fn lead(missing: i64, room: i64, pace: Option<Duration>, shows: Duration) -> i64 {
    let second = Duration::from_secs(1).div_duration_f64(shows);
    let frames = pace.map_or(second, |pace| {
        let behind = pace.div_duration_f64(shows) - 1.;
        (missing as f64 * behind * 1.25).max(second / 4.)
    });
    (frames.ceil() as i64).min(room / 2).max(DEPTH as i64)
}

#[derive(Clone, PartialEq, Eq)]
struct SceneKey {
    revision: u64,
    files: u64,
    path: PrimPath,
    resolution: [u32; 2],
    /// The display transform (cached frames are display-converted).
    display: u64,
    scope_source: bool,
    sources: Option<u64>,
    /// [`PlaybackPreview::effects_version`].
    effects: Option<u64>,
    /// Half-float frames in the window's extended range: a 32-bpc project
    /// with HDR previews on a display that has the range (8 and 16 bpc have
    /// no super-whites: their frames stay 8-bit, the memory unchanged).
    float: bool,
}

impl SceneKey {
    fn frame(&self, time: Time) -> FrameKey {
        FrameKey {
            comp: self.path.clone(),
            time,
            request: (u64::from(self.resolution[0]) | (u64::from(self.resolution[1]) << 32))
                ^ (u64::from(self.float) << 62)
                ^ self.display.rotate_left(40),
        }
    }

    /// What differs from `old` (the debug log of a replaced scene).
    fn changes_from(&self, old: &Self) -> String {
        let mut what = Vec::new();
        if self.revision != old.revision {
            what.push("project");
        }
        if self.files != old.files {
            what.push("media files");
        }
        if self.path != old.path {
            what.push("comp");
        }
        if self.resolution != old.resolution {
            what.push("resolution");
        }
        if self.display != old.display {
            what.push("display transform");
        }
        if self.scope_source != old.scope_source {
            what.push("scopes");
        }
        if self.sources != old.sources {
            what.push("layer sources");
        }
        if self.effects != old.effects {
            what.push("effects");
        }
        what.join(", ")
    }

    fn same_view(&self, other: &Self) -> bool {
        self.path == other.path
            && self.resolution == other.resolution
            && self.display == other.display
            && self.scope_source == other.scope_source
            && self.float == other.float
            && self.same_sources(other)
    }

    /// Drawn from the same files with the same effects: else no frame of the
    /// one is good for the other.
    fn same_sources(&self, other: &Self) -> bool {
        self.files == other.files && self.sources == other.sources && self.effects == other.effects
    }
}

struct Scene {
    reads: std::sync::OnceLock<Arc<Reads>>,
    key: SceneKey,
    files: Arc<crate::footage_status::Snapshot>,
    snapshot: PreviewSnapshot,
    sources: Option<PreviewSources>,
    effects: Option<PreviewEffects>,
}

/// The frame on screen. `hold` keeps its texture from being reused for
/// another frame (spare targets are recycled) and tells frames apart: a new
/// frame can arrive in a recycled texture.
pub(crate) struct ShownFrame {
    pub texture: wgpu::Texture,
    pub rect: IRect,
    pub hold: Arc<dyn Send + Sync>,
}

/// A frame of the comp at the viewer's.
struct Slot {
    time: Time,
    errors: Vec<AttrError>,
    /// The frame this one shows the picture of, when it is the same: footage
    /// of 24 frames a second in a comp of 60 is a new picture for two frames
    /// in five.
    same_as: Option<Time>,
    picture: Arc<Picture>,
}

impl std::ops::Deref for Slot {
    type Target = Picture;
    fn deref(&self) -> &Picture {
        &self.picture
    }
}

impl Slot {
    /// The bytes it takes besides those of the frame it repeats.
    fn own_bytes(&self) -> u64 {
        match self.same_as {
            Some(_) => 0,
            None => self.bytes,
        }
    }

    /// The frame at `time` is the same picture.
    fn again(&self, time: Time) -> Arc<Slot> {
        Arc::new(Slot {
            time,
            errors: self.errors.clone(),
            same_as: Some(self.same_as.unwrap_or(self.time)),
            picture: self.picture.clone(),
        })
    }
}

/// What a frame shows, as a texture of the interface.
struct Picture {
    channels: Option<Arc<crate::gpu_preview::ChannelFrame>>,
    registry: Arc<ViewportTextureRegistry>,
    id: ViewportTextureId,
    rect: IRect,
    bytes: u64,
    source: Option<bae_render::GpuImage>,
    /// The published texture (the Info panel and snapshots read it).
    texture: wgpu::Texture,
    /// Its target, handed to [`Spares`] when the frame is dropped.
    target: Option<OutputTarget>,
    spares: Arc<Mutex<Spares>>,
    /// Its content key as drawn (0: unknown): kept through an edit that does
    /// not change it ([`bae_render::FrameCache::suspect_with`]).
    content_key: u64,
}

impl Drop for Picture {
    fn drop(&mut self) {
        self.registry.remove(self.id);
        if let Some(target) = self.target.take() {
            self.spares.lock().unwrap().give(target);
        }
    }
}

impl Picture {
    fn image(&self) -> Option<PreviewImage> {
        Some(PreviewImage {
            viewport: self.id,
            handle: self.registry.display_handle(self.id)?,
            rect: self.rect,
        })
    }
}

/// Spare output targets kept at most (a 4K target is 33 MB).
const MAX_SPARES: usize = 3;
/// Spare targets allocated while the viewer is idle, so live playback renders
/// into them instead of allocating.
const PREALLOC_SPARES: usize = 2;
/// A dropped frame's target is reused after this: the viewer no longer
/// draws it.
const REUSE_AFTER: Duration = Duration::from_millis(100);

/// Output targets of dropped frames, and targets allocated while idle,
/// rendered into again instead of allocating a whole frame during playback:
/// allocating a 4K target there stalled the first live frame after the
/// prefetched ones by 18–20 ms (the driver growing its heap).
#[derive(Default)]
struct Spares {
    targets: VecDeque<(Instant, OutputTarget, bae_render::cache::RetainedGpuBytes)>,
    /// The frame size spares are made in (the last frame rendered).
    size: Option<[u32; 2]>,
    /// The frames are half floats (HDR previews), else RGBA8.
    float: bool,
}

impl Spares {
    /// The size and format of the frames made now.
    fn follow(&mut self, target: &OutputTarget) {
        self.size = Some(target.size());
        self.float = target.view().texture().format() == wgpu::TextureFormat::Rgba16Float;
    }

    fn format(&self) -> wgpu::TextureFormat {
        if self.float {
            wgpu::TextureFormat::Rgba16Float
        } else {
            wgpu::TextureFormat::Rgba8Unorm
        }
    }

    /// Bytes of a frame of `size`.
    fn bytes(&self, [w, h]: [u32; 2]) -> u64 {
        u64::from(w) * u64::from(h) * if self.float { 8 } else { 4 }
    }

    /// `target` has the frames' size and format.
    fn fits(&self, target: &OutputTarget) -> bool {
        Some(target.size()) == self.size && target.view().texture().format() == self.format()
    }

    fn give(&mut self, target: OutputTarget) {
        if self.targets.len() < MAX_SPARES
            && self.fits(&target)
            && let Some(charge) =
                bae_render::cache::RetainedGpuBytes::claim(self.bytes(target.size()))
        {
            self.targets.push_back((Instant::now(), target, charge));
        }
    }

    /// A spare the viewer no longer draws.
    fn take(&mut self) -> Option<OutputTarget> {
        self.size?;
        let format = self.format();
        let size = self.size;
        self.targets.retain(|(_, t, _)| {
            Some(t.size()) == size
                && t.view().texture().format() == format
                && bae_render::cache::RetainedGpuBytes::within_budget()
        });
        if self.targets.front()?.0.elapsed() < REUSE_AFTER {
            return None;
        }
        self.targets.pop_front().map(|(_, t, _)| t)
    }

    /// The size and format to allocate another spare in, while fewer than
    /// [`PREALLOC_SPARES`] are ready.
    fn wanted(
        &self,
    ) -> Option<(
        [u32; 2],
        wgpu::TextureFormat,
        bae_render::cache::RetainedGpuBytes,
    )> {
        let size = self.size?;
        if self.targets.len() >= PREALLOC_SPARES {
            return None;
        }
        let charge = bae_render::cache::RetainedGpuBytes::claim(self.bytes(size))?;
        Some((size, self.format(), charge))
    }

    /// A target allocated ahead (usable at once).
    fn add(&mut self, target: OutputTarget, charge: bae_render::cache::RetainedGpuBytes) {
        let ready = Instant::now()
            .checked_sub(REUSE_AFTER)
            .unwrap_or_else(Instant::now);
        if self.targets.len() < MAX_SPARES && self.fits(&target) {
            self.targets.push_back((ready, target, charge));
        }
    }
}

struct Demand {
    preview_fps: f64,
    scene: Arc<Scene>,
    /// The playhead.
    at: Time,
    /// What to draw, in this order.
    times: Vec<Time>,
    /// The initial entries are needed for display; the remainder only for caching.
    display_times: usize,
    /// The full-screen viewer draws on the same GPU queue as the renderer.
    present_on_submit: bool,
    /// While playing, how far beyond the playhead the frames are known to be
    /// at hand ([`Mailbox::next_missing`]).
    fill_index: i64,
    /// The first missing one before `fill_index` there was no room for yet.
    passed: Option<i64>,
    /// Every frame in RAM is one of `range` as it is now: none can go without
    /// being drawn again ([`Mailbox::spare`]).
    settled: bool,
    /// Background range and ordering, used after visible frames are ready.
    idle: Option<idle::Plan>,
    idle_index: i64,
    /// A visible viewer renews this allowance on repaint. Hidden tabs stop requesting work.
    idle_allowance: usize,
    range: TimeRange,
    looping: bool,
    reverse: bool,
    skip: u32,
    rate: FrameRate,
    repaint: egui::Context,
}

impl Demand {
    /// One picture is asked for: nothing plays.
    fn stands_still(&self) -> bool {
        self.range.duration() <= self.rate.frame_duration()
    }

    /// The `n`th frame from the playhead on, in the direction it plays.
    fn beyond(&self, n: i64) -> Option<Time> {
        let (first, end) = (
            self.rate.time_to_frame(self.range.start),
            self.rate.time_to_frame(self.range.end),
        );
        let ahead = n * (i64::from(self.skip) + 1);
        let at = self.rate.time_to_frame(self.at);
        let mut frame = if self.reverse { at - ahead } else { at + ahead };
        if !(first..end).contains(&frame) {
            if !self.looping {
                return None;
            }
            frame = first + (frame - first).rem_euclid(end - first);
        }
        Some(self.rate.frame_to_time(frame))
    }

    /// The times to look at for what playback shows within a second of
    /// `time` ([`landmarks`]).
    fn soon(&self, time: Time) -> Vec<Time> {
        if self.stands_still() {
            return Vec::new();
        }
        let frame = |t| self.rate.time_to_frame(t);
        let half = (self.preview_fps / 2.).round().max(1.) as i64;
        let range = frame(self.range.start)..frame(self.range.end);
        landmarks(frame(time), range, half, self.reverse, self.looping)
            .into_iter()
            .map(|frame| self.rate.frame_to_time(frame))
            .collect()
    }

    /// How many frames the playhead has to go to the one at `time`; negative
    /// when it has passed it and does not come back.
    fn until(&self, time: Time) -> i64 {
        let frame = |t| self.rate.time_to_frame(t);
        let ahead = frame(time) - frame(self.at);
        let ahead = if self.reverse { -ahead } else { ahead };
        if self.looping {
            ahead.rem_euclid(frame(self.range.duration()).max(1))
        } else {
            ahead
        }
    }
}

/// The frames to look at for what shows within a second of the one at `at`,
/// playing `range` with `half` frames in half a second; nearest first. They
/// are half a second apart at most and always the same ones, with the last
/// frame: each is looked at once, however many frames come before it.
fn landmarks(
    at: i64,
    range: std::ops::Range<i64>,
    half: i64,
    reverse: bool,
    looping: bool,
) -> Vec<i64> {
    let (first, last) = (range.start, range.end - 1);
    let (mut at, mut far) = (at, 0);
    let mut marks = Vec::new();
    loop {
        let past = if reverse { at <= first } else { at >= last };
        let next = match (past, reverse) {
            (true, _) if !looping => break,
            (true, true) => last,
            (true, false) => first,
            (false, true) => first + (at - 1 - first).div_euclid(half) * half,
            (false, false) => first + ((at - first).div_euclid(half) + 1) * half,
        }
        .clamp(first, last);
        far += if past { 1 } else { (next - at).abs() };
        if far > 2 * half || marks.contains(&next) {
            break;
        }
        marks.push(next);
        at = next;
    }
    marks
}

struct DisplayCache {
    frames: FrameCache<Arc<Slot>>,
    ram: FrameCache<Arc<RamFrame>>,
    /// The budget `ram` counts against with the other viewers' RAM frames:
    /// the app's ([`bae_media::memory::preview_ram`]), set by every viewer
    /// from the same preferences. Tests run side by side, each with
    /// preferences of its own: there every viewer has a budget of its own,
    /// or one reserving all the memory for other programs (a disk cache
    /// test) left every other test's RAM cache no room while it ran.
    ram_budget: &'static bae_media::memory::SharedBudget,
    /// The frames of what no viewer shows, against the same budget (tests:
    /// this viewer's own).
    kept: Arc<Kept>,
    /// The memory to leave to others, as [`ram_budget_now`] takes it.
    reserve: (i64, bool),
    /// The render queue's picture is shown instead ([`PlaybackPreview::rest`]).
    rests: bool,
    /// Requested frames that could be displayed but could not be cached in RAM.
    uncached: Vec<Time>,
    scene: Option<SceneKey>,
    revision: u64,
    /// `bae_media::memory::epoch` the cache last followed.
    memory_epoch: u64,
    /// Tests: [`PlaybackPreview::own_gpu_budget`].
    #[cfg(test)]
    own_gpu: bool,
}

impl Default for DisplayCache {
    fn default() -> Self {
        #[cfg(not(test))]
        let (ram_budget, kept) = {
            // Gone with the last viewer.
            static KEPT: Mutex<Weak<Kept>> = Mutex::new(Weak::new());
            let budget = bae_media::memory::preview_ram();
            let mut one = KEPT.lock().unwrap();
            let kept = one.upgrade().unwrap_or_else(|| Arc::new(Kept::new(budget)));
            *one = Arc::downgrade(&kept);
            (budget, kept)
        };
        #[cfg(test)]
        let (ram_budget, kept) = {
            let budget: &'static bae_media::memory::SharedBudget =
                Box::leak(Box::new(bae_media::memory::SharedBudget::new(0)));
            (budget, Arc::new(Kept::new(budget)))
        };
        Self {
            // Counts against the budget every viewer's frames share.
            frames: FrameCache::shared(64 << 20),
            ram: FrameCache::shared_in(0, ram_budget),
            ram_budget,
            kept,
            reserve: (0, false),
            rests: false,
            uncached: Vec::new(),
            scene: None,
            revision: 1,
            memory_epoch: 0,
            #[cfg(test)]
            own_gpu: false,
        }
    }
}

impl DisplayCache {
    /// Follows the project and what the viewer shows to `key`. On the UI
    /// thread: what takes longer with more frames is left to
    /// [`DisplayCache::tidy`]. Whether something is.
    fn sync(&mut self, stage: &Stage, key: &SceneKey, gpu_budget: u64, ram_budget: u64) -> bool {
        self.fit(gpu_budget, ram_budget);
        self.kept.follow(stage, key);
        if self.scene.as_ref() == Some(key) {
            return self.is_untidy();
        }
        self.uncached.clear();
        let previous = self.scene.replace(key.clone());
        let edits = previous.as_ref().and_then(|old| {
            let drawn = old.same_sources(key);
            drawn.then(|| kept::edits_since(stage, old.revision))?
        });
        // Frames an edit may have changed stay, checked by their content key
        // before they are shown again: an edit that changes nothing drawn
        // (an empty layer, a hidden one) keeps them all.
        for edit in edits.iter().flatten() {
            self.frames.edited(edit);
            self.ram.edited(edit);
        }
        if edits.is_none() {
            ram::free_slots(self.frames.take_all());
            ram::free(self.ram.take_all());
        }
        if let Some(mut old) = previous.filter(|old| !old.same_view(key)) {
            // Another comp, or this one at another resolution: its frames are
            // there again when it is shown again.
            ram::free_slots(self.frames.take_all());
            old.revision = key.revision;
            self.put_aside(old);
        }
        if self.ram.stats().entries == 0
            && let Some(frames) = self.kept.take(key)
        {
            tracing::debug!(
                "preview: {} at {:?} is back, {} frames in RAM",
                key.path,
                key.resolution,
                frames.stats().entries
            );
            self.ram = frames;
            self.ram.resize(ram_budget);
        }
        // Of most comps, all of them.
        self.frames.check(AT_ONCE);
        self.ram.check(AT_ONCE);
        let _ = stage.changes_since(stage.revision());
        self.revision += 1;
        self.is_untidy()
    }

    /// Keeps the cached frames within these bytes: those beyond them go in
    /// [`DisplayCache::tidy`].
    fn fit(&mut self, gpu_budget: u64, ram_budget: u64) {
        // GPU Preview Cache is what all viewers' frames share together.
        bae_media::memory::rendered().set_budget(gpu_budget);
        self.resize_ram(ram_budget);
        let budget = gpu_budget.min(64 << 20);
        if self.frames.stats().budget != budget {
            self.frames.set_budget(budget);
            self.revision += 1;
        }
        let epoch = bae_media::memory::epoch();
        if self.memory_epoch != epoch {
            self.memory_epoch = epoch;
            self.frames.fit();
            self.revision += 1;
        }
    }

    /// With a smaller budget (the system has less free: an AE plug-in's runners
    /// rendering ahead) the frames beyond it go in [`DisplayCache::tidy`].
    fn resize_ram(&mut self, mut budget: u64) {
        if self.rests && bae_media::memory::tight() {
            // An export needs it.
            budget = budget.min(RAM_BLOCK);
        }
        self.ram_budget.set_budget(budget);
        let old = self.ram.stats().budget;
        if old == budget {
            return;
        }
        self.ram.resize(budget);
        tracing::debug!("preview RAM budget {} → {} MiB", old >> 20, budget >> 20);
        self.uncached.clear();
        self.revision += 1;
    }

    /// Whether there is work for [`DisplayCache::tidy`] or [`Kept::check`].
    fn is_untidy(&self) -> bool {
        let edits = self.frames.has_edits() || self.ram.has_edits() || self.kept.has_edits();
        edits || !self.ram_budget.fits(0)
    }

    /// The frames of `view`, on screen until now, are kept for later.
    fn put_aside(&mut self, view: SceneKey) {
        let empty = FrameCache::shared_in(self.ram.stats().budget, self.ram_budget);
        let frames = std::mem::replace(&mut self.ram, empty);
        self.kept.put(view, frames);
    }

    /// Bytes the frames on screen may take: those of the others make room.
    fn room(&self) -> u64 {
        let free = self.ram.capacity().saturating_add(self.kept.bytes());
        free.min(self.ram.stats().budget)
    }

    /// Makes room for `bytes` more in RAM. The frames of what is not on
    /// screen go first; then, while it plays, those playback needs last, else
    /// the least recently used. `None`: not all of it yet, to be called
    /// again. `false`: all that is left plays sooner than the frame (at
    /// `time`) the room is for. Before the others go for that one those that
    /// are to be drawn again anyway, from before an edit (none if `settled`).
    fn make_room(
        &mut self,
        order: Option<PlayOrder>,
        time: Option<Time>,
        settled: bool,
        bytes: u64,
    ) -> Option<bool> {
        if bytes > self.ram.stats().budget {
            return Some(true);
        }
        let started = Instant::now();
        if !self.kept.make_room(bytes, AT_ONCE) {
            return None;
        }
        while started.elapsed() < AT_ONCE {
            if !self.ram.is_over(bytes) {
                return Some(true);
            }
            let playing = order.zip(self.scene.as_ref());
            let last = playing.and_then(|(order, scene)| {
                let last = order.last(&self.ram, scene)?;
                let sooner = |t| time.is_some_and(|time| order.rank(t) <= order.rank(time));
                let stale = (time.is_some() && !settled && !order.rank(last).0)
                    .then(|| order.last_stale(&self.ram, scene))
                    .flatten();
                let last = stale.filter(|t| !sooner(*t)).unwrap_or(last);
                Some((scene.frame(last), sooner(last)))
            });
            match last {
                Some((_, true)) => return Some(false),
                Some((key, false)) => self.ram.remove(&key),
                None if self.ram.drop_oldest() => {}
                None => return Some(true),
            }
        }
        None
    }

    /// The work [`DisplayCache::sync`] left, a part of it; whether there is
    /// more.
    fn tidy(&mut self, order: Option<PlayOrder>) -> bool {
        // Memory another program waits for comes before the edits.
        let before = self.ram.stats().entries;
        let fits = self.make_room(order, None, false, 0).is_some();
        let dropped = before - self.ram.stats().entries;
        if dropped > 0 {
            self.revision += 1;
            tracing::info!(
                "preview RAM budget {} MiB: {dropped} cached frames dropped{}",
                self.ram.stats().budget >> 20,
                if order.is_some() { " (playing)" } else { "" }
            );
        }
        if !fits {
            return true;
        }
        let mut more = !self.frames.check(AT_ONCE);
        if !more && self.ram.has_edits() {
            more = !self.ram.check(AT_ONCE);
            self.revision += 1;
        }
        more
    }
}

/// How long frames are dropped, or compared with an edit, at once: the UI
/// thread waits for it.
const AT_ONCE: Duration = Duration::from_micros(200);

/// Preferences ▸ Memory & CPU: the GPU Preview Cache in MiB, the RAM left to other
/// programs in GB and whether the user set that.
fn memory_prefs(resources: &Resources) -> (i64, i64, bool) {
    resources
        .get::<Arc<bae_prefs::PrefsStore>>()
        .map_or((512, 0, false), |store| {
            let prefs = store.current();
            (
                prefs.int(bae_prefs::keys::PREVIEW_CACHE_MIB),
                prefs.int(bae_prefs::keys::RAM_RESERVED_GB),
                prefs.explicit_ram_reserved_gb().is_some(),
            )
        })
}

/// Where a layer the project just gained shows, in its comp's time (AE
/// redraws only those frames); `None` for other prims and for a soloed
/// layer, which hides the comp's other layers everywhere.
fn new_layer_span(stage: &Stage, path: &PrimPath) -> Option<TimeRange> {
    let view = stage.prim(path)?;
    let solo = bae_motion::query::static_value(&view, "solo").and_then(|v| v.as_bool());
    if !view.is_a(&bae_model::PrimType::LAYER) || solo == Some(true) {
        return None;
    }
    let timing = bae_motion::query::layer_timing(stage, path);
    Some(TimeRange::new(timing.in_point, timing.out_point))
}

/// Where playback stands, to tell which RAM preview frames it needs last.
#[derive(Clone, Copy, Debug)]
struct PlayOrder {
    at: Time,
    range: TimeRange,
    looping: bool,
    reverse: bool,
}

impl PlayOrder {
    /// Playing `range` from `at` (a range of one frame: the viewer is
    /// parked, and the least recently used frames go first as ever).
    fn playing(
        at: Time,
        range: TimeRange,
        looping: bool,
        reverse: bool,
        rate: FrameRate,
    ) -> Option<Self> {
        (range.duration() > rate.frame_duration()).then_some(Self {
            at,
            range,
            looping,
            reverse,
        })
    }

    /// Where `d`'s playback stands (its first frame is the playhead's).
    fn of(d: &Demand) -> Option<Self> {
        Self::playing(d.at, d.range, d.looping, d.reverse, d.rate)
    }

    /// The time in `cache` playback of `scene` needs last. (Those before the
    /// range, in it before and after the playhead, and after it, are each in
    /// their order already.)
    fn last<T>(&self, cache: &FrameCache<T>, scene: &SceneKey) -> Option<Time> {
        let like = scene.frame(self.at);
        let (start, end) = (self.range.start, self.range.end);
        let before = |t: Time| Time(t.0.saturating_sub(1));
        let after = |t: Time| Time(t.0.saturating_add(1));
        let first = |from, to| cache.times(&like, from..=to).next();
        let last = |from, to| cache.times(&like, from..=to).next_back();
        let ends = [
            first(Time::MIN, before(start)),
            last(end, Time::MAX),
            first(start, before(self.at)),
            last(start, before(self.at)),
            first(after(self.at), before(end)),
            last(self.at, before(end)),
        ];
        ends.into_iter().flatten().max_by_key(|&t| self.rank(t))
    }

    /// The last of those from before an edit.
    fn last_stale<T>(&self, cache: &FrameCache<T>, scene: &SceneKey) -> Option<Time> {
        let mut last: Option<Time> = None;
        for t in cache
            .times(&scene.frame(self.at), Time::MIN..=Time::MAX)
            .rev()
        {
            let later = last.is_none_or(|last| self.rank(t) > self.rank(last));
            if later && cache.suspect(&scene.frame(t)).is_some() {
                last = Some(t);
            }
        }
        last
    }

    /// How late playback reaches `t` (higher: later). Frames it does not
    /// reach (behind the playhead without looping, outside the range) come
    /// after all others, the farthest from the playhead last.
    fn rank(&self, t: Time) -> (bool, i64) {
        let (t, at) = (t.flicks(), self.at.flicks());
        let (start, end) = (self.range.start.flicks(), self.range.end.flicks());
        let ahead = if self.reverse { at - t } else { t - at };
        if !(start..end).contains(&t) {
            (true, ahead.abs())
        } else if ahead >= 0 {
            (false, ahead)
        } else if self.looping {
            (false, ahead + (end - start))
        } else {
            (true, -ahead)
        }
    }
}

/// A frame the viewer can show.
struct Ready {
    slot: Arc<Slot>,
    /// Drawn from the project as it is now. When edits follow one another
    /// faster than frames are drawn, one that was on its way is shown in its
    /// turn all the same ([`Mailbox::followed`]), but it is neither kept nor
    /// shown once playback stops.
    current: bool,
}

impl std::ops::Deref for Ready {
    type Target = Slot;
    fn deref(&self) -> &Slot {
        &self.slot
    }
}

#[derive(Default)]
struct Mailbox {
    cache: DisplayCache,
    demand: Option<Demand>,
    ready: VecDeque<Ready>,
    /// A frame of the project as it is now was shown since the last edit. An
    /// edit that comes before one was (another person dragging a value in a
    /// shared project, many edits a second) lets the frames on their way
    /// through: starting over at each stopped playback for as long as they
    /// went on.
    followed: bool,
    /// Only an overlapping stream of edits may display an older in-flight
    /// result. A single edit must not flash the previous slider value.
    allow_old: bool,
    queued: Vec<Time>,
    /// Those of them drawn only for RAM ([`Mailbox::next_missing`]).
    for_ram: Vec<Time>,
    /// Beyond those, the frames being prepared until their turn comes.
    ahead: Vec<Time>,
    /// Frames being prepared at once at most ([`lanes::lane_count`]).
    lanes: usize,
    /// Processor time the lanes had for a frame, and how long it took.
    worked: Vec<(Duration, Duration)>,
    /// How long a frame takes while others are being drawn, from one done to the
    /// next, and when the last one was if others were.
    pace: Option<Duration>,
    done: Option<Instant>,
    /// Tests: `pace` was set and stays.
    #[cfg(test)]
    paced: bool,
    /// How long a lane that knew the comp took for its last frame: evaluated
    /// and planned.
    work: Option<(u64, Duration)>,
    /// Frames going from RAM to the GPU ([`upload_worker`]).
    uploading: Vec<Time>,
    failed: Vec<Time>,
    epoch: u64,
    /// The epoch the present scrub began with: the playhead only moved since,
    /// so a picture of one after it is late, not wrong.
    scrub_from: u64,
    /// The newest such picture, until the viewer has shown it.
    late: Option<Arc<Slot>>,
    shutdown: bool,
    /// The worker is restoring the project (seconds on a large one).
    preparing: bool,
}

enum Work {
    Render(Arc<Scene>, Time, i64),
    /// Evaluate it and build its graph; it is drawn when its turn comes.
    Prepare(Arc<Scene>, Time, i64),
    CheckMore,
    Wait,
}

impl Mailbox {
    /// [`Demand::soon`] of what is asked for now.
    fn soon(&self, time: Time) -> Vec<Time> {
        self.demand.as_ref().map_or_else(Vec::new, |d| d.soon(time))
    }

    /// The frames drawn after the one at `at`, in the order of
    /// [`Mailbox::next_frame`]: jobs already queued, the pictures the viewer
    /// asked for, then every frame from the playhead on that is missing. The
    /// renderer usually works on the last one asked for, so without those
    /// there would be nothing to read ahead.
    fn sequence_playback(&self, at: Time) -> bae_media::sequence::SequencePlayback {
        use bae_media::sequence::SequencePlayback;
        let mut schedule = SequencePlayback {
            at,
            fps: 0.,
            speed: 0.,
            upcoming: Vec::new(),
        };
        let Some(d) = self
            .demand
            .as_ref()
            .filter(|d| d.range.duration() > d.rate.frame_duration())
        else {
            return schedule;
        };
        schedule.fps = d.preview_fps / (1. + f64::from(d.skip));
        schedule.speed = d.preview_fps / d.rate.as_f64();
        let mut add = |time: Time| {
            let offset = time - at;
            if time != at && !schedule.upcoming.contains(&offset) {
                schedule.upcoming.push(offset);
            }
            schedule.upcoming.len() < SequencePlayback::AHEAD
        };
        for &time in self.queued.iter().skip_while(|t| **t != at) {
            add(time);
        }
        let asked = d.times.iter().copied();
        // Not far beyond what is cached already: this runs for every frame.
        let reach = self.reach(d);
        let reach = reach.map_or(i64::MAX, |r| r.frames.max(r.at_once.min(r.in_place)));
        let from = d.passed.unwrap_or(d.fill_index);
        let beyond = (from..reach).take(256).map_while(|n| d.beyond(n));
        for time in asked.chain(beyond) {
            if self.missing(d, time) && !add(time) {
                break;
            }
        }
        schedule
    }

    /// Whether the frame at `time` is not in RAM, nor on its way there.
    fn missing(&self, d: &Demand, time: Time) -> bool {
        !self.cache.ram.contains(&d.scene.key.frame(time))
            && !self.cache.uncached.contains(&time)
            && !self.queued.contains(&time)
            && !self.failed.contains(&time)
    }

    /// Whatever is on its way is not wanted any more.
    fn start_over(&mut self) {
        self.epoch += 1;
        self.done = None;
        self.scrub_from = self.epoch;
        self.late = None;
    }

    /// The playhead was dragged on while a frame of `epoch` was drawn. It
    /// shows all the same: on a slow disk each takes longer than the pointer
    /// takes to the next one, and nothing else would show before it rests.
    fn is_late(&self, epoch: u64) -> bool {
        (self.scrub_from..self.epoch).contains(&epoch)
    }

    /// The frame at `time` is done: how long one takes ([`lead`]).
    fn one_done(&mut self, time: Time, now: Instant) {
        #[cfg(test)]
        if self.paced {
            return;
        }
        if let Some(last) = self.done {
            let took = now.saturating_duration_since(last);
            self.pace = Some(self.pace.map_or(took, |pace| (pace * 3 + took) / 4));
        }
        let more = self.queued.iter().any(|t| *t != time);
        self.done = more.then_some(now);
    }

    /// Whether `scene` is what is asked for now: its frames may be kept.
    fn is_current(&self, scene: &Scene) -> bool {
        let demand = self.demand.as_ref();
        demand.is_some_and(|d| d.scene.key == scene.key)
    }

    /// The next picture the viewer asked for that is in RAM.
    fn next_upload(&mut self) -> Option<(Arc<Scene>, Time, Arc<RamFrame>)> {
        let d = self.demand.as_ref()?;
        let time = d.times[..d.display_times].iter().copied().find(|&t| {
            self.cache.ram.contains(&d.scene.key.frame(t))
                && !self.shows_or_uploads(d, t)
                && !self.queued.contains(&t)
                && !self.failed.contains(&t)
        })?;
        let scene = d.scene.clone();
        let frame = self.cache.ram.get(&scene.key.frame(time))?.clone();
        self.uploading.push(time);
        Some((scene, time, frame))
    }

    fn shows_or_uploads(&self, d: &Demand, time: Time) -> bool {
        self.cache.frames.contains(&d.scene.key.frame(time))
            || self.ready.iter().any(|s| s.time == time)
            || self.uploading.contains(&time)
    }

    /// The next frame to draw, in the order they are played; with [`DEPTH`]
    /// of them on their way, the next to prepare for later.
    fn next_frame(&mut self) -> Work {
        if self.queued.len() < DEPTH {
            return self.next_wanted(false);
        }
        if self.lanes < 2 || self.ahead.len() >= self.lanes {
            return Work::Wait;
        }
        match self.next_wanted(true) {
            Work::Render(scene, time, stride) => Work::Prepare(scene, time, stride),
            work => work,
        }
    }

    /// The next frame that is not at hand nor drawn; `beyond` those being
    /// prepared.
    fn next_wanted(&mut self, beyond: bool) -> Work {
        let Some(d) = self.demand.as_ref() else {
            return Work::Wait;
        };
        let needed = |t: Time, display: bool| {
            let available = self.cache.ram.contains(&d.scene.key.frame(t))
                || if display {
                    self.shows_or_uploads(d, t)
                } else {
                    self.cache.uncached.contains(&t)
                };
            !available
                && !self.queued.contains(&t)
                && !self.failed.contains(&t)
                && !(beyond && self.ahead.contains(&t))
        };
        if let Some((_, &time)) = d
            .times
            .iter()
            .enumerate()
            .find(|&(i, &t)| needed(t, i < d.display_times))
        {
            self.for_ram.retain(|t| *t != time);
            return Work::Render(
                d.scene.clone(),
                time,
                (i64::from(d.skip) + 1) * if d.reverse { -1 } else { 1 },
            );
        }
        if beyond {
            return self.next_missing(true);
        }
        // The playhead stayed on a frame from before an edit: as it is now.
        let time = d.at;
        if self.ready.iter().any(|s| s.time == time && !s.current)
            && !self.cache.frames.contains(&d.scene.key.frame(time))
            && !self.queued.contains(&time)
            && !self.failed.contains(&time)
        {
            return Work::Render(d.scene.clone(), time, 1);
        }
        let Some(plan) = d.idle else {
            return self.next_missing(false);
        };
        if d.idle_allowance == 0 {
            return Work::Wait;
        }
        let stats = self.cache.ram.stats();
        // Frames that repeat a picture take none.
        let average = stats.bytes.checked_div(stats.entries as u64);
        let bytes = average.or_else(|| self.ready.back().map(|s| s.bytes));
        let Some(bytes) = bytes.filter(|b| *b > 0) else {
            return Work::Wait;
        };
        let capacity = self.cache.room() / bytes;
        // Check long runs of already-cached frames in batches. The UI shares
        // this lock to post immediate requests, which always take precedence.
        let (mut index, mut allowance) = (d.idle_index, d.idle_allowance);
        let mut work = Work::CheckMore;
        for _ in 0..64 {
            let frame = Some(index).filter(|i| (*i as u64) < capacity);
            let Some(frame) = frame.and_then(|i| plan.frame(i)) else {
                work = Work::Wait;
                break;
            };
            index += 1;
            let time = d.rate.frame_to_time(frame);
            if needed(time, false) {
                allowance -= 1;
                work = Work::Render(d.scene.clone(), time, 1);
                break;
            }
        }
        if let Some(d) = &mut self.demand {
            (d.idle_index, d.idle_allowance) = (index, allowance);
        }
        work
    }
}

/// How far from the playhead on frames are drawn for RAM.
struct Reach {
    /// All that are missing among so many, as soon as there is `room` for one:
    /// `false` until the playhead moved on.
    frames: i64,
    room: bool,
    /// All that are missing among so many, at once: frames that can go without
    /// being drawn again make room for them ([`Mailbox::spare`]).
    at_once: i64,
    /// Among so many, those RAM still has as they were before an edit: they
    /// take the place of those.
    in_place: i64,
    /// RAM is full, and none of its frames can go without being drawn again.
    settled: bool,
}

impl Mailbox {
    /// [`Reach`] now; `None` before any frame's size is known.
    ///
    /// A loop that RAM holds is drawn as a whole, as soon as possible. In a
    /// longer one some frames are always missing, and each one drawn costs one
    /// that plays again later: drawn as soon as possible, one frame went for
    /// each shown and the whole loop was drawn again each time over, however
    /// little of it was missing. Drawn only so long before they play as it
    /// takes ([`lead`]), about as many are drawn as are missing.
    fn reach(&self, d: &Demand) -> Option<Reach> {
        let ram = &self.cache.ram;
        let (stats, capacity) = (ram.stats(), self.cache.room());
        let average = stats.bytes.checked_div(stats.entries as u64);
        let bytes = average.or_else(|| self.ready.back().map(|s| s.bytes));
        let bytes = bytes.filter(|b| *b > 0)?;
        let stride = i64::from(d.skip) + 1;
        let frames = d.rate.time_to_frame(d.range.end) - d.rate.time_to_frame(d.range.start);
        let frames = frames / stride;
        // Not quite all of it: copies on their way need room too.
        let room = (capacity / bytes).saturating_sub(DEPTH as u64);
        let room = room.min(i64::MAX as u64) as i64;
        let coming = self.queued.len() as u64 + 1;
        let free = capacity.saturating_sub(stats.bytes) / bytes;
        if !d.looping || frames <= room || free >= coming {
            let frames = frames.min(room);
            return Some(Reach {
                frames,
                room: true,
                at_once: frames,
                in_place: frames,
                settled: false,
            });
        }
        let shows = Duration::from_secs_f64(stride as f64 / d.preview_fps.max(1.));
        let shown = |n: &i64| {
            let time = d.beyond(-n);
            time.is_some_and(|t| ram.contains(&d.scene.key.frame(t)))
        };
        let shown = (1..=JUST_SHOWN).filter(shown).count() as u64;
        // One goes for each that is coming.
        let spare = if d.settled { vec![] } else { self.spare(d) };
        Some(Reach {
            frames: lead(frames - room, room, self.pace, shows),
            room: free + shown >= coming,
            at_once: spare.get(self.queued.len()).copied().unwrap_or(0),
            in_place: room,
            settled: spare.is_empty(),
        })
    }

    /// The frames in RAM that can go without being drawn again for it: those that
    /// do not play, and those from before an edit. How many frames beyond the
    /// playhead each is, the last one first.
    fn spare(&self, d: &Demand) -> Vec<i64> {
        let ram = &self.cache.ram;
        let Some(order) = PlayOrder::of(d) else {
            return vec![];
        };
        let far = |t: Time| match order.rank(t) {
            (true, _) => Some(i64::MAX),
            (false, late) => {
                let stale = ram.suspect(&d.scene.key.frame(t)).is_some();
                stale.then(|| d.rate.time_to_frame(Time(late)) / (i64::from(d.skip) + 1))
            }
        };
        let like = d.scene.key.frame(d.at);
        let cached = ram.times(&like, Time::MIN..=Time::MAX);
        let mut spare: Vec<i64> = cached.filter_map(far).collect();
        spare.sort_unstable_by_key(|n| std::cmp::Reverse(*n));
        spare
    }

    /// The next frame of the loop that is not in RAM, from the playhead on,
    /// once the pictures due next are at hand: those the display steps over,
    /// and what comes later (a light stretch makes up for a heavy one). As
    /// many as [`Mailbox::reach`] says: the frames behind the playhead make
    /// room.
    fn next_missing(&mut self, beyond: bool) -> Work {
        let queued = &self.queued;
        self.for_ram.retain(|t| queued.contains(t));
        let Some(d) = &self.demand else {
            return Work::Wait;
        };
        if d.stands_still() || d.display_times < d.times.len() {
            return Work::Wait;
        }
        let Some(reach) = self.reach(d) else {
            return Work::Wait;
        };
        let stride = i64::from(d.skip) + 1;
        let ram = &self.cache.ram;
        // Those being prepared are not drawn yet: they need no room.
        let frames = if reach.room || beyond {
            reach.frames
        } else {
            0
        };
        let frames = frames.max(reach.at_once);
        let may = |n: i64, t: Time| n < frames || ram.suspect(&d.scene.key.frame(t)).is_some();
        let mut passed = d.passed.filter(|n| beyond || *n >= frames);
        let again = d.passed.filter(|_| passed.is_none() || beyond);
        let mut index = again.unwrap_or(d.fill_index);
        // Those being prepared are few and next: not a long way to look.
        let mut work = if beyond { Work::Wait } else { Work::CheckMore };
        for _ in 0..if beyond { 512 } else { 64 } {
            let Some(time) = d.beyond(index).filter(|_| index < reach.in_place) else {
                work = Work::Wait;
                break;
            };
            let missing = self.missing(d, time) && !(beyond && self.ahead.contains(&time));
            if missing && !may(index, time) {
                passed.get_or_insert(index);
            } else if missing {
                let stride = if d.reverse { -stride } else { stride };
                work = Work::Render(d.scene.clone(), time, stride);
                if !beyond {
                    self.for_ram.push(time);
                }
                break;
            }
            index += 1;
        }
        // What is prepared is still to be drawn.
        if let Some(d) = self.demand.as_mut().filter(|_| !beyond) {
            (d.fill_index, d.passed) = (index, passed);
            d.settled |= reach.settled;
        }
        work
    }

    /// Whether the viewer asked for the frame at `time`, or has got to it
    /// since: it shows, however late (with Skip the playhead does not wait).
    /// The others are only for RAM.
    fn for_display(&self, time: Time) -> bool {
        !self.for_ram.contains(&time)
            || self
                .demand
                .as_ref()
                .is_none_or(|d| d.times[..d.display_times].contains(&time))
    }
}

#[derive(Default)]
struct Shared {
    state: Mutex<Mailbox>,
    changed: Condvar,
    /// The later times looked at for the pictures they show ([`lanes`]).
    looked: Mutex<lanes::Looked>,
    /// Project versions restored for evaluation (tests count them).
    restored: std::sync::atomic::AtomicU64,
    /// Frames kept through an edit and shown again without drawing.
    kept: std::sync::atomic::AtomicU64,
    /// Frames drawn (not taken from a cache).
    rendered: std::sync::atomic::AtomicU64,
    /// Tests: how much longer each frame takes to draw, in milliseconds.
    #[cfg(test)]
    slower: std::sync::atomic::AtomicU64,
    /// Tests: and how much longer to prepare.
    #[cfg(test)]
    slower_cpu: std::sync::atomic::AtomicU64,
    /// Tests: frames evaluated.
    #[cfg(test)]
    prepared: std::sync::atomic::AtomicU64,
    /// Tests: lanes that compiled a comp before it played.
    #[cfg(test)]
    readied: std::sync::atomic::AtomicU64,
    /// Tests: the RAM preview's budget instead of the system's (0: that).
    #[cfg(test)]
    test_ram_budget: std::sync::atomic::AtomicU64,
    /// Tests: the memory the budget follows instead of the system's.
    #[cfg(test)]
    test_memory: Mutex<Option<SimulatedMemory>>,
    /// Each rendered frame's render time, GPU included.
    cost: crate::frame_cost::FrameCost,
}

pub(super) struct PlaybackPreview {
    /// Frames of the comp due in one refresh of the display: it shows one.
    per_refresh: i64,
    shared: Arc<Shared>,
    shown: Option<Arc<Slot>>,
    gpu: Arc<GpuContext>,
    registry: Arc<ViewportTextureRegistry>,
    running: bool,
    ranges_revision: u64,
    /// Nothing was shown on the last poll (logged once per gap).
    missing: bool,
    effects_in_use: crate::effects_in_use::EffectsInUse,
}

impl PlaybackPreview {
    /// The render times of its frames.
    pub(super) fn cost(&self) -> &crate::frame_cost::FrameCost {
        &self.shared.cost
    }

    pub(super) fn new(gpu: Arc<GpuContext>, registry: Arc<ViewportTextureRegistry>) -> Self {
        Self {
            per_refresh: 1,
            shared: Arc::default(),
            shown: None,
            gpu,
            registry,
            running: false,
            ranges_revision: 0,
            missing: false,
            effects_in_use: Default::default(),
        }
    }

    /// The version of the effect table frames of `stage` depend on: another
    /// one only when an effect the project uses changed
    /// ([`crate::effects_in_use`]).
    pub(super) fn effects_version(&mut self, stage: &Stage, effects: &PreviewEffects) -> u64 {
        self.effects_in_use.version(stage, &effects.0)
    }

    pub(super) fn publish_ranges(
        &mut self,
        session: &crate::session::SharedSession,
        rate: FrameRate,
    ) {
        let state = self.shared.state.lock().unwrap();
        if self.ranges_revision == state.cache.revision {
            return;
        }
        self.ranges_revision = state.cache.revision;
        let Some(scene) = &state.cache.scene else {
            return;
        };
        let mut spans: Vec<TimeRange> = Vec::new();
        let step = rate.frame_duration().flicks();
        let all = Time::MIN..=Time::MAX;
        for time in state.cache.ram.times(&scene.frame(Time::ZERO), all) {
            // (To the last frame of each, for now.)
            match spans.last_mut() {
                Some(span) if (time - span.end).flicks().abs_diff(step) <= 1 => span.end = time,
                _ => spans.push(TimeRange::new(time, time)),
            }
        }
        for span in &mut spans {
            span.end = rate.frame_to_time(rate.time_to_frame(span.end) + 1);
        }
        session.lock().cached_preview = Some((scene.path.clone(), scene.revision, spans));
    }

    /// Changes the idle range and order, or pauses speculative rendering.
    pub(super) fn prefetch(&self, plan: Option<idle::Plan>) {
        let mut state = self.shared.state.lock().unwrap();
        if let Some(d) = state.demand.as_mut() {
            let changed = d.idle != plan;
            if changed {
                d.idle = plan;
                d.idle_index = 0;
            }
            let resume = plan.is_some() && d.idle_allowance == 0;
            d.idle_allowance = if plan.is_some() { DEPTH } else { 0 };
            if changed || resume {
                self.shared.changed.notify_all();
            }
        }
    }

    /// Advance over completed frames and request at most one small batch.
    /// A long work area must not allocate a frame list on the UI thread.
    pub(super) fn fill_cache(
        &self,
        pass: &mut crate::session::CachePass,
        rate: FrameRate,
        frame_bytes: u64,
    ) -> Option<crate::session::CacheReport> {
        use crate::session::{CacheEnd, CacheReport};
        let mut state = self.shared.state.lock().unwrap();
        let scene = state.cache.scene.as_ref()?;
        let ram = &state.cache.ram;
        let room = state.cache.room();
        let capacity = (room / frame_bytes.max(1)).min(i64::MAX as u64) as i64;
        let limit = pass
            .first
            .saturating_add(capacity.saturating_mul(pass.step).min(pass.frames));
        let mut unavailable = false;
        for _ in 0..32 {
            if pass.next >= limit {
                break;
            }
            let t = rate.frame_to_time(pass.frame(pass.next));
            if state.failed.contains(&t) || state.cache.uncached.contains(&t) {
                unavailable = true;
                break;
            }
            if !ram.contains(&scene.frame(t)) {
                break;
            }
            pass.next += pass.step;
        }
        // A frame may exceed the RGBA estimate (scopes/EXR) or another
        // viewer may occupy RAM during preparation. Check actual residency.
        let lost_start =
            pass.next > pass.first && !ram.contains(&scene.frame(rate.frame_to_time(pass.first)));
        if pass.next >= limit || unavailable || lost_start {
            let requested = pass.frames / pass.step;
            let retained = ram
                .cached_times(&scene.path)
                .into_iter()
                .filter(|&t| {
                    let offset = rate.time_to_frame(t) - pass.base;
                    (0..pass.frames).contains(&offset)
                        && offset % pass.step == 0
                        && ram.contains(&scene.frame(t))
                })
                .count() as i64;
            let reason = if retained == requested {
                CacheEnd::Complete
            } else if unavailable
                && state
                    .failed
                    .contains(&rate.frame_to_time(pass.frame(pass.next)))
            {
                CacheEnd::Unavailable
            } else {
                CacheEnd::Capacity
            };
            return Some(CacheReport {
                reason,
                retained,
                requested,
            });
        }
        if let Some(demand) = state.demand.as_mut() {
            // Keep the displayed frame first while the worker fills this batch.
            let displayed = Some(demand.at);
            demand.times.clear();
            demand.times.push(demand.at);
            demand.display_times = demand.times.len();
            demand.times.extend(
                (pass.next..limit)
                    .step_by(pass.step as usize)
                    .take(16)
                    .map(|f| rate.frame_to_time(pass.frame(f)))
                    .filter(|t| Some(*t) != displayed),
            );
            self.shared.changed.notify_all();
        }
        None
    }

    pub(super) fn purge(&mut self) {
        self.stop();
        let mut state = self.shared.state.lock().unwrap();
        ram::free_slots(state.cache.frames.take_all());
        ram::free(state.cache.ram.take_all());
        state.cache.kept.clear();
        state.cache.uncached.clear();
        state.cache.revision += 1;
    }

    /// Frames kept through edits and shown again without drawing.
    #[cfg(test)]
    pub(crate) fn kept_frames(&self) -> u64 {
        self.shared.kept.load(std::sync::atomic::Ordering::Relaxed)
    }

    /// Frames drawn so far (not taken from a cache).
    #[cfg(test)]
    pub(crate) fn frames_rendered(&self) -> u64 {
        self.shared
            .rendered
            .load(std::sync::atomic::Ordering::Relaxed)
    }

    /// Tests: every frame takes `by` longer to draw.
    #[cfg(test)]
    pub(crate) fn slow_down(&self, by: Duration) {
        self.shared
            .slower
            .store(by.as_millis() as u64, std::sync::atomic::Ordering::Relaxed);
    }

    /// Tests: frames evaluated so far.
    #[cfg(test)]
    pub(crate) fn frames_prepared(&self) -> u64 {
        self.shared
            .prepared
            .load(std::sync::atomic::Ordering::Relaxed)
    }

    /// How long it takes to put a frame of `comp` together, from the last one
    /// of it.
    pub(super) fn frame_work(&self, comp: &PrimPath) -> Option<Duration> {
        let work = self.shared.state.lock().unwrap().work?;
        (work.0 == lanes::comp_id(comp)).then_some(work.1)
    }

    /// Tests: how often a lane compiled the comp on screen before it played.
    #[cfg(test)]
    pub(crate) fn lanes_readied(&self) -> u64 {
        self.shared
            .readied
            .load(std::sync::atomic::Ordering::Relaxed)
    }

    /// Tests: how far the playhead is from the frames prepared ahead.
    #[cfg(test)]
    pub(crate) fn waiting_ahead(&self) -> Vec<i64> {
        let state = self.shared.state.lock().unwrap();
        let demand = state.demand.as_ref();
        let until = |d: &Demand| state.ahead.iter().map(|t| d.until(*t)).collect();
        demand.map_or_else(Vec::new, until)
    }

    /// Tests: how many frames are prepared at once at most.
    #[cfg(test)]
    pub(crate) fn lanes(&self) -> usize {
        self.shared.state.lock().unwrap().lanes
    }

    /// Tests: whether a thread of this viewer still runs, once it is gone.
    #[cfg(test)]
    pub(crate) fn threads_left(&self) -> impl Fn() -> bool + use<> {
        let shared = Arc::downgrade(&self.shared);
        move || shared.strong_count() > 0
    }

    /// Tests: every frame takes `by` longer to prepare (in its lane).
    #[cfg(test)]
    pub(crate) fn slow_down_cpu(&self, by: Duration) {
        self.shared
            .slower_cpu
            .store(by.as_millis() as u64, std::sync::atomic::Ordering::Relaxed);
    }

    /// Tests: the RAM preview's budget instead of the one the system's
    /// memory gives (0: that one again).
    #[cfg(test)]
    pub(crate) fn set_ram_budget(&self, bytes: u64) {
        self.shared
            .test_ram_budget
            .store(bytes, std::sync::atomic::Ordering::Relaxed);
        self.own_gpu_budget();
    }

    /// Tests: its display textures do not count with other tests'.
    #[cfg(test)]
    fn own_gpu_budget(&self) {
        let mut state = self.shared.state.lock().unwrap();
        if !state.cache.own_gpu {
            state.cache.frames = FrameCache::new(64 << 20);
            state.cache.own_gpu = true;
        }
    }

    /// Tests: the budget follows `installed` bytes of memory with
    /// `available` free (beyond the plug-in runners' share) and, with
    /// `pressure`, the system saying memory is short, `elapsed` after the
    /// first call.
    #[cfg(test)]
    pub(crate) fn simulate_memory(
        &self,
        installed: u64,
        available: u64,
        pressure: bool,
        elapsed: Duration,
    ) {
        self.own_gpu_budget();
        let cached = self.shared.state.lock().unwrap().cache.ram_budget.bytes();
        let sample = MemorySample {
            cached,
            other_resident: Some(512 << 20),
            available: Some(available),
        };
        let mut sim = self.shared.test_memory.lock().unwrap();
        let sim = sim.get_or_insert_with(|| SimulatedMemory {
            installed,
            sample,
            pressure,
            start: Instant::now(),
            now: Instant::now(),
            governor: RamGovernor::new(),
        });
        sim.installed = installed;
        sim.sample = sample;
        sim.pressure = pressure;
        sim.now = sim.start + elapsed;
    }

    /// The RAM cache's budget.
    #[cfg(test)]
    pub(crate) fn ram_budget(&self) -> u64 {
        self.shared.state.lock().unwrap().cache.ram.stats().budget
    }

    /// Bytes of the frames in the RAM cache.
    #[cfg(test)]
    pub(crate) fn ram_bytes(&self) -> u64 {
        self.shared.state.lock().unwrap().cache.ram.stats().bytes
    }

    /// Those of what is not on screen too.
    #[cfg(test)]
    pub(crate) fn ram_bytes_of_all(&self) -> u64 {
        self.shared.state.lock().unwrap().cache.ram_budget.bytes()
    }

    /// Tests: bytes dropped that the system does not have back yet.
    #[cfg(test)]
    pub(crate) fn ram_freeing() -> u64 {
        ram::freeing()
    }

    /// Puts a frame in RAM at each of `times` for what is on screen, of
    /// `pixels` pixels that count as `bytes`, built from `deps`.
    #[cfg(test)]
    pub(crate) fn stuff(
        &self,
        times: impl Iterator<Item = Time>,
        pixels: u32,
        bytes: u64,
        deps: impl Fn(Time) -> Vec<bae_render::Dependency>,
    ) {
        let mut state = self.shared.state.lock().unwrap();
        let cache = &mut state.cache;
        let scene = cache.scene.clone().expect("something is on screen");
        for time in times {
            let frame = Arc::new(RamFrame::of(pixels));
            let deps = deps(time);
            cache.ram.insert(scene.frame(time), frame, bytes, deps, 1);
        }
    }

    /// The comps and resolutions whose frames are in RAM although not on
    /// screen, the one shown last at the end, with how many each has.
    #[cfg(test)]
    pub(crate) fn kept_views(&self) -> Vec<(PrimPath, [u32; 2], usize)> {
        self.shared.state.lock().unwrap().cache.kept.list()
    }

    /// Frames in the RAM cache (the green bar), checked or waiting to be.
    #[cfg(test)]
    pub(crate) fn cached_in_ram(&self) -> usize {
        let state = self.shared.state.lock().unwrap();
        state
            .cache
            .scene
            .as_ref()
            .map_or(0, |s| state.cache.ram.cached_times(&s.path).len())
    }

    /// The green bar: how many frames are in RAM, and in how many pieces.
    #[cfg(test)]
    pub(crate) fn cached_runs(&self) -> (usize, usize) {
        let state = self.shared.state.lock().unwrap();
        let (Some(scene), Some(d)) = (&state.cache.scene, &state.demand) else {
            return (0, 0);
        };
        let times = state.cache.ram.cached_times(&scene.path);
        let frames: Vec<i64> = times.iter().map(|t| d.rate.time_to_frame(*t)).collect();
        let breaks = frames.windows(2).filter(|w| w[1] != w[0] + 1).count();
        (frames.len(), breaks + usize::from(!frames.is_empty()))
    }

    #[cfg(test)]
    pub(crate) fn scene_generation(&self) -> (u64, u64) {
        let state = self.shared.state.lock().unwrap();
        (state.epoch, self.projects_restored())
    }

    #[cfg(test)]
    pub(crate) fn displayed_cached_frame(&self, time: Time) -> bool {
        let mut state = self.shared.state.lock().unwrap();
        let Some(key) = state.cache.scene.as_ref().map(|s| s.frame(time)) else {
            return false;
        };
        let is_shown = |s: &Arc<Slot>| self.shown.as_ref().is_some_and(|x| Arc::ptr_eq(x, s));
        // Uploaded from RAM: as current as what was drawn.
        let ready = |r: &Ready| r.current && r.time == time && is_shown(&r.slot);
        state.ready.iter().any(ready) || state.cache.frames.get(&key).is_some_and(is_shown)
    }

    #[cfg(test)]
    pub(crate) fn saved_in_ram(&self, time: Time) -> bool {
        let state = self.shared.state.lock().unwrap();
        state
            .cache
            .scene
            .as_ref()
            .is_some_and(|s| state.cache.ram.contains(&s.frame(time)))
    }

    /// Evict every display texture while retaining the RAM preview.
    #[cfg(test)]
    pub(crate) fn evict_display(&mut self) {
        self.stop();
        self.shared.state.lock().unwrap().cache.frames.clear();
    }

    pub(super) fn failed_at(&self, time: Time) -> bool {
        self.shared.state.lock().unwrap().failed.contains(&time)
    }

    pub(super) fn invalidate_source(&mut self, event: &bae_model::StageEvent) {
        self.stop();
        let mut state = self.shared.state.lock().unwrap();
        state.cache.frames.invalidate(event);
        state.cache.ram.invalidate(event);
        state.cache.kept.clear();
        state.cache.revision += 1;
    }

    /// Whether the worker is restoring the project for the frames asked for.
    pub(super) fn preparing(&self) -> bool {
        self.shared.state.lock().unwrap().preparing
    }

    /// How many project versions the worker has restored.
    pub(crate) fn projects_restored(&self) -> u64 {
        self.shared
            .restored
            .load(std::sync::atomic::Ordering::Relaxed)
    }

    pub(super) fn stop(&mut self) {
        let mut state = self.shared.state.lock().unwrap();
        if state.demand.take().is_some() {
            state.start_over();
            state.ready.clear();
            state.queued.clear();
            state.failed.clear();
            self.shown = None;
            self.shared.changed.notify_all();
            drop(state);
            self.went_elsewhere();
        }
    }

    /// Whether frames are asked for.
    #[cfg(test)]
    pub(crate) fn asks(&self) -> bool {
        self.shared.state.lock().unwrap().demand.is_some()
    }

    /// While the render queue's picture is shown nothing is drawn here: it would be every
    /// one of its frames a second time. What is cached is the first to go when the export
    /// needs the memory.
    pub(super) fn rest(&mut self, resources: &Resources) {
        self.stop();
        let (budget_mib, reserved_gb, explicit) = memory_prefs(resources);
        let mut state = self.shared.state.lock().unwrap();
        state.cache.reserve = (reserved_gb, explicit);
        state.cache.rests = true;
        let ram = ram_budget_now(&self.shared, state.cache.reserve);
        let gpu = (budget_mib.max(0) as u64) << 20;
        state.cache.fit(gpu, ram);
        if state.cache.is_untidy() {
            self.shared.changed.notify_all();
        }
    }

    /// Playback does not come to what it was about to show: the pictures made ready
    /// for that ([`lanes`]) go, and those of the new place are looked for.
    fn went_elsewhere(&self) {
        *self.shared.looked.lock().unwrap() = Default::default();
        if let Some(library) = bae_render::footage::shared_media_library(&self.gpu) {
            library.forget_ahead();
        }
    }

    /// How many frames of the comp are due in one refresh of the display.
    pub(super) fn set_per_refresh(&mut self, frames: u64) {
        self.per_refresh = frames.min(64) as i64;
    }

    /// Returns the newest completed frame at or before the playhead. A slow
    /// producer can finish a late frame while the clock keeps advancing.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn poll(
        &mut self,
        stage: &Stage,
        resources: &Resources,
        path: &PrimPath,
        time: Time,
        rate: FrameRate,
        range: TimeRange,
        looping: bool,
        skip: u32,
        resolution: [u32; 2],
        present_on_submit: bool,
        repaint: &egui::Context,
    ) -> Option<(PreviewImage, Time, &[AttrError])> {
        if !self.running {
            let (gpu, registry, shared) =
                (self.gpu.clone(), self.registry.clone(), self.shared.clone());
            let disk = resources.get::<Arc<DiskFrames>>().cloned();
            std::thread::Builder::new()
                .name("bae-playback".into())
                .spawn(move || worker(gpu, registry, shared, disk))
                .expect("spawn playback worker");
            self.running = true;
        }
        let sources = resources.get::<PreviewSources>();
        let effects = resources.get::<PreviewEffects>();
        let float = crate::project::render_depth(stage) == bae_render::BitDepth::Float32
            && crate::display_color::extended_display().is_some();
        let files = crate::footage_status::FootageStatus::shared(repaint)
            .snapshot(stage, resources, repaint)?;
        let key = SceneKey {
            revision: stage.revision(),
            files: files.generation,
            path: path.clone(),
            resolution,
            display: match float {
                true => crate::display_color::current_extended().map_or(0, |c| c.0),
                false => crate::display_color::current().0,
            },
            float,
            scope_source: crate::scopes::needs_working_frame(repaint),
            sources: sources.map(|s| s.0.generation()),
            effects: effects.map(|e| self.effects_version(stage, e)),
        };
        let preview_fps = resources
            .get::<crate::session::SharedSession>()
            .and_then(|session| session.lock().preview_options().fps)
            .unwrap_or_else(|| rate.as_f64());
        let mut state = self.shared.state.lock().unwrap();
        let (budget_mib, reserved_gb, explicit) = memory_prefs(resources);
        // The cache follows the observed project revision even when the
        // worker can keep the scene it already has. Its next real edit
        // diffs the new snapshot against that earlier immutable snapshot.
        let kept_scene = state.demand.as_ref().is_some_and(|d| {
            d.scene.key.same_view(&key)
                && state.cache.scene.as_ref().is_some_and(|prev| {
                    prev.same_view(&key)
                        && (prev.revision == key.revision
                            || d.scene.reads.get().is_some_and(|reads| {
                                stage
                                    .changes_since(prev.revision)
                                    .is_some_and(|mut events| {
                                        events.all(|ev| {
                                            ev.changes.iter().all(|c| reads.unrelated(stage, c))
                                        })
                                    })
                            }))
                })
        });
        if kept_scene
            && let Some(old) = state.cache.scene.as_mut()
            && old.revision != key.revision
        {
            old.revision = key.revision;
            state.cache.revision += 1;
        }
        let gpu_budget = (budget_mib.max(0) as u64) << 20;
        state.cache.reserve = (reserved_gb, explicit);
        state.cache.rests = false;
        let ram_budget = ram_budget_now(&self.shared, state.cache.reserve);
        if state.cache.sync(stage, &key, gpu_budget, ram_budget) {
            self.shared.changed.notify_all();
        }
        let frame_key = key.frame(time);
        let replaced = !kept_scene && state.demand.as_ref().is_none_or(|d| d.scene.key != key);
        // While playing, an edit after an edit no frame has followed yet.
        let playing = |range: TimeRange, rate: FrameRate| range.duration() > rate.frame_duration();
        // An edit outside the current frame's dependency intervals may
        // affect a later frame. Replace the snapshot for future work but
        // don't tear down the pipeline or drop the current picture.
        state.cache.frames.check_frame(&frame_key);
        state.cache.ram.check_frame(&frame_key);
        let retained =
            state.cache.frames.contains(&frame_key) || state.cache.ram.contains(&frame_key);
        let through = replaced
            && state.demand.as_ref().is_some_and(|d| {
                d.scene.key.same_view(&key)
                    && (retained
                        || (playing(range, rate)
                            && playing(d.range, d.rate)
                            && stage.changes_since(d.scene.key.revision).is_some_and(
                                |mut events| {
                                    !state.followed
                                        || events.all(|e| {
                                            e.changes.iter().all(|c| {
                                                matches!(c, bae_model::Change::AttrChanged { .. })
                                            })
                                        })
                                },
                            )))
            });
        let mut elsewhere = false;
        if through && state.followed {
            if !retained {
                self.shown = None;
            }
            // Drop prefetched frames that did not survive the same edit.
            let Mailbox { ready, cache, .. } = &mut *state;
            ready.retain(|s| {
                let frame = key.frame(s.time);
                cache.frames.contains(&frame) || cache.ram.contains(&frame)
            });
        }
        if replaced {
            state.allow_old = through && !state.followed;
            state.followed = false;
        }
        if through {
            state.failed.clear();
            if state.allow_old {
                for ready in &mut state.ready {
                    ready.current = false;
                }
            }
            let scene = Arc::new(Scene {
                reads: Default::default(),
                key,
                files,
                snapshot: PreviewSnapshot::take(stage),
                sources: sources.cloned(),
                effects: effects.cloned(),
            });
            let d = state.demand.as_mut().expect("just looked at");
            d.scene = scene;
            // RAM has frames now that are to be drawn again.
            (d.fill_index, d.passed, d.settled) = (0, None, false);
            self.shared.changed.notify_all();
        } else if replaced {
            elsewhere = true;
            tracing::debug!(
                "playback: new scene at {:.3} s ({})",
                time.as_seconds(),
                state
                    .demand
                    .as_ref()
                    .map_or_else(|| "started".to_owned(), |d| key.changes_from(&d.scene.key))
            );
            state.start_over();
            state.queued.clear();
            state.ready.clear();
            state.failed.clear();
            self.shown = None;
            state.demand = Some(Demand {
                preview_fps,
                scene: Arc::new(Scene {
                    reads: Default::default(),
                    key,
                    files,
                    snapshot: PreviewSnapshot::take(stage),
                    sources: sources.cloned(),
                    effects: effects.cloned(),
                }),
                at: time,
                times: Vec::with_capacity(DEPTH),
                display_times: 0,
                fill_index: 0,
                passed: None,
                settled: false,
                present_on_submit,
                idle: None,
                idle_index: 0,
                idle_allowance: 0,
                range,
                looping,
                reverse: false,
                skip,
                rate,
                repaint: repaint.clone(),
            });
        }
        let before = self.shown.clone();
        let stride = i64::from(skip) + 1;
        // The pictures the display gets to show come first.
        let shown_every = stride * self.per_refresh.max(1);
        let d = state.demand.as_mut().unwrap();
        d.present_on_submit = present_on_submit;
        // A loop crossing is already in the requested order. Only infer
        // reverse playback from an actual step, never from a distant seek.
        let fresh = d.times.is_empty();
        let previous = (!fresh).then_some(d.at);
        let predicted = d.times[..d.display_times].contains(&time);
        let settings_changed =
            d.range != range || d.skip != skip || d.looping != looping || d.rate != rate;
        let one = |range: TimeRange| range.duration() <= rate.frame_duration();
        let scrubbed = !fresh && one(d.range) && one(range) && d.rate == rate;
        let reverse = !settings_changed
            && if predicted {
                d.reverse
            } else {
                previous.is_some_and(|p| rate.time_to_frame(p) - rate.time_to_frame(time) == stride)
            };
        let backwards = previous.is_some_and(|old| time < old);
        if backwards || reverse && previous != Some(time) {
            self.shown = None;
        }
        // The clock went past the end of the loop, skipping some frames.
        let wrapped = looping
            && backwards
            && previous.is_some_and(|old| {
                let frames = rate.time_to_frame(range.duration()).max(1);
                let ahead = rate.time_to_frame(time) - rate.time_to_frame(old);
                ahead.rem_euclid(frames) <= frames / 2
            });
        let discontinuity =
            settings_changed || d.reverse != reverse || (backwards && !predicted && !wrapped);
        d.reverse = reverse;
        if discontinuity || previous != Some(time) {
            d.at = time;
            d.range = range;
            d.looping = looping;
            d.skip = skip;
            d.rate = rate;
            d.preview_fps = preview_fps;
            d.times.clear();
            let mut frame = rate.time_to_frame(time);
            for _ in 0..DEPTH {
                let mut t = rate.frame_to_time(frame);
                if t >= range.end || (reverse && t < range.start) {
                    if !looping {
                        break;
                    }
                    let (first, end) = (
                        rate.time_to_frame(range.start),
                        rate.time_to_frame(range.end),
                    );
                    frame = if skip == 0 {
                        first + (frame - first).rem_euclid(end - first)
                    } else if reverse {
                        end - 1
                    } else {
                        first
                    };
                    t = rate.frame_to_time(frame);
                }
                if d.times.contains(&t) {
                    break;
                }
                d.times.push(t);
                frame += if reverse { -shown_every } else { shown_every };
            }
            (d.fill_index, d.passed) = (0, None);
            d.settled &= !settings_changed;
            d.display_times = d.times.len();
            let times = d.times.clone();
            if discontinuity {
                elsewhere = true;
                tracing::debug!(
                    "playback: jump to {:.3} s (range {:.3}–{:.3} s, looping {looping})",
                    time.as_seconds(),
                    range.start.as_seconds(),
                    range.end.as_seconds()
                );
                // Jobs already encoded can finish, but cannot publish into the
                // new epoch. Completed frames inside the new horizon are reusable.
                d.idle = None;
                d.idle_index = 0;
                if scrubbed {
                    state.epoch += 1;
                } else {
                    state.start_over();
                }
                state.queued.clear();
                state
                    .ready
                    .retain(|slot| slot.current && times.contains(&slot.time));
                self.shown = None;
            }
            state.failed.retain(|t| times.contains(t));
            state.cache.uncached.retain(|t| times.contains(t));
            self.shared.changed.notify_all();
        }
        let mut shown_current = false;
        if let Some(slot) = state
            .cache
            .frames
            .get(&frame_key)
            .filter(|s| s.image().is_some())
            .cloned()
        {
            self.shown = Some(slot);
            shown_current = true;
        } else if let Some(slot) = state
            .ready
            .iter()
            .filter(|s| {
                range.contains(s.time)
                    && (!reverse || s.time == time)
                    && s.time <= time
                    && self.shown.as_ref().is_none_or(|shown| s.time >= shown.time)
                    && s.image().is_some()
            })
            .max_by_key(|s| s.time)
        {
            self.shown = Some(slot.slot.clone());
            shown_current = slot.current;
        } else if self.shown.as_ref().is_none_or(|s| s.time != time)
            && let Some(late) = state.late.take_if(|s| s.image().is_some())
        {
            self.shown = Some(late);
        }
        if shown_current {
            state.late = None;
        }
        state.followed |= shown_current;
        let registering = state
            .ready
            .iter()
            .any(|s| s.time == time && s.image().is_none());
        if self.shown.is_none() && !self.missing {
            tracing::debug!(
                "playback: no frame to show at {:.3} s (queued {:?}, ready {:?}, failed {})",
                time.as_seconds(),
                state
                    .queued
                    .iter()
                    .map(|t| t.as_seconds())
                    .collect::<Vec<_>>(),
                state
                    .ready
                    .iter()
                    .map(|s| s.time.as_seconds())
                    .collect::<Vec<_>>(),
                state.failed.len()
            );
        }
        self.missing = self.shown.is_none();
        if let Some(shown) = &self.shown
            && before.as_ref().is_none_or(|b| !Arc::ptr_eq(b, shown))
        {
            // Viewer timing (`--log bae_ui_motion::viewer=debug`): each new
            // picture, the comp time it shows and the project version.
            tracing::debug!(
                target: "bae_ui_motion::viewer",
                "shows {:.3} s (asked {:.3} s, project {}, epoch {})",
                shown.time.as_seconds(),
                time.as_seconds(),
                stage.revision(),
                state.epoch
            );
        }
        drop(state);
        if elsewhere {
            self.went_elsewhere();
        }
        if registering {
            repaint.request_repaint();
        }
        let shown = self.shown.as_ref()?;
        Some((shown.image()?, shown.time, &shown.errors))
    }

    pub(super) fn scope_source(&self) -> Option<bae_render::GpuImage> {
        self.shown.as_ref()?.source.clone()
    }

    /// The texture and rect of the frame [`Self::poll`] returned last.
    pub(super) fn shown_channels(&self) -> Option<Arc<crate::gpu_preview::ChannelFrame>> {
        self.shown.as_ref()?.channels.clone()
    }

    /// The time of the picture shown.
    #[cfg(test)]
    pub(crate) fn shown_time(&self) -> Option<Time> {
        self.shown.as_ref().map(|s| s.time)
    }

    /// Tests: as if each frame took so long to draw, however fast the machine is.
    #[cfg(test)]
    pub(crate) fn set_pace(&self, pace: Duration) {
        let mut state = self.shared.state.lock().unwrap();
        (state.pace, state.paced) = (Some(pace), true);
    }

    /// Tests: nothing is on its way, nor drawn before the playhead goes on.
    #[cfg(test)]
    pub(crate) fn rests(&self) -> bool {
        let mut state = self.shared.state.lock().unwrap();
        state.queued.is_empty()
            && state.uploading.is_empty()
            && matches!(state.next_wanted(false), Work::Wait)
    }

    /// The frames asked for now.
    #[cfg(test)]
    pub(crate) fn asked_for(&self) -> Vec<Time> {
        let state = self.shared.state.lock().unwrap();
        state
            .demand
            .as_ref()
            .map_or_else(Vec::new, |d| d.times.clone())
    }

    /// The worker's state, for a test that times out waiting for a frame.
    #[cfg(test)]
    pub(crate) fn debug_state(&self) -> String {
        let s = self.shared.state.lock().unwrap();
        let times = |v: &mut dyn Iterator<Item = Time>| v.map(|t| t.0).collect::<Vec<_>>();
        format!(
            "running={} epoch={} scene_rev={:?} cache={} demand={:?} queued={:?} ready={:?} failed={:?} shown={:?} shutdown={}",
            self.running,
            s.epoch,
            s.demand.as_ref().map(|d| d.scene.key.revision),
            s.cache.frames.stats().entries,
            s.demand
                .as_ref()
                .map(|d| times(&mut d.times.iter().copied())),
            times(&mut s.queued.iter().copied()),
            times(&mut s.ready.iter().map(|r| r.time)),
            times(&mut s.failed.iter().copied()),
            self.shown
                .as_ref()
                .map(|r| (r.time.0, r.rect, r.image().is_some())),
            s.shutdown,
        )
    }

    pub(super) fn shown_texture(&self) -> Option<ShownFrame> {
        let shown = self.shown.as_ref()?;
        Some(ShownFrame {
            texture: shown.texture.clone(),
            rect: shown.rect,
            hold: shown.clone(),
        })
    }
}

impl Drop for PlaybackPreview {
    fn drop(&mut self) {
        let mut state = self.shared.state.lock().unwrap();
        state.shutdown = true;
        // Another viewer may show the comp.
        if let Some(view) = state.cache.scene.take() {
            state.cache.put_aside(view);
        }
        drop(state);
        self.shared.changed.notify_all();
    }
}

/// A frame evaluated and converted, waiting to be rendered.
struct Job {
    disk_revision: u64,
    epoch: u64,
    scene: Arc<Scene>,
    stage: Arc<Stage>,
    time: Time,
    rc: Arc<bae_render::RenderComp>,
    stride: i64,
    errors: Vec<AttrError>,
    reads: FrameReads,
}

/// How often the memory the system has is looked at while no frame is asked for.
const LOOK_AGAIN: Duration = Duration::from_secs(1);

/// Between two parts of a long job on the cache, for whoever waits for it.
const BETWEEN: Duration = Duration::from_micros(100);

/// Shows the frames that are in RAM: on a thread of its own, or they wait
/// behind the ones being drawn ahead of them. In between, it does the work on
/// the cache that would hold the UI thread up ([`DisplayCache::tidy`]).
fn upload_worker(
    gpu: &Arc<GpuContext>,
    registry: &Arc<ViewportTextureRegistry>,
    shared: &Shared,
    spares: &Arc<Mutex<Spares>>,
) {
    // The frame uploaded last: the next is often the same picture.
    let mut last: Option<(Weak<RamFrame>, Weak<Picture>)> = None;
    let mut state = shared.state.lock().unwrap();
    while !state.shutdown && !gpu.is_lost() {
        let Some((scene, time, frame)) = state.next_upload() else {
            let order = state.demand.as_ref().and_then(PlayOrder::of);
            let revision = state.cache.revision;
            let more = state.cache.tidy(order);
            if revision != state.cache.revision
                && let Some(d) = &state.demand
            {
                // The green bar.
                d.repaint.request_repaint();
            }
            state = if more || state.cache.kept.has_edits() {
                // The next part, after whoever waits for the lock.
                let kept = state.cache.kept.clone();
                drop(state);
                kept.check(AT_ONCE);
                std::thread::sleep(BETWEEN);
                shared.state.lock().unwrap()
            } else if state.cache.ram_budget.bytes() == 0 {
                shared.changed.wait(state).unwrap()
            } else {
                let (state, rested) = shared.changed.wait_timeout(state, LOOK_AGAIN).unwrap();
                if !rested.timed_out() {
                    state
                } else {
                    // The interface rests, or BAE is behind another program:
                    // that one may need the memory.
                    let reserve = state.cache.reserve;
                    drop(state);
                    let budget = ram_budget_now(shared, reserve);
                    let mut state = shared.state.lock().unwrap();
                    state.cache.resize_ram(budget);
                    state
                }
            };
            continue;
        };
        let epoch = state.epoch;
        drop(state);
        let from = Arc::downgrade(&frame);
        let same = last.as_ref().filter(|(ram, _)| ram.ptr_eq(&from));
        let slot = match same.and_then(|(_, picture)| picture.upgrade()) {
            Some(picture) => Ok(frame.slot(time, picture)),
            None => frame.upload(gpu, registry, spares, time),
        };
        if let Ok(slot) = &slot {
            last = Some((from, Arc::downgrade(&slot.picture)));
        }
        shared
            .state
            .lock()
            .unwrap()
            .uploading
            .retain(|t| *t != time);
        match slot {
            Ok(slot) => ready(shared, epoch, &scene, slot),
            Err(error) => failed(shared, epoch, &scene, time, &error),
        }
        state = shared.state.lock().unwrap();
    }
}

fn failed(shared: &Shared, epoch: u64, scene: &Scene, time: Time, error: &str) {
    tracing::warn!("playback: {error}");
    let mut state = shared.state.lock().unwrap();
    if state.epoch == epoch {
        // As it was before an edit: tried again as it is now.
        if state.is_current(scene) {
            state.failed.push(time);
        }
        state.queued.retain(|t| *t != time);
        let repaint = state.demand.as_ref().map(|d| d.repaint.clone());
        drop(state);
        if let Some(ctx) = repaint {
            ctx.request_repaint();
        }
        shared.changed.notify_all();
    }
}

/// The pipeline's second stage: encodes and submits converted frames; a
/// frame is published when the GPU has finished it.
/// Whether the viewer is idle (not playing): it then demands only its
/// current frame.
fn idle(shared: &Shared) -> bool {
    shared
        .state
        .lock()
        .unwrap()
        .demand
        .as_ref()
        .is_none_or(|d| d.range.duration() <= d.rate.frame_duration())
}

/// File versions, evaluated content and project versions determine whether a
/// stored image can be reused. Auxiliary EXR picking data needs a fresh render.
fn disk_key(job: &Job, engine: &RenderEngine, binary_stamp: u64) -> Option<u64> {
    use bae_render::{LayerContent, RenderComp};
    use std::hash::{Hash, Hasher};
    fn media_versions(
        comp: &RenderComp,
        files: &crate::footage_status::Snapshot,
        state: &mut impl Hasher,
    ) -> Option<()> {
        for l in &comp.layers {
            if l.effects.iter().any(|e| {
                matches!(
                    e.effect.as_str(),
                    "Cryptomatte" | "EXtractoR" | "IDentifier"
                )
            }) {
                return None;
            }
            match &l.content {
                LayerContent::Comp(c) => media_versions(c, files, state)?,
                LayerContent::Footage(f) => {
                    let mut path = f.file.clone()?;
                    if let Some(rate) = f.sequence {
                        if f.blend.is_some() || f.alphabetical {
                            return None;
                        }
                        let n =
                            bae_media::sequence::parse_numbered_name(path.file_name()?.to_str()?)?;
                        let first = f.range.map_or(n.number, |(first, _)| first);
                        let index = first.checked_add(rate.time_to_frame(f.source_time).max(0))?;
                        path.set_file_name(format!(
                            "{}{:0width$}{}",
                            n.prefix,
                            index,
                            n.suffix,
                            width = n.digits
                        ));
                    }
                    let (len, modified) = files.stamps.get(&path)?;
                    len.hash(state);
                    (*modified)?.hash(state);
                }
                _ => {}
            }
        }
        Some(())
    }
    let mut state = std::collections::hash_map::DefaultHasher::new();
    binary_stamp.hash(&mut state);
    job.disk_revision.hash(&mut state);
    job.scene.key.resolution.hash(&mut state);
    job.scene.key.sources.hash(&mut state);
    job.scene.key.effects.hash(&mut state);
    job.time.hash(&mut state);
    engine.renderer.content_hash(&job.rc).hash(&mut state);
    media_versions(&job.rc, &job.scene.files, &mut state)?;
    Some(state.finish())
}

fn render_worker(
    gpu: Arc<GpuContext>,
    registry: Arc<ViewportTextureRegistry>,
    shared: Arc<Shared>,
    rx: std::sync::mpsc::Receiver<Coming>,
    disk: Option<Arc<DiskFrames>>,
    spares: Arc<Mutex<Spares>>,
) {
    use std::sync::mpsc::{RecvTimeoutError, TryRecvError};
    /// No frame for this long: the renders stopped.
    const RENDERS_STOPPED: Duration = Duration::from_millis(250);
    // One renderer for the whole playback (its pipelines, texture pool and
    // remembered vector images survive edits); sources and effects are
    // registered again when their registries changed.
    let mut engine = RenderEngine::new(gpu.clone(), 0);
    // A worker: its frames never hold the UI's frames back on the GPU.
    engine.renderer.yield_to_ui(true);
    // Frames follow one another while jobs are queued (see the idle branch).
    engine.renderer.set_continuous_preview(true);
    let mut synced = None;
    // The project version the engine's evaluator caches hold.
    let mut evaluated: Option<u64> = None;
    // Packing one mapped 4K picture can take more than a refresh. Pack two
    // different frames concurrently. A rendezvous plus the producer bounds
    // outstanding transfers at three, including across a scrub or stop.
    let (cache_tx, cache_rx) = std::sync::mpsc::sync_channel(0);
    let cache_rx = Arc::new(Mutex::new(cache_rx));
    let (recycle, buffers) = std::sync::mpsc::sync_channel(2);
    for index in 0..2 {
        let (gpu, shared) = (gpu.clone(), shared.clone());
        let (rx, recycle) = (cache_rx.clone(), recycle.clone());
        std::thread::Builder::new()
            .name(format!("bae-playback-readback-{index}"))
            .spawn(move || cache_worker(gpu, shared, rx, recycle))
            .expect("spawn playback RAM cache thread");
    }
    drop(cache_rx);
    drop(recycle);
    let last_done = Arc::new(Mutex::new(Instant::now()));
    let mut last: Option<Drawn> = None;
    loop {
        let coming = match rx.try_recv() {
            Ok(job) => job,
            Err(TryRecvError::Disconnected) => return,
            Err(TryRecvError::Empty) => {
                // Idle viewer: allocate the targets playback will render into.
                if idle(&shared) {
                    loop {
                        let wanted = spares.lock().unwrap().wanted();
                        let Some((size, format, charge)) = wanted else {
                            break;
                        };
                        let target = OutputTarget::with_format(gpu.device(), size, format);
                        spares.lock().unwrap().add(target, charge);
                    }
                }
                // Playback waits for its clock between frames: the textures
                // kept for the next frame go back to the memory budgets only
                // once no frame came for a while.
                match rx.recv_timeout(RENDERS_STOPPED) {
                    Ok(job) => job,
                    Err(RecvTimeoutError::Disconnected) => return,
                    Err(RecvTimeoutError::Timeout) => {
                        engine.renderer.set_continuous_preview(false);
                        last = None;
                        let Ok(job) = rx.recv() else {
                            return;
                        };
                        engine.renderer.set_continuous_preview(true);
                        job
                    }
                }
            }
        };
        let urgent = coming.urgent;
        bae_gpu::warm_up::raise_priority(urgent);
        let Some(Planned {
            job,
            graph,
            disk_key,
        }) = coming.wait(&shared)
        else {
            continue;
        };
        // Superseded by a seek, an edit or a stop while it waited.
        if shared.state.lock().unwrap().epoch != job.epoch {
            tracing::debug!(
                "playback: {:.3} s dropped unrendered",
                job.time.as_seconds()
            );
            continue;
        }
        let generations = (
            job.scene.key.sources,
            job.scene.key.effects,
            job.scene.key.files,
        );
        if synced != Some(generations) {
            sync_engine(&mut engine, &job.scene);
            synced = Some(generations);
        }
        // This engine evaluates other times itself (effects that read other
        // frames, the parameters of frames AE plug-ins render ahead): after
        // an edit its caches would still answer with the old project.
        if evaluated != Some(job.scene.key.revision) {
            if evaluated.is_some() {
                engine.anim.clear_compiled();
            }
            evaluated = Some(job.scene.key.revision);
        }
        engine.extended = job.scene.key.float;
        // RenderComp includes nested instances at the times they showed.
        // The trace adds expressions and the shutter's off-center samples.
        let deps = job.rc.dependencies();
        let reads = Arc::new(job.reads);
        // A frame kept through an edit: shown again without drawing when its
        // content key is unchanged, dropped when it is not.
        let frame_key = job.scene.key.frame(job.time);
        let kept = {
            let state = shared.state.lock().unwrap();
            let cache = state.is_current(&job.scene).then_some(&state.cache);
            cache.and_then(|c| {
                c.ram
                    .suspect(&frame_key)
                    .or_else(|| c.frames.suspect(&frame_key))
            })
        };
        if let Some(kept) = kept {
            let same =
                engine.content_key(&job.stage, &job.rc, job.scene.key.resolution) == Some(kept);
            let mut state = shared.state.lock().unwrap();
            if state.epoch == job.epoch && state.is_current(&job.scene) {
                let cache = &mut state.cache;
                if same {
                    cache.ram.confirm_with(&frame_key, &deps, reads.clone());
                    cache.frames.confirm_with(&frame_key, &deps, reads.clone());
                } else {
                    cache.ram.remove(&frame_key);
                    cache.frames.remove(&frame_key);
                }
                cache.revision += 1;
                if same {
                    shared
                        .kept
                        .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    let time = job.time;
                    state.queued.retain(|t| *t != time);
                    if let Some(demand) = &state.demand {
                        demand.repaint.request_repaint();
                    }
                    drop(state);
                    shared.changed.notify_all();
                    continue;
                }
            }
        }
        let (epoch, time) = (job.epoch, job.time);
        let scene = job.scene.clone();
        // A stored frame that reads back faster than it renders: the disk thread
        // reads it while this one goes on with the next frame.
        if let (Some(d), Some(key)) = (&disk, disk_key)
            && d.worth_reading(key)
        {
            let target = {
                let (spares, gpu) = (spares.clone(), gpu.clone());
                Box::new(move |size: [u32; 2]| {
                    let mut s = spares.lock().unwrap();
                    let spare = if s.size == Some(size) { s.take() } else { None };
                    drop(s);
                    spare.unwrap_or_else(|| OutputTarget::new(gpu.device(), size))
                })
            };
            let (shared, registry, spares) = (shared.clone(), registry.clone(), spares.clone());
            let errors = job.errors;
            d.read_async(
                key,
                target,
                Box::new(move |frame| {
                    let Some((target, rect, pixels)) = frame else {
                        // Unreadable: render it after all.
                        shared.state.lock().unwrap().queued.retain(|t| *t != time);
                        shared.changed.notify_all();
                        return;
                    };
                    spares.lock().unwrap().follow(&target);
                    let texture = target.view().texture().clone();
                    let picture = Picture {
                        channels: None,
                        registry: registry.clone(),
                        id: registry.create("playback frame"),
                        rect,
                        bytes: u64::from(texture.width()) * u64::from(texture.height()) * 4,
                        source: None,
                        texture,
                        target: Some(target),
                        spares,
                        content_key: 0,
                    };
                    let slot = Arc::new(Slot {
                        time,
                        errors,
                        same_as: None,
                        picture: Arc::new(picture),
                    });
                    match registry.publish(slot.id, &slot.texture, wgpu::FilterMode::Linear) {
                        Ok(()) => {
                            let ram = Some(Arc::new(RamFrame::from_disk(&slot, pixels)));
                            deliver(&shared, epoch, &scene, slot, deps, reads, ram);
                        }
                        Err(e) => failed(&shared, epoch, &scene, time, &e.to_string()),
                    }
                }),
            );
            continue;
        }
        let started = Instant::now();
        let stopped = bae_gpu::stopped_submissions();
        let content = graph.as_ref().and_then(|graph| graph.key);
        let same = last.as_ref().filter(|last| {
            Some(last.content) == content
                && last.ram.get().is_none_or(Option::is_some)
                && last.stopped == stopped
                && last.view.same_view(&job.scene.key)
                && last.view.float == job.scene.key.float
                && last.slot.errors.is_empty()
                && job.errors.is_empty()
        });
        let same = same.map(|last| (last.slot.again(job.time), last.ram.clone()));
        // The frame's render cost (what the disk cache and Adaptive
        // Resolution weigh): the CPU time of the render call plus the GPU
        // time of its own work, not the time it waited in the queue nor how
        // late its completion was noticed.
        let clock = match same {
            Some(_) => None,
            None => bae_gpu::timer::FrameClock::start(&gpu),
        };
        #[cfg(test)]
        if same.is_none() {
            std::thread::sleep(Duration::from_millis(
                shared.slower.load(std::sync::atomic::Ordering::Relaxed),
            ));
        }
        // Tell temporal effects which frames will be requested next.
        let stride = job.stride;
        let step = job.rc.frame_rate.frame_duration();
        engine.ahead = (1..=8)
            .map(|k| Time::from_flicks(job.time.flicks() + step.flicks() * k * stride))
            .collect();
        engine.soon = shared.state.lock().unwrap().soon(job.time);
        // The parameters, the time or the comp changed, or playback
        // stopped (a new epoch): this frame is no longer wanted, and an AE
        // plug-in stuck on it is given up.
        let wanted: bae_render::effect::FrameWanted = {
            let (shared, epoch) = (shared.clone(), job.epoch);
            Arc::new(move || shared.state.lock().unwrap().epoch == epoch)
        };
        let render = || {
            let spare = spares.lock().unwrap().take();
            let schedule = shared.state.lock().unwrap().sequence_playback(job.time);
            bae_render::effect::with_frame_wanted(wanted, || {
                bae_render::footage::with_sequence_playback(schedule, || {
                    engine.render(
                        &job.stage,
                        &job.rc,
                        job.scene.key.resolution,
                        bae_render::Display::default(),
                        None,
                        spare,
                        None,
                        graph,
                    )
                })
            })
        };
        let drawing = crate::pace_log::Drawing::begin();
        let result = match &same {
            Some((slot, _)) => Ok(Some((slot.clone(), false))),
            None => render()
                .map_err(|e| e.to_string())
                .and_then(|(target, source, temporal)| {
                    let mut spares_now = spares.lock().unwrap();
                    spares_now.follow(&target);
                    // Not an interactive thread: it waits for the warm-up instead.
                    let Some(source) = source else {
                        spares_now.give(target);
                        return Ok(None);
                    };
                    drop(spares_now);
                    let rect = target.rect();
                    let source = job.scene.key.scope_source.then_some(source);
                    let texture = target.view().texture().clone();
                    let channels = engine.channels.clone();
                    let pick_bytes = channels
                        .as_ref()
                        .map_or(0, |c| c.layers.values().map(|l| l.pick_bytes()).sum());
                    let picture = Picture {
                        channels,
                        registry: registry.clone(),
                        id: registry.create("playback frame"),
                        rect,
                        bytes: u64::from(texture.width())
                            * u64::from(texture.height())
                            * u64::from(
                                bae_gpu::transfer::bytes_per_pixel(texture.format()).unwrap_or(4),
                            )
                            + pick_bytes
                            + source.as_ref().map_or(0, bae_render::GpuImage::byte_size),
                        source,
                        texture,
                        target: Some(target),
                        spares: spares.clone(),
                        content_key: engine.content_key.unwrap_or(0),
                    };
                    let slot = Arc::new(Slot {
                        time: job.time,
                        errors: job.errors,
                        same_as: None,
                        picture: Arc::new(picture),
                    });
                    registry
                        .publish(slot.id, &slot.texture, wgpu::FilterMode::Linear)
                        .map_err(|e| e.to_string())?;
                    Ok(Some((slot, temporal)))
                }),
        };
        match result {
            Ok(None) => {
                // A background pipeline or source is warming up. Keep this
                // frame outstanding and retry instead of ending a Skip 0 run.
                std::thread::sleep(Duration::from_millis(10));
                let mut state = shared.state.lock().unwrap();
                if state.epoch == epoch {
                    state.queued.retain(|t| *t != time);
                }
                shared.changed.notify_all();
            }
            Ok(Some((slot, temporal))) => {
                if same.is_none() {
                    shared
                        .rendered
                        .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                }
                tracing::debug!(
                    target: "bae_ui_motion::viewer",
                    "rendered {:.3} s in {:.1} ms (epoch {epoch}, now {})",
                    time.as_seconds(),
                    started.elapsed().as_secs_f64() * 1e3,
                    shared.state.lock().unwrap().epoch
                );
                if let Some(drawing) = drawing {
                    drawing.end(&scene.key.path, time);
                }
                let reads = if temporal {
                    Arc::new(FrameReads::untracked())
                } else {
                    reads
                };
                let frame =
                    Duration::try_from_secs_f64(job.rc.frame_rate.frame_duration().as_seconds())
                        .unwrap_or_default();
                let store = disk
                    .clone()
                    .zip(disk_key)
                    .filter(|_| !temporal && same.is_none() && slot.channels.is_none());
                let cost = Arc::new(std::sync::OnceLock::new());
                let (report, resolution) = (shared.cost.clone(), scene.key.resolution);
                let timed = clock.is_some() || same.is_some();
                if let Some(clock) = clock {
                    let (cost, report) = (cost.clone(), report.clone());
                    let cpu = started.elapsed();
                    clock.stop(&gpu, move |gpu_time| {
                        let took = cpu + gpu_time;
                        let _ = cost.set(took);
                        report.record(resolution, took);
                    });
                }
                {
                    let (cost, last_done) = (cost.clone(), last_done.clone());
                    let (shared, slot) = (shared.clone(), slot.clone());
                    let (scene, deps, reads) = (scene.clone(), deps.clone(), reads.clone());
                    let eager = {
                        let state = shared.state.lock().unwrap();
                        state.epoch == epoch
                            && state.demand.as_ref().is_some_and(|d| d.present_on_submit)
                    };
                    let publish_frame = move || {
                        // The UI may show this texture while the cache worker
                        // maps and copies it. Keep the request queued until
                        // its RAM entry exists so a cache pass cannot repeat it.
                        let mut state = shared.state.lock().unwrap();
                        if state.is_late(epoch) && state.is_current(&scene) && !state.shutdown {
                            state.late = Some(slot);
                            let repaint = state.demand.as_ref().map(|d| d.repaint.clone());
                            drop(state);
                            if let Some(repaint) = repaint {
                                repaint.request_repaint();
                            }
                            return;
                        }
                        if state.epoch == epoch && state.queued.contains(&time) && !state.shutdown {
                            let current = state.is_current(&scene);
                            // Drawn for RAM only: what is on screen stays.
                            let at_hand = state.cache.frames.contains(&scene.key.frame(time));
                            if !state.for_display(time) || current && at_hand {
                                return;
                            }
                            if current {
                                state.cache.frames.insert(
                                    scene.key.frame(time),
                                    slot.clone(),
                                    slot.own_bytes(),
                                    deps,
                                    slot.content_key,
                                );
                                state.cache.frames.set_reads(&scene.key.frame(time), reads);
                            }
                            crate::pace_log::ready(&scene.key.path, time);
                            publish(&shared, state, Ready { slot, current }, false);
                        }
                    };
                    // The texture's writer has already submitted to this
                    // queue. A later UI submission may sample it directly:
                    // queue ordering enforces the dependency without a CPU
                    // round trip through the GPU completion callback.
                    let on_complete = if eager {
                        publish_frame();
                        None
                    } else {
                        Some(publish_frame)
                    };
                    gpu.queue().on_submitted_work_done(move || {
                        // Without GPU timestamps: from the later of the
                        // render's start and the previous completion.
                        let now = Instant::now();
                        let mut last = last_done.lock().unwrap();
                        let took = now - started.max(*last);
                        *last = now;
                        drop(last);
                        if !timed {
                            let _ = cost.set(took);
                            report.record(resolution, took);
                        }
                        if let Some(publish_frame) = on_complete {
                            publish_frame();
                        }
                    });
                }
                let capture = {
                    let state = shared.state.lock().unwrap();
                    state.epoch == epoch && !state.shutdown && slot.bytes <= state.cache.room()
                };
                let (copy, ram) = match same {
                    Some((_, ram)) => (Copy::Same, ram),
                    None => {
                        let ram = InRam::default();
                        last = content.filter(|_| !temporal).map(|content| Drawn {
                            content,
                            view: scene.key.clone(),
                            slot: slot.clone(),
                            ram: ram.clone(),
                            stopped,
                        });
                        let buffers = || buffers.try_recv().unwrap_or_default();
                        let started = capture.then(|| ram::Pending::start(&gpu, &slot, buffers()));
                        (started.map_or(Copy::None, Copy::Started), ram)
                    }
                };
                let pending = CacheWrite {
                    urgent,
                    copy,
                    ram,
                    epoch,
                    scene,
                    slot,
                    deps,
                    reads,
                    store,
                    frame,
                    cost,
                    stopped,
                };
                if cache_tx.send(pending).is_err() {
                    return;
                }
            }
            Err(error) => failed(&shared, epoch, &job.scene, time, &error),
        }
    }
}

/// The frame drawn last, to show it again where the next one is the same.
struct Drawn {
    /// Its [`bae_render::Renderer::content_key`].
    content: u64,
    view: SceneKey,
    slot: Arc<Slot>,
    ram: InRam,
    /// [`CacheWrite::stopped`].
    stopped: u64,
}

/// A frame's copy in RAM once it is there, `None` when it does not get one.
type InRam = Arc<std::sync::OnceLock<Option<Arc<RamFrame>>>>;

enum Copy {
    None,
    Started(Result<ram::Pending, bae_gpu::GpuError>),
    /// The frame is the picture of one before, whose copy it shares.
    Same,
}

/// Cache writes carry their time and scene generation independently of the
/// order in which CPU copies finish. The GPU callback drives presentation.
struct CacheWrite {
    urgent: bool,
    epoch: u64,
    scene: Arc<Scene>,
    slot: Arc<Slot>,
    deps: Vec<bae_render::Dependency>,
    reads: Arc<FrameReads>,
    store: Option<(Arc<DiskFrames>, u64)>,
    frame: Duration,
    cost: Arc<std::sync::OnceLock<Duration>>,
    copy: Copy,
    ram: InRam,
    /// [`bae_gpu::stopped_submissions`] before the frame was drawn.
    stopped: u64,
}

fn cache_worker(
    gpu: Arc<GpuContext>,
    shared: Arc<Shared>,
    rx: Arc<Mutex<std::sync::mpsc::Receiver<CacheWrite>>>,
    recycle: std::sync::mpsc::SyncSender<ram::Buffers>,
) {
    use crate::disk_frames::SaveImage;
    loop {
        // Drop the receiver lock before mapping or copying any pixels.
        let received = rx.lock().unwrap().recv();
        let Ok(write) = received else { return };
        bae_gpu::warm_up::raise_priority(write.urgent);
        let (shutdown, stale) = {
            let state = shared.state.lock().unwrap();
            (state.shutdown, state.epoch != write.epoch)
        };
        let ram = match write.copy {
            // Written before this one was: another thread has it in hand.
            Copy::Same if !shutdown => write.ram.wait().clone(),
            Copy::Started(pending) if !shutdown && !stale => {
                match pending.and_then(|p| p.finish(&gpu, &write.slot)) {
                    Ok((frame, buffers)) => {
                        let _ = recycle.try_send(buffers);
                        frame.map(Arc::new)
                    }
                    Err(error) => {
                        tracing::warn!(%error, "RAM preview readback failed");
                        None
                    }
                }
            }
            _ => None,
        };
        // Cut short by the system, a frame is not kept: the viewer asks for it
        // again (`GpuPreview::purge`).
        let whole = || write.stopped == bae_gpu::stopped_submissions();
        let ram = ram.filter(|_| whole());
        let _ = write.ram.set(ram.clone());
        if shutdown {
            return;
        }
        if stale {
            continue;
        }
        // The render's cost decides whether the frame is worth storing.
        // Without a RAM copy (no RAM to spare) nothing has waited for the
        // frame's GPU work yet.
        if let Some((disk, key)) = write.store
            && gpu.wait_until(|| write.cost.get().is_some()).is_ok()
            && whole()
        {
            let image = match &ram {
                Some(frame) => SaveImage::Pixels(frame.pixels.share()),
                None => SaveImage::Texture {
                    texture: write.slot.texture.clone(),
                    _hold: write.slot.clone(),
                },
            };
            disk.save(
                key,
                image,
                write.slot.rect,
                *write.cost.get().expect("waited for"),
                write.frame,
            );
        }
        deliver(
            &shared,
            write.epoch,
            &write.scene,
            write.slot,
            write.deps,
            write.reads,
            ram,
        );
    }
}

/// A rendered or disk-loaded frame becomes reusable after its transfer to RAM.
fn deliver(
    shared: &Shared,
    epoch: u64,
    scene: &Scene,
    slot: Arc<Slot>,
    deps: Vec<bae_render::Dependency>,
    reads: Arc<FrameReads>,
    ram: Option<Arc<RamFrame>>,
) {
    let time = slot.time;
    // A frame that repeats a picture in RAM takes none.
    let first = slot.same_as.map(|first| scene.key.frame(first));
    let key = scene.key.frame(time);
    let mut state = shared.state.lock().unwrap();
    let (bytes, kept) = loop {
        if state.epoch != epoch || state.shutdown {
            return;
        }
        let there = |first| state.cache.ram.contains(&first);
        let bytes = match &ram {
            Some(frame) if !first.clone().is_some_and(there) => frame.bytes(),
            _ => 0,
        };
        if ram.is_none() || !state.is_current(scene) {
            break (bytes, false);
        }
        let order = state.demand.as_ref().and_then(PlayOrder::of);
        if state.cache.ram.suspect(&key).is_some() {
            // From before an edit: this one takes its place.
            state.cache.ram.remove(&key);
        }
        let settled = state.demand.as_ref().is_some_and(|d| d.settled);
        if let Some(kept) = (state.cache).make_room(order, Some(time), settled, bytes) {
            break (bytes, kept);
        }
        drop(state);
        std::thread::sleep(BETWEEN);
        state = shared.state.lock().unwrap();
    };
    state.one_done(time, Instant::now());
    if !state.is_current(scene) {
        // Drawn before an edit: shown in its turn, not kept.
        let wanted = |d: &Demand| d.times.contains(&time);
        if state.demand.as_ref().is_some_and(wanted) {
            let current = false;
            publish(shared, state, Ready { slot, current }, true);
        } else {
            state.queued.retain(|t| *t != time);
            shared.changed.notify_all();
        }
        return;
    }
    let requested = state
        .demand
        .as_ref()
        .is_some_and(|d| d.times.contains(&time));
    let cache = &mut state.cache;
    if let Some(frame) = ram.filter(|_| kept) {
        cache
            .ram
            .insert(key.clone(), frame, bytes, deps.clone(), slot.content_key);
        cache.ram.set_reads(&key, reads.clone());
    }
    // Not drawn again for RAM until the playhead moves on.
    if !cache.ram.contains(&key) && !cache.uncached.contains(&time) {
        cache.uncached.push(time);
    }
    if requested && !cache.frames.contains(&key) {
        cache.frames.insert(
            key.clone(),
            slot.clone(),
            slot.own_bytes(),
            deps,
            slot.content_key,
        );
        cache.frames.set_reads(&key, reads);
    }
    cache.revision += 1;
    if requested {
        let current = true;
        publish(shared, state, Ready { slot, current }, true);
    } else {
        // An older copy may finish after newer frames reached the viewer.
        // Its pixels belong in RAM, outside the display-ready queue.
        state.queued.retain(|t| *t != time);
        if let Some(demand) = &state.demand {
            demand.repaint.request_repaint();
        }
        shared.changed.notify_all();
    }
}

fn ready(shared: &Shared, epoch: u64, scene: &Scene, slot: Arc<Slot>) {
    let state = shared.state.lock().unwrap();
    if state.epoch == epoch && !state.shutdown {
        let current = state.is_current(scene);
        publish(shared, state, Ready { slot, current }, true);
    }
}

fn publish(
    shared: &Shared,
    mut state: std::sync::MutexGuard<'_, Mailbox>,
    slot: Ready,
    retire: bool,
) {
    if retire {
        state.queued.retain(|t| *t != slot.time);
    }
    if !slot.current && !state.allow_old {
        shared.changed.notify_all();
        return;
    }
    state.ready.retain(|s| s.time != slot.time);
    state.ready.push_back(slot);
    while state.ready.len() > DEPTH {
        state.ready.pop_front();
    }
    let repaint = state.demand.as_ref().map(|d| d.repaint.clone());
    drop(state);
    if let Some(ctx) = repaint {
        ctx.request_repaint();
    }
    shared.changed.notify_all();
}

/// The process's memory outside the preview cache and what the system can
/// still give out, with the cache's size when they were read.
#[derive(Clone, Copy, Debug, Default)]
struct MemorySample {
    cached: u64,
    other_resident: Option<u64>,
    available: Option<u64>,
}

/// What the system said is free, and what the process and its helpers held then. macOS
/// says the same for up to a second: playback fills gigabytes meanwhile, and plug-ins
/// take and give back as much.
#[derive(Clone, Copy)]
struct SystemSaid {
    free: Option<u64>,
    cached: u64,
    other_resident: Option<u64>,
    swing: bae_platform::memory::Swing,
}

/// Sampled on each budget decision. Even one second of high-rate 4K
/// playback can consume several GiB. RAM already charged to the
/// preview must not be subtracted again from the application's allowance.
/// `available` leaves out the part of the AE plug-in runners' share they do
/// not hold now ([`bae_platform::memory::helpers`]): a runner starting takes
/// that part, not memory the preview counted on. It is the same whether they
/// render at the moment or not ([`bae_platform::memory::Swing`]). The second
/// value is what the system has free now, with all that.
fn memory_sample(reserve: u64) -> (MemorySample, Option<u64>) {
    static LOGGED: Mutex<MemorySample> = Mutex::new(MemorySample {
        cached: 0,
        other_resident: None,
        available: None,
    });
    static SAID: Mutex<Option<SystemSaid>> = Mutex::new(None);
    // Those being given back too: they are not other programs' memory.
    let ram = bae_media::memory::preview_ram();
    let cached = ram.bytes() + bae_media::pictures::bytes() + ram::freeing();
    let helpers = bae_platform::memory::helpers();
    let free = bae_platform::memory::available_bytes();
    let mut said = SAID.lock().unwrap();
    let said = match *said {
        Some(before) if before.free == free => before,
        _ => *said.insert(SystemSaid {
            free,
            cached,
            other_resident: held_by_bae().map(|held| held.saturating_sub(cached)),
            swing: helpers.swing(),
        }),
    };
    // The cache's frames since then.
    let now = |free: u64| (free + said.cached).saturating_sub(cached);
    let s = MemorySample {
        cached,
        other_resident: said.other_resident,
        available: free
            .map(|free| now(said.swing.steady(free, reserve)))
            // (What they take again is off already.)
            .map(|free| less_helpers(free, helpers.unused().saturating_sub(said.swing.up))),
    };
    // A line whenever the cache or the rest of the process moved by 512 MB,
    // so a log tells growth inside the cache from growth outside it.
    let mut logged = LOGGED.lock().unwrap();
    let moved = |a: u64, b: u64| a.abs_diff(b) >= 512 << 20;
    if moved(s.cached, logged.cached)
        || moved(
            s.other_resident.unwrap_or(0),
            logged.other_resident.unwrap_or(0),
        )
    {
        let mib = |b: Option<u64>| b.map_or(-1, |b| (b >> 20) as i64);
        tracing::info!(
            "preview memory: cache {} MiB of {} MiB, rest of the process {} MiB, system available {} MiB",
            s.cached >> 20,
            ram.budget() >> 20,
            mib(s.other_resident),
            mib(s.available),
        );
        *logged = s;
    }
    (s, free.map(now))
}

/// What the process holds. On macOS its footprint: frames the system
/// compressed are no longer resident, and the resident memory was less than
/// the cache alone.
fn held_by_bae() -> Option<u64> {
    if cfg!(target_os = "macos") {
        bae_platform::process::memory_of_pid(std::process::id())
    } else {
        bae_platform::memory::resident_bytes()
    }
}

/// What is free without the part of the AE plug-in runners' share they do not
/// hold yet: at most a quarter of it. Their whole share is an eighth of the
/// memory installed, all there is on a machine busy with other programs.
fn less_helpers(available: u64, unused: u64) -> u64 {
    available - unused.min(available / 4)
}

/// The RAM preview's budget: installed RAM less the reserve for other
/// programs and the rest of this process (AE's rule); and, as other
/// programs' memory counts too, no more than keeps the reserve (at least
/// 1 GiB) free in the system now, but never under [`RAM_FLOOR`] (within the
/// first limit), so a machine short of memory still caches the frames around
/// the current time. A smaller budget evicts the least recently used frames.
fn ram_budget(reserved_gb: i64, installed: Option<u64>, sample: MemorySample) -> u64 {
    const BLOCK: u64 = RAM_BLOCK;
    let reserved = (reserved_gb.max(0) as u64).saturating_mul(1 << 30);
    let installed = installed.map_or(512 << 20, |total| {
        let available = total.saturating_sub(reserved);
        sample.other_resident.map_or(available / 2, |other| {
            available
                .saturating_sub(other.div_ceil(BLOCK).saturating_mul(BLOCK))
                .saturating_sub(BLOCK)
        })
    });
    sample.available.map_or(installed, |available| {
        let room = sample
            .cached
            .saturating_add(available)
            .saturating_sub(reserved.max(1 << 30));
        installed.min((room / BLOCK * BLOCK).max(RAM_FLOOR))
    })
}

/// Leaves room for in-flight transfers and rounds non-cache residency up,
/// so small fluctuations do not cause repeated eviction.
const RAM_BLOCK: u64 = 256 << 20;

/// What the RAM preview may hold with `reserve` left free. Its own bytes
/// are already missing from the available memory. It keeps a few seconds of
/// frames ([`preview_floor`]) when other programs leave less than that, but
/// no more than they leave.
fn preview_room(reserve: u64, installed: Option<u64>, sample: MemorySample) -> u64 {
    sample.available.map_or(u64::MAX, |free| {
        let all = sample.cached.saturating_add(free);
        all.saturating_sub(reserve)
            .max(preview_floor(installed).min(all / 2))
    })
}

/// What other programs cannot take from the RAM preview: 512 MiB on a machine
/// with 16 GiB, 4 GiB (120 frames of 8-bit 4K) with 128. Without it playback
/// draws every frame again on each loop, just when the machine is busy.
fn preview_floor(installed: Option<u64>) -> u64 {
    (installed.unwrap_or_default() / 32).clamp(RAM_FLOOR, 4 << 30)
}

fn preview_reserve(reserved_gb: i64, explicit: bool, installed: Option<u64>) -> u64 {
    let requested = if explicit {
        reserved_gb.max(0) as u64
    } else {
        0
    };
    bae_platform::memory::reserve(installed, requested.saturating_mul(1 << 30))
}

/// The default quarter of the memory (or more by the reserve's rule), if there
/// is room for it.
fn preview_ram_budget(
    reserved_gb: i64,
    explicit: bool,
    installed: Option<u64>,
    sample: MemorySample,
) -> u64 {
    let reserve = preview_reserve(reserved_gb, explicit, installed);
    let mut target = ram_budget(reserved_gb, installed, sample);
    if let Some(total) = installed {
        if !explicit && sample.available.is_some() {
            target = target.max(total / 4);
        }
        target = target.min(
            total
                .saturating_sub(reserve)
                .saturating_sub(sample.other_resident.unwrap_or(0)),
        );
    }
    target.min(preview_room(reserve, installed, sample)) / RAM_BLOCK * RAM_BLOCK
}

/// The RAM preview's budget now: [`preview_ram_budget`] held steady by the
/// process's [`RamGovernor`] (or what a test set).
fn ram_budget_now(shared: &Shared, (reserved_gb, explicit): (i64, bool)) -> u64 {
    #[cfg(test)]
    {
        let set = shared
            .test_ram_budget
            .load(std::sync::atomic::Ordering::Relaxed);
        if set > 0 {
            return set;
        }
        if let Some(sim) = shared.test_memory.lock().unwrap().as_mut() {
            let reserve = preview_reserve(reserved_gb, explicit, Some(sim.installed));
            let pressure = if sim.pressure
                || sim
                    .sample
                    .available
                    .is_some_and(|n| n < reserve.div_ceil(2))
            {
                bae_platform::memory::Pressure::Warning
            } else {
                bae_platform::memory::Pressure::Normal
            };
            return sim.governor.allowed(
                (reserved_gb, explicit),
                Some(sim.installed),
                sim.sample,
                pressure,
                sim.now,
            );
        }
    }
    #[cfg(not(test))]
    let _ = shared;
    static GOVERNOR: Mutex<RamGovernor> = Mutex::new(RamGovernor::new());
    let installed = bae_platform::memory::total_bytes();
    let (mut sample, free) = memory_sample(bae_platform::memory::reserve(installed, 0));
    let reserve = preview_reserve(reserved_gb, explicit, installed);
    let pressure = bae_platform::memory::pressure(free, reserve);
    let mut governor = GOVERNOR.lock().unwrap();
    if let (Some(counted), Some(free)) = (sample.available, free) {
        let mut available = governor.counted(counted, free, reserve, Instant::now());
        // The system says memory is short well before it is (it compresses what programs
        // do not use): what is cached stays then.
        if pressure == bae_platform::memory::Pressure::Warning && free >= reserve / 2 {
            available = available.max(reserve);
        }
        sample.available = Some(available);
    }
    governor.allowed(
        (reserved_gb, explicit),
        installed,
        sample,
        pressure,
        Instant::now(),
    )
}

/// After it shrank, the RAM preview's budget grows again only this much
/// later, so memory coming and going does not empty and refill the cache.
const REGROW_AFTER: Duration = Duration::from_secs(3);

/// How long what plug-ins at work left less than was counted on is remembered.
const REMEMBERED: Duration = Duration::from_secs(300);

/// The RAM preview's budget grows only when the memory allowed more for
/// this long (a moment of free memory is not a reason).
const GROW_AFTER: Duration = Duration::from_secs(2);

/// Holds the RAM preview's budget steady while the memory the system has
/// free moves: a budget that follows it drops cached frames, which then have
/// to be drawn again, and makes the viewer try again the ones that did not
/// fit.
///
/// - With less than the reserve free, the cache stops growing; what is
///   cached stays.
/// - With less than half the reserve free it gives back what the whole reserve
///   needs; when the system says memory is critical, all but [`RAM_FLOOR`].
/// - It grows only by a tenth or more, once the memory allowed that for
///   [`GROW_AFTER`], and not within [`REGROW_AFTER`] of shrinking.
/// - What the rest of BAE takes more for a few seconds goes off it, as far as the
///   memory no longer allows it: unlike free memory that does not swing. (macOS said memory was short
///   with 2.4 GB free: the budget had stayed while the rest grew by 1.1.)
/// - A changed setting (Preferences' reserve) applies at once.
#[derive(Debug)]
struct RamGovernor {
    budget: Option<u64>,
    /// What the rest of BAE held when the budget was last fit to it.
    other: Option<u64>,
    /// Since when it holds more, and the least of that.
    other_more: Option<(Instant, u64)>,
    settings: Option<(i64, bool)>,
    shrunk: Option<Instant>,
    /// Since when the memory allows a tenth more.
    more_since: Option<Instant>,
    /// The cache stopped growing: the reserve is all that is free.
    full: bool,
    /// The budget it had before it stopped or gave way, and since when the memory
    /// allows more than now.
    stopped: Option<(u64, Option<Instant>)>,
    /// Plug-ins at work left so much less than was counted on, and when they did.
    too_much: Option<(u64, Instant)>,
}

impl RamGovernor {
    const fn new() -> Self {
        Self {
            budget: None,
            other: None,
            other_more: None,
            settings: None,
            shrunk: None,
            more_since: None,
            full: false,
            stopped: None,
            too_much: None,
        }
    }

    fn allowed(
        &mut self,
        settings: (i64, bool),
        installed: Option<u64>,
        sample: MemorySample,
        pressure: bae_platform::memory::Pressure,
        now: Instant,
    ) -> u64 {
        use bae_platform::memory::Pressure;
        let (gb, explicit) = settings;
        let mut target = preview_ram_budget(gb, explicit, installed, sample);
        if pressure == Pressure::Critical {
            target = target.min(RAM_FLOOR);
        }
        let short = pressure != Pressure::Normal;
        let reserve = preview_reserve(gb, explicit, installed);
        let before = self.budget;
        // Short, but with the reserve left: no more than before, and no less.
        let left = sample.available.is_some_and(|free| free >= reserve);
        let gives = pressure == Pressure::Critical || (short && !left);
        let wanted = match short && !gives {
            true => target.min(before.unwrap_or(target)),
            false => target,
        };
        let mut kept = self.next(wanted, gives, settings, now);
        if before.is_none_or(|before| kept > before) {
            self.other = None;
        }
        kept = self.less_others(kept, target, sample.other_resident.unwrap_or(0), now);
        let full = short || sample.available.is_some_and(|free| free < reserve);
        // Once, not every time: what is cached goes down with every edit.
        if full && !self.full {
            let less = kept.min(sample.cached.max(target));
            // (Not when it stops for the second time before that is over.)
            let had = before.map_or(kept, |before| before.max(kept));
            let before = self.stopped.map_or(had, |(before, _)| before);
            (self.stopped, self.budget) = (Some((before, None)), Some(less));
            kept = less;
        }
        self.full = full;
        // Once there is more again it grows as far as before, be it less than a tenth: a
        // loop of which a few frames are missing draws them again and again.
        if let Some((before, free)) = self.stopped {
            let passed = |t: Instant, d| now.saturating_duration_since(t) >= d;
            let free = (!full && target > kept).then(|| free.unwrap_or(now));
            let settled = self.shrunk.is_none_or(|t| passed(t, REGROW_AFTER));
            if settled && free.is_some_and(|t| passed(t, GROW_AFTER)) {
                kept = before.min(target).max(kept);
                self.budget = Some(kept);
            }
            self.stopped = (kept < before).then_some((before, free));
        }
        kept
    }

    /// What is `available`, as was counted with what plug-ins take ([`Swing::steady`]):
    /// when no more than half the `reserve` was `free` while they worked, so much less that
    /// this half is, for [`REMEMBERED`] (else it would come again with their next frames).
    ///
    /// [`Swing::steady`]: bae_platform::memory::Swing::steady
    fn counted(&mut self, available: u64, free: u64, reserve: u64, now: Instant) -> u64 {
        let recent = |t: Instant| now.saturating_duration_since(t) < REMEMBERED;
        let known = self.too_much.filter(|(_, at)| recent(*at));
        let known = known.map_or(0, |(bytes, _)| bytes);
        let available = available.saturating_sub(known);
        if free >= reserve / 2 {
            return available;
        }
        let real = free + reserve / 2;
        let more = available.saturating_sub(real);
        if more > 0 {
            self.too_much = Some((known + more, now));
        }
        available.min(real)
    }

    /// `budget` less what the rest of BAE, which holds `other`, has taken since the
    /// budget was set, as far as `target` is less. (Frames that are being given back
    /// count with the rest for a moment.)
    fn less_others(&mut self, budget: u64, target: u64, other: u64, now: Instant) -> u64 {
        let before = *self.other.get_or_insert(other);
        if target >= budget {
            (self.other, self.other_more) = (Some(before.max(other)), None);
            return budget;
        }
        if other < before + RAM_BLOCK {
            self.other_more = None;
            return budget;
        }
        let (since, least) = self.other_more.unwrap_or((now, other));
        let least = least.min(other);
        self.other_more = Some((since, least));
        if now.saturating_duration_since(since) < REGROW_AFTER {
            return budget;
        }
        let more = (least - before) / RAM_BLOCK * RAM_BLOCK;
        let less = budget.saturating_sub(more).max(target);
        (self.other, self.other_more) = (Some(before + more), None);
        self.budget = Some(less);
        less
    }

    /// The budget to keep, given the one the memory allows now (`target`),
    /// whether the system is short of memory, the settings it follows
    /// (reserve, set explicitly) and the time.
    fn next(&mut self, target: u64, pressure: bool, settings: (i64, bool), now: Instant) -> u64 {
        let budget = match self.budget {
            Some(budget) if self.settings == Some(settings) => budget,
            _ => {
                self.settings = Some(settings);
                self.budget = Some(target);
                self.more_since = None;
                return target;
            }
        };
        let more = !pressure && target >= budget.saturating_add((budget / 10).max(RAM_BLOCK));
        if !more {
            self.more_since = None;
        }
        let since = |t: Option<Instant>, d: Duration| {
            t.is_none_or(|t| now.saturating_duration_since(t) >= d)
        };
        let kept = if target < budget && pressure {
            self.shrunk = Some(now);
            target
        } else if more {
            let first = *self.more_since.get_or_insert(now);
            if since(Some(first), GROW_AFTER) && since(self.shrunk, REGROW_AFTER) {
                self.more_since = None;
                target
            } else {
                budget
            }
        } else {
            budget
        };
        self.budget = Some(kept);
        kept
    }
}

/// Tests: the memory a viewer's budget follows, instead of the system's.
#[cfg(test)]
pub(crate) struct SimulatedMemory {
    installed: u64,
    sample: MemorySample,
    pressure: bool,
    start: Instant,
    now: Instant,
    governor: RamGovernor,
}

/// Preferred cache floor before enforcing the system reserve.
const RAM_FLOOR: u64 = 512 << 20;

#[cfg(test)]
mod tests {
    #[test]
    fn the_frames_playback_needs_last_go_first_either_way() {
        use super::{FrameRate, PlayOrder, TimeRange};
        let rate = FrameRate::FPS_30;
        let t = |frame| rate.frame_to_time(frame);
        // A work area of the frames 10 to 19, some cached outside it.
        let range = TimeRange::new(t(10), t(20));
        let order = |looping, reverse| {
            let order = PlayOrder::playing(t(14), range, looping, reverse, rate).unwrap();
            let mut frames = vec![5, 10, 13, 14, 15, 19, 30];
            frames.sort_by_key(|&f| std::cmp::Reverse(order.rank(t(f))));
            frames
        };
        assert_eq!(order(true, false), [30, 5, 13, 10, 19, 15, 14]);
        assert_eq!(order(true, true), [30, 5, 15, 19, 10, 13, 14]);
        // Not to come again: those passed go before any that do.
        assert_eq!(order(false, false), [30, 5, 10, 13, 19, 15, 14]);
        assert_eq!(order(false, true), [30, 5, 19, 15, 10, 13, 14]);
    }

    #[test]
    fn missing_frames_are_drawn_as_early_as_their_weight_asks() {
        let ms = |ms| super::Duration::from_micros((ms * 1e3) as u64);
        let shows = ms(16.667);
        let lead = |missing, room, pace: Option<f64>| {
            let lead = super::lead(missing, room, pace.map(ms), shows);
            // Those missing are then all there when they play.
            let late = missing as f64 * (pace.unwrap_or(0.) / 16.667 - 1.) - lead as f64;
            (lead, late <= 0.)
        };
        // Drawn faster than they play, or not known yet.
        assert_eq!(lead(54, 186, Some(2.)), (15, true));
        assert_eq!(lead(54, 186, Some(16.667)), (15, true));
        assert_eq!(lead(54, 186, None), (60, true));
        // Twice as long: 54 frames take as long as 108 play.
        assert_eq!(lead(54, 186, Some(33.334)), (68, true));
        // Never in time: no earlier than half of what RAM holds.
        assert_eq!(lead(54, 186, Some(100.)), (93, false));
        assert_eq!(lead(200, 40, Some(33.334)), (20, false));
    }

    /// Free memory going up and down by a gigabyte or two (an AE plug-in's
    /// runners starting and stopping) leaves the budget where it is.
    #[test]
    fn playback_is_looked_ahead_a_second_the_way_it_goes() {
        let marks = |at, reverse, looping| landmarks(at, 0..100, 12, reverse, looping);
        assert_eq!(marks(0, false, false), [12, 24]);
        assert_eq!(marks(11, false, false), [12, 24]);
        assert_eq!(marks(12, false, false), [24, 36]);
        // To the last frame, and on from the first when it loops.
        assert_eq!(marks(90, false, false), [96, 99]);
        assert_eq!(marks(90, false, true), [96, 99, 0, 12]);
        assert!(marks(99, false, false).is_empty());
        // Backward.
        assert_eq!(marks(50, true, false), [48, 36]);
        assert_eq!(marks(48, true, false), [36, 24]);
        assert_eq!(marks(5, true, false), [0]);
        assert_eq!(marks(5, true, true), [0, 99, 96, 84]);
        // From outside, and in a loop shorter than a second.
        assert!(landmarks(-30, 0..100, 12, false, false).is_empty());
        assert_eq!(landmarks(3, 0..5, 12, false, true), [4, 0]);
    }

    /// Found by the ends of a few ranges, the frame to drop is the one that
    /// ranks last of all: 300 caches with frames here and there.
    #[test]
    fn the_frame_playback_needs_last_is_found() {
        let key = SceneKey {
            revision: 0,
            files: 0,
            path: PrimPath::new("/comps/a").unwrap(),
            resolution: [1; 2],
            display: 0,
            scope_source: false,
            sources: None,
            effects: None,
            float: false,
        };
        let mut random = 7u64;
        let mut below = |n: i64| {
            random = random.wrapping_mul(6364136223846793005).wrapping_add(1);
            (random >> 33) as i64 % n
        };
        for round in 0..300 {
            let mut cache: FrameCache<()> = FrameCache::new(1 << 20);
            for n in 0..=below(12) {
                cache.insert(key.frame(Time(below(40))), (), 1, vec![], 1);
                if n == 4 {
                    // From before an edit.
                    cache.suspect_all();
                }
            }
            let start = below(30);
            let range = TimeRange::new(Time(start), Time(start + 1 + below(20)));
            let order = PlayOrder {
                at: Time(start + below(range.duration().0)),
                range,
                looping: below(2) == 0,
                reverse: below(2) == 0,
            };
            while cache.stats().entries > 0 {
                let times = cache.cached_times(&key.path);
                let rank = |t: &Time| order.rank(*t);
                let last = order.last(&cache, &key).expect("there are frames");
                let worst = times.iter().map(rank).max().unwrap();
                assert_eq!(rank(&last), worst, "{round}: {order:?} {times:?}");
                let stale = |t: &&Time| cache.suspect(&key.frame(**t)).is_some();
                let stale = times.iter().filter(stale).map(rank).max();
                let last_stale = order.last_stale(&cache, &key).map(|t| rank(&t));
                assert_eq!(last_stale, stale, "{round}: {order:?} {times:?}");
                cache.remove(&key.frame(last));
            }
            assert_eq!(order.last(&cache, &key), None);
        }
    }

    #[test]
    fn the_ram_budget_stays_while_free_memory_swings() {
        use std::time::{Duration, Instant};
        let gib = 1u64 << 30;
        let start = Instant::now();
        let at = |s: u64| start + Duration::from_secs(s);
        let mut g = super::RamGovernor::new();
        let settings = (0, false);
        assert_eq!(g.next(4 * gib, false, settings, at(0)), 4 * gib);
        for (s, target) in [
            (1, 3 * gib),
            (2, 7 * gib / 2),
            (3, 2 * gib),
            (4, 17 * gib / 4),
        ] {
            assert_eq!(g.next(target, false, settings, at(s)), 4 * gib, "{s} s");
        }
        // A tenth more for a moment: stays; for 2 s: grows.
        assert_eq!(g.next(5 * gib, false, settings, at(5)), 4 * gib);
        assert_eq!(g.next(5 * gib, false, settings, at(6)), 4 * gib);
        assert_eq!(g.next(5 * gib, false, settings, at(7)), 5 * gib);
    }

    /// Short of memory, it shrinks at once; it grows again only a few seconds
    /// later, and not while the system is still short.
    #[test]
    fn the_ram_budget_shrinks_under_pressure_and_grows_back_late() {
        use std::time::{Duration, Instant};
        let gib = 1u64 << 30;
        let start = Instant::now();
        let at = |s: u64| start + Duration::from_secs(s);
        let mut g = super::RamGovernor::new();
        let settings = (0, false);
        g.next(4 * gib, false, settings, at(0));
        assert_eq!(g.next(2 * gib, true, settings, at(1)), 2 * gib);
        assert_eq!(g.next(4 * gib, false, settings, at(5)), 2 * gib);
        assert_eq!(g.next(4 * gib, true, settings, at(12)), 2 * gib);
        assert_eq!(g.next(4 * gib, false, settings, at(13)), 2 * gib);
        assert_eq!(g.next(4 * gib, false, settings, at(15)), 4 * gib);
        // Preferences' reserve changed: at once, either way.
        assert_eq!(g.next(gib, false, (6, true), at(16)), gib);
        assert_eq!(g.next(3 * gib, false, (6, false), at(17)), 3 * gib);
    }

    #[test]
    fn the_cache_leaves_the_reserved_ram_alone() {
        let gib = 1u64 << 30;
        let sample =
            |other: Option<u64>, cached: u64, available: Option<u64>| super::MemorySample {
                cached,
                other_resident: other,
                available,
            };
        assert_eq!(
            super::ram_budget(24, Some(128 * gib), sample(Some(4 * gib), 0, None)),
            100 * gib - (256 << 20)
        );
        assert_eq!(
            super::ram_budget(64, Some(16 * gib), sample(Some(gib), 0, None)),
            0
        );
        assert_eq!(super::ram_budget(6, None, sample(None, 0, None)), 512 << 20);
    }

    /// The 5090 case: 128 GB installed, but other programs have committed
    /// all but 70 GB. The cache stops where the reserve would be used up
    /// (it holds 10 GB: 10 + 70 - 24), and shrinks when the system has less
    /// free than the reserve.
    #[test]
    fn the_cache_leaves_the_reserve_free_in_the_system() {
        let gib = 1u64 << 30;
        let sample = |cached: u64, available: u64| super::MemorySample {
            cached,
            other_resident: Some(gib),
            available: Some(available),
        };
        assert_eq!(
            super::ram_budget(24, Some(128 * gib), sample(10 * gib, 70 * gib)),
            56 * gib
        );
        assert_eq!(
            super::ram_budget(24, Some(128 * gib), sample(30 * gib, 4 * gib)),
            10 * gib
        );
        // At least 1 GiB stays free with no reserve.
        assert_eq!(
            super::ram_budget(0, Some(16 * gib), sample(0, 3 * gib)),
            2 * gib
        );
        // Almost nothing free (a 7 GB CI machine): the frames around the
        // current time still fit; the reserve set in Preferences still rules.
        assert_eq!(
            super::ram_budget(3, Some(7 * gib), sample(0, gib)),
            super::RAM_FLOOR
        );
        assert_eq!(super::ram_budget(64, Some(16 * gib), sample(0, gib)), 0);
    }

    /// With Preferences' default reserve the cache may hold a quarter of the
    /// memory (16 GB: 4 GiB) while 2 GiB stay free, never less than the
    /// reserve's rule; it shrinks as the system runs short. A reserve the
    /// user set is the only rule.
    #[test]
    fn the_default_cache_holds_a_quarter_of_the_memory() {
        let gib = 1u64 << 30;
        let sample = |cached: u64, available: u64| super::MemorySample {
            cached,
            other_resident: Some(gib),
            available: Some(available),
        };
        let default = |s| super::preview_ram_budget(3, false, Some(16 * gib), s);
        // The machine measured: 4.3 GB free gave 1280 MiB.
        assert_eq!(
            super::ram_budget(3, Some(16 * gib), sample(0, 4 * gib + (300 << 20))),
            gib + (256 << 20)
        );
        // 6 GB free: the reserve's rule gives 3 GiB, the default 4.
        assert_eq!(
            super::ram_budget(3, Some(16 * gib), sample(0, 6 * gib)),
            3 * gib
        );
        assert_eq!(default(sample(0, 6 * gib)), 4 * gib);
        // Holding 4 GiB, 2.5 GB still free: it keeps them.
        assert_eq!(default(sample(4 * gib, 5 * gib / 2)), 4 * gib);
        // Under pressure it gives back down to what leaves 2 GiB free...
        assert_eq!(default(sample(4 * gib, gib)), 3 * gib);
        // ...and to the floor.
        assert_eq!(default(sample(0, gib)), super::RAM_FLOOR);
        assert_eq!(
            default(sample(0, 4 * gib + (300 << 20))),
            2 * gib + (256 << 20)
        );
        // More than the quarter where the reserve's rule allows it.
        assert_eq!(
            super::preview_ram_budget(24, false, Some(128 * gib), sample(10 * gib, 70 * gib)),
            56 * gib
        );
        // A reserve the user set: its rule alone (1280 MiB here).
        assert_eq!(
            super::preview_ram_budget(3, true, Some(16 * gib), sample(0, 4 * gib + (300 << 20))),
            gib + (256 << 20)
        );
        // No figure for the free memory: the reserve's rule.
        let unknown = super::MemorySample {
            cached: 0,
            other_resident: Some(gib),
            available: None,
        };
        assert_eq!(
            super::preview_ram_budget(3, false, Some(16 * gib), unknown),
            super::ram_budget(3, Some(16 * gib), unknown)
        );
    }

    /// Memory moving around the reserve moves the budget once, not with
    /// every sample, and leaves a full machine a few frames.
    #[test]
    fn the_ram_budget_stops_growing_at_the_reserve() {
        use bae_platform::memory::Pressure::*;
        let (gib, mib) = (1u64 << 30, 1u64 << 20);
        let sample = |cached, available| super::MemorySample {
            cached,
            available: Some(available),
            other_resident: Some(gib),
        };
        let mut g = super::RamGovernor::new();
        let start = std::time::Instant::now();
        let mut budget = |s, ms| {
            let now = start + Duration::from_millis(ms);
            g.allowed((3, false), Some(16 * gib), s, Normal, now)
        };
        assert_eq!(budget(sample(0, 6 * gib), 0), 4 * gib);
        // Another program took memory while the cache was filling.
        assert_eq!(budget(sample(gib, 2 * gib - mib), 100), gib);
        for i in 0..600 {
            let free = 2 * gib - 40 * mib + (i % 5) * 20 * mib;
            assert_eq!(budget(sample(gib, free), 116 + i * 16), gib, "{i}");
        }
        // An edit dropped the cached frames: as many fit again.
        assert_eq!(budget(sample(gib, 2 * gib - mib), 10_000), gib);
        assert_eq!(budget(sample(0, 2 * gib - mib), 10_016), gib);
        // The memory came back, and stayed.
        assert_eq!(budget(sample(gib, 5 * gib), 11_000), gib);
        assert_eq!(budget(sample(gib, 5 * gib), 13_000), 4 * gib);

        let mut g = super::RamGovernor::new();
        let mut full = |s| g.allowed((3, false), Some(16 * gib), s, Normal, start);
        assert_eq!(full(sample(0, 3 * gib / 2)), 512 * mib);
        assert_eq!(full(sample(512 * mib, gib)), 512 * mib);
    }

    /// The 5090 with a renderer next to it (the user's log): 41 GiB free when
    /// BAE started, then between 13 and 23 as the renderer worked. An eighth
    /// of the memory kept free left the preview 512 MiB, then none.
    #[test]
    fn another_large_program_leaves_the_preview_its_frames() {
        use bae_platform::memory::Pressure;
        let (gib, mib) = (1u64 << 30, 1u64 << 20);
        let start = std::time::Instant::now();
        let mut g = super::RamGovernor::new();
        let mut cached = 0;
        let mut seen = Vec::new();
        for (i, free) in [
            41_511, 23_018, 23_261, 21_315, 23_084, 21_322, 13_559, 5_000,
        ]
        .into_iter()
        .chain([1_500, 900, 1_500, 13_000, 20_000, 20_000, 20_000])
        .enumerate()
        {
            let sample = super::MemorySample {
                cached,
                available: Some(free * mib),
                other_resident: Some(gib),
            };
            let reserve = bae_platform::memory::reserve(Some(128 * gib), 0);
            let pressure = if free * mib < reserve / 2 {
                Pressure::Warning
            } else {
                Pressure::Normal
            };
            let now = start + Duration::from_secs(5 * i as u64);
            let budget = g.allowed((24, false), Some(128 * gib), sample, pressure, now);
            seen.push(budget / mib);
            // It fills up in the meantime.
            cached = budget.min(cached + 3 * gib);
        }
        // A plug-in in use: its runners' 16 GiB were taken off as well.
        assert_eq!(
            super::less_helpers(27_166 * mib, 16 * gib),
            20_375 * mib - mib / 2
        );
        assert_eq!(super::less_helpers(60 * gib, 4 * gib), 56 * gib);
        assert!(seen[..8].iter().all(|b| *b == 32 << 10), "{seen:?}");
        assert!(seen.iter().all(|b| *b >= 4 << 10), "{seen:?}");
        assert!(*seen.last().unwrap() >= 16 << 10, "{seen:?}");
    }

    /// Two plug-ins' runners that take 1.8 GB each for a frame and give it back, on a
    /// machine with 16 GB: the budget is the same whether they work or not, and a
    /// gigabyte stays free when they do. It gives way when another program takes that,
    /// as far as it takes, and is back a few seconds after the memory is.
    #[test]
    fn plug_ins_at_work_leave_the_ram_budget_alone() {
        use bae_platform::memory::{Pressure, Swing, reserve};
        let (gib, mib) = (1u64 << 30, 1u64 << 20);
        let (installed, start) = (16 * gib, std::time::Instant::now());
        let mut g = super::RamGovernor::new();
        let (mut cached, mut budget, mut step) = (0, 0, 0);
        let mut least = u64::MAX;
        // Frames of 4K, five a second, with so much taken by others: the budgets.
        let mut play = |others: u64, frames: u64| {
            let mut budgets = Vec::new();
            for _ in 0..frames {
                step += 1;
                let work = step % 3 != 0;
                let held = if work { 3600 * mib } else { 200 * mib };
                let free = installed - others - gib - held - cached;
                let swing = Swing {
                    up: 3600 * mib - held,
                    down: held - 200 * mib,
                };
                least = least.min(free);
                let now = start + Duration::from_millis(200 * step);
                let reserve = reserve(Some(installed), 0);
                let steady = swing.steady(free, reserve);
                let sample = super::MemorySample {
                    cached,
                    other_resident: Some(gib),
                    available: Some(g.counted(steady, free, reserve, now)),
                };
                let pressure = match free < gib {
                    true => Pressure::Warning,
                    false => Pressure::Normal,
                };
                budget = g.allowed((3, false), Some(installed), sample, pressure, now);
                budgets.push(budget);
                cached = (cached + 32 * mib).min(budget);
            }
            (budgets, cached, std::mem::replace(&mut least, u64::MAX))
        };
        let (budgets, cached, least) = play(11 * gib / 2, 200);
        let first = budgets[0];
        assert!(first >= 4 * gib, "{first}");
        assert!(budgets.iter().all(|b| *b == first), "{budgets:?}");
        assert_eq!(cached, first);
        assert!(least >= gib, "{least}");
        // Another program takes a gigabyte more.
        let (budgets, _, _) = play(13 * gib / 2, 50);
        let less = budgets[49];
        assert!(less < first && less >= first - 5 * gib / 4, "{budgets:?}");
        assert!(budgets[3..].iter().all(|b| *b == less), "{budgets:?}");
        // From then on enough is left, also while they work.
        let (budgets, _, least) = play(13 * gib / 2, 50);
        assert!(budgets.iter().all(|b| *b == less), "{budgets:?}");
        assert!(least >= gib, "{least}");
        let (budgets, _, least) = play(11 * gib / 2, 25);
        assert!(budgets[24] >= 4 * gib && least >= gib, "{budgets:?}");
    }

    /// macOS warns while there is memory left, for minutes with other programs at work:
    /// the cache fills what it was given and loses nothing. (Fit to it each time in steps
    /// of 256 MiB it lost a step after the other.)
    #[test]
    fn a_warning_alone_costs_no_cached_frames() {
        use bae_platform::memory::Pressure::*;
        let (gib, mib) = (1u64 << 30, 1u64 << 20);
        let start = std::time::Instant::now();
        let mut g = super::RamGovernor::new();
        let mut budget = |ms: u64, cached: u64, available: u64, pressure| {
            let sample = super::MemorySample {
                cached: cached * mib,
                other_resident: Some(700 * mib),
                available: Some(available * mib),
            };
            let now = start + Duration::from_millis(ms);
            g.allowed((3, false), Some(16 * gib), sample, pressure, now) / mib
        };
        // Warned from the start: what the memory allows.
        assert_eq!(budget(0, 0, 5700, Warning), 3584);
        let mut cached = 0;
        for frame in 1..200 {
            cached = budget(40 * frame, cached, 5700 - cached, Warning).min(cached + 32);
        }
        assert_eq!(cached, 3584);
        for frame in 200..400 {
            assert_eq!(budget(40 * frame, 3164, 2048, Warning), 3584);
        }
        assert_eq!(budget(17_000, 3164, 6000, Warning), 3584);
        // Now it is short.
        assert_eq!(budget(18_000, 3164, 1500, Warning), 2560);
    }

    /// The memory was short for a moment when 94 of a loop's 100 frames were cached: the
    /// other six fit two seconds later, not only once a tenth more would.
    #[test]
    fn a_moment_without_memory_does_not_stop_the_cache_for_good() {
        use bae_platform::memory::Pressure::Normal;
        let (gib, mib) = (1u64 << 30, 1u64 << 20);
        let start = std::time::Instant::now();
        let mut g = super::RamGovernor::new();
        let mut budget = |ms: u64, cached: u64, available: u64| {
            let sample = super::MemorySample {
                cached: cached * mib,
                other_resident: Some(700 * mib),
                available: Some(available * mib),
            };
            let now = start + Duration::from_millis(ms);
            g.allowed((3, false), Some(16 * gib), sample, Normal, now) / mib
        };
        assert_eq!(budget(0, 0, 5700), 3584);
        assert_eq!(budget(1000, 2974, 2000), 2974);
        assert_eq!(budget(1100, 2974, 2300), 2974);
        // Once more, and then no more.
        assert_eq!(budget(2000, 2974, 2000), 2974);
        assert_eq!(budget(2100, 2974, 2500), 2974);
        assert_eq!(budget(4000, 2974, 2600), 2974);
        assert_eq!(budget(4100, 2974, 2600), 3328);
        // Not beyond what the memory allows.
        assert_eq!(budget(6100, 3300, 2300), 3328);
    }

    /// The rest of BAE grew by 1.1 GB while the cache filled (measured on a Mac with
    /// 16 GB, which was short of memory with 2.4 GB free): the budget goes down with it,
    /// but not for memory that comes and goes, nor for frames that are being given back.
    #[test]
    fn what_the_rest_of_bae_takes_goes_off_the_ram_budget() {
        use bae_platform::memory::Pressure::Normal;
        let (gib, mib) = (1u64 << 30, 1u64 << 20);
        let start = std::time::Instant::now();
        let mut g = super::RamGovernor::new();
        let mut budget = |second: u64, cached: u64, other: u64, available: u64| {
            let sample = super::MemorySample {
                cached: cached * mib,
                other_resident: Some(other * mib),
                available: Some(available * mib),
            };
            let now = start + Duration::from_secs(second);
            g.allowed((3, false), Some(16 * gib), sample, Normal, now) / mib
        };
        let first = budget(0, 0, 2100, 8960);
        assert_eq!(first, 5888);
        assert_eq!(budget(1, 2000, 2300, 6700), first);
        // Another program's: nothing changes until the reserve is reached.
        assert_eq!(budget(2, 2000, 2300, 5000), first);
        // For a moment, then to stay.
        assert_eq!(budget(3, 3000, 3000, 5000), first);
        assert_eq!(budget(4, 3000, 2300, 5700), first);
        assert_eq!(budget(5, 3000, 2700, 5300), first);
        assert_eq!(budget(7, 3000, 2800, 5200), first);
        assert_eq!(budget(8, 3000, 2900, 5100), first - 512);
        assert_eq!(budget(9, 4200, 3200, 3500), first - 512);
        assert_eq!(budget(12, 4200, 3200, 3500), first - 1024);
        // It gives some back and takes it again.
        for second in 13..30 {
            let other = if second % 8 < 4 { 2800 } else { 3200 };
            assert_eq!(budget(second, 4200, other, 6700 - other), first - 1024);
        }
    }

    #[test]
    fn preview_ram_budget_returns_memory_with_only_one_gib_free() {
        use bae_platform::memory::Pressure::*;
        let gib = 1 << 30;
        let sample = |cached, available| super::MemorySample {
            cached,
            available: Some(available),
            other_resident: Some(gib),
        };
        let mut g = super::RamGovernor::new();
        let now = std::time::Instant::now();
        let mut limit = |s, pressure| g.allowed((24, false), Some(128 * gib), s, pressure, now);
        assert_eq!(limit(sample(0, 56 * gib), Normal), 32 * gib);
        assert_eq!(limit(sample(31 * gib, gib), Warning), 28 * gib);
        // Never all of it: what is on screen would be drawn again and again.
        assert_eq!(limit(sample(16 * gib, gib / 4), Critical), super::RAM_FLOOR);
        let mut g = super::RamGovernor::new();
        let mut small = |s, p| g.allowed((3, false), Some(16 * gib), s, p, now);
        assert_eq!(small(sample(0, 6 * gib), Normal), 4 * gib);
        // Less than the reserve free: what is cached stays.
        assert_eq!(small(sample(4 * gib, 3 * gib / 2), Normal), 4 * gib);
        assert_eq!(small(sample(4 * gib, 3 * gib), Warning), 4 * gib);
        // Less than half of it: back to the whole reserve.
        assert_eq!(
            small(sample(4 * gib, 3 * gib / 4), Warning),
            2 * gib + 3 * gib / 4
        );
        assert_eq!(
            super::preview_ram_budget(6, true, Some(16 * gib), sample(0, 7 * gib)),
            gib
        );
    }

    use super::*;

    /// HDR previews of a 32-bpc project: half-float spares, charged at 8
    /// bytes a pixel; an 8-bit target is not taken for a float frame.
    #[test]
    fn float_frames_have_float_spares() {
        let Some(gpu) = bae_gpu::testing::shared_context() else {
            return;
        };
        let mut spares = Spares::default();
        let float =
            OutputTarget::with_format(gpu.device(), [64, 32], wgpu::TextureFormat::Rgba16Float);
        spares.follow(&float);
        assert!(spares.float);
        assert_eq!(spares.bytes([64, 32]), 64 * 32 * 8);
        let (size, format, charge) = spares.wanted().expect("room for a spare");
        assert_eq!((size, format), ([64, 32], wgpu::TextureFormat::Rgba16Float));
        spares.add(
            OutputTarget::with_format(gpu.device(), size, format),
            charge,
        );
        let eight_bit = OutputTarget::new(gpu.device(), [64, 32]);
        assert!(!spares.fits(&eight_bit));
        spares.give(eight_bit);
        assert_eq!(spares.targets.len(), 1);
        let taken = spares.take().expect("the float spare");
        assert_eq!(
            taken.view().texture().format(),
            wgpu::TextureFormat::Rgba16Float
        );
    }

    /// Float (HDR) and 8-bit frames of the same time never share a cache
    /// entry.
    #[test]
    fn float_frames_are_cached_apart() {
        let key = |float| SceneKey {
            revision: 1,
            files: 0,
            path: PrimPath::new("/comps/c").unwrap(),
            resolution: [1, 1],
            display: 7,
            scope_source: false,
            sources: None,
            effects: None,
            float,
        };
        assert_ne!(key(true).frame(Time::ZERO), key(false).frame(Time::ZERO));
    }

    #[test]
    fn spare_targets_wait_until_the_viewer_stopped_drawing_them() {
        let Some(gpu) = bae_gpu::testing::shared_context() else {
            return;
        };
        let mut spares = Spares::default();
        assert!(spares.wanted().is_none(), "no frame size yet");
        spares.size = Some([64, 32]);
        // Allocated ahead: usable at once.
        while let Some((size, format, charge)) = spares.wanted() {
            spares.add(
                OutputTarget::with_format(gpu.device(), size, format),
                charge,
            );
        }
        assert_eq!(spares.targets.len(), PREALLOC_SPARES);
        let first = spares.take().expect("a spare");
        assert_eq!(first.size(), [64, 32]);
        // A dropped frame's target waits; another size is not kept.
        let mut fresh = Spares {
            size: Some([64, 32]),
            ..Spares::default()
        };
        fresh.give(first);
        fresh.give(OutputTarget::new(gpu.device(), [10, 10]));
        assert_eq!(fresh.targets.len(), 1);
        assert!(fresh.take().is_none(), "still drawn");
        std::thread::sleep(REUSE_AFTER);
        assert!(fresh.take().is_some());
    }
}
