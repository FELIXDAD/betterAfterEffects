//! Bake layer-space frames on a low-priority worker. Only finished sequences
//! reach the document. Dropping a job cancels it and removes partial output.
mod inputs;

use crate::gpu_preview::{PreviewEffects, PreviewSources};
use bae_anim::{
    EvaluatedComp, Evaluator,
    glam::{DMat4, DVec2},
};
use bae_gpu::{GpuContext, WarmUp};
use bae_model::{PrimPath, Time, Value};
use bae_motion::{import::ImportFile, query};
use bae_render::{
    AnimEvaluator, OutputAlpha, RenderPurpose, RenderRequest, Renderer, RendererConfig,
    export::{ExportReadback, ReadbackFormat},
};
use bae_ui::{PanelContext, tr};
use inputs::FreezeInputs;
use std::{
    fs,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
};
use tempfile::TempDir;

#[derive(Default)]
struct BakeRenderer(Mutex<Option<Arc<Mutex<Renderer>>>>);
impl WarmUp for BakeRenderer {
    fn name(&self) -> &str {
        "vision sequence renderer"
    }
    fn waits(&self) -> bool {
        true
    }
    fn run(&self, gpu: &Arc<GpuContext>) -> Result<(), String> {
        let mut renderer = Renderer::with_config(
            gpu.clone(),
            RendererConfig {
                frame_cache_bytes: 0,
                pool_idle_bytes: 64 << 20,
                // Analysis reads each frame once.
                layer_cache: false,
                batch: false,
            },
        );
        // Only worker threads render with it (freeze, fill, Auto-trace,
        // Photoshop layers): short submissions, the UI's frames in between.
        renderer.yield_to_ui(true);
        *self.0.lock().map_err(|e| e.to_string())? = Some(Arc::new(Mutex::new(renderer)));
        Ok(())
    }
}
/// The warmed-up renderer for layer-space frames on a worker (Auto-trace
/// uses it too).
pub(crate) fn renderer(cx: &PanelContext<'_>) -> Result<Arc<Mutex<Renderer>>, String> {
    cx.resources
        .get::<Arc<BakeRenderer>>()
        .and_then(|r| r.0.lock().ok()?.clone())
        .ok_or_else(|| tr("The sequence renderer is warming up.").to_owned())
}

pub(super) fn register(app: &mut bae_app::AppBuilder) {
    let renderer = Arc::new(BakeRenderer::default());
    app.insert_resource(renderer.clone());
    let _ = app.register_arc::<dyn WarmUp>("vision.sequence", renderer);
    let jobs = Jobs::default();
    app.insert_resource(jobs.clone());
    let _ = app.register_arc::<dyn bae_ui::DialogHost>("vision.jobs", Arc::new(jobs));
    bae_ui::i18n::register(&[
        ("Freezing @0 of @1", "正在冻结第 @0 帧，共 @1 帧"),
        ("Cancel Freeze", "取消冻结"),
        (
            "Object Matte changed during freezing. Freeze again.",
            "冻结时对象遮罩已更改，请重新冻结。",
        ),
        ("Sequence renderer stopped.", "序列渲染已停止。"),
        (
            "The sequence renderer is warming up.",
            "序列渲染器正在预热。",
        ),
        (
            "The layer was removed during generation.",
            "生成期间图层已被删除。",
        ),
        (
            "There are no frames to generate in this range.",
            "这个范围内没有可以生成的帧。",
        ),
        (
            BOUNDS_CHANGED,
            "图层的大小或位置在这段时间内有变化，无法生成序列。",
        ),
        (EMPTY_FRAME, "图层在这段时间内有空白的帧，无法生成序列。"),
        (GPU_LOST, "GPU 停止响应"),
        (
            NOT_READY,
            "图层的某一部分一直没有准备好渲染，无法生成序列。",
        ),
    ]);
}
/// The frames of a generated sequence share one size and origin.
const BOUNDS_CHANGED: &str =
    "The layer's size or position changes within this range, so no sequence can be generated.";
/// A frame in the range where the layer draws nothing.
const EMPTY_FRAME: &str =
    "The layer is empty on a frame within this range, so no sequence can be generated.";
