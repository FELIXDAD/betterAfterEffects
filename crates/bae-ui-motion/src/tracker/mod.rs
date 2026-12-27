//! Motion source selection, tracker controls and non-blocking analysis progress.
pub(crate) mod camera;
mod dialogs;
use bae_track::gpu;
mod menu;
pub(crate) use menu::{track_this_property, trackable_selection};
pub(crate) mod overlay;
pub(crate) mod stabilizer;
#[cfg(test)]
#[path = "tests/analysis.rs"]
mod tests;
mod watch;
mod worker;

use crate::common;
use crate::why;
use bae_app::{AppBuilder, Resources};
use bae_model::{PrimPath, Stage, Value};
use bae_motion::{
    query,
    tracker::{self as model, Frame},
};
use bae_ui::form::{self, Form, Spec};
use bae_ui::{Icon, Panel, PanelContext, PanelKind, TabInfo, tr, widgets};
use dialogs::Dialog;
use egui::Ui;
use serde_json::json;
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, atomic::Ordering};

#[derive(Default)]
struct State {
    source: Option<PrimPath>,
    current: Option<PrimPath>,
    dialog: Option<(PrimPath, Dialog)>,
    job: Option<worker::Job>,
    live: Vec<Frame>,
    message: String,
    display: menu::DisplayOptions,
    choose_source: Option<menu::SourceDialog>,
    /// Track Mask: the Method, and the paths analyzed so far.
    mask_method: worker::mask::MaskMethod,
    live_masks: Masks,
}
/// Track Mask: a frame's time and the masks' paths there.
type Masks = Vec<(bae_model::Time, Vec<(PrimPath, bae_model::BezierPath)>)>;
type Shared = Arc<Mutex<State>>;
/// Another project is open now: what is analyzed for the last one ends.
pub fn project_opened(resources: &Resources) {
    if let Some(shared) = resources.get::<Shared>() {
        let mut state = shared.lock().unwrap();
        *state = State {
            display: std::mem::take(&mut state.display),
            mask_method: state.mask_method,
            ..State::default()
        };
    }
    camera::project_opened(resources);
}
/// A layer by itself as the analyses take it ([`bae_track::Alone`]).
pub fn alone(
    comp: &bae_anim::EvaluatedComp,
    layer: &PrimPath,
) -> Option<(bae_anim::EvaluatedComp, bae_anim::glam::DVec2)> {
    crate::layer_panel::alone(comp, layer, 0)
}
/// What an analysis works with; `None` while its shaders compile.
fn input(resources: &Resources) -> Option<bae_track::Input> {
    use crate::gpu_preview::{PreviewEffects, PreviewSources};
    let gpu = resources.get::<Arc<bae_gpu::GpuContext>>()?;
    Some(bae_track::Input {
        gpu: resources.get::<Arc<gpu::TrackingGpu>>()?.ready(gpu)?,
        sources: resources.get::<PreviewSources>().map(|s| s.0.clone()),
        effects: resources.get::<PreviewEffects>().map(|e| e.0.clone()),
        project: common::project_place(resources),
        alone,
        // Tests on every core would leave it no time at all.
        behind: !cfg!(test),
    })
}
fn shared(resources: &Resources) -> Shared {
    resources
        .get::<Shared>()
        .expect("motion tracker state")
        .clone()
}

/// Inserts the compiled tracker for `gpu` into a harness's resources.
#[cfg(test)]
pub(crate) fn warmed_for_test(gpu: &Arc<bae_gpu::GpuContext>) -> impl Fn(&mut Resources) + use<> {
    let cache = Arc::new(gpu::TrackingGpu::default());
    bae_gpu::WarmUp::run(&*cache, gpu).unwrap();
    move |resources| {
        resources.insert(cache.clone());
    }
}

/// What an analysis of `track` finds from its first frame to its last.
#[cfg(test)]
pub(crate) fn track_for_test(
    cx: &bae_ui::PanelContext<'_>,
    track: &PrimPath,
) -> Vec<bae_motion::tracker::Frame> {
    let ui = egui::Context::default();
    let job = worker::start(cx, &ui, track, bae_model::Time::ZERO, 1, false).unwrap();
    let mut frames = Vec::new();
    for update in &job.run.updates {
        match update {
            worker::Update::Frame(frame) => frames.push(frame),
            worker::Update::Mask(..) => unreachable!(),
            worker::Update::End(result) => {
                result.unwrap();
                break;
            }
        }
    }
    frames
}

