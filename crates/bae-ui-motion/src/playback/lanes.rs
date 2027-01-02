//! Preparing several frames at once. The dispatcher ([`worker`]) keeps the
//! project and hands out times in playback order; each lane is a thread with
//! an expression environment of its own that evaluates a frame and builds its
//! graph. The render thread takes the results in the order they were asked
//! for, whichever is done first.
//!
//! An edit never waits for a lane: every version of the project is a stage of
//! its own (built from the snapshot's mirrors, which it shares), and lanes
//! hear what changed before the first frame of it.

use super::*;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, SyncSender, channel, sync_channel};

/// Lanes at most.
const MAX_LANES: usize = 8;

/// How many frames to prepare at once at most: a quarter of the cores. The
/// others draw, copy to RAM, decode and serve the interface, and beyond that
/// little is gained: three lanes already keep the drawing busy on a machine of
/// 12 cores. `BAE_PREVIEW_LANES` sets another number (measurements).
pub(super) fn lane_count(cores: usize, memory: Option<u64>) -> usize {
    // What a large project compiles to takes 100 MB in each.
    let room = memory.map_or(2, |bytes| (bytes >> 32) as usize);
    (cores / 4).min(room).clamp(1, MAX_LANES)
}

/// How many lanes are in use: fewer while other programs keep the processor
/// busy, seen by the share of it the lanes get.
pub(super) struct Throttle {
    most: usize,
    lanes: usize,
    /// Processor time and time that passed since [`Self::since`].
    busy: Duration,
    passed: Duration,
    since: Instant,
}

impl Throttle {
    pub(super) fn new(most: usize, now: Instant) -> Self {
        Self {
            most,
            lanes: most,
            busy: Duration::ZERO,
            passed: Duration::ZERO,
            since: now,
        }
    }

    pub(super) fn lanes(&self) -> usize {
        self.lanes
    }

    /// A lane had `busy` of the processor in the `passed` it worked.
    pub(super) fn worked(&mut self, busy: Duration, passed: Duration, now: Instant) {
        self.busy += busy;
        self.passed += passed;
        // Windows counts processor time in steps of 16 ms.
        let enough = self.passed >= Duration::from_millis(500);
        if !enough || now.saturating_duration_since(self.since) < Duration::from_millis(500) {
            return;
        }
        let share = self.busy.as_secs_f64() / self.passed.as_secs_f64();
        if share < 0.5 {
            // One goes on at least two: with one, playback has as little of a
            // busy processor as it can.
            self.lanes = (self.lanes - 1).max(self.most.min(2));
        } else if share > 0.7 {
            self.lanes = (self.lanes + 1).min(self.most);
        }
        (self.busy, self.passed) = (Duration::ZERO, Duration::ZERO);
        self.since = now;
    }
}

/// The later times of a version of the project whose pictures were made ready.
#[derive(Default)]
pub(super) struct Looked {
    /// The project's revision and the comp.
    version: (u64, u64),
    times: VecDeque<Time>,
    /// When the first of them was looked at.
    since: Option<Instant>,
}

impl Looked {
    /// Whether nobody looked at `time` yet: whoever asks does now. While edits follow
    /// one another each is a version of its own, and one in half a second is enough.
    fn first(&mut self, version: (u64, u64), time: Time) -> bool {
        if self.version != version || self.since.is_none() {
            let edits = self
                .since
                .is_some_and(|at| at.elapsed() < Duration::from_millis(500));
            if edits {
                return false;
            }
            *self = Self {
                version,
                times: VecDeque::new(),
                since: Some(Instant::now()),
            };
        }
        let first = !self.times.contains(&time);
        if first {
            self.times.push_back(time);
            if self.times.len() > 8 {
                self.times.pop_front();
            }
        }
        first
    }
}

/// One version of the project, for the frames drawn from it.
#[derive(Clone)]
struct Version {
    disk_revision: u64,
    scene: Arc<Scene>,
    stage: Arc<Stage>,
    dynamic: bool,
}

/// The project as the dispatcher follows it.
struct Project {
    version: Version,
    /// Moved from version to version to learn what changed in between. Its
    /// own: frames being prepared read [`Version::stage`].
    follow: Stage,
}

