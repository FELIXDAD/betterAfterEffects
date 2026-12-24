//! Live preview while a value is dragged (#593): the newest uncommitted value
//! renders on a background thread. A newer request replaces one that has not
//! started, a request waits until the GPU finished the previous frame (no
//! queue builds up behind a slow comp), and the viewer shows the newest
//! finished frame without waiting for it.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

use bae_gpu::{GpuContext, wgpu};
use bae_model::{PrimPath, Stage};
use bae_render::{IRect, OutputTarget, RenderComp};

use crate::gpu_preview::{PreviewEffects, PreviewSources, RenderEngine};
use crate::preview_snapshot::PreviewSnapshot;

/// The project version and the layer sources and effects a live frame
/// renders with (the same for the whole drag).
pub(crate) struct LiveScene {
    pub files: Arc<crate::footage_status::Snapshot>,
    /// Stage revision, the sources' registry generation and the version of
    /// the effects the project uses.
    pub key: (u64, Option<u64>, Option<u64>),
    pub nested_switches: bool,
    pub snapshot: PreviewSnapshot,
    pub sources: Option<PreviewSources>,
    pub effects: Option<PreviewEffects>,
}

/// One frame to render: the comp evaluated with the dragged value (this
/// thread converts it for the renderer, so the UI thread never does).
pub(crate) struct LiveJob {
    pub scene: Arc<LiveScene>,
    /// Shared with the viewer that evaluated it (no copy per edit).
    pub comp: Arc<bae_anim::EvaluatedComp>,
    /// A 3D view other than Active Camera.
    pub camera: Option<bae_render::Camera>,
    /// The dragged values (effects reading other frames and motion-blur
    /// samples evaluate them too).
    pub overrides: Vec<bae_anim::AttrOverride>,
    pub resolution: [u32; 2],
    pub display: bae_render::Display,
    pub roi: Option<IRect>,
    /// Rendered into another texture than the one the window shows: that one
    /// stays the frame of its time while the next is made.
    pub keep_shown: bool,
    /// The time plays on: the footage after it is decoded ahead.
    pub plays: bool,
    pub measure: bool,
    /// The viewer's `sampleImage` cache: requests waiting in it are read back
    /// here (this thread may wait for the GPU), and other frames this job
    /// evaluates sample through it too.
    pub samples: Option<Arc<bae_anim::ImageSamples>>,
    /// Render the frame; `false` only reads the samples it needs (the viewer
    /// evaluates again with them and sends the frame then).
    pub render: bool,
    /// The histogram of what reaches this effect is wanted, not the picture
    /// (`unseen`).
    pub histogram: Option<HistogramOf>,
    /// Not shown: rendered ahead of the first drag, or for its histogram. The
    /// attempts so far (it renders again while something is still warming up).
    pub unseen: Option<u32>,
}

/// An effect, and the comp time and project revision its input is of.
pub(crate) type HistogramOf = (PrimPath, bae_model::Time, u64);
/// `None`: the effect draws nothing in that frame.
type FoundHistogram = (HistogramOf, Option<Arc<bae_render::probe::Histogram>>);

/// How many times a frame that is not shown renders again while incomplete
/// (video still opening), [`RETRY`] apart.
const TRIES: u32 = 100;
const RETRY: Duration = Duration::from_millis(20);

/// A finished live frame.
pub(crate) struct LiveFrame {
    pub time: bae_model::Time,
    /// Which one it is of those asked for ([`State::asked`]).
    pub asked: u64,
    /// Nothing was asked for since.
    pub newest: bool,
    pub rect: IRect,
    /// The target it is in. The next live frame renders into the same
    /// texture (but for [`LiveJob::keep_shown`]): only complete frames ever
    /// land in it, in GPU order.
    pub view: wgpu::TextureView,
    pub size: [u32; 2],
    /// `None`: incomplete (something still warming up), the target is
    /// untouched.
    pub source: Option<bae_render::GpuImage>,
    pub layer_times: Option<(PrimPath, Vec<(PrimPath, Duration)>)>,
    /// How long it took to render, as the Timeline shows it.
    pub render_time: Option<Duration>,
    /// What it read from its footage's channels.
    pub channels: Option<Arc<crate::gpu_preview::ChannelFrame>>,
    /// How long it took to put together, without the GPU's part.
    pub work: Duration,
}

#[derive(Default)]
struct State {
    pending: Option<LiveJob>,
    /// How often [`LivePreview::submit`] was called.
    asked: u64,
    /// The texture of the whole frame handed out last.
    shown: Option<wgpu::Texture>,
    /// How often [`LivePreview::forget`] was called: a frame asked for before
    /// the last time is not shown any more.
    forgotten: u64,
    /// A frame wanted for its histogram.
    probe: Option<LiveJob>,
    histogram: Option<FoundHistogram>,
    /// How often [`LivePreview::forget_all`] was called.
    left: u64,
    /// A frame to prepare ahead of the first drag ([`LivePreview::warm`]).
    warm: Option<LiveJob>,
    done: Option<LiveFrame>,
    shutdown: bool,
}