/// The paths of `mask`, which is `path` at `start`, from there on, `step` frames
/// at a time.
#[cfg(test)]
pub(crate) fn mask_for_test(
    cx: &bae_ui::PanelContext<'_>,
    (mask, path): (&PrimPath, &bae_model::BezierPath),
    start: bae_model::Time,
    step: i32,
) -> Masks {
    let ui = egui::Context::default();
    let mode = worker::Mode::Mask {
        masks: vec![(mask.clone(), path.clone())],
        method: worker::mask::MaskMethod::PositionScaleRotation,
        start,
        step,
        single: false,
    };
    let job = worker::launch(cx, &ui, mask, mode).unwrap();
    let mut frames = Vec::new();
    for update in &job.run.updates {
        match update {
            worker::Update::Mask(time, paths, _) => {
                worker::mask::keep(&mut frames, time, paths);
            }
            worker::Update::Frame(..) => unreachable!(),
            worker::Update::End(result) => {
                result.unwrap();
                break;
            }
        }
    }
    frames
}

/// Shows `track` as the Tracker panel's current one, for tests of the Layer
/// panel.
#[cfg(test)]
pub(crate) fn show_for_test(resources: &mut Resources, track: PrimPath) {
    let state = State {
        current: Some(track),
        ..State::default()
    };
    resources.insert::<Shared>(Arc::new(Mutex::new(state)));
}

/// An analysis of `track` on `layer` that finds what it is told.
#[cfg(test)]
pub(crate) fn analyze_for_test(
    resources: &Resources,
    stage: &Stage,
    (comp, layer, track): (&PrimPath, &PrimPath, &PrimPath),
) -> impl Fn(Frame) + use<> {
    let (found, updates) = std::sync::mpsc::channel();
    shared(resources).lock().unwrap().job = Some(worker::Job {
        run: bae_track::worker::Job {
            updates,
            stop: Default::default(),
        },
        end: None,
        watch: watch::Watch::new(stage, comp, layer),
        tracker: track.clone(),
        button: None,
    });
    move |frame| found.send(worker::Update::Frame(frame)).unwrap()
}