impl Project {
    fn new(scene: Arc<Scene>) -> Result<Self, String> {
        let follow = scene.snapshot.restore()?;
        Ok(Self {
            version: Version::of(scene)?,
            follow,
        })
    }

    /// Goes to `scene`: another view of the same version, or a later version
    /// of the same documents. What changed; `None` when it is neither.
    fn go_to(&mut self, scene: &Arc<Scene>) -> Result<Option<Vec<bae_model::StageEvent>>, String> {
        let old = self.version.scene.clone();
        if old.snapshot.same_version(&scene.snapshot) {
            if old.key.path == scene.key.path
                && let Some(reads) = old.reads.get()
            {
                let _ = scene.reads.set(reads.clone());
            }
            let stage = self.version.stage.clone();
            self.version = Version::with(scene.clone(), stage);
            return Ok(Some(Vec::new()));
        }
        let Some(events) = scene.snapshot.update(&old.snapshot, &mut self.follow)? else {
            return Ok(None);
        };
        if scene.key.path == old.key.path
            && let Some(reads) = old.reads.get()
            && reads.stable(&self.follow, &events)
        {
            let _ = scene.reads.set(reads.clone());
        }
        self.version = Version::of(scene.clone())?;
        Ok(Some(events))
    }
}

impl Version {
    fn of(scene: Arc<Scene>) -> Result<Self, String> {
        let stage = Arc::new(scene.snapshot.restore()?);
        Ok(Self::with(scene, stage))
    }

    fn with(scene: Arc<Scene>, stage: Arc<Stage>) -> Self {
        let dynamic = scene
            .reads
            .get_or_init(|| Arc::new(Reads::collect(&stage, &scene.key.path)))
            .dynamic;
        Self {
            disk_revision: scene.snapshot.disk_revision(),
            dynamic,
            stage,
            scene,
        }
    }
}

/// What a lane keeps from frame to frame. It holds no stage.
struct Evaluate {
    scene: Arc<Scene>,
    eval: Evaluator,
    anim: AnimEvaluator,
    gpu: Arc<GpuContext>,
    /// Layer pixels for `sampleImage`, and the renderer that reads them back
    /// (made when an expression first samples).
    samples: Arc<bae_anim::ImageSamples>,
    sampler: Option<RenderEngine>,
    /// Builds the graphs. It can evaluate other times (for Echo), so it has
    /// an evaluator of its own.
    engine: RenderEngine,
    /// Processor time of evaluating the last frame, and how long it took.
    share: Option<(Duration, Duration)>,
}

impl Evaluate {
    fn new(scene: Arc<Scene>, gpu: Arc<GpuContext>) -> Self {
        let samples = Arc::new(bae_anim::ImageSamples::new());
        let mut eval = Evaluator::new();
        eval.set_image_samples(Some(samples.clone()));
        let mut anim = AnimEvaluator::new(None).with_purpose(RenderPurpose::Preview);
        anim.set_preview_files(scene.files.files.clone(), scene.files.stamps.clone());
        let mut engine = RenderEngine::new(gpu.clone(), 0);
        sync_engine(&mut engine, &scene);
        Self {
            eval,
            anim,
            gpu,
            samples,
            sampler: None,
            engine,
            scene,
            share: None,
        }
    }

    /// The project changed.
    fn edited(&mut self, events: &[bae_model::StageEvent]) {
        for event in events {
            self.eval.invalidate(event);
            bae_render::CompEvaluator::invalidate(&mut self.anim, event);
        }
        self.engine.anim.clear_compiled();
        self.forget_samples();
    }

    fn forget_samples(&mut self) {
        self.sampler = None;
        self.samples = Arc::new(bae_anim::ImageSamples::new());
        self.eval.set_image_samples(Some(self.samples.clone()));
    }