/// The device was lost (Windows resets one whose work takes too long).
const GPU_LOST: &str = "The GPU stopped responding";
/// Something the frame needs stays "warming up" (it never got ready).
const NOT_READY: &str =
    "A part of the layer never got ready to render, so no sequence can be generated.";
/// How long a frame may stay incomplete before the generation gives up.
const READY_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(60);

/// `error` as the user sees it: a lost device says so and names the adapter
/// (a failed buffer mapping is then only its consequence).
fn gpu_failure(gpu: Option<&GpuContext>, error: String) -> String {
    match gpu.and_then(|g| Some((g, g.lost_info()?))) {
        Some((gpu, info)) => {
            let reason = gpu
                .removed_reason()
                .map(|r| format!(", {r}"))
                .unwrap_or_default();
            format!("{} ({}): {info}{reason}", tr(GPU_LOST), gpu.summary())
        }
        None => error,
    }
}
#[derive(Clone)]
pub(super) enum Mode {
    Freeze(PrimPath),
    Fill(PrimPath, bae_vision::FillSettings),
    /// Create Reference Frame: one whole filled frame, added as a still.
    Reference(PrimPath, bae_vision::FillSettings),
}

struct Sequence {
    dir: TempDir,
    file: ImportFile,
    origin: [f64; 2],
}
enum Update {
    Frame(u64),
    End(Result<Sequence, String>),
}
struct Job {
    updates: mpsc::Receiver<Update>,
    stop: Arc<AtomicBool>,
    mode: Mode,
    done: u64,
    frames: u64,
    start: Time,
    duration: Time,
    freeze_inputs: Option<FreezeInputs>,
}

/// What the panel that started a job shows.
pub(super) enum Status {
    Running { done: u64, frames: u64 },
    Failed(String),
}

/// The running freeze and fill jobs, by the effect or layer they are for.
/// Every frame (a [`bae_ui::DialogHost`]) they are moved on and finished, so
/// a fill layer is added also while its panel is hidden or closed; reopening
/// the panel shows the progress again.
#[derive(Clone, Default)]
pub(super) struct Jobs(Arc<Mutex<JobsInner>>);

#[derive(Default)]
struct JobsInner {
    running: Vec<Job>,
    failed: Vec<(PrimPath, String)>,
    /// The last failure, kept (tests read it).
    last_failure: Option<String>,
}

/// Why the last freeze or fill failed, if one did (a failure is also shown
/// in an alert and in its panel).
pub fn last_failure(resources: &bae_app::Resources) -> Option<String> {
    let jobs = resources.get::<Jobs>()?;
    let jobs = jobs.0.lock().unwrap();
    jobs.last_failure.clone()
}

impl Jobs {
    pub(super) fn freezing(&self, effect: &PrimPath) -> bool {
        self.0
            .lock()
            .unwrap()
            .running
            .iter()
            .any(|job| matches!(&job.mode,Mode::Freeze(fx) if fx == effect))
    }

    /// The job for `target` (the Object Matte effect, the layer to fill); a
    /// failure is reported once.
    pub(super) fn status(&self, target: &PrimPath) -> Option<Status> {
        let mut jobs = self.0.lock().unwrap();
        if let Some(job) = jobs.running.iter().find(|j| j.target() == target) {
            return Some(Status::Running {
                done: job.done,
                frames: job.frames,
            });
        }
        let at = jobs.failed.iter().position(|(t, _)| t == target)?;
        Some(Status::Failed(jobs.failed.remove(at).1))
    }

    /// Stops the job for `target` (its partial output is removed).
    pub(super) fn cancel(&self, target: &PrimPath) {
        let mut jobs = self.0.lock().unwrap();
        jobs.running.retain(|j| j.target() != target);
    }

    /// Queue a completed but not yet imported matte for cancellation tests.
    #[cfg(test)]
    pub(super) fn queued_freeze(
        &self,
        effect: PrimPath,
        stage: &bae_model::Stage,
        dir: TempDir,
    ) -> Arc<AtomicBool> {
        let (sender, updates) = mpsc::channel();
        let stop = Arc::new(AtomicBool::new(false));
        let file = serde_json::from_value(serde_json::json!({"path":dir.path().join("frame.png")}))
            .unwrap();
        sender
            .send(Update::End(Ok(Sequence {
                dir,
                file,
                origin: [0.; 2],
            })))
            .unwrap();
        self.add(Job {
            updates,
            stop: stop.clone(),
            freeze_inputs: Some(FreezeInputs::capture(stage, &effect).unwrap()),
            mode: Mode::Freeze(effect),
            done: 1,
            frames: 1,
            start: Time::ZERO,
            duration: Time::from_seconds(1.),
        });
        stop
    }