/// The panel and the width its form took last (the dock keeps it that wide).
#[derive(Default)]
struct TrackerPanel {
    width: f32,
}
pub(crate) fn register(app: &mut AppBuilder) {
    app.insert_resource(stabilizer::Shared::default());
    bae_ui::i18n::register(&[
        ("Analyzing", "正在分析"),
        ("Analyzing in background", "正在后台分析"),
        ("Analysis cancelled", "分析已取消"),
        ("Analyze", "分析"),
        // Track Mask (AE 26's Chinese Tracker panel).
        ("Method:", "方法:"),
        ("Position & Rotation", "位置及旋转"),
        ("Position, Scale & Rotation", "位置、缩放及旋转"),
        ("Position, Scale, Rotation & Skew", "位置、缩放、旋转及倾斜"),
        ("Perspective", "透视"),
        ("Face Tracking (Outline Only)", "脸部跟踪（仅限轮廓）"),
        ("Face Tracking (Detailed Features)", "脸部跟踪（详细五官）"),
        (
            "Track selected masks backward 1 frame",
            "向后跟踪所选蒙版 1 个帧",
        ),
        ("Track selected masks backward", "向后跟踪所选蒙版"),
        ("Track selected masks forward", "向前跟踪所选蒙版"),
        (
            "Track selected masks forward 1 frame",
            "向前跟踪所选蒙版 1 个帧",
        ),
        ("Select a mask", "请选择蒙版"),
    ]);
    camera::register(app);
    app.insert_resource(Shared::default());
    let gpu = Arc::new(gpu::TrackingGpu::default());
    app.insert_resource(gpu.clone());
    let _ = app.register_arc::<dyn bae_gpu::WarmUp>("motion.tracker", gpu);
    let _ = app.register_arc::<dyn bae_ui::DialogHost>("tracker", Arc::new(Host));
    crate::register_panel(
        app,
        "tracker",
        PanelKind::new("Tracker", |_| Box::new(TrackerPanel::default())),
    );
    bae_ui::i18n::register(dialogs::ZH);
    bae_ui::i18n::register(menu::ZH);
}
fn configure(cx: &mut PanelContext<'_>, tracker: &PrimPath, values: BTreeMap<String, Value>) {
    cx.invoke_with(
        "tracker.configure",
        json!({"tracker":tracker,"values":values}),
    );
}
fn set(cx: &mut PanelContext<'_>, tracker: &PrimPath, key: &str, v: Value) {
    configure(cx, tracker, BTreeMap::from([(key.into(), v)]));
}
fn token(stage: &Stage, path: &PrimPath, key: &str) -> String {
    model::setting(stage, path, key)
        .and_then(|v| v.as_str().map(str::to_owned))
        .unwrap_or_default()
}
fn flag(stage: &Stage, path: &PrimPath, key: &str) -> bool {
    model::setting(stage, path, key) == Some(Value::Bool(true))
}
/// A dropdown of tokens; `selected` becomes the one chosen.
fn combo(
    ui: &mut Ui,
    id: &str,
    label: &str,
    selected: &mut String,
    items: &[(&str, &str)],
    width: f32,
) -> bool {
    let names: Vec<Option<&str>> = items.iter().map(|(_, name)| Some(tr(name))).collect();
    let index = items.iter().position(|(key, _)| *key == *selected);
    let current = index.and_then(|i| names[i]).unwrap_or(tr("None"));
    let id = ui.id().with(id);
    let picked = widgets::list_dropdown(ui, id, current, index, &names, width, tr(label));
    match picked.map(|i| items[i].0) {
        Some(key) if key != *selected => {
            *selected = key.to_owned();
            true
        }
        _ => false,
    }
}
/// A dropdown of layers or trackers, "None" while none is chosen.
fn choose_path(
    ui: &mut Ui,
    stage: &Stage,
    label: &str,
    current: &mut Option<PrimPath>,
    paths: &[PrimPath],
    width: f32,
) -> bool {
    let name = current
        .as_ref()
        .map(|p| query::display_name_of(stage, p))
        .unwrap_or_else(|| tr("None").into());
    let names: Vec<Option<String>> = paths
        .iter()
        .map(|p| Some(query::display_name_of(stage, p)))
        .collect();
    let id = ui.id().with(label);
    let index = current
        .as_ref()
        .and_then(|c| paths.iter().position(|p| p == c));
    let picked = widgets::list_dropdown(ui, id, &name, index, &names, width, tr(label));
    match picked.and_then(|i| paths.get(i)) {
        Some(path) if current.as_ref() != Some(path) => {
            *current = Some(path.clone());
            true
        }
        _ => false,
    }
}
fn source_layers(stage: &Stage, comp: &PrimPath) -> Vec<PrimPath> {
    query::comp_layers(stage, comp)
        .into_iter()
        .filter(|p| {
            matches!(
                query::layer_kind(stage, p).as_deref(),
                Some("footage" | "solid" | "shape" | "text" | "pre_comp")
            )
        })
        .collect()
}
/// The selected masks (their rows or their properties) of the first selected
/// one's layer, when that layer is unlocked: what Track Mask follows.
pub(crate) fn selected_masks(stage: &Stage, s: &crate::session::Session) -> Vec<PrimPath> {
    let mut masks: Vec<PrimPath> = Vec::new();
    let candidates = s
        .selected_groups
        .iter()
        .filter_map(|g| crate::session::group_prim(g))
        .chain(s.selected_props.iter().map(|(p, _)| p.clone()));
    for m in candidates {
        if stage
            .prim(&m)
            .is_some_and(|v| v.is_a(&bae_model::PrimType::MASK))
            && !masks.contains(&m)
            && masks
                .first()
                .is_none_or(|f| query::owning_layer(stage, f) == query::owning_layer(stage, &m))
        {
            masks.push(m);
        }
    }
    if masks
        .first()
        .is_some_and(|m| query::locked_layer_of(stage, m).is_some())
    {
        masks.clear();
    }
    masks
}