    /// Another version or view: its files, sources, effects and switches.
    fn retarget(&mut self, scene: &Arc<Scene>) {
        if Arc::ptr_eq(&self.scene, scene) {
            return;
        }
        let (old, new) = (&self.scene.key, &scene.key);
        if old.files != new.files || old.sources != new.sources || old.effects != new.effects {
            self.engine = RenderEngine::new(self.gpu.clone(), 0);
            sync_engine(&mut self.engine, scene);
            self.forget_samples();
        }
        let files = &scene.files;
        (self.anim).set_preview_files(files.files.clone(), files.stamps.clone());
        self.scene = scene.clone();
    }

    fn evaluate(
        &mut self,
        stage: &Stage,
        time: Time,
    ) -> Result<(bae_anim::EvaluatedComp, bae_render::RenderComp, FrameReads), String> {
        let (comp, mut reads) = self
            .eval
            .evaluate_comp_traced(stage, &self.scene.key.path, time)
            .map_err(|e| e.to_string())?;
        let rc = self
            .anim
            .convert_traced(stage, &comp, &mut reads)
            .map_err(|e| e.to_string())?;
        Ok((comp, rc, reads))
    }

    fn frame(
        &mut self,
        version: Version,
        epoch: u64,
        time: Time,
        stride: i64,
    ) -> Result<Job, String> {
        let stage = &version.stage;
        let (started, had) = (Instant::now(), bae_platform::process::thread_cpu_time());
        let (mut comp, mut rc, mut reads) = self.evaluate(stage, time)?;
        self.share = had
            .zip(bae_platform::process::thread_cpu_time())
            .map(|(had, has)| (has.saturating_sub(had), started.elapsed()));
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
                .read_samples(stage, &rc, &self.samples)
                .and_then(|()| sampler.renderer.wait_samples(&self.samples))
                .map_err(|e| e.to_string())?;
            (comp, rc, reads) = self.evaluate(stage, time)?;
        }
        Ok(Job {
            stride,
            disk_revision: version.disk_revision,
            epoch,
            scene: version.scene,
            stage: version.stage,
            time,
            rc: Arc::new(rc),
            errors: comp.errors,
            reads: if version.dynamic {
                FrameReads::untracked()
            } else {
                reads
            },
        })
    }

    /// Has the pictures of the next second made ready ([`Demand::soon`]): a shot that
    /// begins with many held playback up until they were all decoded. Each of those
    /// times is looked at once, by whichever lane comes to it first.
    fn look_ahead(&mut self, stage: &Stage, now: Time, soon: &[Time], shared: &Shared) {
        for &time in soon {
            let version = (self.scene.key.revision, comp_id(&self.scene.key.path));
            let first = shared.looked.lock().unwrap().first(version, time);
            if first && let Ok((_, comp, _)) = self.evaluate(stage, time) {
                let (request, _) =
                    RenderEngine::request(stage, &comp, self.scene.key.resolution, None);
                // (Backwards, or once around.)
                let within = (time > now).then(|| time - now);
                (self.engine.renderer).footage_ahead(&comp, &request, within);
            }
        }
    }

    /// `soon`: [`Demand::soon`] of the frame.
    fn plan(
        &mut self,
        job: Job,
        disk: Option<&DiskFrames>,
        soon: Vec<Time>,
    ) -> Result<Planned, String> {
        let engine = &mut self.engine;
        engine.soon = soon;
        // The disk cache keeps 8-bit frames only.
        let disk_key = disk
            .filter(|d| d.enabled() && !job.scene.key.scope_source && !job.scene.key.float)
            .and_then(|d| disk_key(&job, engine, d.binary_stamp()));
        let from_disk = disk.zip(disk_key).is_some_and(|(d, k)| d.worth_reading(k));
        let graph = if from_disk {
            None
        } else {
            engine
                .plan(&job.stage, &job.rc, job.scene.key.resolution, job.stride)
                .map_err(|e| e.to_string())?
        };
        Ok(Planned {
            job,
            graph,
            disk_key,
        })
    }
}