    fn add(&self, job: Job) {
        let mut jobs = self.0.lock().unwrap();
        let target = job.target().clone();
        jobs.running.retain(|j| j.target() != &target);
        jobs.failed.retain(|(t, _)| t != &target);
        jobs.running.push(job);
    }
}

impl bae_ui::DialogHost for Jobs {
    fn is_open(&self, _: &bae_app::Resources) -> bool {
        self.0
            .lock()
            .unwrap()
            .running
            .iter()
            .any(|j| matches!(j.mode, Mode::Freeze(_)))
    }

    fn ui(&self, ctx: &egui::Context, cx: &mut PanelContext<'_>) {
        // Keep Stop accessible even when the tool changes or the panel closes.
        // Drop the receiver before polling: a queued End cannot publish after
        // the user cancels on the last frame.
        let freeze = {
            let jobs = self.0.lock().unwrap();
            jobs.running
                .iter()
                .find(|j| matches!(j.mode, Mode::Freeze(_)))
                .map(|j| (j.target().clone(), j.done, j.frames))
        };
        if let Some((effect, done, frames)) = freeze {
            let dialog = egui::Modal::new(egui::Id::new("roto.freeze")).show(ctx, |ui| {
                ui.set_min_width(300.);
                ui.heading(tr("Object Matte"));
                ui.label(
                    tr("Freezing @0 of @1")
                        .replace("@0", &done.to_string())
                        .replace("@1", &frames.to_string()),
                );
                ui.add(egui::ProgressBar::new(done as f32 / frames as f32).show_percentage());
                ui.button(tr("Cancel Freeze")).clicked()
            });
            if dialog.inner || ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
                self.cancel(&effect);
                ctx.request_repaint();
            }
        }
        let mut jobs = self.0.lock().unwrap();
        let mut i = 0;
        while i < jobs.running.len() {
            match jobs.running[i].poll(cx) {
                None => i += 1,
                Some(result) => {
                    let job = jobs.running.remove(i);
                    if let Err(e) = result {
                        tracing::warn!(error = %e, "sequence generation failed");
                        // AE: an error alert, also when the panel is hidden.
                        let title = match job.mode {
                            Mode::Freeze(_) => tr("Object Matte"),
                            Mode::Fill(..) | Mode::Reference(..) => tr("Content-Aware Fill"),
                        };
                        crate::dialogs::alert(cx, title, e.clone());
                        jobs.last_failure = Some(e.clone());
                        jobs.failed.push((job.target().clone(), e));
                    }
                }
            }
        }
    }
}
impl Drop for Job {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
    }
}
impl Job {
    /// The Object Matte effect to freeze, the layer to fill.
    fn target(&self) -> &PrimPath {
        match &self.mode {
            Mode::Freeze(effect) => effect,
            Mode::Fill(layer, _) | Mode::Reference(layer, _) => layer,
        }
    }