/// Animation ▸ Track Mask: the Tracker panel, in its mask mode, for the
/// selected masks.
pub(crate) fn track_mask(cx: &mut PanelContext<'_>) {
    let session = common::session(cx.resources);
    let masks = selected_masks(cx.stage, &session.lock());
    let Some(layer) = masks.first().and_then(|m| query::owning_layer(cx.stage, m)) else {
        why::say(cx, crate::actions::ids::TRACK_MASK, why::SELECT_MASK);
        return;
    };
    shared(cx.resources).lock().unwrap().source = Some(layer);
    cx.open_panel("tracker");
}

/// Starts following `masks` from the current time (`dir` −1 / 1, `single`:
/// one frame).
fn start_mask_track(
    cx: &PanelContext<'_>,
    ui: &egui::Context,
    masks: &[PrimPath],
    method: worker::mask::MaskMethod,
    dir: i32,
    single: bool,
) -> Result<worker::Job, String> {
    let session = common::session(cx.resources);
    let first = masks.first().ok_or("Select a mask")?;
    let comp = query::owning_comp(cx.stage, first).ok_or("Missing composition")?;
    let now = session.lock().time(&comp);
    let mut paths = Vec::new();
    for m in masks {
        let key = query::to_key_time(cx.stage, m, now);
        if let Some(Value::Bezier(path)) = query::sample_attr(cx.stage, m, "path", key) {
            paths.push((m.clone(), std::sync::Arc::unwrap_or_clone(path)));
        }
    }
    if paths.is_empty() {
        return Err("Select a mask".into());
    }
    worker::launch(
        cx,
        ui,
        first,
        worker::Mode::Mask {
            masks: paths,
            method,
            start: now,
            step: dir,
            single,
        },
    )
}

pub(crate) fn create(cx: &mut PanelContext<'_>, layer: &PrimPath, stabilize: bool) {
    create_for(cx, layer, stabilize, None);
}
fn create_for(
    cx: &mut PanelContext<'_>,
    layer: &PrimPath,
    stabilize: bool,
    target: Option<(PrimPath, String)>,
) {
    let session = common::session(cx.resources);
    let Some(comp) = query::owning_comp(cx.stage, layer) else {
        return;
    };
    let time = session.lock().time(&comp);
    let Some((min, max)) = bae_anim::evaluate_comp(cx.stage, &comp, time)
        .ok()
        .and_then(|c| crate::render::layer_bounds(c.layer(layer)?))
    else {
        why::say(cx, crate::actions::ids::TRACK_MOTION, why::NOTHING_SHOWN);
        return;
    };
    cx.invoke_with(
        "tracker.create",
        json!({"layer":layer,"center":((min+max)*0.5).to_array(),"stabilize":stabilize,"property_target":target}),
    );
    let folder = layer.child(model::FOLDER).expect("folder");
    let pending = (1..).find_map(|i| {
        let p = folder.child(&format!("tracker_{i}")).ok()?;
        (!cx.stage.has_prim(&p)).then_some(p)
    });
    let shared = shared(cx.resources);
    let mut s = shared.lock().unwrap();
    s.current = pending;
    s.source = Some(layer.clone());
    s.message.clear();
    session.lock().layer_panel = Some(layer.clone());
    cx.open_panel("layer");
    cx.open_panel("tracker");
}

