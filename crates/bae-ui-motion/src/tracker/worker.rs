//! Starts `bae-track`'s analyses for the panel, and keeps what it has to know of
//! a running one.
use super::watch::Watch;
use bae_model::{PrimPath, Time};
use bae_motion::query;
pub(super) use bae_track::worker::{Mode, Update, mask, quality};
use bae_ui::PanelContext;

pub(super) struct Job {
    pub run: bae_track::worker::Job,
    /// How it ended, once [`super::receive`] got there.
    pub end: Option<Result<(), String>>,
    pub watch: Watch,
    pub tracker: PrimPath,
    /// The Analyze button it started from: direction, one frame.
    pub button: Option<(i32, bool)>,
}

pub(super) fn start(
    cx: &PanelContext<'_>,
    ui: &egui::Context,
    tracker: &PrimPath,
    start: Time,
    step: i32,
    single: bool,
) -> Result<Job, String> {
    let mode = Mode::Point {
        start,
        step,
        single,
    };
    launch(cx, ui, tracker, mode)
}

pub(super) fn launch(
    cx: &PanelContext<'_>,
    ui: &egui::Context,
    tracker: &PrimPath,
    mode: Mode,
) -> Result<Job, String> {
    let input = super::input(cx.resources).ok_or("Tracker is warming up")?;
    let source = query::owning_layer(cx.stage, tracker).ok_or("Missing motion source")?;
    let comp = query::owning_comp(cx.stage, &source).ok_or("Missing composition")?;
    let watch = Watch::new(cx.stage, &comp, &source);
    let button = match mode {
        Mode::Point { step, single, .. } | Mode::Mask { step, single, .. } => Some((step, single)),
        Mode::Stabilize(_) => None,
    };
    let ui = ui.clone();
    let wake = move || ui.request_repaint();
    Ok(Job {
        run: bae_track::worker::launch(cx.stage, input, tracker, mode, wake)?,
        end: None,
        watch,
        tracker: tracker.clone(),
        button,
    })
}
