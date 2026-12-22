//! Layer ▸ Auto-trace… (自动追踪): AE's dialog (Time Span: Current Frame /
//! Work Area; Channel, Invert, Blur, Tolerance, Threshold, Minimum Area,
//! Corner Roundness, Apply to New Layer), then a worker renders each selected
//! layer alone in its own space (with its effects, without masks) on every
//! frame of the span, traces the channel (`bae_vector::trace`) and hands the
//! outlines to `mask.auto_trace`, one undo step per layer. A progress window
//! with Cancel shows while it runs, as in AE.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, mpsc};

use bae_anim::Evaluator;
use bae_model::{PrimPath, Stage, Time};
use bae_motion::auto_trace::TracedFrame;
use bae_motion::query::{self, CompInfo};
use bae_render::{AnimEvaluator, OutputAlpha, RenderPurpose, RenderRequest};
use bae_ui::dialog::{self, Outcome};
use bae_ui::{PanelContext, tr};
use bae_vector::trace::{TraceChannel, TraceOptions};
use egui::{Id, Ui};
use serde_json::json;

use super::fields;
use bae_ui::widgets::menu_dropdown;

pub(crate) const ACTION: &str = "motion.layer.auto_trace";

/// AE 26 zh_CN (`$$$/AE/Dialogs/AutoTrace/…`, `$$$/AE/CLayer/AutoTrace_ProgDlg/…`).
pub(crate) const ZH: &[(&str, &str)] = &[
    ("Auto-trace", "自动追踪"),
    ("Time Span", "时间跨度"),
    ("Channel:", "通道:"),
    ("Invert", "反转"),
    ("pixels before auto-trace", "自动追踪前的像素"),
    ("Threshold:", "阈值:"),
    ("Minimum Area:", "最小区域:"),
    ("Corner Roundness:", "圆角值:"),
    ("Apply to new layer", "应用到新图层"),
    ("1 layer will be auto-traced.", "将自动追踪 1 图层。"),
    ("{} layers will be auto-traced.", "将自动追踪 {} 图层。"),
    ("Auto-trace...", "自动跟踪..."),
    ("Tracing frames...", "正在跟踪帧..."),
    ("Auto-trace found no outlines.", "自动追踪没有找到轮廓。"),
    ("Auto-trace interrupted.", "自动追踪中断。"),
];

const CHANNELS: [(TraceChannel, &str); 5] = [
    (TraceChannel::Alpha, "Alpha"),
    (TraceChannel::Red, "Red"),
    (TraceChannel::Green, "Green"),
    (TraceChannel::Blue, "Blue"),
    (TraceChannel::Luminance, "Luminance"),
];

enum Update {
    Frame(usize),
    Layer(PrimPath, Vec<TracedFrame>),
    End(Result<(), String>),
}

/// The tracing worker: progress and results.
pub struct Job {
    updates: mpsc::Receiver<Update>,
    stop: Arc<AtomicBool>,
    done: usize,
    frames: usize,
    name: String,
}

impl std::fmt::Debug for Job {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Job")
            .field("done", &self.done)
            .field("frames", &self.frames)
            .finish_non_exhaustive()
    }
}

impl Drop for Job {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
    }
}

/// The open Auto-trace dialog (its options, then its progress).
#[derive(Clone, Debug)]
pub struct AutoTraceDialog {
    layers: Vec<PrimPath>,
    info: CompInfo,
    now: Time,
    work_area: bool,
    channel: usize,
    invert: bool,
    blur: bool,
    blur_px: f64,
    tolerance: f64,
    threshold: f64,
    min_area: f64,
    roundness: f64,
    new_layer: bool,
    label: Option<i64>,
    preview: bool,
    /// The Blur field opens edited (AE).
    first: bool,
    job: Option<Arc<Mutex<Job>>>,
}

impl AutoTraceDialog {
    pub(crate) fn new(info: CompInfo, now: Time, layers: Vec<PrimPath>, label: i64) -> Self {
        Self {
            layers,
            info,
            now,
            work_area: false,
            channel: 0,
            invert: false,
            blur: true,
            blur_px: 1.0,
            tolerance: 1.0,
            threshold: 50.0,
            min_area: 10.0,
            roundness: 50.0,
            // AE 26.2.1 opens with Apply to New Layer on (checked with aectl).
            new_layer: true,
            label: Some(label),
            preview: false,
            first: true,
            job: None,
        }
    }

    fn options(&self) -> TraceOptions {
        TraceOptions {
            channel: CHANNELS[self.channel].0,
            invert: self.invert,
            blur: self.blur.then_some(self.blur_px),
            tolerance: self.tolerance,
            threshold: self.threshold / 100.0,
            min_area: self.min_area,
            corner_roundness: self.roundness / 100.0,
        }
    }

