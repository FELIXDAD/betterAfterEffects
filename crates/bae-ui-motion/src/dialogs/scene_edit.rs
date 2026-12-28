//! Layer ▸ Scene Edit Detection… (场景编辑检测): AE's dialog (at each
//! detected cut point: Create Layer Markers, Split Layer at Scene Edit, Create
//! Precomps), then a worker decodes the footage of each selected video layer
//! over the part of the layer after the comp start, finds the hard cuts by
//! how much a frame's colours and coarse layout differ from the frame before,
//! and hands the cut times to `layer.apply_scene_edits` (AE's undo step
//! "Apply Detections", one per layer). A progress window with Cancel shows
//! meanwhile, as in AE.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, mpsc};

use bae_anim::LayerTiming;
use bae_model::{FrameRate, PrimPath, Stage, Time};
use bae_motion::query;
use bae_ui::dialog::{self, Outcome};
use bae_ui::{PanelContext, tr};
use egui::Id;
use serde_json::json;

use crate::why;

pub(crate) const ACTION: &str = "motion.layer.scene_edit_detection";

const TIME_REMAP: &str = "Scene Edit Detection cannot be used on layers with Time Remapping enabled. Please disable Time Remapping for the selected layers and try again.";
const NO_FRAMES: &str = "Scene Edit Detection could not analyze the layer because there were no frames after the start of the composition.";
const FAILURE: &str = "Scene Edit Detection encountered a failure when analyzing the clip.";

/// AE 26 zh_CN (`$$$/AE/Dialogs/SceneEditDetection/…`,
/// `$$$/AE/SceneEditDetection/Warning/…`,
/// `$$$/AfterEffects/SceneEditDetection/ShotCutDetectionBatchOperation/…`).
pub(crate) const ZH: &[(&str, &str)] = &[
    ("Scene Edit Detection", "场景编辑检测"),
    ("At each detected cut point:", "在每个检测到的剪切点："),
    ("Create Layer Markers", "创建图层标记"),
    ("Split Layer at Scene Edit", "在场景编辑位置拆分图层"),
    ("Create Precomps", "创建预合成"),
    (
        "Analyzing clip for shot boundaries...",
        "正在分析剪辑以获取镜头边界...",
    ),
    (
        TIME_REMAP,
        "场景编辑检测无法用于启用了“时间重映射”的图层。请禁用所选图层的“时间重映射”并重试。",
    ),
    (
        NO_FRAMES,
        "场景编辑检测无法分析图层，因为合成开始后没有帧。",
    ),
    (FAILURE, "“场景编辑检测”在分析剪辑时遇到问题。"),
    // $$$/AE/DialogSceneEditDetection/ApplyDetections/Undo
    ("Apply Detections", "应用检测"),
];

/// One layer to analyse.
#[derive(Clone, Debug)]
struct Clip {
    layer: PrimPath,
    file: PathBuf,
    timing: LayerTiming,
    /// The comp times analysed: the layer after the comp start.
    span: (Time, Time),
}

enum Update {
    Progress { done: usize, total: usize },
    Layer(PrimPath, Vec<Time>),
    End(Result<(), String>),
}

/// The analysis worker: progress and results.
pub struct Job {
    updates: mpsc::Receiver<Update>,
    stop: Arc<AtomicBool>,
    done: usize,
    total: usize,
}

impl std::fmt::Debug for Job {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Job")
            .field("done", &self.done)
            .field("total", &self.total)
            .finish_non_exhaustive()
    }
}

impl Drop for Job {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
    }
}

/// The open Scene Edit Detection dialog (its options, then its progress).
#[derive(Clone, Debug)]
pub struct SceneEditDialog {
    clips: Vec<Clip>,
    comp_rate: FrameRate,
    markers: bool,
    split: bool,
    precomps: bool,
    job: Option<Arc<Mutex<Job>>>,
}