/// The Tracker panel's labels and side-by-side buttons (AE 26: labels end 86 pt
/// from the panel's edge, dropdowns are 113 wide).
fn form_spec<'a>(labels: &'a [&'a str], buttons: &'a [&'a str]) -> Spec<'a> {
    Spec {
        labels,
        label_width: 76.0,
        control_width: 113.0,
        buttons,
    }
}

/// The Analyze buttons of the panel's two modes: icon, direction, one frame.
const ANALYZE: [(Icon, i32, bool); 4] = [
    (Icon::PrevFrame, -1, true),
    (Icon::PlayBackward, -1, false),
    (Icon::Play, 1, false),
    (Icon::NextFrame, 1, true),
];

/// The Analyze row: the four buttons; the one an analysis runs from stops it
/// (AE). Returns the button clicked.
fn analyze_row(
    ui: &mut Ui,
    form: &Form,
    job: Option<&worker::Job>,
    enabled: bool,
    names: [&str; 4],
) -> Option<(i32, bool)> {
    let mut clicked = None;
    bae_ui::dialog::enabled_ui(ui, enabled || job.is_some(), |ui| {
        form.row(ui, tr("Analyze:"), |ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            // AE: 26 pt apart; closer where the panel is narrower.
            let width = (form.control / ANALYZE.len() as f32).min(26.0);
            for ((icon, dir, single), name) in ANALYZE.into_iter().zip(names) {
                let running = job.filter(|j| j.button == Some((dir, single)));
                let (icon, name) = running.map_or((icon, name), |_| (Icon::Stop, "Stop"));
                if form::icon_button(ui, icon, width, tr(name)).clicked() {
                    match running {
                        Some(job) => job.run.stop.store(true, Ordering::Relaxed),
                        None if job.is_none() => clicked = Some((dir, single)),
                        None => {}
                    }
                }
            }
        });
    });
    clicked
}

impl Panel for TrackerPanel {
    fn tab(&self, _: &PanelContext<'_>) -> TabInfo {
        TabInfo::new(tr("Tracker")).min_size(egui::vec2(self.width, 0.0))
    }
    fn menu(&mut self, ui: &mut Ui, cx: &mut PanelContext<'_>) {
        menu::show(ui, cx);
    }
    fn ui(&mut self, ui: &mut Ui, cx: &mut PanelContext<'_>) {
        let labels = [
            tr("Motion Source:"),
            tr("Current Track:"),
            tr("Track Type:"),
            tr("Motion Target:"),
            tr("Analyze:"),
            tr("Method:"),
        ];
        let buttons = [
            tr("Track Camera"),
            tr("Warp Stabilizer"),
            tr("Track Motion"),
            tr("Stabilize Motion"),
            tr("Edit Target..."),
            tr("Options..."),
            tr("Reset"),
            tr("Apply"),
        ];
        let spec = form_spec(&labels, &buttons);
        self.width = Form::panel_width(ui, spec);
        Form::show(ui, spec, |ui, form| controls(ui, cx, form));
    }
}
/// The panel's rows.
fn controls(ui: &mut Ui, cx: &mut PanelContext<'_>, form: &Form) {
    let session = common::session(cx.resources);
    let info = common::active_comp(cx.stage, &session);
    let layers = info
        .as_ref()
        .map(|c| source_layers(cx.stage, &c.path))
        .unwrap_or_default();
    let shared = shared(cx.resources);
    let (mut src, mut tracker, busy) = {
        let s = shared.lock().unwrap();
        (s.source.clone(), s.current.clone(), s.job.is_some())
    };
    src = src.filter(|l| layers.contains(l)).or_else(|| {
        session
            .lock()
            .selected_layers
            .iter()
            .find(|l| layers.contains(l))
            .cloned()
    });
    let editable = src.as_ref().is_some_and(|l| !query::is_locked(cx.stage, l));
    let effect = form.buttons(
        ui,
        &[
            (tr("Track Camera"), editable),
            (tr("Warp Stabilizer"), editable),
        ],
    );
    if let (Some(i), Some(l)) = (effect, &src) {
        let name = [
            bae_motion::camera_track::MATCH_NAME,
            bae_model::effect::stabilizer::MATCH_NAME,
        ][i];
        crate::effects::apply(cx, std::slice::from_ref(l), name);
    }
    let create_track = form.buttons(
        ui,
        &[
            (tr("Track Motion"), editable && !busy),
            (tr("Stabilize Motion"), editable && !busy),
        ],
    );
    if let (Some(i), Some(l)) = (create_track, &src) {
        create(cx, l, i == 1);
        return;
    }
    // A selected mask turns the panel to mask tracking (AE).
    let masks = selected_masks(cx.stage, &session.lock());
    if !masks.is_empty() {
        let mut s = shared.lock().unwrap();
        form.row(ui, tr("Method:"), |ui| {
            bae_ui::dialog::enabled_ui(ui, !busy, |ui| {
                mask_method(ui, &mut s.mask_method, form.control);
            });
        });
        let start = analyze_row(
            ui,
            form,
            s.job.as_ref(),
            true,
            [
                "Track selected masks backward 1 frame",
                "Track selected masks backward",
                "Track selected masks forward",
                "Track selected masks forward 1 frame",
            ],
        );
        if let Some((dir, single)) = start {
            s.message.clear();
            s.live_masks.clear();
            session.lock().stop();
            let method = s.mask_method;
            match start_mask_track(cx, ui.ctx(), &masks, method, dir, single) {
                Ok(job) => s.job = Some(job),
                Err(e) => s.message = e,
            }
        }
        if !s.message.is_empty() {
            form.note(ui, tr(&s.message));
        }
        return;
    }
    let dropdown = |ui: &mut Ui, label: &str, enabled, current: &mut _, paths: &[_]| {
        bae_ui::dialog::enabled_ui(ui, enabled, |ui| {
            form.row(ui, tr(label), |ui| {
                choose_path(ui, cx.stage, label, current, paths, form.control)
            })
        })
    };
    let changed = dropdown(ui, "Motion Source:", !busy, &mut src, &layers);
    let tracks = src
        .as_ref()
        .map(|p| model::trackers(cx.stage, p))
        .unwrap_or_default();
    if changed {
        tracker = None;
    }
    tracker = tracker
        .filter(|p| tracks.contains(p))
        .or_else(|| tracks.last().cloned());
    let choosable = !busy && !tracks.is_empty();
    dropdown(ui, "Current Track:", choosable, &mut tracker, &tracks);
    if changed {
        session.lock().layer_panel = src.clone();
        cx.open_panel("layer");
    }
    let mut s = shared.lock().unwrap();
    s.source = src.clone();
    s.current = tracker.clone();
    let has_track = tracker.is_some();
    let track = tracker.unwrap_or_else(PrimPath::root);
    let locked = !has_track || query::locked_layer_of(cx.stage, &track).is_some();
    bae_ui::dialog::enabled_ui(ui, !busy && !locked, |ui| {
        let mut mode = if has_track {
            model::mode(cx.stage, &track)
        } else {
            // AE shows the type a new track starts with.
            "stabilize".to_owned()
        };
        form.row(ui, tr("Track Type:"), |ui| {
            if combo(
                ui,
                "track_type",
                "Track Type:",
                &mut mode,
                &[
                    ("stabilize", "Stabilize"),
                    ("transform", "Transform"),
                    ("parallel", "Parallel corner pin"),
                    ("perspective", "Perspective corner pin"),
                    ("raw", "Raw"),
                ],
                form.control,
            ) {
                set(cx, &track, "track_type", Value::Enum(mode.clone()));
            }
        });
        // Raw tracks a point for expressions: no motion target (AE).
        let raw = mode == "raw";
        let corner = matches!(mode.as_str(), "parallel" | "perspective");
        bae_ui::dialog::enabled_ui(ui, !corner && !raw, |ui| {
            let keys = ["position", "rotation", "scale"];
            let on = |key| flag(cx.stage, &track, key);
            let mut checks = [
                (tr("Position"), !has_track || on(keys[0])),
                (tr("Rotation"), has_track && on(keys[1])),
                (tr("Scale"), has_track && on(keys[2])),
            ];
            if let Some(i) = form.checks(ui, &mut checks) {
                set(cx, &track, keys[i], Value::Bool(checks[i].1));
            }
        });
        let target = if mode == "stabilize" {
            src.clone()
        } else {
            model::setting(cx.stage, &track, "target").and_then(|v| v.as_prim_ref().cloned())
        };
        // AE leaves the target empty until there is a track.
        let target = match target.filter(|_| has_track && !raw) {
            Some(p) => query::display_name_of(cx.stage, &p),
            None if has_track && !raw => tr("None").into(),
            None => String::new(),
        };
        form.row(ui, tr("Motion Target:"), |ui| {
            form::text(ui, form.control, &target).on_hover_text(&target);
        });
        let dialog = form.buttons(
            ui,
            &[
                (tr("Edit Target..."), mode != "stabilize" && !raw),
                (tr("Options..."), true),
            ],
        );
        match dialog {
            Some(0) => s.dialog = Some((track.clone(), Dialog::target(cx, &track))),
            Some(_) => s.dialog = Some((track.clone(), Dialog::options(cx.stage, &track))),
            None => {}
        }
    });
    let ready = cx
        .resources
        .get::<Arc<bae_gpu::GpuContext>>()
        .is_some_and(|g| {
            cx.resources
                .get::<Arc<gpu::TrackingGpu>>()
                .and_then(|cache| cache.ready(g))
                .is_some()
        });
    let names = if ready || !has_track {
        [
            "Analyze One Frame Backward",
            "Analyze Backward",
            "Analyze Forward",
            "Analyze One Frame Forward",
        ]
    } else {
        ["Tracker is warming up"; 4]
    };
    if let Some((dir, single)) = analyze_row(ui, form, s.job.as_ref(), ready && !locked, names) {
        s.message.clear();
        s.live.clear();
        session.lock().stop();
        session.lock().layer_panel = src.clone();
        cx.open_panel("layer");
        match worker::start(
            cx,
            ui.ctx(),
            &track,
            session.lock().active_time(),
            dir,
            single,
        ) {
            Ok(job) => s.job = Some(job),
            Err(e) => s.message = e,
        }
    }
    let has_keys = model::points(cx.stage, &track)
        .first()
        .and_then(|p| query::attr_spec(cx.stage, p, "attach_point"))
        .is_some_and(|a| !a.keyframes.is_empty())
        && model::mode(cx.stage, &track) != "raw";
    let free = !busy && !locked;
    match form.buttons(ui, &[(tr("Reset"), free), (tr("Apply"), free && has_keys)]) {
        Some(0) => cx.invoke_with("tracker.reset", json!({"tracker":track})),
        Some(_) => s.dialog = Some((track.clone(), Dialog::Apply("xy".into()))),
        None => {}
    }
    if !s.message.is_empty() {
        form.note(ui, tr(&s.message));
    }
}

/// Track Mask's Method dropdown. AE's face tracking needs a face landmark
/// model BAE does not ship: listed, greyed.
fn mask_method(ui: &mut Ui, method: &mut worker::mask::MaskMethod, width: f32) {
    use bae_ui::dialog::Choice;
    let titles = worker::mask::MaskMethod::ALL.iter().map(|(_, t)| tr(t));
    let faces = worker::mask::FACE_METHODS.iter().map(|t| tr(t));
    let items: Vec<Choice<'_>> = titles
        .map(Choice::Item)
        .chain(faces.map(Choice::Disabled))
        .collect();
    let mut index = worker::mask::MaskMethod::ALL
        .iter()
        .position(|(m, _)| m == method)
        .unwrap_or(0);
    let size = egui::vec2(width, form::ROW_H);
    bae_ui::dialog::dropdown_sized(ui, "mask_method", &mut index, &items, size);
    if let Some((m, _)) = worker::mask::MaskMethod::ALL.get(index) {
        *method = *m;
    }
}
/// Keeps what an analysis found, in one undo step.
fn record(cx: &mut PanelContext<'_>, s: &mut State, tracker: &PrimPath) {
    let frames = std::mem::take(&mut s.live);
    let points = model::points(cx.stage, tracker).len();
    if frames.first().is_some_and(|f| f.points.len() == points) {
        let frames = json!({"tracker": tracker, "frames": frames});
        cx.invoke_with("tracker.record", frames);
    }
    // Track Mask: every tracked frame keys the Mask Path.
    let mut masks = std::mem::take(&mut s.live_masks);
    for (_, paths) in &mut masks {
        paths.retain(|(mask, _)| cx.stage.has_prim(mask));
    }
    let edits = worker::mask::keys(cx.stage, &masks);
    if !edits.is_empty() {
        cx.invoke_with("attr.set_many", json!({"auto_key": true, "edits": edits}));
    }
}
/// Takes in what the analysis `job` found since the last time.
fn receive(job: &mut worker::Job, live: &mut Vec<Frame>, masks: &mut Masks) {
    use std::sync::mpsc::TryRecvError;
    while job.end.is_none() {
        match job.run.updates.try_recv() {
            Ok(worker::Update::Frame(f)) => live.push(f),
            Ok(worker::Update::Mask(t, paths, _)) => worker::mask::keep(masks, t, paths),
            Ok(worker::Update::End(r)) => job.end = Some(r),
            Err(TryRecvError::Empty) => break,
            Err(TryRecvError::Disconnected) => {
                job.end = Some(Err("Analysis interrupted".into()));
            }
        }
    }
}
/// The time goes to the newest frame found.
fn show_newest(cx: &PanelContext<'_>, s: &State, tracker: &PrimPath) {
    let mask = s.live_masks.last().map(|(t, _)| *t);
    if let Some(t) = s.live.last().map(|f| f.time).or(mask)
        && let Some(comp) = query::owning_comp(cx.stage, tracker)
        && let Some(info) = query::comp_info(cx.stage, &comp)
    {
        common::session(cx.resources).lock().set_time(&info, t);
    }
}
/// While an analysis runs the time is at its newest frame: called right before
/// the Layer panel draws, so the picture it asks for is one the frame cache
/// still has. (A few frames later a 4K one is gone, and decoding it again takes
/// the decoder back and away from the analysis.)
pub(crate) fn follow(cx: &PanelContext<'_>) {
    let Some(shared) = cx.resources.get::<Shared>() else {
        return;
    };
    let mut guard = shared.lock().unwrap();
    let s = &mut *guard;
    let Some(job) = &mut s.job else {
        return;
    };
    let track = job.tracker.clone();
    // On a locked layer the frames wait until they can be kept.
    if cx.stage.has_prim(&track) && query::locked_layer_of(cx.stage, &track).is_none() {
        receive(job, &mut s.live, &mut s.live_masks);
        show_newest(cx, s, &track);
    }
}
struct Host;
impl bae_ui::DialogHost for Host {
    fn is_open(&self, r: &Resources) -> bool {
        let state = shared(r);
        let s = state.lock().unwrap();
        s.dialog.is_some() || s.choose_source.is_some()
    }
    fn ui(&self, ctx: &egui::Context, cx: &mut PanelContext<'_>) {
        stabilizer::tick(ctx, cx);
        let shared = shared(cx.resources);
        let mut s = shared.lock().unwrap();
        // On a locked layer the frames wait until they can be kept.
        let locked =
            |job: &mut worker::Job| query::locked_layer_of(cx.stage, &job.tracker).is_some();
        if let Some(mut job) = s.job.take_if(|job| !locked(job)) {
            let own = &job.tracker;
            let edited = job.watch.edited(cx.stage, |change| {
                own.is_prefix_of(change.path()).then_some(true)
            });
            if !cx.stage.has_prim(own) {
                s.live.clear();
                s.live_masks.clear();
            } else {
                let s = &mut *s;
                receive(&mut job, &mut s.live, &mut s.live_masks);
                // What was found before an edit stays.
                if edited {
                    let points = s.live.iter_mut().map(|f| &mut f.time);
                    let masks = s.live_masks.iter_mut().map(|(t, _)| t);
                    job.watch.follow(cx.stage, points.chain(masks));
                    let stopped = "Analysis stopped because the project changed";
                    job.end.get_or_insert(Err(stopped.into()));
                }
                show_newest(cx, s, &job.tracker);
                if let Some(result) = job.end.take() {
                    if let Err(e) = result {
                        s.message = e;
                    }
                    record(cx, s, &job.tracker);
                } else {
                    s.job = Some(job);
                }
            }
        }
        if let Some(mut source) = s.choose_source.take() {
            drop(s);
            if source.show(ctx, cx) {
                shared.lock().unwrap().choose_source = Some(source);
            }
            return;
        }
        if let Some((track, mut dialog)) = s.dialog.take()
            && cx.stage.has_prim(&track)
            && dialog.show(ctx, cx, &track)
        {
            s.dialog = Some((track, dialog));
        }
    }
}