/// Registers `scene`'s layer sources and effects with `engine`.
pub(super) fn sync_engine(engine: &mut RenderEngine, scene: &Scene) {
    engine.sync_files(&scene.files);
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

/// A frame ready for the render thread.
pub(super) struct Planned {
    pub job: Job,
    pub graph: Option<crate::gpu_preview::PlaybackGraph>,
    pub disk_key: Option<u64>,
}

/// A frame a lane works on, in its place in the order.
pub(super) struct Coming {
    epoch: u64,
    time: Time,
    scene: Arc<Scene>,
    result: Receiver<Planned>,
    /// Someone waits for it: not a frame cached while nothing else is done.
    pub(super) urgent: bool,
    /// How many frames the playhead was before it ([`Demand::until`]).
    until: i64,
}

impl Coming {
    /// Waits for it. `None` when nobody wants it any more (a seek, an edit, a
    /// stop) or there is none (it failed).
    pub fn wait(self, shared: &Shared) -> Option<Planned> {
        loop {
            match self.result.recv_timeout(Duration::from_millis(10)) {
                Ok(planned) => return Some(planned),
                Err(RecvTimeoutError::Disconnected) => return None,
                Err(RecvTimeoutError::Timeout) => {
                    let state = shared.state.lock().unwrap();
                    if state.shutdown || state.epoch != self.epoch {
                        return None;
                    }
                }
            }
        }
    }
}

enum Task {
    Edit(Arc<[bae_model::StageEvent]>),
    /// Compile the comp with its frame at `time`, before frames are asked for.
    Ready {
        version: Version,
        epoch: u64,
        time: Time,
    },
    Frame {
        version: Version,
        epoch: u64,
        time: Time,
        stride: i64,
        urgent: bool,
        result: SyncSender<Planned>,
    },
}

struct Lane {
    tasks: Sender<Task>,
    /// Frames it has to do.
    load: Arc<AtomicUsize>,
    /// The comp it has compiled ([`comp_id`]; 0: none yet).
    knows: Arc<AtomicU64>,
}

/// How long nothing happens before the lanes compile the comp on screen.
const QUIET: Duration = Duration::from_millis(300);

pub(super) fn comp_id(comp: &PrimPath) -> u64 {
    use std::hash::{BuildHasher, BuildHasherDefault};
    let hasher = BuildHasherDefault::<std::collections::hash_map::DefaultHasher>::default();
    hasher.hash_one(comp).max(1)
}

/// The lanes started so far.
struct Lanes {
    gpu: Arc<GpuContext>,
    shared: Arc<Shared>,
    disk: Option<Arc<DiskFrames>>,
    list: Vec<Lane>,
}

impl Lanes {
    /// The lane for the next frame of `scene`, `count` in use at most: the
    /// first that is idle, so a lone frame (scrubbing) always goes to one
    /// that has the comp compiled. One that is due `soon` goes there even if
    /// it has others to do first: when playback starts, the other lanes
    /// compile the comp (a tenth of a second and more) with frames that are
    /// further ahead.
    fn choose(&mut self, scene: &Scene, count: usize, soon: bool) -> usize {
        self.list.truncate(count);
        let comp = comp_id(&scene.key.path);
        let loads = || {
            let lanes = self.list.iter().enumerate();
            lanes.map(|(i, l)| (l.load.load(Ordering::Relaxed), i))
        };
        let knows = |i: &usize| self.list[*i].knows.load(Ordering::Relaxed) == comp;
        let warm = loads().filter(|(_, i)| knows(i)).min();
        match (warm, loads().min()) {
            (Some((load, i)), _) if soon && load < DEPTH => i,
            (_, Some((0, i))) => i,
            (_, Some((_, i))) if self.list.len() == count => i,
            _ => {
                self.start();
                self.list.len() - 1
            }
        }
    }

    /// Gives `version`'s frame at `time` to a lane ([`Self::choose`]).
    #[allow(clippy::too_many_arguments)]
    fn prepare(
        &mut self,
        count: usize,
        version: Version,
        time: Time,
        stride: i64,
        epoch: u64,
        urgent: bool,
        soon: bool,
    ) -> Coming {
        let lane = self.choose(&version.scene, count, soon);
        let lane = &self.list[lane];
        lane.load.fetch_add(1, Ordering::Relaxed);
        let (result, coming) = sync_channel(1);
        let scene = version.scene.clone();
        // A lane that is gone drops the sender: the frame does not come.
        let _ = lane.tasks.send(Task::Frame {
            version,
            epoch,
            time,
            stride,
            urgent,
            result,
        });
        Coming {
            epoch,
            time,
            scene,
            result: coming,
            urgent,
            until: 0,
        }
    }

    /// Whether one of `count` lanes has not compiled `scene`'s comp as it is
    /// now, and none is doing it.
    fn cold(&self, scene: &Scene, count: usize) -> bool {
        let comp = comp_id(&scene.key.path);
        let lanes = self.list.iter().take(count);
        let done = lanes
            .clone()
            .filter(|l| l.knows.load(Ordering::Relaxed) == comp)
            .count();
        // The first has it from the picture on screen.
        done > 0
            && done < count
            && lanes
                .into_iter()
                .all(|l| l.load.load(Ordering::Relaxed) == 0)
    }

    /// Has the first cold lane ([`Self::cold`]) compile the comp of `version`.
    fn get_ready(&mut self, version: Version, count: usize, epoch: u64, time: Time) {
        let comp = comp_id(&version.scene.key.path);
        let knows = |l: &Lane| l.knows.load(Ordering::Relaxed) == comp;
        let lane = self.list.iter().take(count).position(|l| !knows(l));
        let lane = lane.unwrap_or_else(|| {
            self.start();
            self.list.len() - 1
        });
        let lane = &self.list[lane];
        lane.load.fetch_add(1, Ordering::Relaxed);
        let _ = lane.tasks.send(Task::Ready {
            version,
            epoch,
            time,
        });
    }

    fn edited(&self, events: Vec<bae_model::StageEvent>) {
        let events: Arc<[_]> = events.into();
        for lane in &self.list {
            let _ = lane.tasks.send(Task::Edit(events.clone()));
        }
    }

    fn start(&mut self) {
        let (tasks, work) = channel();
        let (load, knows) = <(Arc<AtomicUsize>, Arc<AtomicU64>)>::default();
        let lane = Lane {
            tasks,
            load: load.clone(),
            knows: knows.clone(),
        };
        let (gpu, shared, disk) = (self.gpu.clone(), self.shared.clone(), self.disk.clone());
        std::thread::Builder::new()
            .name(format!("bae-preview-{}", self.list.len()))
            .spawn(move || run_lane(&gpu, &shared, disk.as_deref(), &work, &load, &knows))
            .expect("spawn preview preparation thread");
        self.list.push(lane);
    }
}

fn run_lane(
    gpu: &Arc<GpuContext>,
    shared: &Shared,
    disk: Option<&DiskFrames>,
    work: &Receiver<Task>,
    load: &AtomicUsize,
    knows: &AtomicU64,
) {
    let mut local: Option<Evaluate> = None;
    for task in work {
        let (version, epoch, time, stride, urgent, result) = match task {
            Task::Edit(events) => {
                if let Some(local) = &mut local {
                    local.edited(&events);
                }
                // What it compiled may have changed.
                knows.store(0, Ordering::Relaxed);
                continue;
            }
            Task::Ready {
                version,
                epoch,
                time,
            } => {
                bae_gpu::warm_up::raise_priority(false);
                let started = Instant::now();
                let scene = version.scene.clone();
                if shared.state.lock().unwrap().epoch == epoch {
                    let local =
                        local.get_or_insert_with(|| Evaluate::new(scene.clone(), gpu.clone()));
                    local.retarget(&scene);
                    // (An error comes again with the frame itself.)
                    let done = local
                        .frame(version, epoch, time, 1)
                        .and_then(|job| local.plan(job, None, Vec::new()).map(drop));
                    tracing::debug!(
                        "playback: {} compiled in {:.0} ms ({})",
                        scene.key.path,
                        started.elapsed().as_secs_f64() * 1e3,
                        done.err().unwrap_or_else(|| "ready".into())
                    );
                    knows.store(comp_id(&scene.key.path), Ordering::Relaxed);
                    #[cfg(test)]
                    shared.readied.fetch_add(1, Ordering::Relaxed);
                }
                load.fetch_sub(1, Ordering::Relaxed);
                shared.changed.notify_all();
                continue;
            }
            Task::Frame {
                version,
                epoch,
                time,
                stride,
                urgent,
                result,
            } => (version, epoch, time, stride, urgent, result),
        };
        bae_gpu::warm_up::raise_priority(urgent);
        let wanted = || {
            let state = shared.state.lock().unwrap();
            !state.shutdown && state.epoch == epoch
        };
        let started = Instant::now();
        if wanted() {
            #[cfg(test)]
            {
                shared.prepared.fetch_add(1, Ordering::Relaxed);
                std::thread::sleep(Duration::from_millis(
                    shared.slower_cpu.load(Ordering::Relaxed),
                ));
            }
            let scene = version.scene.clone();
            let comp = comp_id(&scene.key.path);
            let knew = knows.load(Ordering::Relaxed) == comp;
            let local = local.get_or_insert_with(|| Evaluate::new(scene.clone(), gpu.clone()));
            local.retarget(&scene);
            let (stage, soon) = (
                version.stage.clone(),
                shared.state.lock().unwrap().soon(time),
            );
            let (view, moving, ahead) = {
                let state = shared.state.lock().unwrap();
                let moving = state.demand.as_ref().is_some_and(|d| !d.stands_still());
                let idle = state
                    .demand
                    .as_ref()
                    .is_some_and(|d| d.at != time && !moving);
                let stream = if idle {
                    &state.cycles_idle
                } else {
                    &state.cycles
                };
                let ahead = state.demand.as_ref().filter(|_| moving).and_then(|d| {
                    let next = d
                        .rate
                        .frame_to_time(d.rate.time_to_frame(time) + 4 * stride);
                    (next >= d.range.start && next < d.range.end).then_some(next)
                });
                (
                    stream.view(moving, idle).raster_root(state.raster_root),
                    moving,
                    ahead,
                )
            };
            local.anim.follow_cycles(view.clone());
            let prepared = local.frame(version, epoch, time, stride).and_then(|job| {
                if local.anim.cycles_active() || local.anim.cycles_missing() {
                    let mut state = shared.state.lock().unwrap();
                    if state.epoch == epoch {
                        state.cycles_active |= local.anim.cycles_active();
                        state.cycles_missing = local.anim.cycles_missing();
                        if local.anim.cycles_provisional() {
                            state
                                .tracing_frames
                                .insert(time, (moving, local.anim.cycles_pending().to_vec()));
                        } else {
                            state.tracing_frames.remove(&time);
                        }
                    }
                    drop(state);
                    if local.anim.cycles_active()
                        && let Some(next) = ahead
                    {
                        local
                            .anim
                            .prefetch_cycles(&job.stage, &scene.key.path, next, view);
                    }
                }
                // Superseded meanwhile: no graph for it.
                let soon = soon.clone();
                wanted().then(|| local.plan(job, disk, soon)).transpose()
            });
            knows.store(comp, Ordering::Relaxed);
            match prepared {
                Ok(Some(planned)) => {
                    if let Some((busy, passed)) = local.share {
                        let mut state = shared.state.lock().unwrap();
                        state.worked.push((busy, passed));
                        if knew {
                            state.work = Some((comp, started.elapsed()));
                        }
                    }
                    tracing::debug!(
                        "playback: {:.3} s prepared in {:.0} ms",
                        time.as_seconds(),
                        started.elapsed().as_secs_f64() * 1e3
                    );
                    let _ = result.send(planned);
                    // The Cycles path already has a short, frame-by-frame lead.
                    // Distant footage landmarks would evict those jobs.
                    if !local.anim.cycles_active() {
                        local.look_ahead(&stage, time, &soon, shared);
                    }
                }
                Ok(None) => {}
                Err(error) => failed(shared, epoch, &scene, time, &error),
            }
        }
        load.fetch_sub(1, Ordering::Relaxed);
    }
}

/// The dispatcher: follows the project and what the viewer asks for.
pub(super) fn worker(
    gpu: Arc<GpuContext>,
    registry: Arc<ViewportTextureRegistry>,
    shared: Arc<Shared>,
    disk: Option<Arc<DiskFrames>>,
) {
    let (order, rx) = sync_channel::<Coming>(DEPTH);
    let spares: Arc<Mutex<Spares>> = Arc::default();
    {
        let (gpu, registry) = (gpu.clone(), registry.clone());
        let (shared, spares) = (shared.clone(), spares.clone());
        std::thread::Builder::new()
            .name("bae-playback-upload".into())
            .spawn(move || upload_worker(&gpu, &registry, &shared, &spares))
            .expect("spawn playback upload thread");
    }
    {
        let (registry, spares) = (registry.clone(), spares.clone());
        let (gpu, shared, disk) = (gpu.clone(), shared.clone(), disk.clone());
        std::thread::Builder::new()
            .name("bae-playback-render".into())
            .spawn(move || render_worker(gpu, registry, shared, rx, disk, spares))
            .expect("spawn playback render thread");
    }
    let cores = std::thread::available_parallelism().map_or(1, usize::from);
    let set = std::env::var("BAE_PREVIEW_LANES").ok();
    let set = set.and_then(|n| n.parse::<usize>().ok());
    let most = set.map(|n| n.clamp(1, 64));
    let most = most.unwrap_or_else(|| lane_count(cores, bae_platform::memory::total_bytes()));
    let mut throttle = Throttle::new(most, Instant::now());
    let mut lanes = Lanes {
        gpu: gpu.clone(),
        shared: shared.clone(),
        disk,
        list: Vec::new(),
    };
    let mut current: Option<Project> = None;
    // Frames prepared ahead of their turn.
    let mut ahead: Vec<Coming> = Vec::new();
    loop {
        // Since when there is nothing to do.
        let mut quiet: Option<Instant> = None;
        let (epoch, scene, time, stride, cached, show, urgent, count, until) = {
            let mut state = shared.state.lock().unwrap();
            loop {
                if state.shutdown || gpu.is_lost() {
                    return;
                }
                for (busy, passed) in state.worked.drain(..) {
                    // A number that was asked for stays.
                    if set.is_none() {
                        throttle.worked(busy, passed, Instant::now());
                    }
                }
                // Frames that are drawn while the one before is still on the
                // GPU hold as many working textures again.
                state.lanes = if bae_media::memory::under_pressure() && set.is_none() {
                    1
                } else {
                    throttle.lanes()
                };
                let mailbox = &*state;
                ahead.retain(|c| {
                    let demand = mailbox.demand.as_ref();
                    c.epoch == mailbox.epoch
                        && !mailbox.cache.ram.contains(&c.scene.key.frame(c.time))
                        && !mailbox.failed.contains(&c.time)
                        && demand.is_some_and(|d| {
                            // The playhead went past it: with frames that are
                            // skipped its turn comes in the next loop.
                            (0..=c.until).contains(&d.until(c.time))
                                && (mailbox.allow_old || Arc::ptr_eq(&c.scene, &d.scene))
                        })
                });
                state.ahead = ahead.iter().map(|c| c.time).collect();
                let urgent = state.demand.as_ref().is_some_and(|d| d.idle.is_none());
                match state.next_frame() {
                    Work::Render(scene, time, stride) => {
                        state.queued.push(time);
                        let cached = state.cache.ram.get(&scene.key.frame(time)).cloned();
                        break (
                            state.epoch,
                            scene,
                            time,
                            stride,
                            cached,
                            true,
                            urgent,
                            state.lanes,
                            0,
                        );
                    }
                    Work::Prepare(scene, time, stride) => {
                        let until = state.demand.as_ref().map_or(0, |d| d.until(time));
                        break (
                            state.epoch,
                            scene,
                            time,
                            stride,
                            None,
                            false,
                            urgent,
                            state.lanes,
                            until,
                        );
                    }
                    Work::CheckMore => {
                        drop(state);
                        std::thread::yield_now();
                        state = shared.state.lock().unwrap();
                        continue;
                    }
                    Work::Wait => {}
                }
                // The comp stands still on screen: the lanes compile it one
                // after the other, before the user plays it.
                let still = state.demand.as_ref().filter(|d| d.stands_still());
                let still = still.map(|d| (d.scene.clone(), d.at));
                if let Some((scene, at)) = still
                    && state.queued.is_empty()
                    && let Some(p) = &current
                    && Arc::ptr_eq(&p.version.scene, &scene)
                    && lanes.cold(&scene, state.lanes)
                {
                    let since = *quiet.get_or_insert_with(Instant::now);
                    if since.elapsed() >= QUIET && !bae_gpu::warm_up::user_is_busy() {
                        lanes.get_ready(p.version.clone(), state.lanes, state.epoch, at);
                    } else {
                        state = shared.changed.wait_timeout(state, QUIET).unwrap().0;
                        continue;
                    }
                }
                // Frames finishing on the GPU or a new demand wake us.
                state = shared.changed.wait(state).unwrap();
            }
        };
        bae_gpu::warm_up::raise_priority(urgent);
        let prepared = ahead.iter().position(|c| c.time == time);
        let prepared = prepared.map(|i| ahead.swap_remove(i));
        if let Some(cached) = cached {
            match cached.upload(&gpu, &registry, &spares, time) {
                Ok(slot) => ready(&shared, epoch, &scene, slot),
                Err(error) => failed(&shared, epoch, &scene, time, &error),
            }
            continue;
        }
        if let Some(prepared) = prepared {
            if order.send(prepared).is_err() {
                return;
            }
            continue;
        }
        let started = Instant::now();
        let version = (|| {
            let reused = match &mut current {
                Some(p) if Arc::ptr_eq(&p.version.scene, &scene) => true,
                Some(p) => match p.go_to(&scene) {
                    Ok(Some(events)) => {
                        if !events.is_empty() {
                            lanes.edited(events);
                        }
                        tracing::debug!(
                            "playback: scene updated in {:.0} ms",
                            started.elapsed().as_secs_f64() * 1e3
                        );
                        true
                    }
                    Ok(None) => false,
                    Err(error) => {
                        tracing::warn!("playback: {error}; restoring the project again");
                        false
                    }
                },
                None => false,
            };
            if !reused {
                // Drop the old project first: two large ones at once can be
                // more memory than there is.
                current = None;
                lanes.list.clear();
                shared.state.lock().unwrap().preparing = true;
                let made = Project::new(scene.clone());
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
            Ok::<_, String>(current.as_ref().expect("just made").version.clone())
        })();
        let version = match version {
            Ok(version) => version,
            Err(error) => {
                failed(&shared, epoch, &scene, time, &error);
                continue;
            }
        };
        let mut coming = lanes.prepare(count, version, time, stride, epoch, urgent, show);
        if !show {
            coming.until = until;
            ahead.push(coming);
        } else if order.send(coming).is_err() {
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_quarter_of_the_cores_prepare_frames_where_there_is_memory_for_them() {
        let gib = |n: u64| Some(n << 30);
        assert_eq!(lane_count(12, gib(16)), 3);
        assert_eq!(lane_count(32, gib(128)), 8);
        assert_eq!(lane_count(64, gib(128)), 8);
        assert_eq!(lane_count(32, gib(16)), 4);
        assert_eq!(lane_count(8, gib(8)), 2);
        assert_eq!(lane_count(4, gib(8)), 1);
        assert_eq!(lane_count(2, None), 1);
    }

    /// Other programs take the processor: the lanes get less of it, and
    /// there are fewer of them until it is free again.
    #[test]
    fn lanes_step_back_while_the_processor_is_busy() {
        let ms = Duration::from_millis;
        let start = Instant::now();
        let mut now = start;
        let mut play = |t: &mut Throttle, share: f64, seconds: u64| {
            for _ in 0..seconds * 20 {
                now += ms(50);
                t.worked(ms(50).mul_f64(share), ms(50), now);
            }
            t.lanes()
        };
        let mut t = Throttle::new(5, start);
        assert_eq!(play(&mut t, 0.95, 5), 5);
        // As many frames, in twice the time or more.
        assert_eq!(play(&mut t, 0.4, 1), 3);
        assert_eq!(play(&mut t, 0.4, 10), 2);
        assert_eq!(play(&mut t, 0.6, 5), 2);
        assert_eq!(play(&mut t, 0.9, 5), 5);
        // A lone lane stays.
        let mut t = Throttle::new(1, start);
        assert_eq!(play(&mut t, 0.1, 5), 1);
    }
}
