//! Background camera analysis runs independently of the active panel.
use super::{
    gpu::TrackingGpu,
    worker::{FrameInput, pictures},
};
use crate::gpu_preview::{PreviewEffects, PreviewSources};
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
        atomic::{AtomicBool, AtomicU8, Ordering},
        mpsc,
    },
    time::Duration,
};

#[derive(Default)]
struct Analysis {
    jobs: BTreeMap<PrimPath, Job>,
    finished: BTreeMap<PrimPath, (Settings, String)>,
    /// Solve again once the stage moved past this revision (points were deleted).
    resolve: BTreeMap<PrimPath, u64>,
}
type Shared = Arc<Mutex<Analysis>>;
struct Job {
    settings: Settings,
    stop: Arc<AtomicBool>,
    step: Arc<AtomicU8>,
    result: mpsc::Receiver<Result<serde_json::Value, String>>,
    revision: u64,
    sources: Vec<PrimPath>,
    comp: PrimPath,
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
        ("Analysis interrupted", "分析意外中断，请重新分析。"),
        (
            "Analysis stopped because the project changed",
            "工程已更改，分析已停止。请重新分析。",
        ),
        (
            "Specify a horizontal angle of view between 0 and 180 degrees",
            "请指定大于 0° 且小于 180° 的水平视角",
        ),
        (
            "Track points changed size during analysis",
            "分析期间素材尺寸发生变化",
        ),
        ("Tracked layer has zero scale", "跟踪图层的缩放为零"),
        ("Average Error", "平均误差"),
        ("Analyze Camera", "分析摄像机"),
        ("Camera solved", "摄像机解算完成"),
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
    let source = query::owning_layer(cx.stage, effect).ok_or("Missing motion source")?;
    let effect_path = effect.clone();
    let read = cx.stage.snapshot_reader();
    let sources = cx.resources.get::<PreviewSources>().cloned();
    let effects = cx.resources.get::<PreviewEffects>().cloned();
    let project = crate::common::project_place(cx.resources);
    let (send, result) = mpsc::channel();
    let stop = Arc::new(AtomicBool::new(false));
    let step = Arc::new(AtomicU8::new(1));
    let mut inputs = vec![source.clone()];
    let mut n = 0;
    while n < inputs.len() {
        let path = &inputs[n];
        let mut next = query::comp_layers(cx.stage, path);
        if let Some(v) = cx
            .stage
            .prim(path)
            .and_then(|p| query::static_value(&p, "source"))
            && let Some(src) = v.as_prim_ref()
        {
            next.push(src.clone());
        }
        for p in next {
            if !inputs.contains(&p) {
                inputs.push(p);
            }
        }
        n += 1;
    }
    let job = Job {
        settings,
        stop: stop.clone(),
        step: step.clone(),
        result,
        revision: cx.stage.revision(),
        sources: inputs,
        comp: comp.clone(),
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
                if let Ok(prior) = camera_track::attach::solution(&stage, &effect_path)
                    && prior.settings.detailed == settings.detailed
                    && (prior.settings != settings
                        || stage
                            .prim(&effect_path)
                            .and_then(|p| query::static_value(&p, "tracker:needs_solve"))
                            == Some(Value::Bool(true)))
                {
                    step.store(2, Ordering::Relaxed);
                    ui.request_repaint();
                    let frames = prior
                        .frames
                        .into_iter()
                        .map(|f| camera_track::Measurements {
                            time: f.time,
                            samples: f.samples,
                            layer_from_comp: f.layer_from_comp,
                        })
                        .collect();
                    return camera_track::solve(prior.size, frames, settings, || {
                        stop.load(Ordering::Relaxed)
                    })
                    .and_then(prepare);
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
                )?;
                step.store(2, Ordering::Relaxed);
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
) -> Result<([u32; 2], Vec<camera_track::Measurements>), String> {
    use bae_anim::glam::DVec2;
    let comp = query::owning_comp(stage, source).ok_or("Missing composition")?;
    let info = query::comp_info(stage, &comp).ok_or("Missing composition")?;
    let duration = info.frame_duration().0.max(1);
    let timing = query::layer_timing(stage, source);
    let lo = timing.in_point.min(timing.out_point).0.max(0);
    let hi = timing.in_point.max(timing.out_point).min(info.duration).0;
    let mut slot = ready.renderer.lock().map_err(|e| e.to_string())?;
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
        true
    };
    let mut shot: Option<super::features::Shot<'_>> = None;
    for t in ((lo + duration - 1) / duration * duration..hi).step_by(duration as usize) {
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
/// Solves `effect` again once the stage moved past `revision` (its points were
/// just deleted; the delete applies after this frame).
pub(crate) fn request_solve(r: &Resources, effect: &PrimPath, revision: u64) {
    shared(r)
        .lock()
        .unwrap()
        .resolve
        .insert(effect.clone(), revision);
}
fn shared(r: &Resources) -> Shared {
    r.get::<Shared>().expect("camera tracker state").clone()
}
fn label(step: u8) -> &'static str {
    if step == 1 {
        "Analyzing in background (step 1 of 2)"
    } else {
        "Solving camera (step 2 of 2)"
    }
}
fn recorded(stage: &bae_model::Stage, effect: &PrimPath) -> Option<Settings> {
    stage
        .prim(effect)?
        .value(camera_track::RECORDED_SETTINGS)
        .and_then(Value::as_str)
        .and_then(|v| serde_json::from_str(v).ok())
}
pub(crate) fn average_error(cx: &PanelContext<'_>, effect: &PrimPath) -> Option<f64> {
    let settings = Settings::read(cx.stage, effect);
    let p = cx.stage.prim(effect)?;
    if recorded(cx.stage, effect) != Some(settings)
        || query::static_value(&p, "tracker:needs_solve") == Some(Value::Bool(true))
    {
        return None;
    }
    let shared = cx.resources.get::<Shared>()?;
    let state = shared.lock().ok()?;
    if state.jobs.contains_key(effect)
        || state
            .finished
            .get(effect)
            .is_some_and(|(s, status)| *s == settings && status != "Camera solved")
    {
        return None;
    }
    query::static_value(&p, camera_track::ERROR)?.as_f64()
}

pub(crate) fn controls(ui: &mut egui::Ui, cx: &PanelContext<'_>, effect: &PrimPath) {
    let shared = shared(cx.resources);
    let mut state = shared.lock().unwrap();
    let settings = Settings::read(cx.stage, effect);
    if let Some(job) = state.jobs.get(effect) {
        ui.horizontal(|ui| {
            ui.label(tr(label(job.step.load(Ordering::Relaxed))));
            if ui.button(tr("Cancel")).clicked() {
                job.stop.store(true, Ordering::Relaxed);
            }
        });
        return;
    }
    let stored = query::attr_spec(cx.stage, effect, camera_track::SOLUTION).is_some();
    let completed = state.finished.get(effect);
    let prior_settings = recorded(cx.stage, effect);
    // Settings that match the stored solution (an undo back to it) or the last
    // attempt are not analyzed again.
    let tried = completed.map(|(s, _)| *s);
    let restart = (prior_settings.is_some() || tried.is_some())
        && prior_settings != Some(settings)
        && tried != Some(settings);
    let dirty = cx
        .stage
        .prim(effect)
        .and_then(|v| query::static_value(&v, "tracker:needs_solve"))
        == Some(Value::Bool(true));
    let mut analyze = restart || (!stored && completed.is_none());
    if !analyze {
        let status = completed
            .filter(|(s, _)| *s == settings)
            .map_or("Camera solved", |(_, s)| s.as_str());
        if status != "Camera solved" {
            ui.add(egui::Label::new(tr(status)).wrap());
        } else if !dirty && prior_settings == Some(settings) {
            ui.label(tr(status));
        }
        analyze = ui.button(tr("Analyze Camera")).clicked();
    }
    if analyze && query::locked_layer_of(cx.stage, effect).is_none() {
        match start(cx, ui.ctx(), effect, settings) {
            Ok(Some(job)) => {
                state.jobs.insert(effect.clone(), job);
            }
            Ok(None) => {
                ui.label(tr("Tracker is warming up"));
                ui.ctx().request_repaint_after(Duration::from_millis(100));
            }
            Err(e) => {
                state.finished.insert(effect.clone(), (settings, e));
            }
        }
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
        state.finished.retain(|p, _| cx.stage.has_prim(p));
        let revision = cx.stage.revision();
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
        let mut completed = Vec::new();
        state.jobs.retain(|p, j| {
            if !cx.stage.has_prim(p) {
                return false;
            }
            let invalid = cx.stage.changes_since(j.revision).is_none_or(|events| {
                events.flat_map(|e| &e.changes).any(|change| {
                    let path = change.path();
                    // The points it solves changed (an undo or redo of a delete).
                    if let bae_model::Change::AttrChanged { attr, .. } = change
                        && path == p
                        && (attr == camera_track::SOLUTION || attr == "tracker:needs_solve")
                    {
                        return true;
                    }
                    if p.is_prefix_of(path) {
                        return Settings::read(cx.stage, p) != j.settings;
                    }
                    let touches = |path: &PrimPath| {
                        path == &j.comp
                            || j.sources
                                .iter()
                                .any(|src| src.is_prefix_of(path) || path.is_prefix_of(src))
                    };
                    touches(path)
                        || matches!(change,bae_model::Change::PrimMoved{from,..} if touches(from))
                })
            });
            j.revision = cx.stage.revision();
            if invalid {
                completed.push((
                    p.clone(),
                    j.settings,
                    Err("Analysis stopped because the project changed".into()),
                ));
                return false;
            }
            let result = match j.result.try_recv() {
                Ok(r) => r,
                Err(mpsc::TryRecvError::Empty) => return true,
                Err(_) => Err("Analysis interrupted".into()),
            };
            let result = if j.stop.load(Ordering::Relaxed) {
                Err("Tracking stopped".into())
            } else {
                result
            };
            completed.push((p.clone(), j.settings, result));
            false
        });
        for (p, settings, result) in completed {
            let message = match result {
                Ok(solution) => {
                    cx.invoke_with("camera_tracker.record", solution);
                    "Camera solved".into()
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
pub(crate) fn banner(ui: &egui::Ui, cx: &PanelContext<'_>, area: egui::Rect) {
    let Some(shared) = cx.resources.get::<Shared>() else {
        return;
    };
    let s = shared.lock().unwrap();
    let session = crate::common::session(cx.resources);
    let session = session.lock();
    let Some((p, j)) = s
        .jobs
        .iter()
        .find(|(p, _)| query::owning_comp(cx.stage, p) == session.active_comp)
    else {
        return;
    };
    if cx
        .stage
        .prim(p)
        .and_then(|v| query::static_value(&v, &bae_model::effect::param_attr(26)))
        == Some(Value::Bool(true))
    {
        return;
    }
    let rect = egui::Rect::from_min_max(area.min, egui::pos2(area.right(), area.top() + 24.));
    let painter = ui.painter_at(area);
    painter.rect_filled(rect, 0., egui::Color32::from_rgb(37, 74, 129));
    painter.text(
        rect.center(),
        egui::Align2::CENTER_CENTER,
        tr(label(j.step.load(Ordering::Relaxed))),
        egui::FontId::proportional(14.),
        egui::Color32::WHITE,
    );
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
    )
}