#[derive(Default)]
struct Shared {
    state: Mutex<State>,
    wake: Condvar,
    /// Project versions restored and updated (tests count them).
    restored: AtomicU64,
    updated: AtomicU64,
    /// Each shown frame's render time, GPU included.
    cost: crate::frame_cost::FrameCost,
}

pub(crate) struct LivePreview {
    gpu: Arc<GpuContext>,
    shared: Arc<Shared>,
    running: bool,
}

impl LivePreview {
    pub(crate) fn new(gpu: Arc<GpuContext>) -> Self {
        Self {
            gpu,
            shared: Arc::default(),
            running: false,
        }
    }

    /// Render `job` next, dropping a request that has not started.
    pub(crate) fn submit(&mut self, job: LiveJob) {
        if !self.start() {
            return;
        }
        tracing::debug!("live preview: asked for a frame");
        let mut state = self.shared.state.lock().unwrap();
        state.pending = Some(job);
        state.asked += 1;
        state.warm = None;
        drop(state);
        self.shared.wake.notify_one();
    }

    /// Takes a histogram ([`LiveJob::histogram`]) once no frame is wanted for the
    /// window, dropping a request for another that has not started.
    pub(crate) fn probe(&mut self, job: LiveJob) {
        if !self.start() {
            return;
        }
        self.shared.state.lock().unwrap().probe = Some(job);
        self.shared.wake.notify_one();
    }

    /// The newest histogram taken since the last call.
    pub(crate) fn take_histogram(&self) -> Option<FoundHistogram> {
        self.shared.state.lock().unwrap().histogram.take()
    }

    /// Restore `job`'s project version in the background (a later one
    /// imports only the operations added since), convert its comp and, with
    /// [`LiveJob::render`], render it unseen: the first drag renders at once
    /// instead of waiting for the project, shaders, video decoders and the
    /// target.
    pub(crate) fn warm(&mut self, job: LiveJob) {
        if !self.start() {
            return;
        }
        let mut state = self.shared.state.lock().unwrap();
        if state.pending.is_none() {
            state.warm = Some(job);
        }
        drop(state);
        self.shared.wake.notify_one();
    }

    /// Starts the thread; `false` if it cannot run.
    fn start(&mut self) -> bool {
        if !self.running {
            let (gpu, shared) = (self.gpu.clone(), self.shared.clone());
            let spawned = std::thread::Builder::new()
                .name("bae-live-preview".into())
                .spawn(move || worker(gpu, shared));
            self.running = spawned.is_ok();
        }
        self.running
    }

    /// How many project versions the thread has restored and updated.
    #[cfg(test)]
    pub(crate) fn projects(&self) -> (u64, u64) {
        (
            self.shared.restored.load(Ordering::Relaxed),
            self.shared.updated.load(Ordering::Relaxed),
        )
    }

    /// The render times of its frames.
    pub(crate) fn cost(&self) -> &crate::frame_cost::FrameCost {
        &self.shared.cost
    }

    /// The viewer drew a newer frame itself: what was asked for before is not
    /// shown any more.
    pub(crate) fn forget(&self) {
        let mut state = self.shared.state.lock().unwrap();
        state.forgotten += 1;
        state.done = None;
        // (One that only reads samples is still needed.)
        if state.pending.as_ref().is_some_and(|job| job.render) {
            state.pending = None;
        }
    }

    /// Another comp or project is shown: nothing of the last one's is.
    pub(crate) fn forget_all(&self) {
        self.forget();
        let mut state = self.shared.state.lock().unwrap();
        state.left += 1;
        state.probe = None;
        state.histogram = None;
    }

    /// Whether [`Self::take`] has a whole frame, and nothing was asked for since.
    pub(crate) fn is_there(&self) -> bool {
        let state = self.shared.state.lock().unwrap();
        let whole = |f: &LiveFrame| f.source.is_some() && f.asked == state.asked;
        state.done.as_ref().is_some_and(whole)
    }

    /// The newest frame finished since the last call.
    pub(crate) fn take(&self) -> Option<LiveFrame> {
        let mut state = self.shared.state.lock().unwrap();
        let mut frame = state.done.take()?;
        frame.newest = frame.asked == state.asked;
        if frame.source.is_some() {
            state.shown = Some(frame.view.texture().clone());
        }
        Some(frame)
    }
}