    /// The comp times to trace: the current frame, or every frame of the
    /// work area.
    fn times(&self) -> Vec<Time> {
        if !self.work_area {
            return vec![self.now];
        }
        let step = self.info.frame_duration();
        let mut t = self.info.work_area.start;
        let mut out = Vec::new();
        while t < self.info.work_area.end && step > Time::ZERO {
            out.push(t);
            t += step;
        }
        out
    }

    /// Time Span's Start, End and Duration: the current frame, or the work
    /// area (AE shows the last frame as End).
    fn span(&self) -> (Time, Time, Time) {
        let frame = self.info.frame_duration();
        let (start, duration) = if self.work_area {
            let wa = self.info.work_area;
            (wa.start, wa.end - wa.start)
        } else {
            (self.now, frame)
        };
        let end = if duration > frame {
            start + duration - frame
        } else {
            start
        };
        (start, end, duration)
    }

    /// Draws the dialog; `false` when it closed.
    pub(crate) fn ui(&mut self, ctx: &egui::Context, cx: &mut PanelContext<'_>) -> bool {
        if let Some(job) = self.job.clone() {
            return self.progress(ctx, cx, &job);
        }
        let id = Id::new("bae-ui-motion.auto-trace");
        let shown = dialog::window(ctx, id, tr("Auto-trace"), |ui| self.body(ui, id));
        match shown {
            Some(Outcome::Ok) => match start(cx, ctx, self) {
                Ok(job) => {
                    self.job = Some(Arc::new(Mutex::new(job)));
                    true
                }
                Err(message) => {
                    tracing::warn!("auto-trace: {message}");
                    false
                }
            },
            Some(Outcome::Cancel) => false,
            Some(Outcome::None) => true,
            None => !dialog::closed_by_title_bar(ctx, id),
        }
    }