impl SceneEditDialog {
    /// Draws the dialog; `false` when it closed.
    pub(crate) fn ui(&mut self, ctx: &egui::Context, cx: &mut PanelContext<'_>) -> bool {
        if let Some(job) = self.job.clone() {
            return self.progress(ctx, cx, &job);
        }
        let id = Id::new("bae-ui-motion.scene-edit-detection");
        let shown = dialog::window(ctx, id, tr("Scene Edit Detection"), |ui| {
            ui.set_min_width(280.0);
            ui.label(tr("At each detected cut point:"));
            ui.indent(id.with("options"), |ui| {
                bae_ui::widgets::checkbox(ui, &mut self.markers, tr("Create Layer Markers"));
                bae_ui::widgets::checkbox(ui, &mut self.split, tr("Split Layer at Scene Edit"));
                ui.indent(id.with("split"), |ui| {
                    ui.add_enabled_ui(self.split, |ui| {
                        bae_ui::widgets::checkbox(ui, &mut self.precomps, tr("Create Precomps"));
                    });
                });
            });
            ui.add_space(6.0);
            dialog::buttons(ui, self.markers || self.split)
        });
        match shown {
            Some(Outcome::Ok) => {
                let job = start(ctx, self.clips.clone(), self.comp_rate);
                self.job = Some(Arc::new(Mutex::new(job)));
                true
            }
            Some(Outcome::Cancel) => false,
            Some(Outcome::None) => true,
            None => !dialog::closed_by_title_bar(ctx, id),
        }
    }

    fn progress(
        &self,
        ctx: &egui::Context,
        cx: &mut PanelContext<'_>,
        job: &Arc<Mutex<Job>>,
    ) -> bool {
        let mut job = job.lock().unwrap();
        loop {
            match job.updates.try_recv() {
                Ok(Update::Progress { done, total }) => (job.done, job.total) = (done, total),
                Ok(Update::Layer(layer, times)) => cx.invoke_with(
                    "layer.apply_scene_edits",
                    json!({
                        "layer": layer,
                        "times": times,
                        "markers": self.markers,
                        "split": self.split,
                        "precomps": self.split && self.precomps,
                        "folder_name": tr("Scene Edit Detection"),
                    }),
                ),
                Ok(Update::End(result)) => {
                    if let Err(message) = result {
                        super::alert(cx, tr("Scene Edit Detection"), message);
                    }
                    return false;
                }
                Err(mpsc::TryRecvError::Empty) => break,
                Err(mpsc::TryRecvError::Disconnected) => return false,
            }
        }
        let id = Id::new("bae-ui-motion.scene-edit-progress");
        let shown = dialog::window(ctx, id, tr("Scene Edit Detection"), |ui| {
            ui.set_min_width(320.0);
            ui.label(tr("Analyzing clip for shot boundaries..."));
            ui.add(egui::ProgressBar::new(
                job.done as f32 / job.total.max(1) as f32,
            ));
            ui.horizontal(|ui| {
                if ui.button(tr("Cancel")).clicked() {
                    Outcome::Cancel
                } else {
                    Outcome::None
                }
            })
            .inner
        });
        if matches!(shown, Some(Outcome::Cancel)) {
            job.stop.store(true, Ordering::Release);
            return false;
        }
        ctx.request_repaint_after(std::time::Duration::from_millis(50));
        true
    }
}

/// The selected layers Scene Edit Detection works on: footage layers of
/// movie files with video.
pub(crate) fn video_layers(stage: &Stage, layers: &[PrimPath]) -> Vec<PrimPath> {
    layers
        .iter()
        .filter(|l| {
            query::layer_kind(stage, l).as_deref() == Some("footage")
                && query::source_duration(stage, l).is_some()
                && bae_motion::markers::marker_source(stage, l)
                    .and_then(|s| stage.prim(&s))
                    .is_some_and(|s| {
                        s.value("kind").and_then(|v| v.as_str()) == Some("footage")
                            && s.value("has_video").and_then(|v| v.as_bool()) != Some(false)
                    })
        })
        .cloned()
        .collect()
}

/// Opens the dialog for the selected video layers, or AE's alert when one
/// of them has Time Remapping on or nothing after the comp start.
pub(crate) fn open(cx: &PanelContext<'_>) {
    let session = crate::common::session(cx.resources);
    let Some(info) = crate::common::active_comp(cx.stage, &session) else {
        why::say(cx, ACTION, why::NO_COMP);
        return;
    };
    let layers = video_layers(cx.stage, &session.lock().selected_layers);
    if layers.is_empty() {
        why::say(cx, ACTION, why::NO_VIDEO);
        return;
    }
    let title = tr("Scene Edit Detection");
    if layers
        .iter()
        .any(|l| crate::actions::switch_on(cx.stage, l, "time_remap_enabled"))
    {
        super::alert(cx, title, tr(TIME_REMAP).to_owned());
        return;
    }
    let mut clips = Vec::new();
    for layer in layers {
        let timing = query::layer_timing(cx.stage, &layer);
        let (a, b) = (
            timing.in_point.min(timing.out_point).max(Time::ZERO),
            timing.in_point.max(timing.out_point),
        );
        if b <= a {
            super::alert(cx, title, tr(NO_FRAMES).to_owned());
            return;
        }
        let Some(file) = bae_motion::markers::marker_source(cx.stage, &layer)
            .and_then(|s| crate::import::footage_file(cx.stage, &s))
        else {
            super::alert(cx, title, tr(FAILURE).to_owned());
            return;
        };
        clips.push(Clip {
            layer,
            file,
            timing,
            span: (a, b),
        });
    }
    let dialogs = super::shared(cx.resources);
    let mut d = dialogs.lock();
    if d.open.is_none() {
        d.open = Some(super::Dialog::SceneEdit(Box::new(SceneEditDialog {
            clips,
            comp_rate: info.frame_rate,
            markers: true,
            split: false,
            precomps: false,
            job: None,
        })));
    }
}

