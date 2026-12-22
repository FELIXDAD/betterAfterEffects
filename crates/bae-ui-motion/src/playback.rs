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
use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

pub(crate) mod idle;
mod ram;
mod reads;
use ram::RamFrame;
use reads::Reads;

const DEPTH: usize = 3;

#[derive(Clone, PartialEq, Eq)]
struct SceneKey {
    revision: u64,
    files: u64,
    path: PrimPath,
    resolution: [u32; 2],
    nested_switches: bool,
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
                ^ (u64::from(self.nested_switches) << 63)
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
        if self.nested_switches != old.nested_switches {
            what.push("nested switches");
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
            && self.files == other.files
            && self.resolution == other.resolution
            && self.nested_switches == other.nested_switches
            && self.display == other.display
            && self.scope_source == other.scope_source
            && self.sources == other.sources
            && self.effects == other.effects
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

struct Slot {
    channels: Option<Arc<crate::gpu_preview::ChannelFrame>>,
    registry: Arc<ViewportTextureRegistry>,
    id: ViewportTextureId,
    rect: IRect,
    time: Time,
    errors: Vec<AttrError>,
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

impl Drop for Slot {
    fn drop(&mut self) {
        self.registry.remove(self.id);
        if let Some(target) = self.target.take() {
            self.spares.lock().unwrap().give(target);
        }
    }
}

impl Slot {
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
    scene: Arc<Scene>,
    /// The playhead.
    at: Time,
    /// What to draw, in this order.
    times: Vec<Time>,
    /// The initial entries are needed for display; the remainder only for caching.
    display_times: usize,
    /// The full-screen viewer draws on the same GPU queue as the renderer.
    present_on_submit: bool,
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
    /// Requested frames that could be displayed but could not be cached in RAM.
    uncached: Vec<Time>,
    // Only valid in this scene. A held frame shares both allocations
    // with its original, without extending the original's lifetime.
    held: HashMap<Time, Time>,
    scene: Option<SceneKey>,
    revision: u64,
    /// `bae_media::memory::epoch` the cache last followed.
    memory_epoch: u64,
    /// Tests: `ram` has a budget of its own, outside the one every viewer
    /// in the process shares ([`PlaybackPreview::set_ram_budget`]).
    #[cfg(test)]
    private_ram: bool,
}

impl Default for DisplayCache {
    fn default() -> Self {
        #[cfg(not(test))]
        let ram_budget = bae_media::memory::preview_ram();
        #[cfg(test)]
        let ram_budget: &'static bae_media::memory::SharedBudget =
            Box::leak(Box::new(bae_media::memory::SharedBudget::new(0)));
        Self {
            // Counts against the budget every viewer's frames share.
            frames: FrameCache::shared(64 << 20),
            ram: FrameCache::shared_in(0, ram_budget),
            ram_budget,
            uncached: Vec::new(),
            held: HashMap::new(),
            scene: None,
            revision: 1,
            memory_epoch: 0,
            #[cfg(test)]
            private_ram: false,
        }
    }
}

impl DisplayCache {
    fn picture(&self, scene: &SceneKey, time: Time) -> FrameKey {
        scene.frame(self.held.get(&time).copied().unwrap_or(time))
    }

    fn cached_times(&self, scene: &SceneKey) -> Vec<Time> {
        let mut times = self.ram.cached_times(&scene.path);
        if !self.held.is_empty() {
            times.extend(self.held.iter().filter_map(|(&t, &original)| {
                self.ram.contains(&scene.frame(original)).then_some(t)
            }));
            times.sort_unstable();
            times.dedup();
        }
        times
    }

    fn hold(&mut self, scene: &SceneKey, time: Time, original: Time) {
        if time == original || self.held.insert(time, original) == Some(original) {
            return;
        }
        if self.held.len().is_multiple_of(512) {
            self.held.retain(|_, &mut t| {
                let key = scene.frame(t);
                t == original || self.ram.contains(&key) || self.frames.contains(&key)
            });
        }
        self.revision += 1;
    }

    fn sync(
        &mut self,
        stage: &Stage,
        key: &SceneKey,
        gpu_budget: u64,
        ram_budget: u64,
        order: Option<PlayOrder>,
    ) {
        // GPU Preview Cache is what all viewers' frames share together.
        bae_media::memory::rendered().set_budget(gpu_budget);
        #[cfg(test)]
        let shared_ram = !self.private_ram;
        #[cfg(not(test))]
        let shared_ram = true;
        if shared_ram {
            self.ram_budget.set_budget(ram_budget);
        }
        let old_budget = self.ram.stats().budget;
        if old_budget != ram_budget {
            let frames = self.ram.stats().entries;
            // A smaller budget (the system has less free: an AE plug-in's
            // runners rendering ahead) drops what playback needs last.
            if let (Some(order), Some(scene)) = (order, &self.scene) {
                make_room_in_play_order(&mut self.ram, scene, order, 0, ram_budget);
            }
            self.ram.set_budget(ram_budget);
            let dropped = frames.saturating_sub(self.ram.stats().entries);
            if dropped > 0 {
                tracing::info!(
                    "preview RAM budget {} → {} MiB: {dropped} cached frames dropped{}",
                    old_budget >> 20,
                    ram_budget >> 20,
                    if order.is_some() { " (playing)" } else { "" }
                );
            }
            self.uncached.clear();
            self.revision += 1;
        }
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
        if self.scene.as_ref() == Some(key) {
            return;
        }
        self.uncached.clear();
        self.held.clear();
        let previous = self.scene.replace(key.clone());
        // Frames an edit may have changed stay, checked by their content key
        // before they are shown again: an edit that changes nothing drawn
        // (an empty layer, a hidden one) keeps them all.
        if let Some(old) = previous
            && old.same_view(key)
            && let Some(changes) = stage.changes_since(old.revision)
        {
            for event in changes {
                self.frames
                    .suspect_with(event, |p| new_layer_span(stage, p));
                self.ram.suspect_with(event, |p| new_layer_span(stage, p));
            }
        } else {
            self.frames.clear();
            self.ram.clear();
        }
        let _ = stage.changes_since(stage.revision());
        self.revision += 1;
    }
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
}

impl PlayOrder {
    /// Playing `range` from `at` (a range of one frame: the viewer is
    /// parked, and the least recently used frames go first as ever).
    fn playing(at: Time, range: TimeRange, looping: bool, rate: FrameRate) -> Option<Self> {
        (range.duration() > rate.frame_duration()).then_some(Self { at, range, looping })
    }

    /// Where `d`'s playback stands (its first frame is the playhead's).
    fn of(d: &Demand) -> Option<Self> {
        Self::playing(d.at, d.range, d.looping, d.rate)
    }

    /// How late playback reaches `t` (higher: later). Frames it does not
    /// reach (behind the playhead without looping, outside the range) come
    /// after all others, the farthest from the playhead last.
    fn rank(&self, t: Time) -> (bool, i64) {
        let (t, at) = (t.flicks(), self.at.flicks());
        let (start, end) = (self.range.start.flicks(), self.range.end.flicks());
        if !(start..end).contains(&t) {
            (true, (t - at).abs())
        } else if t >= at {
            (false, t - at)
        } else if self.looping {
            (false, (end - at) + (t - start))
        } else {
            (true, at - t)
        }
    }
}

/// Makes room in `cache` for `incoming` more bytes within its capacity and
/// `budget` (a smaller budget about to be set) by dropping the frames
/// playback needs last. Its own eviction drops the least recently used:
/// while playing, the frames right ahead of the playhead (those behind it
/// were just shown). The frame drawn again to fill that gap then pushed out
/// the next one ahead, and so on to the end of the range: a cached range
/// was drawn again behind a gap running ahead of the playhead.
fn make_room_in_play_order<T>(
    cache: &mut FrameCache<T>,
    scene: &SceneKey,
    order: PlayOrder,
    incoming: u64,
    budget: u64,
) {
    let fits =
        |c: &FrameCache<T>| c.stats().bytes.saturating_add(incoming) <= c.capacity().min(budget);
    if fits(cache) {
        return;
    }
    let mut times = cache.cached_times(&scene.path);
    times.sort_by_key(|&t| std::cmp::Reverse(order.rank(t)));
    for t in times {
        if fits(cache) {
            break;
        }
        cache.remove(&scene.frame(t));
    }
}

/// Several presentation times can share one picture and display handle.
#[derive(Clone)]
struct Ready {
    time: Time,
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
    failed: Vec<Time>,
    pace: Pace,
    epoch: u64,
    shutdown: bool,
    /// The worker is restoring the project (seconds on a large one).
    preparing: bool,
}

/// How long frames take to draw, measured as they are done.
#[derive(Default)]
struct Pace {
    /// The frames being drawn: since when, and whether no other was then.
    sent: Vec<(Time, Instant, bool)>,
    last: Option<Instant>,
    /// Seconds each stage needs for a frame (evaluating it, building its
    /// graph, encoding it, the GPU's work). They work on different frames at
    /// once, so the slowest is how often one could be done.
    stages: [f64; 4],
    /// Seconds from one finished frame to the next while drawing, and from
    /// asking for one to having it.
    every: f64,
    latency: f64,
}

/// An entry of [`Pace::stages`].
#[derive(Clone, Copy)]
enum DrawStage {
    Evaluate,
    Graph,
    Encode,
    Gpu,
}

impl Pace {
    fn mix(old: &mut f64, new: f64) {
        *old = if *old == 0.0 {
            new
        } else {
            *old * 0.7 + new * 0.3
        };
    }

    fn stage(&mut self, stage: DrawStage, took: Duration) {
        Self::mix(&mut self.stages[stage as usize], took.as_secs_f64());
    }

    fn sent(&mut self, time: Time, alone: bool) {
        // Some never come (dropped by an edit or a seek).
        if self.sent.len() > 4 * DEPTH {
            self.sent.remove(0);
        }
        self.sent.push((time, Instant::now(), alone));
    }

    fn done(&mut self, time: Time, now: Instant) {
        let Some(i) = self.sent.iter().position(|(t, ..)| *t == time) else {
            return;
        };
        let (_, sent, alone) = self.sent.swap_remove(i);
        let from = self.last.map_or(sent, |last| last.max(sent));
        self.last = Some(now);
        let slowest = self.stages.iter().copied().fold(0.0, f64::max);
        let every = if alone && slowest > 0.0 {
            // Nothing else was asked for: how long it took does not say how
            // often one could have been done.
            slowest
        } else {
            now.saturating_duration_since(from).as_secs_f64()
        };
        Self::mix(&mut self.every, every);
        let latency = now.saturating_duration_since(sent).as_secs_f64();
        Self::mix(&mut self.latency, latency);
    }

    /// The frames to draw when one is due every `period` seconds: how many
    /// frames ahead of the playhead the first can be ready in time, and one
    /// out of how many. `(0, 1)` while drawing keeps up.
    fn reach(&self, period: f64) -> (i64, i64) {
        if self.every <= period * 1.1 {
            return (0, 1);
        }
        let frames = |seconds: f64| (seconds / period).ceil().clamp(1.0, 1e6) as i64;
        (frames(self.latency), frames(self.every))
    }
}

enum Work {
    Render(Arc<Scene>, Time, i64),
    CheckMore,
    Wait,
}

impl Mailbox {
    /// Whether `scene` is what is asked for now: its frames may be kept.
    fn is_current(&self, scene: &Scene) -> bool {
        let demand = self.demand.as_ref();
        demand.is_some_and(|d| d.scene.key == scene.key)
    }

    fn next_frame(&mut self) -> Work {
        let Some(d) = self.demand.as_mut() else {
            return Work::Wait;
        };
        if self.queued.len() >= DEPTH {
            return Work::Wait;
        }
        let needed = |t: Time, display: bool| {
            let key = self.cache.picture(&d.scene.key, t);
            let available = if display {
                self.cache.frames.contains(&key) || self.ready.iter().any(|s| s.time == t)
            } else {
                self.cache.ram.contains(&key) || self.cache.uncached.contains(&t)
            };
            !available && !self.queued.contains(&t) && !self.failed.contains(&t)
        };
        if let Some((_, &time)) = d
            .times
            .iter()
            .enumerate()
            .find(|&(i, &t)| needed(t, i < d.display_times))
        {
            return Work::Render(
                d.scene.clone(),
                time,
                (i64::from(d.skip) + 1) * if d.reverse { -1 } else { 1 },
            );
        }
        // The playhead stayed on a frame from before an edit: as it is now.
        let time = d.at;
        if self.ready.iter().any(|s| s.time == time && !s.current)
            && !self
                .cache
                .frames
                .contains(&self.cache.picture(&d.scene.key, time))
            && !self.queued.contains(&time)
            && !self.failed.contains(&time)
        {
            return Work::Render(d.scene.clone(), time, 1);
        }
        let Some(plan) = d.idle else {
            return Work::Wait;
        };
        if d.idle_allowance == 0 {
            return Work::Wait;
        }
        let stats = self.cache.ram.stats();
        let bytes = self
            .ready
            .back()
            .map(|s| s.bytes)
            .or_else(|| stats.bytes.checked_div(stats.entries as u64));
        let Some(bytes) = bytes.filter(|b| *b > 0) else {
            return Work::Wait;
        };
        let capacity = self.cache.ram.capacity() / bytes;
        // Check long runs of already-cached frames in batches. The UI shares
        // this lock to post immediate requests, which always take precedence.
        for _ in 0..64 {
            if d.idle_index as u64 >= capacity {
                return Work::Wait;
            }
            let Some(frame) = plan.frame(d.idle_index) else {
                return Work::Wait;
            };
            d.idle_index += 1;
            let time = d.rate.frame_to_time(frame);
            if needed(time, false) {
                d.idle_allowance -= 1;
                return Work::Render(d.scene.clone(), time, 1);
            }
        }
        Work::CheckMore
    }
}

#[derive(Default)]
struct Shared {
    state: Mutex<Mailbox>,
    changed: Condvar,
    /// Project versions restored for evaluation (tests count them).
    restored: std::sync::atomic::AtomicU64,
    /// Frames kept through an edit and shown again without drawing.
    kept: std::sync::atomic::AtomicU64,
    /// Frames drawn (not taken from a cache).
    rendered: std::sync::atomic::AtomicU64,
    /// Tests: how much longer each frame takes to draw, in milliseconds.
    #[cfg(test)]
    slower: std::sync::atomic::AtomicU64,
    /// Tests: the RAM preview's budget instead of the system's (0: that).
    #[cfg(test)]
    test_ram_budget: std::sync::atomic::AtomicU64,
    /// Tests: the memory the budget follows instead of the system's.
    #[cfg(test)]
    test_memory: Mutex<Option<SimulatedMemory>>,
    /// Each rendered frame's render time, GPU included.
    cost: crate::frame_cost::FrameCost,
}

impl Shared {
    /// A stage of drawing a frame is over.
    fn took(&self, stage: DrawStage, since: Instant) {
        let took = since.elapsed();
        self.state.lock().unwrap().pace.stage(stage, took);
    }
}

pub(super) struct PlaybackPreview {
    shared: Arc<Shared>,
    shown: Option<Ready>,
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
        for time in state.cache.cached_times(scene) {
            let end = rate.frame_to_time(rate.time_to_frame(time) + 1);
            if let Some(last) = spans.last_mut()
                && last.end == time
            {
                last.end = end;
            } else {
                spans.push(TimeRange::new(time, end));
            }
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
        let capacity = (ram.capacity() / frame_bytes.max(1)).min(i64::MAX as u64) as i64;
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
            if !ram.contains(&state.cache.picture(scene, t)) {
                break;
            }
            pass.next += pass.step;
        }
        // A frame may exceed the RGBA estimate (scopes/EXR) or another
        // viewer may occupy RAM during preparation. Check actual residency.
        let lost_start = pass.next > pass.first
            && !ram.contains(&state.cache.picture(scene, rate.frame_to_time(pass.first)));
        if pass.next >= limit || unavailable || lost_start {
            let requested = pass.frames / pass.step;
            let retained = state
                .cache
                .cached_times(scene)
                .into_iter()
                .filter(|&t| {
                    let offset = rate.time_to_frame(t) - pass.base;
                    (0..pass.frames).contains(&offset)
                        && offset % pass.step == 0
                        && ram.contains(&state.cache.picture(scene, t))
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
            self.shared.changed.notify_one();
        }
        None
    }

    pub(super) fn purge(&mut self) {
        self.stop();
        let mut state = self.shared.state.lock().unwrap();
        state.cache.frames.clear();
        state.cache.ram.clear();
        state.cache.held.clear();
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

    /// Tests: the RAM preview's budget instead of the one the system's
    /// memory gives (0: that one again).
    /// The cache then has a budget of its own, so other tests' viewers
    /// neither set it nor share it.
    #[cfg(test)]
    pub(crate) fn set_ram_budget(&self, bytes: u64) {
        self.shared
            .test_ram_budget
            .store(bytes, std::sync::atomic::Ordering::Relaxed);
        let mut state = self.shared.state.lock().unwrap();
        if !state.cache.private_ram {
            state.cache.ram = FrameCache::new(bytes);
            state.cache.frames = FrameCache::new(64 << 20);
            state.cache.private_ram = true;
        }
    }

    /// Tests: the budget follows `installed` bytes of memory with
    /// `available` free (beyond the plug-in runners' share) and, with
    /// `pressure`, the system saying memory is short, `elapsed` after the
    /// first call. The cache has a budget of its own, as with
    /// [`Self::set_ram_budget`].
    #[cfg(test)]
    pub(crate) fn simulate_memory(
        &self,
        installed: u64,
        available: u64,
        pressure: bool,
        elapsed: Duration,
    ) {
        let mut state = self.shared.state.lock().unwrap();
        if !state.cache.private_ram {
            state.cache.ram = FrameCache::new(0);
            state.cache.frames = FrameCache::new(64 << 20);
            state.cache.private_ram = true;
        }
        let cached = state.cache.ram.stats().bytes;
        drop(state);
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

    /// Frames in the RAM cache (the green bar), checked or waiting to be.
    #[cfg(test)]
    pub(crate) fn cached_in_ram(&self) -> usize {
        let state = self.shared.state.lock().unwrap();
        state
            .cache
            .scene
            .as_ref()
            .map_or(0, |s| state.cache.cached_times(s).len())
    }

    #[cfg(test)]
    pub(crate) fn scene_generation(&self) -> (u64, u64) {
        let state = self.shared.state.lock().unwrap();
        (state.epoch, self.projects_restored())
    }

    #[cfg(test)]
    pub(crate) fn displayed_cached_frame(&self, time: Time) -> bool {
        let mut state = self.shared.state.lock().unwrap();
        let Some(key) = state
            .cache
            .scene
            .as_ref()
            .map(|s| state.cache.picture(s, time))
        else {
            return false;
        };
        state.cache.frames.get(&key).is_some_and(|s| {
            self.shown
                .as_ref()
                .is_some_and(|shown| Arc::ptr_eq(&shown.slot, s))
        })
    }

    #[cfg(test)]
    pub(crate) fn saved_in_ram(&self, time: Time) -> bool {
        let state = self.shared.state.lock().unwrap();
        state
            .cache
            .scene
            .as_ref()
            .is_some_and(|s| state.cache.ram.contains(&state.cache.picture(s, time)))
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
        state.cache.held.clear();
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
            state.epoch += 1;
            state.ready.clear();
            state.queued.clear();
            state.failed.clear();
            self.shown = None;
            self.shared.changed.notify_one();
        }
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
            nested_switches: crate::prefs::current(resources)
                .bool("composition.switches_affect_nested_comps"),
            display: match float {
                true => crate::display_color::current_extended().map_or(0, |c| c.0),
                false => crate::display_color::current().0,
            },
            float,
            scope_source: crate::scopes::needs_working_frame(repaint),
            sources: sources.map(|s| s.0.generation()),
            effects: effects.map(|e| self.effects_version(stage, e)),
        };
        let mut state = self.shared.state.lock().unwrap();
        let (budget_mib, reserved_gb, explicit) = resources
            .get::<Arc<bae_prefs::PrefsStore>>()
            .map_or((512, 0, false), |store| {
                let prefs = store.current();
                (
                    prefs.int(bae_prefs::keys::PREVIEW_CACHE_MIB),
                    prefs.int(bae_prefs::keys::RAM_RESERVED_GB),
                    prefs.explicit_ram_reserved_gb().is_some(),
                )
            });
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
        state.cache.sync(
            stage,
            &key,
            (budget_mib.max(0) as u64) << 20,
            ram_budget_now(&self.shared, reserved_gb, explicit),
            PlayOrder::playing(time, range, looping, rate),
        );
        let frame_key = state.cache.picture(&key, time);
        let replaced = !kept_scene && state.demand.as_ref().is_none_or(|d| d.scene.key != key);
        // While playing, an edit after an edit no frame has followed yet.
        let playing = |range: TimeRange, rate: FrameRate| range.duration() > rate.frame_duration();
        // An edit outside the current frame's dependency intervals may
        // affect a later frame. Replace the snapshot for future work but
        // don't tear down the pipeline or drop the current picture.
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
            state.demand.as_mut().expect("just looked at").scene = scene;
            self.shared.changed.notify_one();
        } else if replaced {
            tracing::debug!(
                "playback: new scene at {:.3} s ({})",
                time.as_seconds(),
                state
                    .demand
                    .as_ref()
                    .map_or_else(|| "started".to_owned(), |d| key.changes_from(&d.scene.key))
            );
            state.epoch += 1;
            state.queued.clear();
            state.ready.clear();
            state.failed.clear();
            let same = |d: &Demand| d.scene.key.same_view(&key);
            if state.demand.as_ref().is_some_and(same) {
                state.pace.sent.clear();
            } else {
                state.pace = Pace::default();
            }
            self.shown = None;
            state.demand = Some(Demand {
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
        // Which of the next frames to draw: all of them, or when that takes
        // longer than playing them, those that can be ready in time.
        let stride = i64::from(skip) + 1;
        let (lead, step) = if playing(range, rate) {
            let period = rate.frame_duration().as_seconds() * stride as f64;
            state.pace.reach(period)
        } else {
            (0, 1)
        };
        let Mailbox {
            demand,
            cache,
            ready,
            queued,
            ..
        } = &mut *state;
        let d = demand.as_mut().unwrap();
        d.present_on_submit = present_on_submit;
        // A loop crossing is already in the requested order. Only infer
        // reverse playback from an actual step, never from a distant seek.
        let fresh = d.times.is_empty();
        let previous = (!fresh).then_some(d.at);
        let predicted = d.times[..d.display_times].contains(&time);
        let settings_changed =
            d.range != range || d.skip != skip || d.looping != looping || d.rate != rate;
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
            d.times.clear();
            let have = |t: Time| {
                let key = cache.picture(&d.scene.key, t);
                cache.frames.contains(&key)
                    || cache.ram.contains(&key)
                    || ready.iter().any(|s| s.time == t)
            };
            let mut frame = rate.time_to_frame(time);
            // Those at hand are shown in between, the others are `step`
            // apart. Without a gap to skip: the next few, whatever they are.
            let depth = DEPTH as i64;
            let horizon = if step == 1 && lead == 0 {
                depth
            } else {
                lead + step * depth + depth
            };
            let (mut free, mut at_hand, mut drawn) = (lead, 0, 0);
            for k in 0..horizon {
                let mut t = rate.frame_to_time(frame);
                if t >= range.end || (reverse && t < range.start) {
                    if !looping {
                        break;
                    }
                    frame = if reverse {
                        rate.time_to_frame(range.end) - 1
                    } else {
                        rate.time_to_frame(range.start)
                    };
                    t = rate.frame_to_time(frame);
                }
                if d.times.contains(&t) {
                    break;
                }
                if have(t) {
                    if at_hand < DEPTH {
                        at_hand += 1;
                        d.times.push(t);
                    }
                } else if drawn < DEPTH && (k >= free || queued.contains(&t)) {
                    drawn += 1;
                    free = free.max(k + step);
                    d.times.push(t);
                }
                frame += if reverse { -stride } else { stride };
            }
            // Nothing else to do: the one the playhead is on.
            if !d.times.contains(&time) {
                d.times.push(time);
            }
            d.display_times = d.times.len();
            let times = d.times.clone();
            if discontinuity {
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
                state.epoch += 1;
                state.queued.clear();
                state.pace.sent.clear();
                state
                    .ready
                    .retain(|slot| slot.current && times.contains(&slot.time));
                self.shown = None;
            }
            state.failed.retain(|t| times.contains(t));
            state.cache.uncached.retain(|t| times.contains(t));
            self.shared.changed.notify_one();
        }
        let mut shown_current = false;
        if let Some(slot) = state
            .cache
            .frames
            .get(&frame_key)
            .filter(|s| s.image().is_some())
            .cloned()
        {
            self.shown = Some(Ready {
                time,
                slot,
                current: true,
            });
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
            self.shown = Some(slot.clone());
            shown_current = slot.current;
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
            && before
                .as_ref()
                .is_none_or(|b| !Arc::ptr_eq(&b.slot, &shown.slot))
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
            hold: shown.slot.clone(),
        })
    }
}

impl Drop for PlaybackPreview {
    fn drop(&mut self) {
        self.shared.state.lock().unwrap().shutdown = true;
        self.shared.changed.notify_one();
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

/// The pipeline's first stage: evaluates and converts frames ahead.
struct Evaluate {
    disk_revision: u64,
    scene: Arc<Scene>,
    stage: Arc<Stage>,
    eval: Evaluator,
    anim: AnimEvaluator,
    gpu: Arc<GpuContext>,
    /// Layer pixels for `sampleImage`, and the renderer that reads them back
    /// (made when an expression first samples).
    samples: Arc<bae_anim::ImageSamples>,
    sampler: Option<RenderEngine>,
    dynamic: bool,
}

impl Evaluate {
    fn new(scene: Arc<Scene>, gpu: Arc<GpuContext>) -> Result<Self, String> {
        let stage = scene.snapshot.restore()?;
        let dynamic = scene
            .reads
            .get_or_init(|| Arc::new(Reads::collect(&stage, &scene.key.path)))
            .dynamic;
        let samples = Arc::new(bae_anim::ImageSamples::new());
        let mut eval = Evaluator::new();
        eval.set_image_samples(Some(samples.clone()));
        let mut anim = AnimEvaluator::new(None).with_purpose(RenderPurpose::Preview);
        anim.set_preview_files(scene.files.files.clone());
        anim.set_nested_switches(scene.key.nested_switches);
        Ok(Self {
            disk_revision: scene.snapshot.disk_revision(),
            dynamic,
            stage: Arc::new(stage),
            eval,
            anim,
            gpu,
            samples,
            sampler: None,
            scene,
        })
    }

    /// Evaluates `scene`, a later version of the current project, by
    /// importing only the operations in between (an edit's: milliseconds)
    /// instead of restoring the whole project (seconds on a large one).
    /// False when that cannot be done.
    fn update(&mut self, scene: &Arc<Scene>) -> bool {
        // The render thread holds the last job's stage until it finishes
        // or drops that frame.
        let deadline = Instant::now() + std::time::Duration::from_secs(2);
        while Arc::strong_count(&self.stage) > 1 {
            if Instant::now() > deadline {
                return false;
            }
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        let Some(stage) = Arc::get_mut(&mut self.stage) else {
            return false;
        };
        let events = match scene.snapshot.update(&self.scene.snapshot, stage) {
            Ok(Some(events)) => events,
            Ok(None) => return false,
            Err(error) => {
                tracing::warn!("playback: {error}; restoring the project again");
                return false;
            }
        };
        for event in &events {
            self.eval.invalidate(event);
            bae_render::CompEvaluator::invalidate(&mut self.anim, event);
        }
        if scene.key.path == self.scene.key.path
            && let Some(old) = self.scene.reads.get()
            && old.stable(stage, &events)
        {
            let _ = scene.reads.set(old.clone());
        }
        self.disk_revision = scene.snapshot.disk_revision();
        self.sampler = None;
        self.samples = Arc::new(bae_anim::ImageSamples::new());
        self.eval.set_image_samples(Some(self.samples.clone()));
        self.retarget(scene.clone());
        true
    }

    /// Evaluates `scene` with the project restored for the current one: it
    /// holds the same project version, and only the view differs (the
    /// resolution, the display transform, the comp or the switches).
    fn retarget(&mut self, scene: Arc<Scene>) {
        let (old, new) = (&self.scene.key, &scene.key);
        if old.files != new.files
            || old.sources != new.sources
            || old.effects != new.effects
            || old.nested_switches != new.nested_switches
        {
            self.sampler = None;
            self.samples = Arc::new(bae_anim::ImageSamples::new());
            self.eval.set_image_samples(Some(self.samples.clone()));
        }
        self.dynamic = scene
            .reads
            .get_or_init(|| Arc::new(Reads::collect(&self.stage, &new.path)))
            .dynamic;
        self.anim.set_preview_files(scene.files.files.clone());
        self.anim.set_nested_switches(new.nested_switches);
        self.scene = scene;
    }

    fn evaluate(
        &mut self,
        time: Time,
    ) -> Result<(bae_anim::EvaluatedComp, bae_render::RenderComp, FrameReads), String> {
        let (comp, mut reads) = self
            .eval
            .evaluate_comp_traced(&self.stage, &self.scene.key.path, time)
            .map_err(|e| e.to_string())?;
        let rc = self
            .anim
            .convert_traced(&self.stage, &comp, &mut reads)
            .map_err(|e| e.to_string())?;
        Ok((comp, rc, reads))
    }

    fn frame(&mut self, epoch: u64, time: Time, stride: i64) -> Result<Job, String> {
        let (mut comp, mut rc, mut reads) = self.evaluate(time)?;
        // sampleImage: not an interactive thread, so it waits for the sampled
        // pixels (as export does) and evaluates again.
        for _ in 0..bae_anim::SAMPLE_ROUNDS {
            if !self.samples.has_requests() {
                break;
            }
            let sampler = match &mut self.sampler {
                Some(s) => s,
                None => {
                    let mut engine = RenderEngine::new(self.gpu.clone(), 0);
                    sync_engine(&mut engine, &self.scene);
                    self.sampler.insert(engine)
                }
            };
            sampler
                .read_samples(&self.stage, &rc, &self.samples)
                .and_then(|()| sampler.renderer.wait_samples(&self.samples))
                .map_err(|e| e.to_string())?;
            (comp, rc, reads) = self.evaluate(time)?;
        }
        Ok(Job {
            stride,
            disk_revision: self.disk_revision,
            epoch,
            scene: self.scene.clone(),
            stage: self.stage.clone(),
            time,
            rc: Arc::new(rc),
            errors: comp.errors,
            reads: if self.dynamic {
                FrameReads::untracked()
            } else {
                reads
            },
        })
    }
}

/// Registers `scene`'s layer sources and effects with `engine`.
fn sync_engine(engine: &mut RenderEngine, scene: &Scene) {
    engine.sync_files(&scene.files);
    engine.anim.set_nested_switches(scene.key.nested_switches);
    if let Some(sources) = &scene.sources {
        for entry in sources.0.snapshot().iter() {
            engine
                .renderer
                .providers_mut()
                .register(entry.item().clone());
        }
    }
    if let Some(effects) = &scene.effects {
        engine.renderer.sync_effects(&effects.0);
    }
}

struct Planned {
    job: Job,
    graph: Option<crate::gpu_preview::PlaybackGraph>,
    disk_key: Option<u64>,
}

/// Graph construction can evaluate other times (for example Echo). Keep
/// that evaluator on this thread, separate from the playhead evaluator.
/// Only the render thread owns the GPU frame caches and submits frames.
fn build_frames(
    gpu: Arc<GpuContext>,
    shared: Arc<Shared>,
    jobs: std::sync::mpsc::Receiver<Job>,
    planned: std::sync::mpsc::SyncSender<Planned>,
    disk: Option<Arc<DiskFrames>>,
) {
    let mut current: Option<(Arc<Scene>, RenderEngine)> = None;
    for job in jobs {
        {
            let state = shared.state.lock().unwrap();
            if state.shutdown {
                return;
            }
            if state.epoch != job.epoch {
                continue;
            }
        }
        if let Some((scene, engine)) = &mut current
            && !Arc::ptr_eq(scene, &job.scene)
        {
            let (old, new) = (&scene.key, &job.scene.key);
            if old.sources == new.sources
                && old.effects == new.effects
                && old.nested_switches == new.nested_switches
            {
                // An edit or another view: only what it compiled goes.
                engine.anim.clear_compiled();
                *scene = job.scene.clone();
            } else {
                current = None;
            }
        }
        let (_, engine) = current.get_or_insert_with(|| {
            let mut engine = RenderEngine::new(gpu.clone(), 0);
            sync_engine(&mut engine, &job.scene);
            (job.scene.clone(), engine)
        });
        // The disk cache keeps 8-bit frames only.
        let disk_key = disk
            .as_ref()
            .filter(|d| d.enabled() && !job.scene.key.scope_source && !job.scene.key.float)
            .and_then(|d| disk_key(&job, engine, d.binary_stamp()));
        let from_disk = disk
            .as_ref()
            .zip(disk_key)
            .is_some_and(|(d, k)| d.worth_reading(k));
        let started = Instant::now();
        let graph = if from_disk {
            None
        } else {
            match engine.plan(&job.stage, &job.rc, job.scene.key.resolution, job.stride) {
                Ok(graph) => graph,
                Err(e) => {
                    failed(&shared, job.epoch, &job.scene, job.time, &e.to_string());
                    continue;
                }
            }
        };
        shared.took(DrawStage::Graph, started);
        if planned
            .send(Planned {
                job,
                graph,
                disk_key,
            })
            .is_err()
        {
            return;
        }
    }
}

fn worker(
    gpu: Arc<GpuContext>,
    registry: Arc<ViewportTextureRegistry>,
    shared: Arc<Shared>,
    disk: Option<Arc<DiskFrames>>,
) {
    let (tx, jobs) = std::sync::mpsc::sync_channel::<Job>(0);
    let (planned, rx) = std::sync::mpsc::sync_channel::<Planned>(0);
    {
        let (gpu, shared) = (gpu.clone(), shared.clone());
        let disk = disk.clone();
        std::thread::Builder::new()
            .name("bae-playback-graph".into())
            .spawn(move || build_frames(gpu, shared, jobs, planned, disk))
            .expect("spawn playback graph thread");
    }
    let spares: Arc<Mutex<Spares>> = Arc::default();
    {
        let (registry, spares) = (registry.clone(), spares.clone());
        let (gpu, shared) = (gpu.clone(), shared.clone());
        std::thread::Builder::new()
            .name("bae-playback-render".into())
            .spawn(move || render_worker(gpu, registry, shared, rx, disk, spares))
            .expect("spawn playback render thread");
    }
    let mut current: Option<Evaluate> = None;
    loop {
        let (epoch, scene, time, stride, cached) = {
            let mut state = shared.state.lock().unwrap();
            loop {
                if state.shutdown || gpu.is_lost() {
                    return;
                }
                match state.next_frame() {
                    Work::Render(scene, time, stride) => {
                        state.queued.push(time);
                        let key = state.cache.picture(&scene.key, time);
                        let cached = state.cache.ram.get(&key).cloned();
                        if cached.is_none() {
                            state.cache.held.remove(&time);
                            let alone = state.queued.len() == 1;
                            state.pace.sent(time, alone);
                        }
                        break (state.epoch, scene, time, stride, cached);
                    }
                    Work::CheckMore => {
                        drop(state);
                        std::thread::yield_now();
                        state = shared.state.lock().unwrap();
                        continue;
                    }
                    Work::Wait => {}
                }
                // Frames finishing on the GPU or a new demand wake us.
                state = shared.changed.wait(state).unwrap();
            }
        };
        if let Some(cached) = cached {
            match cached.upload(&gpu, &registry, &spares, time) {
                Ok(slot) => ready(&shared, epoch, &scene, slot),
                Err(error) => failed(&shared, epoch, &scene, time, &error),
            }
            continue;
        }
        let started = Instant::now();
        let result = (|| {
            let reused = match &mut current {
                Some(c) if Arc::ptr_eq(&c.scene, &scene) => true,
                // A view change: restoring the same project again takes
                // seconds on a large one.
                Some(c) if c.scene.snapshot.same_version(&scene.snapshot) => {
                    c.retarget(scene.clone());
                    true
                }
                // An edit: only its operations are imported.
                Some(c) => {
                    let updated = c.update(&scene);
                    if updated {
                        tracing::debug!(
                            "playback: scene updated in {:.0} ms",
                            started.elapsed().as_secs_f64() * 1e3
                        );
                    }
                    updated
                }
                None => false,
            };
            if !reused {
                // Drop the old project first: two large ones at once can be
                // more memory than there is.
                current = None;
                shared.state.lock().unwrap().preparing = true;
                let made = Evaluate::new(scene.clone(), gpu.clone());
                shared.state.lock().unwrap().preparing = false;
                current = Some(made?);
                shared
                    .restored
                    .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                tracing::debug!(
                    "playback: scene prepared in {:.0} ms",
                    started.elapsed().as_secs_f64() * 1e3
                );
            }
            current.as_mut().unwrap().frame(epoch, time, stride)
        })();
        tracing::debug!(
            "playback: {:.3} s evaluated in {:.0} ms",
            time.as_seconds(),
            started.elapsed().as_secs_f64() * 1e3
        );
        match result {
            Ok(job) => {
                shared.took(DrawStage::Evaluate, started);
                if tx.send(job).is_err() {
                    return;
                }
            }
            Err(error) => failed(&shared, epoch, &scene, time, &error),
        }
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
                        let index = n
                            .number
                            .checked_add(rate.time_to_frame(f.source_time).max(0))?;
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
    rx: std::sync::mpsc::Receiver<Planned>,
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
    // Never keep a target alive beyond the display and cache budgets.
    let mut previous: Option<(u64, std::sync::Weak<Scene>, std::sync::Weak<Slot>)> = None;
    loop {
        let Planned {
            job,
            graph,
            disk_key,
        } = match rx.try_recv() {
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
                        let Ok(job) = rx.recv() else {
                            return;
                        };
                        engine.renderer.set_continuous_preview(true);
                        job
                    }
                }
            }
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
        // A held source frame can cover several composition ticks. Compare
        // the complete graph (including animated transforms and effects),
        // never just the movie index. Explicit cache passes need a RAM entry.
        if let Some((generation, snapshot, picture)) = &previous
            && *generation == epoch
            && snapshot.ptr_eq(&Arc::downgrade(&scene))
            && job.errors.is_empty()
            && let Some(slot) = picture.upgrade()
            && graph
                .as_ref()
                .is_some_and(|plan| plan.unchanged(&engine, slot.content_key))
        {
            let mut state = shared.state.lock().unwrap();
            if state.epoch == epoch
                && state.is_current(&scene)
                && state.demand.as_ref().is_some_and(|d| {
                    PlayOrder::of(d).is_some()
                        && d.idle.is_none()
                        && d.display_times == d.times.len()
                })
            {
                state.cache.hold(&scene.key, time, slot.time);
                state.pace.done(time, Instant::now());
                publish(
                    &shared,
                    state,
                    Ready {
                        time,
                        slot,
                        current: true,
                    },
                    true,
                );
                continue;
            }
        }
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
                    let slot = Arc::new(Slot {
                        channels: None,
                        registry: registry.clone(),
                        id: registry.create("playback frame"),
                        rect,
                        time,
                        errors,
                        bytes: u64::from(texture.width()) * u64::from(texture.height()) * 4,
                        source: None,
                        texture,
                        target: Some(target),
                        spares,
                        content_key: 0,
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
        // The frame's render cost (what the disk cache and Adaptive
        // Resolution weigh): the CPU time of the render call plus the GPU
        // time of its own work, not the time it waited in the queue nor how
        // late its completion was noticed.
        let clock = bae_gpu::timer::FrameClock::start(&gpu);
        #[cfg(test)]
        std::thread::sleep(Duration::from_millis(
            shared.slower.load(std::sync::atomic::Ordering::Relaxed),
        ));
        let spare = spares.lock().unwrap().take();
        // Tell temporal effects which frames will be requested next.
        let stride = job.stride;
        let step = job.rc.frame_rate.frame_duration();
        engine.ahead = (1..=8)
            .map(|k| Time::from_flicks(job.time.flicks() + step.flicks() * k * stride))
            .collect();
        // The parameters, the time or the comp changed, or playback
        // stopped (a new epoch): this frame is no longer wanted, and an AE
        // plug-in stuck on it is given up.
        let wanted: bae_render::effect::FrameWanted = {
            let (shared, epoch) = (shared.clone(), job.epoch);
            Arc::new(move || shared.state.lock().unwrap().epoch == epoch)
        };
        let result = bae_render::effect::with_frame_wanted(wanted, || {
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
            let slot = Arc::new(Slot {
                channels,
                registry: registry.clone(),
                id: registry.create("playback frame"),
                rect,
                time: job.time,
                errors: job.errors,
                bytes: u64::from(texture.width())
                    * u64::from(texture.height())
                    * u64::from(bae_gpu::transfer::bytes_per_pixel(texture.format()).unwrap_or(4))
                    + pick_bytes
                    + source.as_ref().map_or(0, bae_render::GpuImage::byte_size),
                source,
                texture,
                target: Some(target),
                spares: spares.clone(),
                content_key: engine.content_key.unwrap_or(0),
            });
            registry
                .publish(slot.id, &slot.texture, wgpu::FilterMode::Linear)
                .map_err(|e| e.to_string())?;
            Ok(Some((slot, temporal)))
        });
        match result {
            Ok(None) => {
                // A background pipeline or source is warming up. Keep this
                // frame outstanding and retry instead of ending a Skip 0 run.
                std::thread::sleep(Duration::from_millis(10));
                let mut state = shared.state.lock().unwrap();
                if state.epoch == epoch {
                    state.queued.retain(|t| *t != time);
                }
                shared.changed.notify_one();
            }
            Ok(Some((slot, temporal))) => {
                previous = (!temporal && slot.errors.is_empty() && slot.content_key != 0)
                    .then(|| (epoch, Arc::downgrade(&scene), Arc::downgrade(&slot)));
                shared
                    .rendered
                    .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                tracing::debug!(
                    target: "bae_ui_motion::viewer",
                    "rendered {:.3} s in {:.1} ms (epoch {epoch}, now {})",
                    time.as_seconds(),
                    started.elapsed().as_secs_f64() * 1e3,
                    shared.state.lock().unwrap().epoch
                );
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
                    .filter(|_| !temporal && slot.channels.is_none());
                let cost = Arc::new(std::sync::OnceLock::new());
                let (report, resolution) = (shared.cost.clone(), scene.key.resolution);
                let timed = clock.is_some();
                shared.took(DrawStage::Encode, started);
                if let Some(clock) = clock {
                    let (cost, report) = (cost.clone(), report.clone());
                    let cpu = started.elapsed();
                    let shared = shared.clone();
                    clock.stop(&gpu, move |gpu_time| {
                        let mut state = shared.state.lock().unwrap();
                        state.pace.stage(DrawStage::Gpu, gpu_time);
                        drop(state);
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
                        if state.epoch == epoch && state.queued.contains(&time) && !state.shutdown {
                            state.pace.done(time, Instant::now());
                            let current = state.is_current(&scene);
                            if current {
                                state.cache.frames.insert(
                                    scene.key.frame(time),
                                    slot.clone(),
                                    slot.bytes,
                                    deps,
                                    slot.content_key,
                                );
                                state.cache.frames.set_reads(&scene.key.frame(time), reads);
                            }
                            publish(
                                &shared,
                                state,
                                Ready {
                                    time: slot.time,
                                    slot,
                                    current,
                                },
                                false,
                            );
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
                    state.epoch == epoch
                        && !state.shutdown
                        && slot.bytes <= state.cache.ram.capacity()
                };
                let readback = capture.then(|| {
                    ram::Pending::start(&gpu, &slot, buffers.try_recv().unwrap_or_default())
                });
                let pending = CacheWrite {
                    readback,
                    epoch,
                    scene,
                    slot,
                    deps,
                    reads,
                    store,
                    frame,
                    cost,
                };
                if cache_tx.send(pending).is_err() {
                    return;
                }
            }
            Err(error) => failed(&shared, epoch, &job.scene, time, &error),
        }
    }
}

/// Cache writes carry their time and scene generation independently of the
/// order in which CPU copies finish. The GPU callback drives presentation.
struct CacheWrite {
    epoch: u64,
    scene: Arc<Scene>,
    slot: Arc<Slot>,
    deps: Vec<bae_render::Dependency>,
    reads: Arc<FrameReads>,
    store: Option<(Arc<DiskFrames>, u64)>,
    frame: Duration,
    cost: Arc<std::sync::OnceLock<Duration>>,
    readback: Option<Result<ram::Pending, bae_gpu::GpuError>>,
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
        {
            let state = shared.state.lock().unwrap();
            if state.shutdown {
                return;
            }
            if state.epoch != write.epoch {
                continue;
            }
        }
        let ram = write.readback.and_then(|pending| {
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
        });
        // The render's cost decides whether the frame is worth storing.
        // Without a RAM copy (no RAM to spare) nothing has waited for the
        // frame's GPU work yet.
        if let Some((disk, key)) = write.store
            && gpu.wait_until(|| write.cost.get().is_some()).is_ok()
        {
            let image = match &ram {
                Some(frame) => SaveImage::Pixels(frame.pixels.clone()),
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
    let mut state = shared.state.lock().unwrap();
    if state.epoch != epoch || state.shutdown {
        return;
    }
    let time = slot.time;
    if !state.is_current(scene) {
        // Drawn before an edit: shown in its turn, not kept.
        let wanted = |d: &Demand| d.times.contains(&time);
        if state.demand.as_ref().is_some_and(wanted) {
            let current = false;
            publish(
                shared,
                state,
                Ready {
                    time: slot.time,
                    slot,
                    current,
                },
                true,
            );
        } else {
            state.queued.retain(|t| *t != time);
            shared.changed.notify_all();
        }
        return;
    }
    let key = scene.key.frame(time);
    let requested = state
        .demand
        .as_ref()
        .is_some_and(|d| d.times.contains(&time));
    let order = state.demand.as_ref().and_then(PlayOrder::of);
    let cache = &mut state.cache;
    if let Some(frame) = ram {
        let bytes = frame.bytes();
        if let Some(order) = order {
            make_room_in_play_order(&mut cache.ram, &scene.key, order, bytes, u64::MAX);
        }
        cache
            .ram
            .insert(key.clone(), frame, bytes, deps.clone(), slot.content_key);
        cache.ram.set_reads(&key, reads.clone());
    }
    if requested && !cache.ram.contains(&key) && !cache.uncached.contains(&time) {
        cache.uncached.push(time);
    }
    if requested && !cache.frames.contains(&key) {
        cache.frames.insert(
            key.clone(),
            slot.clone(),
            slot.bytes,
            deps,
            slot.content_key,
        );
        cache.frames.set_reads(&key, reads);
    }
    cache.revision += 1;
    if requested {
        let current = true;
        publish(
            shared,
            state,
            Ready {
                time: slot.time,
                slot,
                current,
            },
            true,
        );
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
        publish(
            shared,
            state,
            Ready {
                time: slot.time,
                slot,
                current,
            },
            true,
        );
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

/// Sampled on each budget decision. Even one second of high-rate 4K
/// playback can consume several GiB. RAM already charged to the
/// preview must not be subtracted again from the application's allowance.
/// `available` leaves out the part of the AE plug-in runners' share they do
/// not hold now ([`bae_platform::memory::helpers`]): a runner starting takes
/// that part, not memory the preview counted on.
fn memory_sample() -> MemorySample {
    static LOGGED: Mutex<MemorySample> = Mutex::new(MemorySample {
        cached: 0,
        other_resident: None,
        available: None,
    });
    let ram = bae_media::memory::preview_ram();
    let cached = ram.bytes();
    let s = MemorySample {
        cached,
        other_resident: bae_platform::memory::resident_bytes()
            .map(|rss| rss.saturating_sub(cached)),
        available: bae_platform::memory::available_bytes()
            .map(|a| a.saturating_sub(bae_platform::memory::helpers().unused())),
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
    s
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
/// are already missing from the available memory. With less than the
/// reserve free, a few frames all the same: up to [`RAM_FLOOR`], and no more
/// than half of what is there beyond half the reserve, so holding them does
/// not make memory short ([`bae_platform::memory::pressure`]).
fn preview_room(reserve: u64, sample: MemorySample) -> u64 {
    sample.available.map_or(u64::MAX, |free| {
        let all = sample.cached.saturating_add(free);
        let few = all.saturating_sub(reserve.div_ceil(2)) / 2;
        all.saturating_sub(reserve).max(few.min(RAM_FLOOR))
    })
}

fn preview_reserve(reserved_gb: i64, explicit: bool, installed: Option<u64>) -> u64 {
    let requested = if explicit {
        reserved_gb.max(0) as u64
    } else {
        0
    };
    bae_platform::memory::reserve(installed, requested.saturating_mul(1 << 30))
}

/// Keep the default quarter on smaller machines if there is room.
/// Neither it nor the preferred floor may consume the system reserve.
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
    target.min(preview_room(reserve, sample)) / RAM_BLOCK * RAM_BLOCK
}

/// The RAM preview's budget now: [`preview_ram_budget`] held steady by the
/// process's [`RamGovernor`] (or what a test set).
fn ram_budget_now(shared: &Shared, reserved_gb: i64, explicit: bool) -> u64 {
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
    let sample = memory_sample();
    let installed = bae_platform::memory::total_bytes();
    let reserve = preview_reserve(reserved_gb, explicit, installed);
    let pressure = bae_platform::memory::pressure(sample.available, reserve);
    GOVERNOR.lock().unwrap().allowed(
        (reserved_gb, explicit),
        installed,
        sample,
        pressure,
        Instant::now(),
    )
}

/// After it shrank, the RAM preview's budget grows again only this much
/// later, so memory coming and going does not empty and refill the cache.
const REGROW_AFTER: Duration = Duration::from_secs(60);

/// The RAM preview's budget grows only when the memory allowed more for
/// this long (a moment of free memory is not a reason).
const GROW_AFTER: Duration = Duration::from_secs(10);

/// Holds the RAM preview's budget steady while the memory the system has
/// free moves: a budget that follows it drops cached frames, which then have
/// to be drawn again, and makes the viewer try again the ones that did not
/// fit.
///
/// - With less than the reserve free, the cache stops growing; what is
///   cached stays.
/// - Under pressure (less than half the reserve free, or the system says so)
///   it gives back what the whole reserve needs; at a critical level, all.
/// - It grows only by a tenth or more, once the memory allowed that for
///   [`GROW_AFTER`], and not within [`REGROW_AFTER`] of shrinking.
/// - A changed setting (Preferences' reserve) applies at once.
#[derive(Debug)]
struct RamGovernor {
    budget: Option<u64>,
    settings: Option<(i64, bool)>,
    shrunk: Option<Instant>,
    /// Since when the memory allows a tenth more.
    more_since: Option<Instant>,
    /// The cache stopped growing: the reserve is all that is free.
    full: bool,
}

impl RamGovernor {
    const fn new() -> Self {
        Self {
            budget: None,
            settings: None,
            shrunk: None,
            more_since: None,
            full: false,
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
        let target = if pressure == Pressure::Critical {
            0
        } else {
            preview_ram_budget(gb, explicit, installed, sample)
        };
        let short = pressure != Pressure::Normal;
        let mut kept = self.next(target, short, settings, now);
        let reserve = preview_reserve(gb, explicit, installed);
        let full = short || sample.available.is_some_and(|free| free < reserve);
        // Once, not every time: what is cached goes down with every edit.
        if full && !self.full {
            kept = kept.min(sample.cached.max(target));
            self.budget = Some(kept);
        }
        self.full = full;
        kept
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
    /// Frames asked for every `spacing` ms, each `latency` ms on its way,
    /// `every` ms after the one before at best.
    fn paced(spacing: u64, latency: u64, every: u64, slowest: u64) -> super::Pace {
        use super::*;
        let ms = Duration::from_millis;
        let start = Instant::now();
        let mut pace = Pace::default();
        pace.stage(DrawStage::Encode, ms(slowest));
        let mut last = 0;
        for n in 0..40 {
            let sent = n * spacing;
            let done = (sent + latency).max(last + every);
            let time = Time::from_flicks(n as i64);
            pace.sent.push((time, start + ms(sent), last <= sent));
            pace.done(time, start + ms(done));
            last = done;
        }
        pace
    }

    #[test]
    fn frames_that_cannot_be_ready_in_time_are_left_out() {
        let period = 1.0 / 30.0;
        // Three at once, each 60 ms on its way, one done every 20: all.
        assert_eq!(paced(33, 60, 20, 20).reach(period), (0, 1));
        // One done every 110 ms: every fourth, asked for in time.
        let (lead, step) = paced(33, 110, 110, 110).reach(period);
        assert_eq!(step, 4);
        assert!(lead >= 4, "{lead}");
        // Asked for one in two, done in between: it could be all again.
        assert_eq!(paced(67, 50, 20, 20).reach(period), (0, 1));
        // Not when a single stage takes that long.
        assert_eq!(paced(67, 60, 55, 55).reach(period).1, 2);
        // Nothing drawn yet.
        assert_eq!(super::Pace::default().reach(period), (0, 1));
    }

    /// Free memory going up and down by a gigabyte or two (an AE plug-in's
    /// runners starting and stopping) leaves the budget where it is.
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
        // A tenth more for a moment: stays; for 10 s: grows.
        assert_eq!(g.next(5 * gib, false, settings, at(5)), 4 * gib);
        assert_eq!(g.next(5 * gib, false, settings, at(10)), 4 * gib);
        assert_eq!(g.next(5 * gib, false, settings, at(15)), 5 * gib);
    }

    /// Short of memory, it shrinks at once; it grows again only a minute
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
        assert_eq!(g.next(4 * gib, false, settings, at(30)), 2 * gib);
        assert_eq!(g.next(4 * gib, true, settings, at(70)), 2 * gib);
        assert_eq!(g.next(4 * gib, false, settings, at(71)), 2 * gib);
        assert_eq!(g.next(4 * gib, false, settings, at(81)), 4 * gib);
        // Preferences' reserve changed: at once, either way.
        assert_eq!(g.next(gib, false, (6, true), at(72)), gib);
        assert_eq!(g.next(3 * gib, false, (6, false), at(73)), 3 * gib);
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
        // No room for the preferred floor.
        assert_eq!(default(sample(0, gib)), 0);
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
        assert_eq!(budget(sample(gib, 5 * gib), 21_000), 4 * gib);

        let mut g = super::RamGovernor::new();
        let mut full = |s| g.allowed((3, false), Some(16 * gib), s, Normal, start);
        assert_eq!(full(sample(0, 3 * gib / 2)), 256 * mib);
        assert_eq!(full(sample(256 * mib, 5 * gib / 4)), 256 * mib);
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
        assert_eq!(limit(sample(31 * gib, gib), Warning), 16 * gib);
        assert_eq!(limit(sample(16 * gib, 16 * gib), Critical), 0);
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
            nested_switches: false,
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