impl Drop for LivePreview {
    fn drop(&mut self) {
        self.shared.state.lock().unwrap().shutdown = true;
        self.shared.wake.notify_one();
    }
}

fn worker(gpu: Arc<GpuContext>, shared: Arc<Shared>) {
    let mut engine = RenderEngine::new(gpu, 0);
    // Its frames are the viewer's while a value is dragged.
    engine.extended = true;
    // A worker: its frames never hold the UI's frames back on the GPU.
    engine.renderer.yield_to_ui(true);
    let mut scene: Option<(Arc<LiveScene>, Arc<Stage>)> = None;
    // One, but for frames that keep the one shown: that, the next one waiting
    // for the window and the one being made.
    let mut targets: Vec<OutputTarget> = Vec::new();
    loop {
        let (mut job, asked, forgotten, left) = {
            let mut state = shared.state.lock().unwrap();
            loop {
                if state.shutdown {
                    return;
                }
                let next = state.pending.take().or_else(|| state.probe.take());
                if let Some(job) = next.or_else(|| state.warm.take()) {
                    break (job, state.asked, state.forgotten, state.left);
                }
                state = shared.wake.wait(state).unwrap();
            }
        };
        let took = std::time::Instant::now();
        if !prepare(&mut engine, &mut scene, &job.scene, &shared) {
            continue;
        }
        let prepared = took.elapsed();
        let stage = scene.as_ref().unwrap().1.clone();
        engine
            .anim
            .set_overrides(std::mem::take(&mut job.overrides));
        bae_render::CompEvaluator::set_image_samples(&mut engine.anim, job.samples.clone());
        let rc = match engine.anim.convert(&stage, &job.comp, 0) {
            Ok(rc) => with_camera(rc, job.camera),
            Err(e) => {
                tracing::warn!("live preview: {e}");
                continue;
            }
        };
        let converted = took.elapsed();
        if let Some(samples) = &job.samples
            && samples.has_requests()
        {
            let read = engine
                .read_samples(&stage, &rc, samples)
                .and_then(|()| engine.renderer.wait_samples(samples));
            if let Err(e) = read {
                tracing::warn!("live preview: sampleImage: {e}");
            }
            bae_gpu::warm_up::request_redraw();
        }
        if !job.render {
            continue;
        }
        engine.renderer.set_layer_times(job.measure);
        if engine.anim.audio_preparation_pending() {
            continue;
        }
        let started = std::time::Instant::now();
        // A newer request (a drag moved on) makes this frame unwanted: an
        // AE plug-in stuck on it is given up.
        let wanted: bae_render::effect::FrameWanted = {
            let (shared, probing) = (shared.clone(), job.histogram.is_some());
            Arc::new(move || {
                let state = shared.state.lock().unwrap();
                let newer = state.pending.is_some() || (probing && state.probe.is_some());
                !newer && !state.shutdown
            })
        };
        let effect = job.histogram.as_ref().map(|(effect, ..)| effect.clone());
        engine.renderer.set_histogram_probe(effect);
        let target = {
            let state = shared.state.lock().unwrap();
            let done = state.done.as_ref().map(|frame| frame.view.texture());
            let in_use = |t: &OutputTarget| {
                let texture = Some(t.view().texture());
                job.keep_shown && (texture == state.shown.as_ref() || texture == done)
            };
            let free = targets.iter().position(|t| !in_use(t));
            free.map(|i| targets.swap_remove(i))
        };
        let render = || {
            engine.render(
                &stage,
                &rc,
                job.resolution,
                job.display,
                job.roi,
                target,
                None,
                None,
            )
        };
        let reading = bae_render::footage::Reading {
            decoded_only: false,
            plays: job.plays,
        };
        let rendered = bae_render::effect::with_frame_wanted(wanted, || {
            bae_render::footage::with_reading(reading, render)
        });
        let Ok((out, source, _)) = rendered else {
            continue;
        };
        tracing::debug!(
            "live preview: {} frame {:?}: prepared {:.1} ms, converted {:.1} ms, rendered {:.1} ms",
            match (&job.histogram, job.unseen) {
                (Some(_), _) => "histogram",
                (None, Some(_)) => "warm-up",
                (None, None) => "drag",
            },
            job.resolution,
            prepared.as_secs_f64() * 1e3,
            converted.as_secs_f64() * 1e3,
            took.elapsed().as_secs_f64() * 1e3,
        );
        if let Some(tries) = job.unseen {
            // The first drag renders into the same target.
            targets.push(out);
            let done = source.is_some()
                && (job.histogram.is_none()
                    || engine.renderer.histogram_taken() && engine.renderer.wait_idle().is_ok());
            let mut state = shared.state.lock().unwrap();
            if done {
                if let Some(of) = job.histogram.take()
                    && state.left == left
                {
                    state.histogram = Some((of, engine.renderer.histogram()));
                    drop(state);
                    bae_gpu::warm_up::request_redraw();
                }
            } else if tries < TRIES {
                job.unseen = Some(tries + 1);
                let pause = match &job.histogram {
                    Some(_) => RETRY * (1 << tries.min(5)),
                    None => RETRY,
                };
                let idle = |s: &mut State| s.pending.is_none() && s.probe.is_none() && !s.shutdown;
                (state, _) = (shared.wake)
                    .wait_timeout_while(state, pause, idle)
                    .unwrap();
                if job.histogram.is_none() {
                    if state.pending.is_none() && state.warm.is_none() {
                        state.warm = Some(job);
                    }
                } else if state.probe.is_none() && state.left == left {
                    state.probe = Some(job);
                }
            }
            continue;
        }
        let frame = LiveFrame {
            time: job.comp.time,
            asked,
            newest: false,
            rect: out.rect(),
            view: out.view().clone(),
            size: out.size(),
            source,
            layer_times: engine.layer_times.take(),
            render_time: engine.render_time.take(),
            channels: engine.channels.clone(),
            work: took.elapsed().saturating_sub(prepared),
        };
        targets.push(out);
        // The next request starts once the GPU finished this frame: a slow
        // comp shows fewer values, it does not fall behind the pointer.
        if engine.renderer.wait_idle().is_err() {
            continue;
        }
        if frame.source.is_some() {
            shared.cost.record(job.resolution, started.elapsed());
        }
        let mut state = shared.state.lock().unwrap();
        if state.forgotten != forgotten {
            continue;
        }
        state.done = Some(frame);
        drop(state);
        bae_gpu::warm_up::request_redraw();
    }
}

