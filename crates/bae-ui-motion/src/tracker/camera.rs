//! Background camera analysis runs independently of the active panel.
use super::{
    gpu::TrackingGpu,
    watch::Watch,
    worker::{FrameInput, pictures},
};
use crate::gpu_preview::{PreviewEffects, PreviewSources};
use bae_anim::camera_points::{LINK, Recorded, recorded as recorded_points};
use bae_app::{AppBuilder, Resources};
use bae_gpu::GpuContext;
use bae_model::{PrimPath, Time, Value};
use bae_motion::{
    camera_track::{self, Settings},
    query,
};
use bae_ui::{PanelContext, tr};
use std::{
    collections::BTreeMap,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU32, Ordering},
        mpsc,
    },
    time::{Duration, Instant},
};

#[derive(Default)]
struct Analysis {
    jobs: BTreeMap<PrimPath, Job>,
    finished: BTreeMap<PrimPath, (Settings, String)>,
    /// Solve again once the stage moved past this revision (points were deleted).
    resolve: BTreeMap<PrimPath, u64>,
    /// Waiting for the shaders to compile.
    waiting: std::collections::BTreeSet<PrimPath>,
    covers: BTreeMap<PrimPath, Covered>,
}
/// What an effect has of its last analysis, looked up once per `revision`.
struct Covered {
    revision: u64,
    recorded: Option<Arc<Recorded>>,
    /// How many frames, the first of them when in the layer.
    frames: Option<(usize, Time)>,
}
impl Covered {
    fn new(stage: &bae_model::Stage, effect: &PrimPath) -> Self {
        use bae_model::effect::{camera_tracks::DISPLAY_POINTS, param_attr};
        let recorded = stage.prim(effect).and_then(|p| recorded_points(&p));
        let frames = match &recorded {
            Some(r) => Some((r.link().frames(), r.link().first_shown())),
            // An analysis of an older version.
            None => query::attr_spec(stage, effect, &param_attr(DISPLAY_POINTS)).and_then(|a| {
                let (first, _) = a.keyframes.first_key_value()?;
                Some((a.keyframes.len(), *first))
            }),
        };
        Self {
            revision: stage.revision(),
            recorded,
            frames,
        }
    }
    /// The cameras are there, the points they were found with are not.
    fn lost(&self) -> bool {
        self.recorded
            .as_ref()
            .map_or(self.frames.is_none(), |r| r.damaged())
    }
}
const LOST: &str = "Track points cannot be read; click Analyze.";
/// The message of an analysis the user stopped.
const STOPPED: &str = "Tracking stopped";
const SOLVED: &str = "Camera solved";
type Shared = Arc<Mutex<Analysis>>;
struct Job {
    settings: Settings,
    stop: Arc<AtomicBool>,
    progress: Arc<Progress>,
    started: Instant,
    result: mpsc::Receiver<Result<serde_json::Value, String>>,
    watch: Watch,
}
/// How many of the frames are measured; none are left when it solves.
#[derive(Default)]
struct Progress {
    done: AtomicU32,
    frames: AtomicU32,
    /// Solves again from what an earlier analysis measured.
    again: AtomicBool,
}
impl Progress {
    fn read(&self) -> (u32, u32) {
        let done = self.done.load(Ordering::Relaxed);
        (done, self.frames.load(Ordering::Relaxed))
    }
    fn measuring(&self) -> bool {
        let (done, frames) = self.read();
        !self.again.load(Ordering::Relaxed) && (frames == 0 || done < frames)
    }
    fn label(&self) -> &'static str {
        if self.again.load(Ordering::Relaxed) {
            "Solving camera"
        } else if self.measuring() {
            "Analyzing in background (step 1 of 2)"
        } else {
            "Solving camera (step 2 of 2)"
        }
    }
}
impl Drop for Job {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}
pub(super) fn register(app: &mut AppBuilder) {
    app.insert_resource(Shared::default());
    bae_ui::i18n::register(crate::viewer::TRACKER_ZH);
    let _ = app.register_arc::<dyn bae_ui::DialogHost>("camera-tracker", Arc::new(Host));
    bae_ui::i18n::register(&[
        (
            "Analyzing in background (step 1 of 2)",
            "在后台分析（第 1 步，共 2 步）",
        ),
        (
            "Solving camera (step 2 of 2)",
            "解析摄像机（第 2 步，共 2 步）",
        ),
        ("Solving camera", "解析摄像机"),
        ("@0% (frame @1 of @2)", "@0%（第 @1 帧，共 @2 帧）"),
        ("Time Remaining: @0 minutes", "剩余时间: @0 分钟"),
        ("Time Remaining: @0 seconds", "剩余时间: @0 秒"),
        ("@0 frames @ @1", "@0 帧 @ @1"),
        ("Click Analyze to begin.", "单击“分析”开始。"),
        (
            "New frames need analysis; click Analyze.",
            "新帧需要分析；单击“分析”。",
        ),
        ("Analyze", "分析"),
        ("Initializing...", "正在初始化..."),
        ("Create Camera", "创建摄像机"),
        ("Method Used", "采用的方法"),
        ("Typical", "典型"),
        ("Mostly Flat Scene", "最平场景"),
        ("Tripod Pan", "三脚架全景"),
        (camera_track::SHORT, "帧数不足。请将图层延长到至少两帧。"),
        (
            camera_track::FEATURES,
            "可辨认的特征点太少或过于集中。请启用“详细分析”，或选用纹理更丰富的画面。",
        ),
        (
            camera_track::LINKS,
            "连续跟踪点丢失。请在镜头切换处分割图层，快速运动的片段可尝试“详细分析”。",
        ),
        (
            camera_track::DEPTH,
            "视差不足。纯旋转镜头请尝试“三脚架摇摄”，平面镜头请尝试“大致平坦的场景”。",
        ),
        (
            camera_track::UNSTABLE,
            "无法确定一致的摄像机运动。请遮住移动物体，或分割镜头后重新分析。",
        ),
        (camera_track::OFF, "跟踪点平均差 @0 像素"),
        (
            camera_track::LOST,
            "到第 @0 帧，@2 个跟踪点里只有 @1 个对得上",
        ),
        (camera_track::NO_PARALLAX, "视差不足"),
        (camera_track::NO_START, "分布够广的跟踪点太少"),
        (camera_track::NO_LINKS, "跟踪点中断"),
        (camera_track::NO_CAMERA, "解出的视角比摄像机能有的还宽"),
        ("Analysis interrupted", "分析意外中断，请重新分析。"),
        (LOST, "跟踪点无法读取，请点“分析”。"),
        (
            "Analysis stopped because the project changed",
            "工程已更改，分析已停止。请重新分析。",
        ),
        (camera_track::ANGLE, "请填写水平视角"),
        (camera_track::WIDE, "水平视角最大 @0°"),
        (
            "Track points changed size during analysis",
            "分析期间素材尺寸发生变化",
        ),
        ("Tracked layer has zero scale", "跟踪图层的缩放为零"),
        ("Average Error", "平均误差"),
        // Also the point tracker's message when it is stopped.
        ("Tracking stopped", "跟踪已停止"),
    ]);
}
fn start(
    cx: &PanelContext<'_>,
    ui: &egui::Context,
    effect: &PrimPath,
    settings: Settings,
) -> Result<Option<Job>, String> {
    let Some(ready) = cx
        .resources
        .get::<Arc<GpuContext>>()
        .and_then(|g| cx.resources.get::<Arc<TrackingGpu>>()?.ready(g))
    else {
        return Ok(None);
    };
    let comp = query::owning_comp(cx.stage, effect).ok_or("Missing composition")?;
    let info = query::comp_info(cx.stage, &comp).ok_or("Missing composition")?;
    // Known to fail before the frames are analyzed.
    settings.zoom(info.width)?;
    let source = query::owning_layer(cx.stage, effect).ok_or("Missing motion source")?;
    let effect_path = effect.clone();
    let read = cx.stage.snapshot_reader();
    let sources = cx.resources.get::<PreviewSources>().cloned();
    let effects = cx.resources.get::<PreviewEffects>().cloned();
    let project = crate::common::project_place(cx.resources);
    let (send, result) = mpsc::channel();
    let stop = Arc::new(AtomicBool::new(false));
    let progress = Arc::new(Progress::default());
    let job = Job {
        settings,
        stop: stop.clone(),
        progress: progress.clone(),
        started: Instant::now(),
        result,
        watch: Watch::new(cx.stage, &comp, &source),
    };
    let ui = ui.clone();
    std::thread::Builder::new()
        .name("camera-tracker".into())
        .spawn(move || {
            bae_gpu::warm_up::lower_priority();
            let run = || {
                let stage = read().map_err(|e| e.to_string())?;
                let prepare = |solution: camera_track::Solution| {
                    if stop.load(Ordering::Relaxed) {
                        return Err("Tracking stopped".into());
                    }
                    let record = camera_track::Recording::prepare(&stage, &effect_path, &solution)
                        .map_err(|e| e.to_string())?;
                    serde_json::to_value(record).map_err(|e| e.to_string())
                };
                // Without the points it was found with it is measured again.
                if let Ok(prior) = camera_track::attach::solution(&stage, &effect_path)
                    && (prior.kept.is_some() || prior.frames.iter().any(|f| !f.samples.is_empty()))
                    && prior.settings.detailed == settings.detailed
                    && (prior.settings != settings
                        || stage
                            .prim(&effect_path)
                            .and_then(|p| query::static_value(&p, "tracker:needs_solve"))
                            == Some(Value::Bool(true)))
                {
                    progress.again.store(true, Ordering::Relaxed);
                    ui.request_repaint();
                    let kept = prior.kept;
                    let frames = prior
                        .frames
                        .into_iter()
                        .map(|f| camera_track::Measurements {
                            time: f.time,
                            samples: f.samples,
                            layer_from_comp: f.layer_from_comp,
                        })
                        .collect();
                    let mut solved = camera_track::solve(prior.size, frames, settings, || {
                        stop.load(Ordering::Relaxed)
                    })?;
                    solved.kept = kept;
                    return prepare(solved);
                }
                let (size, frames) = measure(
                    &ready,
                    &stage,
                    &source,
                    settings.detailed,
                    Inputs {
                        sources,
                        effects,
                        project,
                    },
                    &stop,
                    &progress,
                )?;
                ui.request_repaint();
                camera_track::solve(size, frames, settings, || stop.load(Ordering::Relaxed))
                    .and_then(prepare)
            };
            let _ = send.send(run());
            ui.request_repaint();
        })
        .map_err(|e| e.to_string())?;
    Ok(Some(job))
}
/// What the analysis renders with besides the project.
struct Inputs {
    sources: Option<PreviewSources>,
    effects: Option<PreviewEffects>,
    project: Option<std::path::PathBuf>,
}
/// Step 1: where the features of `source` are in every frame, in pixels from
/// the middle of its composition, whose size is returned too.
fn measure(
    ready: &super::gpu::Ready,
    stage: &bae_model::Stage,
    source: &PrimPath,
    detailed: bool,
    inputs: Inputs,
    stop: &AtomicBool,
    progress: &Progress,
) -> Result<([u32; 2], Vec<camera_track::Measurements>), String> {
    use bae_anim::glam::DVec2;
    let comp = query::owning_comp(stage, source).ok_or("Missing composition")?;
    let info = query::comp_info(stage, &comp).ok_or("Missing composition")?;
    let duration = info.frame_duration().0.max(1);
    let times = frame_times(stage, source, &info);
    let count = times.clone().count() as u32;
    progress.frames.store(count, Ordering::Relaxed);
    let mut slot = ready.renderer();
    let renderer = &mut *slot;
    if let Some(src) = inputs.sources {
        for entry in src.0.snapshot().iter() {
            renderer.providers_mut().register(entry.item().clone());
        }
    }
    if let Some(fx) = inputs.effects {
        renderer.sync_effects(&fx.0);
    }
    let mut picture = pictures(
        renderer,
        FrameInput {
            stage,
            comp: &comp,
            source,
            duration,
            fields: false,
            // Matched at half that size anyway.
            most: super::features::FINE,
            project: inputs.project.as_deref(),
            stop,
        },
    );
    let comp_center = DVec2::new(info.width as f64, info.height as f64) * 0.5;
    let mut frames: Vec<camera_track::Measurements> = Vec::new();
    // Frames whose measurements are on their way: time, layer to comp, where
    // the middle of the picture is on the layer, and its pixels' size there.
    let mut pending = std::collections::VecDeque::new();
    let mut place = |measured: Option<Vec<camera_track::Sample>>,
                     pending: &mut std::collections::VecDeque<_>| {
        let Some(mut samples) = measured else {
            return false;
        };
        let (time, placement, center, scale): (Time, bae_anim::glam::DAffine2, DVec2, f64) =
            pending.pop_front().expect("a frame per measurement");
        for sample in &mut samples {
            sample.pixel = (placement.transform_point2(sample.xy() * scale + center) - comp_center)
                .as_vec2()
                .to_array();
        }
        frames.push(camera_track::Measurements {
            time,
            samples,
            layer_from_comp: placement.inverse().to_cols_array(),
        });
        progress.done.store(frames.len() as u32, Ordering::Relaxed);
        true
    };
    let mut shot: Option<super::features::Shot<'_>> = None;
    for t in times {
        if stop.load(Ordering::Relaxed) {
            return Err("Tracking stopped".into());
        }
        let image = picture(Time(t))?;
        let texture = image.texture();
        let size = [texture.width(), texture.height()];
        if image.placement.matrix2.determinant().abs() < 1e-10 {
            return Err("Tracked layer has zero scale".into());
        }
        let shot = shot.get_or_insert_with(|| ready.features.start(&ready.gpu, size, detailed));
        if shot.size != size {
            return Err("Track points changed size during analysis".into());
        }
        let middle = DVec2::new(size[0] as f64, size[1] as f64) * 0.5 * image.size;
        pending.push_back((Time(t), image.placement, middle + image.origin, image.size));
        let measured = shot.push(texture)?;
        place(measured, &mut pending);
    }
    if let Some(shot) = &mut shot {
        while place(shot.next()?, &mut pending) {}
    }
    Ok(([info.width, info.height], frames))
}
/// The comp frames `layer` shows in.
fn frame_times(
    stage: &bae_model::Stage,
    layer: &PrimPath,
    info: &query::CompInfo,
) -> std::iter::StepBy<std::ops::Range<i64>> {
    let duration = info.frame_duration().0.max(1);
    let timing = query::layer_timing(stage, layer);
    let lo = timing.in_point.min(timing.out_point).0.max(0);
    let hi = timing.in_point.max(timing.out_point).min(info.duration).0;
    ((lo + duration - 1) / duration * duration..hi).step_by(duration as usize)
}
/// Solves `effect` again once the stage moved past `revision` (its points were
/// just deleted; the delete applies after this frame).
pub(crate) fn request_solve(r: &Resources, effect: &PrimPath, revision: u64) {
    shared(r)
        .lock()
        .unwrap()
        .resolve
        .insert(effect.clone(), revision);
}
pub(super) fn project_opened(r: &Resources) {
    if let Some(shared) = r.get::<Shared>() {
        *shared.lock().unwrap() = Analysis::default();
    }
}
fn shared(r: &Resources) -> Shared {
    r.get::<Shared>().expect("camera tracker state").clone()
}
fn recorded(stage: &bae_model::Stage, effect: &PrimPath) -> Option<Settings> {
    stage
        .prim(effect)?
        .value(camera_track::RECORDED_SETTINGS)
        .and_then(Value::as_str)
        .and_then(|v| serde_json::from_str(v).ok())
}
/// Starts the analysis of `effect` when it is due: on a new tracker, and
/// after a setting changed.
pub(crate) fn update(ui: &egui::Ui, cx: &PanelContext<'_>, effect: &PrimPath) {
    let shared = shared(cx.resources);
    let mut state = shared.lock().unwrap();
    if state.jobs.contains_key(effect) {
        return;
    }
    let settings = Settings::read(cx.stage, effect);
    let stored = query::attr_spec(cx.stage, effect, camera_track::SOLUTION).is_some();
    let prior = recorded(cx.stage, effect);
    // Settings that match the stored solution (an undo back to it) or the last
    // attempt are not analyzed again.
    let tried = state.finished.get(effect).map(|(s, _)| *s);
    let restart =
        (prior.is_some() || tried.is_some()) && prior != Some(settings) && tried != Some(settings);
    if restart || (!stored && tried.is_none()) {
        analyze(ui.ctx(), cx, effect, &mut state);
    }
}
fn analyze(ui: &egui::Context, cx: &PanelContext<'_>, effect: &PrimPath, state: &mut Analysis) {
    if query::locked_layer_of(cx.stage, effect).is_some() {
        return;
    }
    let settings = Settings::read(cx.stage, effect);
    match start(cx, ui, effect, settings) {
        Ok(Some(job)) => {
            state.jobs.insert(effect.clone(), job);
        }
        // The shaders are still compiling.
        Ok(None) => {
            state.waiting.insert(effect.clone());
            ui.request_repaint_after(Duration::from_millis(100));
        }
        Err(e) => {
            state.finished.insert(effect.clone(), (settings, e));
        }
    }
}
/// A row of the Effect Controls the tracker fills in: the text in the name
/// column, and a button with whether it can be pressed.
pub(crate) struct Row {
    pub text: String,
    pub button: Option<(&'static str, bool)>,
}
/// The parameters shown as [`Row`]s.
pub(crate) const ANALYZE: u32 = 1;
pub(crate) const CANCEL: u32 = 11;
pub(crate) const CREATE_CAMERA: u32 = 400;
pub(crate) const RESULT: u32 = 313;

pub(crate) fn rows(cx: &PanelContext<'_>, effect: &PrimPath, param: u32) -> Vec<Row> {
    let shared = shared(cx.resources);
    let mut state = shared.lock().unwrap();
    let state = &mut *state;
    let job = state.jobs.get(effect);
    let settings = Settings::read(cx.stage, effect);
    let prim = cx.stage.prim(effect);
    let value = |attr| prim.as_ref().and_then(|p| query::static_value(p, attr));
    let solved = job.is_none()
        && recorded(cx.stage, effect) == Some(settings)
        && value("tracker:needs_solve") != Some(Value::Bool(true));
    let row = |text: String, button| vec![Row { text, button }];
    match param {
        ANALYZE => {
            let text = match job {
                Some(job) if job.progress.measuring() => {
                    let (done, frames) = job.progress.read();
                    tr("@0% (frame @1 of @2)")
                        .replace("@0", &(done * 100 / frames.max(1)).to_string())
                        .replace("@1", &done.to_string())
                        .replace("@2", &frames.to_string())
                }
                Some(job) => tr(job.progress.label()).to_owned(),
                None => {
                    let revision = cx.stage.revision();
                    let known = state.covers.get(effect);
                    if known.is_none_or(|c| c.revision != revision) {
                        let covered = Covered::new(cx.stage, effect);
                        state.covers.insert(effect.clone(), covered);
                    }
                    let covered = &state.covers[effect];
                    let failed = state.finished.get(effect);
                    let failed = failed.filter(|(s, m)| *s == settings && m != SOLVED);
                    match (failed, analyzed(cx.stage, effect, covered)) {
                        (Some((_, message)), _) => {
                            let width = query::owning_comp(cx.stage, effect)
                                .and_then(|c| query::comp_info(cx.stage, &c))
                                .map_or(0, |c| c.width);
                            let widest = camera_track::widest_angle(width);
                            told(message).remove(0).replace("@0", &widest.to_string())
                        }
                        _ if solved && covered.lost() => tr(LOST).to_owned(),
                        (None, Some((text, current))) if solved => {
                            let again = tr("New frames need analysis; click Analyze.");
                            let text = if current { text } else { again.to_owned() };
                            return row(text, Some(("Analyze", !current)));
                        }
                        _ => tr("Click Analyze to begin.").to_owned(),
                    }
                }
            };
            row(text, Some(("Analyze", job.is_none())))
        }
        CANCEL => {
            let text = job.and_then(|job| {
                let (done, frames) = job.progress.read();
                let spent = job.started.elapsed().as_secs_f64();
                (job.progress.measuring() && done > 0 && spent > 1.).then(|| {
                    let left = spent / f64::from(done) * f64::from(frames - done);
                    let (text, left) = if left >= 60. {
                        ("Time Remaining: @0 minutes", left / 60.)
                    } else {
                        ("Time Remaining: @0 seconds", left)
                    };
                    tr(text).replace("@0", &left.ceil().to_string())
                })
            });
            let waiting = state.waiting.contains(effect);
            let caption = if waiting { "Initializing..." } else { "Cancel" };
            row(text.unwrap_or_default(), Some((caption, job.is_some())))
        }
        CREATE_CAMERA => {
            let camera = value(camera_track::attach::CAMERA);
            let camera = camera.as_ref().and_then(Value::as_prim_ref);
            let exists = camera.is_some_and(|c| !c.is_root() && cx.stage.has_prim(c));
            let ready = solved && !exists;
            row(String::new(), Some(("Create Camera", ready)))
        }
        _ => {
            let shown = |name: &str, value: Option<String>| Row {
                text: format!("{}: {}", tr(name), value.as_deref().unwrap_or("-")),
                button: None,
            };
            let method = value(camera_track::METHOD).filter(|_| solved);
            let method = method
                .as_ref()
                .and_then(Value::as_str)
                .map(|m| tr(m).to_owned());
            let error = value(camera_track::ERROR).filter(|_| solved);
            let error = error
                .and_then(|v| v.as_f64())
                .map(|e| format!("{e:.2} {}", tr("pixels")));
            vec![shown("Method Used", method), shown("Average Error", error)]
        }
    }
}
/// The lines of a failed solve's message: what is the matter, and then each method that was
/// tried and why it gave nothing.
fn told(message: &str) -> Vec<String> {
    let line = |line: &str| {
        let mut parts = line.split('\t');
        let first = tr(parts.next().unwrap_or_default());
        let Some(reason) = parts.next() else {
            return first.to_owned();
        };
        let mut reason = tr(reason).to_owned();
        for (i, number) in parts.enumerate() {
            reason = reason.replace(&format!("@{i}"), number);
        }
        format!("{first}: {reason}")
    };
    message.split('\n').map(line).collect()
}
/// What the last analysis covers ("120 frames @ 0:00:00:00"), and whether
/// that is still all of the layer.
fn analyzed(
    stage: &bae_model::Stage,
    effect: &PrimPath,
    covered: &Covered,
) -> Option<(String, bool)> {
    let (count, first) = covered.frames?;
    let info = query::comp_info(stage, &query::owning_comp(stage, effect)?)?;
    let first = query::to_comp_time(stage, effect, first);
    let layer = query::owning_layer(stage, effect)?;
    let mut now = frame_times(stage, &layer, &info);
    let current = now.clone().count() == count && now.next() == Some(first.0);
    let text = tr("@0 frames @ @1")
        .replace("@0", &count.to_string())
        .replace("@1", &crate::common::timecode(&info, first));
    Some((text, current))
}
/// A press of a [`Row`]'s button.
pub(crate) fn press(
    ui: &egui::Context,
    cx: &mut PanelContext<'_>,
    effect: &PrimPath,
    param: u32,
    now: Time,
) {
    let shared = shared(cx.resources);
    let mut state = shared.lock().unwrap();
    match param {
        ANALYZE => analyze(ui, cx, effect, &mut state),
        CANCEL => {
            if let Some(job) = state.jobs.get(effect) {
                job.stop.store(true, Ordering::Relaxed);
            }
        }
        _ => cx.invoke_with(
            "camera_tracker.attach",
            serde_json::json!({"effect": effect, "time": now, "points": [], "action": "camera"}),
        ),
    }
}
struct Host;
impl bae_ui::DialogHost for Host {
    fn is_open(&self, _: &Resources) -> bool {
        false
    }
    fn ui(&self, ctx: &egui::Context, cx: &mut PanelContext<'_>) {
        let shared = shared(cx.resources);
        let mut state = shared.lock().unwrap();
        let revision = cx.stage.revision();
        state.finished.retain(|p, _| cx.stage.has_prim(p));
        state.covers.retain(|p, _| cx.stage.has_prim(p));
        let due: Vec<_> = state
            .resolve
            .iter()
            .filter(|(p, r)| **r != revision && !state.jobs.contains_key(*p))
            .map(|(p, _)| p.clone())
            .collect();
        for effect in due {
            if !cx.stage.has_prim(&effect) || query::locked_layer_of(cx.stage, &effect).is_some() {
                state.resolve.remove(&effect);
                continue;
            }
            let settings = Settings::read(cx.stage, &effect);
            match start(cx, ctx, &effect, settings) {
                Ok(Some(job)) => {
                    state.resolve.remove(&effect);
                    state.jobs.insert(effect, job);
                }
                // Warming up: tried again next frame.
                Ok(None) => ctx.request_repaint_after(Duration::from_millis(100)),
                Err(e) => {
                    state.resolve.remove(&effect);
                    state.finished.insert(effect, (settings, e));
                }
            }
        }
        for effect in std::mem::take(&mut state.waiting) {
            if cx.stage.has_prim(&effect) && !state.jobs.contains_key(&effect) {
                analyze(ctx, cx, &effect, &mut state);
            }
        }
        let mut completed = Vec::new();
        state.jobs.retain(|p, j| {
            if !cx.stage.has_prim(p) {
                return false;
            }
            let edited = j.watch.edited(cx.stage, |change| {
                let path = change.path();
                // The points it solves changed (an undo or redo of a delete).
                if let bae_model::Change::AttrChanged { attr, .. } = change
                    && path == p
                    && [camera_track::SOLUTION, LINK, "tracker:needs_solve"]
                        .contains(&attr.as_str())
                {
                    return Some(true);
                }
                let own = p.is_prefix_of(path);
                own.then(|| Settings::read(cx.stage, p) != j.settings)
            });
            if edited {
                completed.push((
                    p.clone(),
                    j.settings,
                    Err("Analysis stopped because the project changed".into()),
                ));
                return false;
            }
            // On a locked layer the result waits until it can be kept.
            let stopped = j.stop.load(Ordering::Relaxed);
            if !stopped && query::locked_layer_of(cx.stage, p).is_some() {
                return true;
            }
            let result = match j.result.try_recv() {
                Ok(r) => r,
                Err(mpsc::TryRecvError::Empty) => return true,
                Err(_) => Err("Analysis interrupted".into()),
            };
            let result = if stopped { Err(STOPPED.into()) } else { result };
            completed.push((p.clone(), j.settings, result));
            false
        });
        for (p, settings, result) in completed {
            let message = match result {
                Ok(solution) => {
                    cx.invoke_with("camera_tracker.record", solution);
                    SOLVED.into()
                }
                Err(e) => e,
            };
            state.finished.insert(p, (settings, message));
        }
        if !state.jobs.is_empty() {
            ctx.request_repaint_after(Duration::from_millis(80));
        }
    }
}
/// The band over the picture: what the analysis does, or in red why it gave no camera,
/// until something of it changes (AE; Hide Warning Banner hides both).
pub(crate) fn banner(ui: &egui::Ui, cx: &PanelContext<'_>, area: egui::Rect) {
    let Some(shared) = cx.resources.get::<Shared>() else {
        return;
    };
    let s = shared.lock().unwrap();
    let comp = crate::common::session(cx.resources)
        .lock()
        .active_comp
        .clone();
    let here = |p: &PrimPath| cx.stage.has_prim(p) && query::owning_comp(cx.stage, p) == comp;
    let running = s.jobs.iter().find(|(p, _)| here(p));
    let failed = || {
        s.finished.iter().find(|(p, (settings, message))| {
            ![SOLVED, STOPPED].contains(&message.as_str())
                && here(p)
                && *settings == Settings::read(cx.stage, p)
        })
    };
    let (effect, lines, fill) = match running {
        Some((p, job)) => {
            let blue = egui::Color32::from_rgb(37, 74, 129);
            (p, vec![tr(job.progress.label()).to_owned()], blue)
        }
        None => match failed() {
            Some((p, (_, message))) => (p, told(message), egui::Color32::from_rgb(150, 28, 28)),
            None => return,
        },
    };
    let hide = cx.stage.prim(effect);
    let hide = hide.and_then(|v| query::static_value(&v, &bae_model::effect::param_attr(26)));
    if hide == Some(Value::Bool(true)) {
        return;
    }
    let painter = ui.painter_at(area);
    let mut top = area.top() + 4.;
    let height = 8. + 18. * lines.len() as f32 - 2.;
    let band = egui::Rect::from_min_size(area.min, egui::vec2(area.width(), height));
    painter.rect_filled(band, 0., fill);
    for (i, line) in lines.into_iter().enumerate() {
        painter.text(
            egui::pos2(area.center().x, top),
            egui::Align2::CENTER_TOP,
            line,
            egui::FontId::proportional(if i == 0 { 14. } else { 12. }),
            egui::Color32::WHITE,
        );
        top += 18.;
    }
}

/// [`measure`] of the layer `effect` is on.
#[cfg(test)]
pub(crate) fn measure_for_test(
    cx: &PanelContext<'_>,
    effect: &PrimPath,
    detailed: bool,
) -> Result<([u32; 2], Vec<camera_track::Measurements>), String> {
    let gpu = cx.resources.get::<Arc<GpuContext>>().unwrap();
    let ready = cx.resources.get::<Arc<TrackingGpu>>().unwrap().ready(gpu);
    let inputs = Inputs {
        sources: cx.resources.get::<PreviewSources>().cloned(),
        effects: cx.resources.get::<PreviewEffects>().cloned(),
        project: None,
    };
    let source = query::owning_layer(cx.stage, effect).unwrap();
    measure(
        &ready.expect("warm"),
        cx.stage,
        &source,
        detailed,
        inputs,
        &AtomicBool::new(false),
        &Progress::default(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use bae_anim::camera_points::Link;
    use bae_model::{AuthorId, CommandRegistry, Stage};
    use bae_motion::camera_track::{Frame, Pose, Recording, Solution};
    use bae_ui::{PanelId, PanelRequests};
    use serde_json::json;

    /// AE's texts and buttons before an analysis, after it, and after the
    /// layer became longer.
    #[test]
    fn rows_follow_the_analysis() {
        let mut registry = CommandRegistry::with_builtins();
        bae_motion::register_commands(&mut registry);
        let author = AuthorId::new("user:tracker").unwrap();
        let mut stage = Stage::new();
        let run = |s: &mut Stage, id, p| registry.execute(s, &author, id, p).unwrap().output;
        let comp = run(
            &mut stage,
            "comp.create",
            json!({"width": 64, "height": 48, "fps": 30}),
        )["path"]
            .clone();
        let plate = json!({"comp": comp, "kind": "solid"});
        let plate = run(&mut stage, "layer.create", plate)["path"].clone();
        let plate = PrimPath::new(plate.as_str().unwrap()).unwrap();
        let effects = plate.child("effects").unwrap();
        let effect = effects.child("tracker").unwrap();
        for (path, kind) in [(&effects, "Scope"), (&effect, "Effect")] {
            let made = json!({"path": path, "prim_type": kind});
            run(&mut stage, "prim.create", made);
        }
        let name = Value::String(camera_track::MATCH_NAME.into());
        let name = json!({"path": effect, "attr": "match_name", "value": name});
        run(&mut stage, "attr.set", name);
        let last = |frames: i64| {
            let end = Value::Time(Time(
                frames * bae_model::FrameRate::FPS_30.frame_duration().0,
            ));
            json!({"path": plate, "attr": "out_point", "value": end})
        };
        run(&mut stage, "attr.set", last(3));

        let mut resources = Resources::new();
        resources.insert(Shared::default());
        let shown = |stage: &Stage| -> Vec<String> {
            let mut requests = PanelRequests::default();
            let id = PanelId::new("effect_controls");
            let cx = PanelContext::new(&id, "", stage, &author, &resources, &mut requests);
            [ANALYZE, CANCEL, CREATE_CAMERA, RESULT]
                .into_iter()
                .flat_map(|param| rows(&cx, &effect, param))
                .map(|row| match row.button {
                    Some((name, true)) => format!("{} [{name}]", row.text),
                    Some((name, false)) => format!("{} ({name})", row.text),
                    None => row.text,
                })
                .collect()
        };
        assert_eq!(
            shown(&stage),
            [
                "Click Analyze to begin. [Analyze]",
                " (Cancel)",
                " (Create Camera)",
                "Method Used: -",
                "Average Error: -",
            ]
        );
        let info = query::comp_info(&stage, &query::owning_comp(&stage, &plate).unwrap()).unwrap();
        let frames = frame_times(&stage, &plate, &info).map(|t| Frame {
            time: Time(t),
            layer_from_comp: [1., 0., 0., 1., 0., 0.],
            camera: Pose {
                center: [0.; 3],
                rotation: [0., 0., 0., 1.],
                zoom: 64.,
            },
            samples: Vec::new(),
        });
        let solution = Solution {
            settings: Settings::read(&stage, &effect),
            method: camera_track::Method::Tripod,
            size: [64, 48],
            frames: frames.collect(),
            points: BTreeMap::new(),
            error: 0.251,
            kept: None,
        };
        let record = Recording::prepare(&stage, &effect, &solution).unwrap();
        let record = serde_json::to_value(record).unwrap();
        run(&mut stage, "camera_tracker.record", record);
        assert_eq!(
            shown(&stage),
            [
                "3 frames @ 0:00:00:00 (Analyze)",
                " (Cancel)",
                " [Create Camera]",
                "Method Used: Tripod Pan",
                "Average Error: 0.25 pixels",
            ]
        );
        run(&mut stage, "attr.set", last(5));
        assert_eq!(
            shown(&stage)[0],
            "New frames need analysis; click Analyze. [Analyze]"
        );
        // The points are damaged: the camera is still there.
        let prim = stage.prim(&effect).unwrap();
        let mut link = Link::read(prim.value(LINK)).unwrap();
        link.measured = Some("0-00000000".into());
        let link = json!({"path": effect, "attr": LINK, "value": link.value()});
        run(&mut stage, "attr.set", link);
        shown(&stage);
        let points = recorded_points(&stage.prim(&effect).unwrap()).unwrap();
        assert!(points.points().is_none());
        assert_eq!(shown(&stage)[0], format!("{LOST} [Analyze]"));
        assert_eq!(shown(&stage)[2], " [Create Camera]");
        let failed = (Settings::read(&stage, &effect), camera_track::WIDE.into());
        let state = shared(&resources);
        state
            .lock()
            .unwrap()
            .finished
            .insert(effect.clone(), failed);
        assert_eq!(shown(&stage)[0], "Maximum angle: 176.42° [Analyze]");
        // Several methods were tried: the first line in the panel, all of them in the band.
        let message = format!(
            "{}\nTypical\t{}\t57\t12\t140\nTripod Pan\t{}\t6.3",
            camera_track::UNSTABLE,
            camera_track::LOST,
            camera_track::OFF
        );
        assert_eq!(
            told(&message)[1..],
            [
                "Typical: at frame 57 only 12 of 140 track points fit",
                "Tripod Pan: track points are 6.3 pixels off on average",
            ]
        );
        let failed = (Settings::read(&stage, &effect), message);
        state
            .lock()
            .unwrap()
            .finished
            .insert(effect.clone(), failed);
        let line = format!("{} [Analyze]", camera_track::UNSTABLE);
        assert_eq!(shown(&stage)[0], line);
    }
}