    /// Moves the job on; at its end, adds the result to the project. Edits
    /// made during a fill keep it unless its layer is gone. For freezes,
    /// concurrent edits matter only if they changed the rendered inputs.
    fn poll(&mut self, cx: &mut PanelContext<'_>) -> Option<Result<(), String>> {
        loop {
            match self.updates.try_recv() {
                Ok(Update::Frame(n)) => self.done = n,
                Ok(Update::End(result)) => {
                    if result.is_ok() && !cx.stage.has_prim(self.target()) {
                        // Dropping the sequence removes its files.
                        return Some(Err(
                            tr("The layer was removed during generation.").to_owned()
                        ));
                    }
                    if result.is_ok()
                        && let Some(inputs) = &self.freeze_inputs
                        && FreezeInputs::capture(cx.stage, self.target()).as_ref() != Some(inputs)
                    {
                        return Some(Err(tr(
                            "Object Matte changed during freezing. Freeze again.",
                        )
                        .to_owned()));
                    }
                    return Some(result.map(|seq| {
                        let _directory = seq.dir.keep();
                        match &self.mode {
                            Mode::Freeze(effect) => cx.invoke_with(
                                "roto.freeze",
                                serde_json::json!({
                                    "effect": effect, "file": seq.file,
                                    "start": self.start, "duration": self.duration
                                }),
                            ),
                            Mode::Fill(layer, _) | Mode::Reference(layer, _) => cx.invoke_with(
                                if matches!(self.mode, Mode::Reference(..)) {
                                    "vision.reference_frame"
                                } else {
                                    "vision.fill_layer"
                                },
                                serde_json::json!({
                                    "layer": layer, "file": seq.file, "origin": seq.origin,
                                    "start": self.start, "duration": self.duration
                                }),
                            ),
                        }
                    }));
                }
                Err(mpsc::TryRecvError::Empty) => return None,
                Err(mpsc::TryRecvError::Disconnected) => {
                    return Some(Err(tr("Sequence renderer stopped.").to_owned()));
                }
            }
        }
    }
}
pub(super) fn start(
    cx: &PanelContext<'_>,
    ui: &egui::Context,
    layer: PrimPath,
    mode: Mode,
    range: [Time; 2],
) -> Result<(), String> {
    let comp = query::owning_comp(cx.stage, &layer).ok_or("Missing composition")?;
    let info = query::comp_info(cx.stage, &comp).ok_or("Missing composition settings")?;
    let step = info.frame_duration().0;
    let frame_at_or_after = move |t: Time| (t.0.max(0) as u64).div_ceil(step as u64) as i64;
    let first = frame_at_or_after(range[0]);
    let end = match mode {
        // The propagation span includes its end frame, as the live effect
        // does (`p.time <= end`); a one-frame span freezes that frame.
        Mode::Freeze(_) => (range[1].0.max(0) / step + 1).min(frame_at_or_after(info.duration)),
        // A fill covers [in, out) of the layer or the work area.
        Mode::Fill(..) | Mode::Reference(..) => frame_at_or_after(range[1].min(info.duration)),
    };
    if end <= first {
        return Err(tr("There are no frames to generate in this range.").to_owned());
    }
    let frames = (end - first) as u64;
    let ready = cx
        .resources
        .get::<Arc<BakeRenderer>>()
        .and_then(|r| r.0.lock().ok()?.clone())
        .ok_or_else(|| tr("The sequence renderer is warming up.").to_owned())?;
    // 8-bit PNGs in an 8 bpc project, 16-bit PNGs in a 16 or 32 bpc one: AE
    // imports both as sRGB, as the effect reads them back. (A float EXR would
    // be taken as linear and shift the frozen matte's values.)
    let sixteen = crate::project::project_depth(cx.stage) != "8";
    let sources = cx.resources.get::<PreviewSources>().cloned();
    let effects = cx.resources.get::<PreviewEffects>().cloned();
    let project = crate::common::project_place(cx.resources);
    let folder = cx
        .resources
        .get::<bae_ui::files::ProjectFile>()
        .and_then(|p| p.get())
        .and_then(|p| p.parent().map(Path::to_owned))
        .or_else(|| {
            std::env::var_os("USERPROFILE")
                .or_else(|| std::env::var_os("HOME"))
                .map(PathBuf::from)
                .map(|p| p.join("Movies"))
        })
        .ok_or("Missing generated media directory")?
        .join("BAE Generated");
    let snapshot = cx.stage.snapshot_reader();
    let (tx, updates) = mpsc::channel();
    let job = Job {
        updates,
        stop: Arc::default(),
        mode: mode.clone(),
        done: 0,
        frames,
        start: Time(first * step),
        duration: Time((end - first) * step),
        freeze_inputs: match &mode {
            Mode::Freeze(effect) => {
                Some(FreezeInputs::capture(cx.stage, effect).ok_or("Missing Object Matte")?)
            }
            _ => None,
        },
    };
    let stop = job.stop.clone();
    let ui = ui.clone();
    // AE names fills "Fill 1", "Fill 2", ... and imports them into a "Fills"
    // project folder (zh: 填充 @0, folder 填充).
    let (name, item_folder) = match mode {
        Mode::Freeze(_) => (tr("Frozen Matte").to_owned(), None),
        Mode::Fill(..) => (
            query::next_numbered_name(cx.stage, &query::layers_folder(&comp), tr("Fill")),
            Some(tr("Fills").to_owned()),
        ),
        // AE: "Reference Frame" (zh 引用帧), not numbered.
        Mode::Reference(..) => (
            tr("Reference Frame").to_owned(),
            Some(tr("Fills").to_owned()),
        ),
    };
    std::thread::Builder::new()
        .name("vision-bake".into())
        .spawn(move || {
            bae_gpu::warm_up::lower_priority();
            let render = || -> Result<Sequence, String> {
                let stage = snapshot().map_err(|e| e.to_string())?;
                let mut renderer = ready.lock().map_err(|e| e.to_string())?;
                if let Some(sources) = sources {
                    for e in sources.0.snapshot().iter() {
                        renderer.providers_mut().register(e.item().clone());
                    }
                }
                if let Some(effects) = effects {
                    renderer.sync_effects(&effects.0);
                }
                fs::create_dir_all(&folder).map_err(|e| e.to_string())?;
                let dir = tempfile::Builder::new()
                    .prefix("sequence-")
                    .tempdir_in(folder)
                    .map_err(|e| e.to_string())?;
                let mut eval = Evaluator::new();
                let mut anim = AnimEvaluator::new(None)
                    .with_assets(bae_render::AssetFiles::open(project.as_deref()))
                    .with_purpose(RenderPurpose::Final);
                // The layer on frame `n`, or a reference frame layer on its
                // frame, framed as the layer is (origin, size).
                let mut read_source =
                    |renderer: &mut Renderer,
                     n: i64,
                     reference: Option<(&PrimPath, DVec2, [u32; 2])>|
                     -> Result<(bae_render::RenderedFrame, [f64; 2]), String> {
                        let t = Time(n * step);
                        let evaluated = eval
                            .evaluate_comp(&stage, &comp, t)
                            .map_err(|e| e.to_string())?;
                        let (one, min) = if let Some((path, min, size)) = reference {
                            let one = aligned(&evaluated, &layer, path, min, size)
                                .ok_or("Missing reference frame")?;
                            (one, min)
                        } else {
                            let src = evaluated.layer(&layer).ok_or("Missing source layer")?;
                            let freeze = match &mode {
                                Mode::Freeze(effect) => Some(
                                    src.effects
                                        .iter()
                                        .position(|e| &e.path == effect)
                                        .ok_or("Missing Object Matte")?,
                                ),
                                Mode::Fill(..) | Mode::Reference(..) => None,
                            };
                            let (mut one, min) = crate::layer_panel::alone(
                                &evaluated,
                                &layer,
                                freeze.map_or(src.effects.len(), |i| i + 1),
                            )
                            .ok_or_else(|| tr(EMPTY_FRAME).to_owned())?;
                            if let Some(i) = freeze {
                                std::sync::Arc::make_mut(&mut one.layers[0].effects[i].params)
                                    .insert(format!("{:04}", bae_vision::BAKE), Value::Bool(true));
                            }
                            one.layers[0].masks = src.masks.clone();
                            (one, min)
                        };
                        let rc = anim.convert(&stage, &one, 0).map_err(|e| e.to_string())?;
                        let mut samples = bae_render::eval::EvaluatorFrames {
                            stage: &stage,
                            evaluator: &mut anim,
                        };
                        let started = std::time::Instant::now();
                        let frame = loop {
                            if stop.load(Ordering::Acquire) {
                                return Err("Generation cancelled".into());
                            }
                            let out = renderer
                                .render_frame_with(&rc, &RenderRequest::full(), Some(&mut samples))
                                .map_err(|e| e.to_string())?;
                            if !out.incomplete {
                                break out;
                            }
                            // Never wait for ever: a lost device or a part
                            // that never gets ready ends the generation.
                            if renderer.gpu().is_lost() {
                                return Err(tr(GPU_LOST).to_owned());
                            }
                            if started.elapsed() > READY_TIMEOUT {
                                return Err(tr(NOT_READY).to_owned());
                            }
                            std::thread::sleep(std::time::Duration::from_millis(20));
                        };
                        if !frame.warnings.is_empty() {
                            return Err(frame.warnings.join("\n"));
                        }
                        Ok((frame, min.to_array()))
                    };
                let mut size = None;
                let mut readback = sixteen.then(|| ExportReadback::new(renderer.gpu().clone(), 1));
                let mut origin = None;
                let mut cached = std::collections::BTreeMap::new();
                let settings = match &mode {
                    Mode::Fill(_, s) => Some(*s),
                    Mode::Reference(_, s) => Some(bae_vision::FillSettings {
                        whole_frame: true,
                        ..*s
                    }),
                    Mode::Freeze(_) => None,
                };
                // Reference frame layers above the layer, by their frame; each
                // is drawn once, when a frame first needs it.
                let layers = query::comp_layers(&stage, &comp);
                let above = layers.iter().position(|l| l == &layer).unwrap_or(0);
                let references: Vec<(i64, PrimPath)> = layers[..above]
                    .iter()
                    .filter(|_| settings.is_some())
                    .filter(|l| {
                        stage
                            .prim(l)
                            .and_then(|p| query::static_value(&p, bae_vision::REFERENCE_FRAME))
                            .and_then(|v| v.as_bool())
                            == Some(true)
                    })
                    .map(|l| {
                        let start = query::layer_timing(&stage, l).in_point;
                        (frame_at_or_after(start), l.clone())
                    })
                    .collect();
                let mut guides = std::collections::HashMap::new();
                let mut target = settings.map(|_| {
                    bae_effects::Standalone::new(
                        renderer.gpu().clone(),
                        renderer.work_format(&RenderRequest::full()),
                    )
                });
                let timing = query::layer_timing(&stage, &layer);
                let first_visible = (timing.in_point.0.max(0) as u64).div_ceil(step as u64) as i64;
                let last_visible = (timing.out_point.min(info.duration).0 - 1).div_euclid(step);
                for n in first..end {
                    if stop.load(Ordering::Acquire) {
                        return Err("Generation cancelled".into());
                    }
                    if renderer.gpu().is_lost() {
                        return Err(tr(GPU_LOST).to_owned());
                    }
                    let temporal =
                        settings.is_some_and(|s| s.method == bae_vision::FillMethod::Object);
                    let left = if temporal {
                        (n - 1).max(first_visible).min(n)
                    } else {
                        n
                    };
                    let right = if temporal {
                        (n + 1).min(last_visible).max(n)
                    } else {
                        n
                    };
                    cached.retain(|&t, _| t >= left);
                    for t in left..=right {
                        if let std::collections::btree_map::Entry::Vacant(slot) = cached.entry(t) {
                            slot.insert(read_source(&mut renderer, t, None)?);
                        }
                    }
                    let (mut frame, min) = cached[&n].clone();
                    if origin.replace(min).is_some_and(|old| old != min) {
                        return Err(tr(BOUNDS_CHANGED).to_owned());
                    }
                    if let (Some(s), Some(target)) = (settings, target.as_mut()) {
                        let nearest =
                            (0..references.len()).min_by_key(|&i| (references[i].0 - n).abs());
                        if let Some(i) = nearest
                            && !guides.contains_key(&i)
                        {
                            let (at, path) = &references[i];
                            let framing = Some((path, DVec2::from(min), frame.image.texel_size()));
                            let guide = read_source(&mut renderer, *at, framing).ok();
                            guides.insert(i, guide.map(|(f, _)| f));
                        }
                        let reference = nearest
                            .and_then(|i| guides[&i].as_ref())
                            .map(|f| &f.image)
                            .filter(|image| image.rect == frame.image.rect);
                        let neighbor = |t| {
                            let (f, pos) = &cached[&t];
                            if *pos == min && f.image.rect == frame.image.rect {
                                &f.image
                            } else {
                                &cached[&n].0.image
                            }
                        };
                        frame.image = bae_effects::content_aware_fill(
                            target,
                            &frame.image,
                            neighbor(left),
                            neighbor(right),
                            reference,
                            s,
                        )
                        .map_err(|e| e.to_string())?;
                        target.submit();
                    }
                    // 16-bit samples are big-endian in PNG.
                    let (width, height, depth, data) = match readback.as_mut() {
                        Some(readback) => {
                            readback.submit(
                                &mut renderer,
                                &frame,
                                OutputAlpha::Straight,
                                ReadbackFormat::Rgba16Float,
                                0,
                            );
                            let read = readback
                                .wait_next()
                                .ok_or("Frame readback failed")?
                                .map_err(|e| e.to_string())?;
                            let data = half_to_png16(&read.data);
                            (read.width, read.height, png::BitDepth::Sixteen, data)
                        }
                        None => {
                            let pixels = renderer
                                .read_rgba8(&frame, OutputAlpha::Straight)
                                .map_err(|e| e.to_string())?;
                            (
                                pixels.width,
                                pixels.height,
                                png::BitDepth::Eight,
                                pixels.data,
                            )
                        }
                    };
                    if size
                        .replace([width, height])
                        .is_some_and(|s| s != [width, height])
                    {
                        return Err(tr(BOUNDS_CHANGED).to_owned());
                    }
                    let file = dir.path().join(format!("frame_{:08}.png", n - first));
                    let stream =
                        std::io::BufWriter::new(fs::File::create(file).map_err(|e| e.to_string())?);
                    let mut enc = png::Encoder::new(stream, width, height);
                    enc.set_color(png::ColorType::Rgba);
                    enc.set_depth(depth);
                    let mut writer = enc.write_header().map_err(|e| e.to_string())?;
                    writer.write_image_data(&data).map_err(|e| e.to_string())?;
                    writer.finish().map_err(|e| e.to_string())?;
                    tx.send(Update::Frame((n - first + 1) as u64))
                        .map_err(|e| e.to_string())?;
                    ui.request_repaint();
                }
                let first = dir.path().join("frame_00000000.png");
                // A reference frame is a still, as AE's.
                let options = match &mode {
                    Mode::Reference(..) => bae_media::OpenOptions::default(),
                    _ => bae_media::OpenOptions::sequence(info.frame_rate),
                };
                let media = bae_media::MediaFormats::builtin()
                    .open(&first, &options)
                    .map_err(|e| e.to_string())?;
                let file = ImportFile {
                    path: first.to_string_lossy().into_owned(),
                    name: Some(name),
                    folder: item_folder,
                    markers: Vec::new(),
                    attrs: media
                        .info()
                        .asset_attributes()
                        .into_iter()
                        .map(|(k, v)| (k.to_owned(), v))
                        .collect(),
                };
                Ok(Sequence {
                    dir,
                    file,
                    origin: origin.ok_or("Empty frame range")?,
                })
            };
            let gpu = ready.lock().ok().map(|r| r.gpu().clone());
            let result = render().map_err(|e| gpu_failure(gpu.as_deref(), e));
            let _ = tx.send(Update::End(result));
            ui.request_repaint();
        })
        .map_err(|e| e.to_string())?;
    cx.resources
        .get::<Jobs>()
        .ok_or("Missing generation jobs")?
        .add(job);
    Ok(())
}

