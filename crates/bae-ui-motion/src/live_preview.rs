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
    pub measure: bool,
    /// The viewer's `sampleImage` cache: requests waiting in it are read back
    /// here (this thread may wait for the GPU), and other frames this job
    /// evaluates sample through it too.
    pub samples: Option<Arc<bae_anim::ImageSamples>>,
    /// Render the frame; `false` only reads the samples it needs (the viewer
    /// evaluates again with them and sends the frame then).
    pub render: bool,
    /// A frame rendered ahead of the first drag and not shown: the attempts
    /// so far (it renders again while something is still warming up).
    pub warm: Option<u32>,
}

/// How many times a warm-up frame renders again while incomplete (video
/// still opening), [`WARM_RETRY`] apart.
const WARM_TRIES: u32 = 100;
const WARM_RETRY: Duration = Duration::from_millis(20);

/// A finished live frame.
pub(crate) struct LiveFrame {
    pub rect: IRect,
    /// The target it is in. The next live frame renders into the same
    /// texture: only complete frames ever land in it, in GPU order.
    pub view: wgpu::TextureView,
    pub size: [u32; 2],
    /// `None`: incomplete (something still warming up), the target is
    /// untouched.
    pub source: Option<bae_render::GpuImage>,
    pub layer_times: Option<(PrimPath, Vec<(PrimPath, Duration)>)>,
    /// How long it took to put together, without the GPU's part.
    pub work: Duration,
}

#[derive(Default)]
struct State {
    pending: Option<LiveJob>,
    /// A frame to prepare ahead of the first drag ([`LiveJob::warm`]).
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
        state.warm = None;
        drop(state);
        self.shared.wake.notify_one();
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

    /// The newest frame finished since the last call.
    pub(crate) fn take(&self) -> Option<LiveFrame> {
        self.shared.state.lock().unwrap().done.take()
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
    let mut target: Option<OutputTarget> = None;
    loop {
        let job = {
            let mut state = shared.state.lock().unwrap();
            loop {
                if state.shutdown {
                    return;
                }
                if let Some(job) = state.pending.take() {
                    break Ok(job);
                }
                if let Some(warm) = state.warm.take() {
                    break Err(warm);
                }
                state = shared.wake.wait(state).unwrap();
            }
        };
        let mut job = match job {
            Ok(job) | Err(job) => job,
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
            let shared = shared.clone();
            Arc::new(move || {
                let state = shared.state.lock().unwrap();
                state.pending.is_none() && !state.shutdown
            })
        };
        let rendered = bae_render::effect::with_frame_wanted(wanted, || {
            engine.render(
                &stage,
                &rc,
                job.resolution,
                job.display,
                job.roi,
                target.take(),
                None,
                None,
            )
        });
        let Ok((out, source, _)) = rendered else {
            continue;
        };
        tracing::debug!(
            "live preview: {} frame {:?}: prepared {:.1} ms, converted {:.1} ms, rendered {:.1} ms",
            if job.warm.is_some() {
                "warm-up"
            } else {
                "drag"
            },
            job.resolution,
            prepared.as_secs_f64() * 1e3,
            converted.as_secs_f64() * 1e3,
            took.elapsed().as_secs_f64() * 1e3,
        );
        if let Some(tries) = job.warm {
            // Not shown; the first drag renders into the same target.
            target = Some(out);
            if source.is_none() && tries < WARM_TRIES {
                std::thread::sleep(WARM_RETRY);
                let mut state = shared.state.lock().unwrap();
                if state.pending.is_none() && state.warm.is_none() {
                    job.warm = Some(tries + 1);
                    state.warm = Some(job);
                }
            }
            continue;
        }
        let frame = LiveFrame {
            rect: out.rect(),
            view: out.view().clone(),
            size: out.size(),
            source,
            layer_times: engine.layer_times.take(),
            work: took.elapsed().saturating_sub(prepared),
        };
        target = Some(out);
        // The next request starts once the GPU finished this frame: a slow
        // comp shows fewer values, it does not fall behind the pointer.
        if engine.renderer.wait_idle().is_err() {
            continue;
        }
        if frame.source.is_some() {
            shared.cost.record(job.resolution, started.elapsed());
        }
        shared.state.lock().unwrap().done = Some(frame);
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