fn start(ui: &egui::Context, clips: Vec<Clip>, comp_rate: FrameRate) -> Job {
    let (tx, updates) = mpsc::channel();
    let stop = Arc::new(AtomicBool::new(false));
    let job = Job {
        updates,
        stop: stop.clone(),
        done: 0,
        total: 0,
    };
    let ui = ui.clone();
    let spawned = std::thread::Builder::new()
        .name("scene-edit-detection".into())
        .spawn({
            let tx = tx.clone();
            let ui = ui.clone();
            move || {
                bae_gpu::warm_up::lower_priority();
                let result = (|| {
                    for clip in &clips {
                        let progress = |done, total| {
                            let _ = tx.send(Update::Progress { done, total });
                            ui.request_repaint();
                        };
                        let Some(cuts) = analyse(clip, comp_rate, &stop, progress)? else {
                            return Ok(());
                        };
                        if !cuts.is_empty() {
                            let _ = tx.send(Update::Layer(clip.layer.clone(), cuts));
                        }
                    }
                    Ok(())
                })();
                let _ = tx.send(Update::End(result));
                ui.request_repaint();
            }
        });
    if spawned.is_err() {
        let _ = tx.send(Update::End(Err(tr(FAILURE).to_owned())));
    }
    job
}

/// The comp times where a new shot starts in `clip`; `None` when stopped.
fn analyse(
    clip: &Clip,
    comp_rate: FrameRate,
    stop: &AtomicBool,
    progress: impl Fn(usize, usize),
) -> Result<Option<Vec<Time>>, String> {
    let failure = || tr(FAILURE).to_owned();
    let mut source = crate::import::formats()
        .open(&clip.file, &bae_media::OpenOptions::default())
        .map_err(|e| {
            tracing::warn!("scene edit detection: {e}");
            failure()
        })?;
    let video = source.info().video.clone().ok_or_else(failure)?;
    let rate = video.frame_rate.ok_or_else(failure)?;
    let count = video.frame_count.map_or(i64::MAX, |n| n as i64);
    let (a, b) = (
        clip.timing.layer_time(clip.span.0),
        clip.timing.layer_time(clip.span.1),
    );
    let (a, b) = (a.min(b), a.max(b));
    let first = source.frame_at(a).max(0);
    let last = source.frame_at(b - Time(1)).min(count - 1);
    if last < first {
        return Err(tr(NO_FRAMES).to_owned());
    }
    let total = (last - first + 1) as usize;
    let goes_on = |n: usize| {
        if n % 8 == 0 {
            progress(n, total);
        }
        !stop.load(Ordering::Acquire)
    };
    let found = bae_media::shots::cuts(&mut *source, (first, last), goes_on).map_err(|e| {
        tracing::warn!("scene edit detection: {e}");
        failure()
    })?;
    progress(total, total);
    let at = |i: i64| snap_up(comp_rate, clip.timing.comp_time(rate.frame_to_time(i)));
    Ok(found.map(|all| all.into_iter().map(at).collect()))
}

/// The start of the first comp frame at or after `t` (where the new shot
/// first shows).
fn snap_up(rate: FrameRate, t: Time) -> Time {
    let f = rate.time_to_frame(t);
    let start = rate.frame_to_time(f);
    if start < t {
        rate.frame_to_time(f + 1)
    } else {
        start
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_shot_begins_on_the_first_frame_that_shows_it() {
        assert_eq!(
            snap_up(FrameRate::FPS_30, Time(1)),
            FrameRate::FPS_30.frame_to_time(1)
        );
        assert_eq!(snap_up(FrameRate::FPS_30, Time::ZERO), Time::ZERO);
    }
}