/// Brings `scene` (the project version restored and the scene it was
/// restored for) to `new`; `false` if the project cannot be restored.
fn prepare(
    engine: &mut RenderEngine,
    scene: &mut Option<(Arc<LiveScene>, Arc<Stage>)>,
    new: &Arc<LiveScene>,
    shared: &Shared,
) -> bool {
    let changed = engine.sync_files(&new.files);
    if !changed
        && scene
            .as_ref()
            .is_some_and(|(s, _)| s.key == new.key && s.nested_switches == new.nested_switches)
    {
        return true;
    }
    // The same sources and effects: compiled comps stay but what the edit
    // touched.
    let same_inputs = !changed
        && scene.as_ref().is_some_and(|(s, _)| {
            s.key.1 == new.key.1 && s.key.2 == new.key.2 && s.nested_switches == new.nested_switches
        });
    // An edit since: import its operations into the project already
    // restored (milliseconds), rather than restoring it again (seconds on a
    // large one).
    let started = std::time::Instant::now();
    let updated = scene.as_mut().and_then(|(old, stage)| {
        let stage = Arc::get_mut(stage)?;
        new.snapshot.update(&old.snapshot, stage).ok()?
    });
    let (stage, events) = match (updated, scene.take()) {
        (Some(events), Some((_, stage))) => {
            tracing::debug!(
                "live preview: project updated in {:.0} ms",
                started.elapsed().as_secs_f64() * 1e3
            );
            shared.updated.fetch_add(1, Ordering::Relaxed);
            (stage, Some(events))
        }
        _ => {
            let Ok(stage) = new.snapshot.restore() else {
                return false;
            };
            tracing::debug!(
                "live preview: project restored in {:.0} ms",
                started.elapsed().as_secs_f64() * 1e3
            );
            shared.restored.fetch_add(1, Ordering::Relaxed);
            (Arc::new(stage), None)
        }
    };
    if let Some(sources) = &new.sources {
        for entry in sources.0.snapshot().iter() {
            engine
                .renderer
                .providers_mut()
                .register(entry.item().clone());
        }
    }
    if let Some(effects) = &new.effects {
        engine.renderer.sync_effects(&effects.0);
    }
    match events {
        Some(events) if same_inputs => {
            for event in &events {
                bae_render::CompEvaluator::invalidate(&mut engine.anim, event);
            }
        }
        _ => engine.anim.clear_compiled(),
    }
    engine.anim.set_nested_switches(new.nested_switches);
    *scene = Some((new.clone(), stage));
    true
}

/// `rc` seen through `camera` (a 3D view other than Active Camera; the
/// output never changes).
pub(crate) fn with_camera(mut rc: RenderComp, camera: Option<bae_render::Camera>) -> RenderComp {
    if let Some(camera) = camera {
        rc.camera = Some(camera);
        if let Some(blur) = &mut rc.motion_blur {
            let blur = std::sync::Arc::make_mut(blur);
            blur.cameras.fill(Some(camera));
        }
    }
    rc
}