/// `reference` drawn in `layer`'s space, framed as `layer` is drawn alone
/// (origin `min`, `size`): a reference frame follows the layer it was made from.
fn aligned(
    comp: &EvaluatedComp,
    layer: &PrimPath,
    reference: &PrimPath,
    min: DVec2,
    size: [u32; 2],
) -> Option<EvaluatedComp> {
    let to_layer = comp.layer(layer)?.world_matrix.inverse();
    let src = comp.layer(reference)?;
    let m = DMat4::from_translation((-min).extend(0.0)) * to_layer * src.world_matrix;
    if !m.is_finite() {
        return None;
    }
    let (mut one, _) = crate::layer_panel::alone(comp, reference, usize::MAX)?;
    let l = &mut one.layers[0];
    l.local_matrix = m;
    l.world_matrix = m;
    l.masks = src.masks.clone();
    [one.width, one.height] = size;
    Some(one)
}

/// Half-float RGBA samples (native endian) as 16-bit PNG samples: clamped to
/// 0–1, big-endian. A plain loop: the generic per-pixel conversion took
/// seconds per HD frame in debug builds.
fn half_to_png16(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len());
    for sample in data.as_chunks::<2>().0 {
        let value = half::f16::from_ne_bytes(*sample).to_f32();
        let v = (value.clamp(0., 1.) * 65535. + 0.5) as u16;
        out.extend_from_slice(&v.to_be_bytes());
    }
    out
}