    /// AE 26's layout: Time Span (the two choices, and the span's Start, End
    /// and Duration at the right); Options (Channel and Invert, Blur, the four
    /// values in two columns, Apply to new layer); Preview and the layer count
    /// at the bottom left, Cancel and OK at the right.
    fn body(&mut self, ui: &mut Ui, id: Id) -> Outcome {
        use egui::{Align, Layout};
        ui.set_width(330.0);
        dialog::group_box(ui, dialog::GroupTitle::Text(tr("Time Span")), |ui| {
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 12.0;
                    bae_ui::widgets::radio_value(
                        ui,
                        &mut self.work_area,
                        false,
                        tr("Current Frame"),
                    );
                    bae_ui::widgets::radio_value(ui, &mut self.work_area, true, tr("Work Area"));
                });
                let (start, end, duration) = self.span();
                // Right-aligned rows: the timecodes line up, and so do the
                // colons before them.
                ui.with_layout(Layout::top_down(Align::Max), |ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;
                    for (label, t) in [("Start:", start), ("End:", end), ("Duration:", duration)] {
                        ui.horizontal(|ui| {
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                ui.label(crate::common::timecode(&self.info, t));
                                ui.label(tr(label));
                            });
                        });
                    }
                });
            });
        });
        dialog::group_box(ui, dialog::GroupTitle::Text(tr("Options")), |ui| {
            ui.horizontal(|ui| {
                ui.label(tr("Channel:"));
                let items: Vec<Option<String>> = CHANNELS
                    .iter()
                    .map(|(_, n)| Some(tr(n).to_owned()))
                    .collect();
                if let Some(i) = menu_dropdown(
                    ui,
                    id.with("channel"),
                    tr(CHANNELS[self.channel].1),
                    &items,
                    170.0,
                    tr("Channel:"),
                ) {
                    self.channel = i;
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    bae_ui::widgets::checkbox(ui, &mut self.invert, tr("Invert"));
                });
            });
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.add_space(60.0);
                bae_ui::widgets::checkbox(ui, &mut self.blur, tr("Blur"));
                ui.add_enabled_ui(self.blur, |ui| {
                    fields::value(
                        ui,
                        &mut self.blur_px,
                        0.0..=100.0,
                        0,
                        "",
                        tr("Blur"),
                        &mut self.first,
                    );
                    ui.label(tr("pixels before auto-trace"));
                });
            });
            ui.add_space(6.0);
            egui::Grid::new(id.with("values"))
                .num_columns(4)
                .spacing([6.0, 8.0])
                .show(ui, |ui| {
                    let mut none = false;
                    let mut cell =
                        |ui: &mut Ui, label: &str, value: &mut f64, range, decimals, unit: &str| {
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                ui.label(tr(label));
                            });
                            ui.horizontal(|ui| {
                                fields::value_sized(
                                    ui,
                                    value,
                                    range,
                                    decimals,
                                    unit,
                                    tr(label),
                                    &mut none,
                                    36.0,
                                );
                            });
                        };
                    cell(ui, "Tolerance:", &mut self.tolerance, 0.1..=100.0, 1, "px");
                    cell(
                        ui,
                        "Minimum Area:",
                        &mut self.min_area,
                        0.0..=100_000.0,
                        0,
                        "px",
                    );
                    ui.end_row();
                    cell(ui, "Threshold:", &mut self.threshold, 0.0..=100.0, 0, "%");
                    cell(
                        ui,
                        "Corner Roundness:",
                        &mut self.roundness,
                        0.0..=100.0,
                        0,
                        "%",
                    );
                    ui.end_row();
                });
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.add_space(60.0);
                bae_ui::widgets::checkbox(ui, &mut self.new_layer, tr("Apply to new layer"));
            });
        });
        let n = self.layers.len();
        let count = if n == 1 {
            tr("1 layer will be auto-traced.").to_owned()
        } else {
            tr("{} layers will be auto-traced.").replace("{}", &n.to_string())
        };
        let mut out = Outcome::None;
        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                // Live preview comes with the dialogs' shared preview.
                ui.add_enabled_ui(false, |ui| {
                    bae_ui::widgets::checkbox(ui, &mut self.preview, tr("Preview"));
                });
                ui.label(count);
            });
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                out = dialog::buttons(ui, true);
            });
        });
        out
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
                Ok(Update::Frame(n)) => job.done = n,
                Ok(Update::Layer(layer, frames)) => cx.invoke_with(
                    "mask.auto_trace",
                    json!({"layer": layer, "frames": frames, "new_layer": self.new_layer, "label": self.label}),
                ),
                Ok(Update::End(result)) => {
                    if let Err(message) = result {
                        tracing::warn!("auto-trace: {message}");
                    }
                    return false;
                }
                Err(mpsc::TryRecvError::Empty) => break,
                Err(mpsc::TryRecvError::Disconnected) => return false,
            }
        }
        let id = Id::new("bae-ui-motion.auto-trace-progress");
        let text = format!(
            "{} - {} ({}/{})",
            job.name,
            tr("Tracing frames..."),
            job.done,
            job.frames
        );
        let shown = dialog::window(ctx, id, tr("Auto-trace..."), |ui| {
            ui.set_min_width(320.0);
            ui.label(text);
            ui.add(egui::ProgressBar::new(
                job.done as f32 / job.frames.max(1) as f32,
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

/// Opens the dialog for the selected layers that can be traced.
pub(crate) fn open(cx: &PanelContext<'_>) {
    let session = crate::common::session(cx.resources);
    let Some(info) = crate::common::active_comp(cx.stage, &session) else {
        return;
    };
    let (now, layers) = {
        let s = session.lock();
        (s.time(&info.path), traceable(cx.stage, &s.selected_layers))
    };
    if layers.is_empty() {
        return;
    }
    let label = crate::prefs::layer_label(
        &crate::prefs::current(cx.resources),
        bae_model::LayerKind::Solid,
    );
    let dialogs = super::shared(cx.resources);
    let mut d = dialogs.lock();
    if d.open.is_none() {
        d.open = Some(super::Dialog::AutoTrace(Box::new(AutoTraceDialog::new(
            info, now, layers, label,
        ))));
    }
}

/// The layers Auto-trace works on: visual layers (not cameras, lights, nulls
/// or audio).
pub(crate) fn traceable(stage: &Stage, layers: &[PrimPath]) -> Vec<PrimPath> {
    layers
        .iter()
        .filter(|l| query::layer_kind(stage, l).is_some_and(|k| bae_motion::shape::takes_masks(&k)))
        .cloned()
        .collect()
}

fn start(cx: &PanelContext<'_>, ui: &egui::Context, d: &AutoTraceDialog) -> Result<Job, String> {
    let renderer = crate::vision_bake::renderer(cx)?;
    let sources = cx
        .resources
        .get::<crate::gpu_preview::PreviewSources>()
        .cloned();
    let effects = cx
        .resources
        .get::<crate::gpu_preview::PreviewEffects>()
        .cloned();
    let project = crate::common::project_place(cx.resources);
    let times = d.times();
    let layers = d.layers.clone();
    let options = d.options();
    let new_layer = d.new_layer;
    let comp = d.info.path.clone();
    let snapshot = cx.stage.snapshot_reader();
    let (tx, updates) = mpsc::channel();
    let stop = Arc::new(AtomicBool::new(false));
    let job = Job {
        updates,
        stop: stop.clone(),
        done: 0,
        frames: times.len() * layers.len(),
        name: layers
            .first()
            .map(|l| query::display_name_of(cx.stage, l))
            .unwrap_or_default(),
    };
    let ui = ui.clone();
    std::thread::Builder::new()
        .name("auto-trace".into())
        .spawn(move || {
            bae_gpu::warm_up::lower_priority();
            let run = || -> Result<(), String> {
                let stage = snapshot().map_err(|e| e.to_string())?;
                let mut renderer = renderer.lock().map_err(|e| e.to_string())?;
                if let Some(sources) = sources {
                    for e in sources.0.snapshot().iter() {
                        renderer.providers_mut().register(e.item().clone());
                    }
                }
                if let Some(effects) = effects {
                    renderer.sync_effects(&effects.0);
                }
                let mut eval = Evaluator::new();
                let mut anim = AnimEvaluator::new(None)
                    .with_assets(bae_render::AssetFiles::open(project.as_deref()))
                    .with_purpose(RenderPurpose::Final);
                let mut done = 0;
                let mut found = false;
                for layer in &layers {
                    let mut frames = Vec::new();
                    for &t in &times {
                        if stop.load(Ordering::Acquire) {
                            return Err(tr("Auto-trace interrupted.").to_owned());
                        }
                        let evaluated = eval
                            .evaluate_comp(&stage, &comp, t)
                            .map_err(|e| e.to_string())?;
                        let Some(src) = evaluated.layer(layer) else {
                            continue;
                        };
                        let world = src.world_matrix;
                        let Some((one, min)) =
                            crate::layer_panel::alone(&evaluated, layer, src.effects.len())
                        else {
                            frames.push(TracedFrame {
                                time: t,
                                paths: Vec::new(),
                            });
                            continue;
                        };
                        let rc = anim.convert(&stage, &one, 0).map_err(|e| e.to_string())?;
                        let mut samples = bae_render::eval::EvaluatorFrames {
                            stage: &stage,
                            evaluator: &mut anim,
                        };
                        let frame = loop {
                            if stop.load(Ordering::Acquire) {
                                return Err(tr("Auto-trace interrupted.").to_owned());
                            }
                            let out = renderer
                                .render_frame_with(&rc, &RenderRequest::full(), Some(&mut samples))
                                .map_err(|e| e.to_string())?;
                            if !out.incomplete {
                                break out;
                            }
                            std::thread::sleep(std::time::Duration::from_millis(20));
                        };
                        let pixels = renderer
                            .read_rgba8(&frame, OutputAlpha::Straight)
                            .map_err(|e| e.to_string())?;
                        let mut paths = bae_vector::trace::trace(
                            &pixels.data,
                            pixels.width,
                            pixels.height,
                            &options,
                        );
                        for p in &mut paths {
                            for v in p.vertices.iter_mut() {
                                let (x, y) = (v[0] + min.x, v[1] + min.y);
                                *v = if new_layer {
                                    let c = world
                                        .transform_point3(bae_anim::glam::DVec3::new(x, y, 0.0));
                                    [c.x, c.y]
                                } else {
                                    [x, y]
                                };
                            }
                            if new_layer {
                                for t in p.in_tangents.iter_mut().chain(p.out_tangents.iter_mut()) {
                                    let c = world.transform_vector3(bae_anim::glam::DVec3::new(
                                        t[0], t[1], 0.0,
                                    ));
                                    *t = [c.x, c.y];
                                }
                            }
                        }
                        found |= !paths.is_empty();
                        frames.push(TracedFrame { time: t, paths });
                        done += 1;
                        let _ = tx.send(Update::Frame(done));
                        ui.request_repaint();
                    }
                    if frames.iter().any(|f| !f.paths.is_empty()) {
                        let _ = tx.send(Update::Layer(layer.clone(), frames));
                    }
                }
                if found {
                    Ok(())
                } else {
                    Err(tr("Auto-trace found no outlines.").to_owned())
                }
            };
            let _ = tx.send(Update::End(run()));
            ui.request_repaint();
        })
        .map_err(|e| e.to_string())?;
    Ok(job)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// AE's defaults; Work Area lists every frame of the work area.
    #[test]
    fn defaults_and_work_area_frames() {
        let info = CompInfo {
            path: PrimPath::new("/comps/c").unwrap(),
            name: "c".into(),
            width: 100,
            height: 100,
            pixel_aspect: 1.0,
            frame_rate: bae_model::FrameRate::from_fps(25.0),
            duration: Time::from_seconds(2.0),
            work_area: bae_model::TimeRange {
                start: Time::from_seconds(0.4),
                end: Time::from_seconds(0.8),
            },
            bg_color: [0.0; 4],
            display_start: Time::ZERO,
        };
        let mut d = AutoTraceDialog::new(info, Time::ZERO, Vec::new(), 1);
        assert_eq!(d.options(), TraceOptions::default());
        assert_eq!(d.times(), vec![Time::ZERO]);
        d.work_area = true;
        assert_eq!(d.times().len(), 10);
    }
}
