//! Modal dialogs of the motion workspace (AE's Composition Settings, …), drawn by
//! the workbench through [`bae_ui::DialogHost`].
//!
//! The open dialog and the values AE remembers between uses ("last used"
//! settings) live in the [`SharedDialogs`] app resource. A dialog only collects
//! values; OK runs one `bae-motion` command (one undo step), Cancel runs none.

pub(crate) mod ae_import;
pub(crate) mod auto_trace;
mod camera_settings;
pub(crate) mod collect_files;
mod comp_from_selection;
mod comp_settings;
pub(crate) mod delete_items;
pub(crate) mod fields;
mod frame_export;
pub(crate) mod go_to_time;
pub(crate) mod gradient_editor;
pub(crate) mod interpret_footage;
mod layer_time;
mod light_settings;
mod live;
mod mask_value;
pub mod memory;
pub(crate) mod missing_footage;
pub(crate) mod package_project;
pub(crate) mod photoshop;
pub(crate) mod photoshop_layers;
mod placeholder;
mod precompose;
pub(crate) mod project_fonts;
mod project_settings;
mod render_output;
mod render_templates;
pub(crate) mod replace_files;
pub(crate) mod scene_edit;
pub(crate) mod simulate_output;
mod slider_value;
mod solid_settings;
pub(crate) mod timeline_export;
pub(crate) mod timeline_import;
mod transform_value;
pub(crate) mod unlabeled_alpha;

use std::sync::{Arc, Mutex, MutexGuard};

use bae_app::Resources;
use bae_model::PrimPath;
use bae_motion::query;
use bae_ui::PanelContext;

pub use camera_settings::{CameraSettings, CameraSettingsMemory, CameraValues, FilmUnits};
pub use comp_settings::{CompSettings, CompSettingsMemory};
pub(crate) use comp_settings::{fps_text, menu_button};
pub use light_settings::{LightSettings, LightSettingsMemory, LightValues};
pub use mask_value::{Kind as MaskKind, MaskValue};
pub use precompose::{PrecomposeDialog, PrecomposeMemory};
pub use slider_value::SliderValue;
pub use solid_settings::{SolidSettings, SolidSettingsMemory, Units};
pub use transform_value::{Kind as TransformKind, TransformValue};

use crate::session::SharedSession;
use crate::why;

/// The dialog that is open.
#[derive(Clone, Debug)]
pub enum Dialog {
    Decoder(Box<crate::import::DecoderDialog>),
    Photoshop(Box<photoshop::PhotoshopDialog>),
    /// Analysis of the composition work area for the Keyframe Assistant.
    AudioAnalysis(crate::audio_analysis::Analysis),
    /// Display units and slider floor of the Audio panel.
    AudioOptions(crate::panels::audio::AudioOptionsDialog),
    /// Composition > New Composition (Cmd/Ctrl+N) and Composition Settings
    /// (Cmd/Ctrl+K).
    CompSettings(Box<CompSettings>),
    /// Layer > New > Solid (Cmd/Ctrl+Y) and Solid Settings (Cmd/Ctrl+Shift+Y).
    SolidSettings(Box<SolidSettings>),
    /// Layer > New > Camera and Camera Settings.
    CameraSettings(Box<CameraSettings>),
    /// Layer > New > Light and Light Settings.
    LightSettings(Box<LightSettings>),
    /// Layer > Pre-compose (Cmd/Ctrl+Shift+C).
    Precompose(Box<PrecomposeDialog>),
    /// File > Interpret Footage > Main (Cmd/Ctrl+Alt+G).
    InterpretFootage(Box<interpret_footage::InterpretFootage>),
    UnlabeledAlpha(Box<unlabeled_alpha::UnlabeledAlpha>),
    /// Layer > Time > Time Stretch.
    TimeStretch(Box<layer_time::TimeStretch>),
    /// Layer > Transform > Auto-Orient (Cmd/Ctrl+Alt+O).
    AutoOrient(Box<layer_time::AutoOrient>),
    /// View > Go to Time (Alt+Shift+J).
    GoToTime(Box<go_to_time::GoToTime>),
    /// File > Project Settings (Cmd/Ctrl+Alt+Shift+K).
    ProjectSettings(Box<project_settings::ProjectSettings>),
    /// File ▸ Import ▸ Placeholder….
    NewPlaceholder(Box<placeholder::NewPlaceholder>),
    /// File ▸ Export ▸ Frame as PDF… / SVG….
    FrameExport(frame_export::FrameExport),
    EffectManager(Box<crate::effects::manager::EffectManager>),
    /// Layer ▸ Transform ▸ Position… and the other value dialogs, and a
    /// keyframe's Edit Value….
    TransformValue(Box<TransformValue>),
    /// Layer ▸ Mask ▸ Mask Shape… / Feather… / Opacity… / Expansion….
    MaskValue(Box<MaskValue>),
    /// Edit Value… on an effect's slider.
    SliderValue(Box<SliderValue>),
    /// A gradient fill's or stroke's Colors (Edit Gradient...).
    GradientEditor(Box<gradient_editor::GradientEditor>),
    /// A Render Queue item's Render Settings.
    RenderSettings(Box<render_output::RenderSettings>),
    /// A Render Queue item's Output Module Settings.
    OutputModule(Box<render_output::OutputModule>),
    /// Edit ▸ Templates ▸ Render Settings… and Output Module….
    RenderTemplates(Box<render_templates::RenderTemplates>),
    /// File ▸ New Comp from Selection….
    CompFromSelection(Box<comp_from_selection::CompFromSelection>),
    /// File ▸ Import ▸ AE Project: what came over and what did not.
    AeImportReport(Box<bae_interop_ae::ImportReport>),
    /// File ▸ Import ▸ Import Adobe Premiere Project…: which sequences.
    ImportTimeline(Box<timeline_import::ImportTimeline>),
    /// File ▸ Export ▸ Export Adobe Premiere Project… (its progress).
    ExportTimeline(timeline_export::ExportTimeline),
    /// An alert: a message and OK (import errors …).
    Alert {
        title: String,
        message: String,
    },
    MissingFonts(String),
    /// View ▸ View Options (Cmd/Ctrl+Alt+U).
    ViewOptions(Box<(crate::viewer::view_options::LayerControls, bool)>),
    /// View ▸ Panel Background Color ▸ Select Custom Background Color…
    BackgroundColor([u8; 3]),
    /// View ▸ Resolution ▸ Custom…: pixel steps (horizontal, vertical);
    /// `nested`: also for the comps nested in the active one.
    CustomResolution {
        steps: [u32; 2],
        nested: bool,
    },
    /// View ▸ Simulate Output ▸ Custom….
    SimulateOutput(simulate_output::SimulateOutputDialog),
    /// Tools ▸ Puppet ▸ Record Options…
    PuppetRecordOptions(crate::tools::PuppetRecord),
    /// Layer ▸ Auto-trace… (its options, then its progress).
    AutoTrace(Box<auto_trace::AutoTraceDialog>),
    /// Layer ▸ Scene Edit Detection… (its options, then its progress).
    SceneEdit(Box<scene_edit::SceneEditDialog>),
    /// File ▸ Dependencies ▸ Collect Files… (its options, then its progress).
    CollectFiles(Box<collect_files::CollectFilesDialog>),
    /// File ▸ Dependencies ▸ Package Project… (its options, then its progress).
    PackageProject(Box<package_project::PackageProjectDialog>),
    /// Composition ▸ Save Frame As ▸ Photoshop Layers… (its progress).
    PhotoshopLayers(photoshop_layers::PhotoshopLayersDialog),
    /// Render's question for files that are already there.
    ReplaceFiles(replace_files::ReplaceFiles),
    /// Delete's question for project items in use (Project panel, Flowchart).
    DeleteItems(Box<delete_items::DeleteItems>),
    /// AE's warning after a paint or Roto Brush drag in the Composition panel
    /// (`never`: Show Warning: Never Again is chosen; `layer`: the one under
    /// the pointer).
    LayerPanelTools {
        never: bool,
        layer: Option<PrimPath>,
    },
}

/// Open dialog and remembered values.
#[derive(Debug, Default)]
pub struct Dialogs {
    pub open: Option<Dialog>,
    /// What comes up once the open one is closed: alerts of the meantime, and the dialog an
    /// alert came up over.
    waiting: std::collections::VecDeque<Dialog>,
    pending_fonts: Vec<String>,
    /// The footage of the project just opened is being looked for.
    pending_footage: bool,
    recent_fonts: Vec<String>,
    pub(crate) decoder_queue: std::collections::VecDeque<crate::import::DecoderDialog>,
    pub(crate) photoshop_queue: std::collections::VecDeque<photoshop::PhotoshopDialog>,
    /// Files File ▸ Import asks about (unlabeled alpha, Ask User).
    pub(crate) unlabeled_queue: std::collections::VecDeque<unlabeled_alpha::UnlabeledAlpha>,
    pub(crate) frame_checks: crate::import::FrameChecks,
    /// Settings of the last comp created through the dialog (AE starts the next
    /// New Composition from them).
    pub comp: CompSettingsMemory,
    /// Where the remembered values are saved (`dialogs.json`), if anywhere.
    pub file: Option<std::path::PathBuf>,
    /// The file was looked for (on the first dialog: the config folder is
    /// known only after start-up).
    pub loaded: bool,
    /// Color and options of the last new solid.
    pub solid: SolidSettingsMemory,
    /// Lens and options of the last new camera.
    pub camera: CameraSettingsMemory,
    /// Settings of the last new light.
    pub light: LightSettingsMemory,
    /// Pre-compose options.
    pub precompose: PrecomposeMemory,
    /// File ▸ Import ▸ AE Project: the report being worked out.
    pub(crate) ae_report: Option<ae_import::Pending>,
    /// Premiere projects (and the like) being read.
    pub(crate) timelines: std::collections::VecDeque<timeline_import::Pending>,
    /// The paint tools' warning was shown this session (AE: Once Per Session).
    pub(crate) layer_panel_tools_warned: bool,
    /// Its Never Again (remembered across runs).
    pub(crate) layer_panel_tools_never: bool,
    /// View ▸ Simulate Output ▸ Custom….
    pub(crate) simulate_output: simulate_output::CustomMemory,
}

impl Dialogs {
    /// `dialog` was drawn and stays. Where it raised an alert, that is read first.
    fn goes_on(&mut self, dialog: Dialog) {
        match &self.open {
            None => self.open = Some(dialog),
            Some(Dialog::Alert { .. }) => self.waiting.push_front(dialog),
            Some(_) => {}
        }
    }
}

/// The dialogs as an app resource (inserted by [`crate::MotionUiModule`]).
#[derive(Clone, Debug, Default)]
pub struct SharedDialogs(Arc<Mutex<Dialogs>>);

impl SharedDialogs {
    /// Dialogs that remember their values in `file` across runs (loaded now).
    pub fn with_file(file: std::path::PathBuf) -> Self {
        let mut d = Dialogs::default();
        memory::load(&file).apply(&mut d);
        d.file = Some(file);
        d.loaded = true;
        SharedDialogs(Arc::new(Mutex::new(d)))
    }

    pub fn lock(&self) -> MutexGuard<'_, Dialogs> {
        self.0.lock().unwrap()
    }

    /// Whether a motion dialog is open.
    pub fn is_open(&self) -> bool {
        let d = self.lock();
        d.open.is_some()
            || !d.waiting.is_empty()
            || !d.decoder_queue.is_empty()
            || !d.photoshop_queue.is_empty()
            || !d.unlabeled_queue.is_empty()
    }
}

/// Read the remembered values from the config folder the first time a
/// dialog opens (the app knows the folder only after start-up; tests have
/// none and remember nothing across runs).
fn remember(resources: &Resources, d: &mut Dialogs) {
    if d.loaded {
        return;
    }
    d.loaded = true;
    if let Some(dirs) = resources.get::<bae_platform::AppDirs>() {
        let file = dirs.config_file(memory::FILE_NAME);
        memory::load(&file).apply(d);
        d.file = Some(file);
    }
}

/// The dialogs resource; a private one when the app did not insert it (tests).
pub(crate) fn shared(resources: &Resources) -> SharedDialogs {
    resources
        .get::<SharedDialogs>()
        .cloned()
        .unwrap_or_else(|| {
            thread_local! {
                static LOCAL: SharedDialogs = SharedDialogs::default();
            }
            LOCAL.with(Clone::clone)
        })
}

/// Open Composition Settings for a new comp (in `folder`, default /comps).
pub(crate) fn new_comp(cx: &PanelContext<'_>, session: &SharedSession, folder: Option<PrimPath>) {
    let dialogs = shared(cx.resources);
    let mut d = dialogs.lock();
    // One dialog at a time (two Cmd+N in one frame open it once).
    if d.open.is_some() {
        return;
    }
    remember(cx.resources, &mut d);
    let settings = CompSettings::new_comp(cx.stage, session, &d.comp, folder);
    d.open = Some(Dialog::CompSettings(Box::new(settings)));
}

/// Open Composition Settings for an existing comp.
pub(crate) fn comp_settings(cx: &PanelContext<'_>, comp: &PrimPath) {
    let dialogs = shared(cx.resources);
    let mut d = dialogs.lock();
    if d.open.is_some() {
        return;
    }
    remember(cx.resources, &mut d);
    if let Some(settings) = CompSettings::edit(cx.stage, comp, &d.comp) {
        d.open = Some(Dialog::CompSettings(Box::new(settings)));
    }
}

/// Open Solid Settings for a new solid in the active comp.
pub(crate) fn new_solid(cx: &PanelContext<'_>, session: &SharedSession) {
    let dialogs = shared(cx.resources);
    let mut d = dialogs.lock();
    if d.open.is_some() {
        return;
    }
    remember(cx.resources, &mut d);
    if let Some(s) = SolidSettings::new_solid(cx.stage, session, &d.solid) {
        d.open = Some(Dialog::SolidSettings(Box::new(s)));
    }
}

/// File ▸ Import ▸ Placeholder…: New Placeholder.
pub(crate) fn import_placeholder(cx: &PanelContext<'_>) {
    let dialogs = shared(cx.resources);
    let mut d = dialogs.lock();
    if d.open.is_none() {
        d.open = Some(Dialog::NewPlaceholder(Box::default()));
    }
}

/// File ▸ Export ▸ Frame as PDF… / SVG….
pub(crate) fn frame_export(cx: &PanelContext<'_>, format: crate::artwork::Format) {
    let dialogs = shared(cx.resources);
    let mut d = dialogs.lock();
    if d.open.is_none() {
        let new = frame_export::FrameExport::new(format);
        d.open = Some(Dialog::FrameExport(new));
    }
}

/// File ▸ Replace Footage ▸ Solid… / Placeholder…: Solid Settings or New
/// Placeholder for the item that takes `item`'s place.
pub(crate) fn replace_footage_with(
    cx: &PanelContext<'_>,
    session: &SharedSession,
    item: PrimPath,
    solid: bool,
) {
    let dialogs = shared(cx.resources);
    let mut d = dialogs.lock();
    if d.open.is_some() {
        return;
    }
    if solid {
        remember(cx.resources, &mut d);
        let s = SolidSettings::replace_item(cx.stage, session, &d.solid, item);
        d.open = Some(Dialog::SolidSettings(Box::new(s)));
    } else {
        let p = placeholder::NewPlaceholder::replacing(item);
        d.open = Some(Dialog::NewPlaceholder(Box::new(p)));
    }
}

/// File ▸ Import ▸ Solid…: Solid Settings for a new solid item.
pub(crate) fn import_solid(cx: &PanelContext<'_>, session: &SharedSession) {
    let dialogs = shared(cx.resources);
    let mut d = dialogs.lock();
    if d.open.is_some() {
        return;
    }
    remember(cx.resources, &mut d);
    let s = SolidSettings::new_item(cx.stage, session, &d.solid);
    d.open = Some(Dialog::SolidSettings(Box::new(s)));
}

/// Open the settings dialog of a layer or a solid item: Solid Settings
/// (solid and adjustment layers, solid items), Camera Settings or Light
/// Settings.
pub(crate) fn layer_settings(cx: &PanelContext<'_>, session: &SharedSession, target: &PrimPath) {
    let dialogs = shared(cx.resources);
    let mut d = dialogs.lock();
    if d.open.is_some() {
        return;
    }
    let stage = cx.stage;
    let open = match query::layer_kind(stage, target).as_deref() {
        Some("camera") => CameraSettings::edit(stage, session, target)
            .map(|s| Dialog::CameraSettings(Box::new(s))),
        Some("light") => {
            LightSettings::edit(stage, session, target).map(|s| Dialog::LightSettings(Box::new(s)))
        }
        _ => SolidSettings::edit(stage, session, &d.solid, target)
            .map(|s| Dialog::SolidSettings(Box::new(s))),
    };
    if open.is_some() {
        d.open = open;
    }
}

/// Open `dialog` unless one is open already.
pub(crate) fn open(resources: &Resources, dialog: Dialog) {
    let dialogs = shared(resources);
    let mut d = dialogs.lock();
    if d.open.is_none() {
        d.open = Some(dialog);
    }
}

/// Packing for somebody else ([`bae_model::Stage::without_history`]).
pub(crate) const NO_HISTORY: &str =
    "Without the edit history, and without the folder paths of this computer.";

/// [`NO_HISTORY`], in a dialog that packs the project.
pub(crate) fn no_history_note(ui: &mut egui::Ui) {
    ui.label(
        egui::RichText::new(bae_ui::tr(NO_HISTORY))
            .small()
            .color(bae_ui::theme::color::TEXT_DIM),
    );
}

/// Show an alert (AE's error dialogs): `message` and OK. Waits for the open
/// dialog to close first when one is open.
pub(crate) fn alert(cx: &PanelContext<'_>, title: &str, message: String) {
    let dialogs = shared(cx.resources);
    let mut d = dialogs.lock();
    // (The same thing several times is said once.)
    let said = |d: &Dialog| matches!(d, Dialog::Alert { title: t, message: m } if t == title && *m == message);
    if d.open.iter().chain(&d.waiting).any(said) {
        return;
    }
    let alert = Dialog::Alert {
        title: title.to_owned(),
        message,
    };
    if d.open.is_none() {
        d.open = Some(alert);
    } else {
        d.waiting.push_back(alert);
    }
}

/// Draw an alert; returns whether it stays open.
fn alert_ui(ctx: &egui::Context, title: &str, message: &str) -> bool {
    use bae_ui::dialog::{self, Outcome};
    let id = egui::Id::new("bae-ui-motion.alert");
    let shown = dialog::window(ctx, id, title, |ui| {
        ui.set_max_width(420.0);
        egui::ScrollArea::vertical()
            .max_height((ctx.content_rect().height() - 120.0).clamp(70.0, 400.0))
            .show(ui, |ui| ui.label(message));
        ui.add_space(8.0);
        let mut ok = false;
        ui.allocate_ui_with_layout(
            egui::vec2(ui.available_width(), 24.0),
            egui::Layout::right_to_left(egui::Align::Center),
            |ui| {
                let b = egui::Button::new(bae_ui::tr("OK")).min_size(egui::vec2(72.0, 22.0));
                ok = ui.add(b).clicked();
            },
        );
        // Enter and Esc both close it.
        ok || dialog::keys(ui.ctx(), true) != Outcome::None
    });
    match shown {
        Some(done) => !done,
        None => !dialog::closed_by_title_bar(ctx, id),
    }
}

/// AE's message for a paint or Roto Brush drag in the Composition panel.
pub(crate) const LAYER_PANEL_TOOLS: &str = "Use the paint and Object Matte tools in a Layer panel. With these tools, double-click a layer to open it in a Layer panel.";

/// A paint or Roto Brush drag in the Composition panel: AE's warning, once a
/// session (for all these tools together) unless Never Again was chosen.
/// `layer`: the one the stroke began on, to open. Returns false when it was
/// said before.
pub(crate) fn warn_layer_panel_tools(resources: &Resources, layer: Option<PrimPath>) -> bool {
    let dialogs = shared(resources);
    let mut d = dialogs.lock();
    remember(resources, &mut d);
    if d.layer_panel_tools_warned || d.layer_panel_tools_never {
        return false;
    }
    if d.open.is_none() {
        d.layer_panel_tools_warned = true;
        let never = false;
        d.open = Some(Dialog::LayerPanelTools { never, layer });
    }
    true
}

/// AE's Warning box: the message, Show Warning: Once Per Session / Never
/// Again, and OK; and what AE leaves to the user, Open Layer. Returns whether
/// it stays open.
fn layer_panel_tools_ui(
    ctx: &egui::Context,
    cx: &mut PanelContext<'_>,
    never: &mut bool,
    layer: Option<&PrimPath>,
    dialogs: &SharedDialogs,
) -> bool {
    use bae_ui::dialog::{self, Outcome};
    use bae_ui::tr;
    let id = egui::Id::new("bae-ui-motion.layer_panel_tools");
    let shown = dialog::window(ctx, id, tr("Warning"), |ui| {
        ui.set_max_width(400.0);
        ui.label(tr(LAYER_PANEL_TOOLS));
        ui.add_space(36.0);
        let (mut ok, mut open) = (false, false);
        ui.horizontal(|ui| {
            ui.label(tr("Show Warning:"));
            ui.vertical(|ui| {
                bae_ui::widgets::radio_value(ui, never, false, tr("Once Per Session"));
                bae_ui::widgets::radio_value(ui, never, true, tr("Never Again"));
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Max), |ui| {
                if layer.is_some() {
                    open = dialog::pill(ui, tr("Open Layer"), true, true).clicked();
                }
                ok = dialog::pill(ui, tr("OK"), layer.is_none(), true).clicked();
            });
        });
        // Esc closes it, Enter is the filled button.
        let keys = dialog::keys(ui.ctx(), true);
        open |= keys == Outcome::Ok && layer.is_some();
        (ok || open || keys != Outcome::None, open)
    });
    let (done, open) = match shown {
        Some(done) => done,
        None => (dialog::closed_by_title_bar(ctx, id), false),
    };
    if open && let Some(layer) = layer {
        crate::common::session(cx.resources).lock().layer_panel = Some(layer.clone());
        cx.open_panel("layer");
    }
    if done && *never {
        let mut d = dialogs.lock();
        d.layer_panel_tools_never = true;
        memory::save(&d);
    }
    !done
}

/// Open Pre-compose for `layers` (unlocked layers of one comp).
pub(crate) fn precompose(cx: &PanelContext<'_>, layers: Vec<PrimPath>) {
    let dialogs = shared(cx.resources);
    let mut d = dialogs.lock();
    if d.open.is_some() || layers.is_empty() {
        return;
    }
    if let Some(p) = PrecomposeDialog::new(cx.stage, layers, &d.precompose) {
        d.open = Some(Dialog::Precompose(Box::new(p)));
    }
}

/// Open Interpret Footage for the footage selected in the Project panel
/// (`proxy`: for their proxies, File > Interpret Footage > Proxy...).
pub(crate) fn interpret_footage(cx: &PanelContext<'_>, session: &SharedSession, proxy: bool) {
    let dialogs = shared(cx.resources);
    let mut d = dialogs.lock();
    let mut selected = session.lock().selected_items.clone();
    let why = if proxy {
        why::NO_PROXY
    } else {
        why::NO_FOOTAGE
    };
    if proxy {
        // Interpret Footage > Proxy...: the selected items' proxies.
        selected = selected
            .iter()
            .filter_map(|item| bae_model::asset::proxy_of(cx.stage, item))
            .collect();
    }
    if d.open.is_some() {
        return;
    }
    match interpret_footage::InterpretFootage::new(cx.stage, &selected) {
        Some(f) => d.open = Some(Dialog::InterpretFootage(Box::new(f))),
        None => why::say(cx, crate::actions::ids::INTERPRET_FOOTAGE, why),
    }
}

/// Open Time Stretch for the selected layers.
pub(crate) fn time_stretch(cx: &PanelContext<'_>, session: &SharedSession) {
    let dialogs = shared(cx.resources);
    let mut d = dialogs.lock();
    if d.open.is_none()
        && let Some(t) = layer_time::TimeStretch::new(cx.stage, session)
    {
        d.open = Some(Dialog::TimeStretch(Box::new(t)));
    }
}

/// Open Auto-Orient for the selected layers.
pub(crate) fn auto_orient(cx: &PanelContext<'_>, session: &SharedSession) {
    let dialogs = shared(cx.resources);
    let mut d = dialogs.lock();
    if d.open.is_none()
        && let Some(a) = layer_time::AutoOrient::new(cx.stage, session)
    {
        d.open = Some(Dialog::AutoOrient(Box::new(a)));
    }
}

/// Open Go to Time for the active comp.
pub(crate) fn go_to_time(cx: &PanelContext<'_>, session: &SharedSession) {
    let dialogs = shared(cx.resources);
    let mut d = dialogs.lock();
    if d.open.is_none()
        && let Some(g) = go_to_time::GoToTime::new(cx.stage, session)
    {
        d.open = Some(Dialog::GoToTime(Box::new(g)));
    }
}

pub(crate) use project_settings::display_menu as display_color_space;

/// Open Project Settings.
pub(crate) fn project_settings(cx: &PanelContext<'_>) {
    let dialogs = shared(cx.resources);
    let mut d = dialogs.lock();
    if d.open.is_none() {
        d.open = Some(Dialog::ProjectSettings(Box::new(
            project_settings::ProjectSettings::new(cx.stage),
        )));
    }
}

pub(crate) fn audio_options(
    cx: &PanelContext<'_>,
    options: crate::panels::audio::AudioOptionsDialog,
) {
    let dialogs = shared(cx.resources);
    let mut d = dialogs.lock();
    if d.open.is_none() {
        d.open = Some(Dialog::AudioOptions(options));
    }
}

/// Open Render Settings for render queue item `item`.
pub(crate) fn render_settings(cx: &PanelContext<'_>, item: u64) {
    let queue = crate::render_queue::shared(cx.resources);
    let dialogs = shared(cx.resources);
    let mut d = dialogs.lock();
    if d.open.is_none()
        && let Some(r) = render_output::RenderSettings::new(cx.stage, &queue, item)
    {
        d.open = Some(Dialog::RenderSettings(Box::new(r)));
    }
}

/// Open Output Module Settings for render queue item `item`.
pub(crate) fn output_module(cx: &PanelContext<'_>, item: u64, module: usize) {
    let queue = crate::render_queue::shared(cx.resources);
    let dialogs = shared(cx.resources);
    let mut d = dialogs.lock();
    if d.open.is_none()
        && let Some(o) = render_output::OutputModule::new(&queue, item, module)
    {
        d.open = Some(Dialog::OutputModule(Box::new(o)));
    }
}

/// Open Render Settings Templates, or (`output`) Output Module Templates.
pub(crate) fn render_templates(cx: &PanelContext<'_>, output: bool) {
    let dialogs = shared(cx.resources);
    let mut d = dialogs.lock();
    if d.open.is_none()
        && let Some(store) = cx
            .resources
            .get::<std::sync::Arc<crate::render_queue::Store>>()
    {
        store.load();
        let new = render_templates::RenderTemplates::new(store, output);
        d.open = Some(Dialog::RenderTemplates(Box::new(new)));
    }
}

/// Open Camera Settings for a new camera in the active comp.
pub(crate) fn new_camera(cx: &PanelContext<'_>, session: &SharedSession) {
    let dialogs = shared(cx.resources);
    let mut d = dialogs.lock();
    if d.open.is_some() {
        return;
    }
    if let Some(s) = CameraSettings::new_camera(cx.stage, session, &d.camera) {
        d.open = Some(Dialog::CameraSettings(Box::new(s)));
    }
}

/// Open Light Settings for a new light in the active comp.
pub(crate) fn new_light(cx: &PanelContext<'_>, session: &SharedSession) {
    let dialogs = shared(cx.resources);
    let mut d = dialogs.lock();
    if d.open.is_some() {
        return;
    }
    if let Some(s) = LightSettings::new_light(cx.stage, session, &d.light) {
        d.open = Some(Dialog::LightSettings(Box::new(s)));
    }
}

/// Open the value dialog of `kind` for `layers` at comp time `now`, or for one
/// keyframe of `key_attr` (`layers`: its layer, `now`: its comp time).
pub(crate) fn transform_value(
    cx: &PanelContext<'_>,
    comp: &PrimPath,
    layers: &[PrimPath],
    now: bae_model::Time,
    kind: TransformKind,
    key_attr: Option<&str>,
) {
    let dialogs = shared(cx.resources);
    let mut d = dialogs.lock();
    if d.open.is_some() {
        return;
    }
    if let Some(v) = TransformValue::new(cx.stage, comp, layers, now, kind, key_attr) {
        d.open = Some(Dialog::TransformValue(Box::new(v)));
    }
}

/// Edit Value… on the slider `param` of `effect`, titled `title` (the
/// property's name).
pub(crate) fn slider_value(
    cx: &PanelContext<'_>,
    effect: &PrimPath,
    param: &bae_model::effect::EffectParamDef,
    title: String,
    now: bae_model::Time,
) {
    let dialogs = shared(cx.resources);
    let mut d = dialogs.lock();
    if d.open.is_some() {
        return;
    }
    if let Some(v) = SliderValue::new(cx.stage, effect, param, title, now) {
        d.open = Some(Dialog::SliderValue(Box::new(v)));
    }
}

/// File ▸ New Comp from Selection… for `items` (Project panel selection, or
/// items dropped on the Project panel's New Composition button). One item makes
/// its comp at once; several open the dialog (AE).
pub(crate) fn comp_from_selection(
    cx: &mut PanelContext<'_>,
    session: &crate::session::SharedSession,
    items: Vec<PrimPath>,
    still: Option<bae_model::Time>,
) {
    if let [item] = items.as_slice() {
        comp_from_selection::create_single(cx, session, item, still);
        return;
    }
    let dialogs = shared(cx.resources);
    let mut d = dialogs.lock();
    if d.open.is_some() {
        return;
    }
    if let Some(v) = comp_from_selection::CompFromSelection::new(cx.stage, items, still) {
        d.open = Some(Dialog::CompFromSelection(Box::new(v)));
    }
}

/// Open the mask value dialog of `kind` for `masks` at comp time `now`.
pub(crate) fn mask_value(
    cx: &PanelContext<'_>,
    comp: &PrimPath,
    masks: &[PrimPath],
    now: bae_model::Time,
    kind: MaskKind,
) {
    let dialogs = shared(cx.resources);
    let mut d = dialogs.lock();
    if d.open.is_some() {
        return;
    }
    if let Some(v) = MaskValue::new(cx.stage, comp, masks, now, kind) {
        d.open = Some(Dialog::MaskValue(Box::new(v)));
    }
}

/// Open the Gradient Editor for the gradient fills and strokes among `items`
/// at comp time `now`.
pub(crate) fn gradient_editor(cx: &PanelContext<'_>, items: &[PrimPath], now: bae_model::Time) {
    let dialogs = shared(cx.resources);
    let mut d = dialogs.lock();
    if d.open.is_some() {
        return;
    }
    if let Some(v) = gradient_editor::GradientEditor::new(cx.stage, items, now) {
        d.open = Some(Dialog::GradientEditor(Box::new(v)));
    }
}

/// AE's initial New Solid color (tests).
#[cfg(test)]
pub(crate) fn solid_settings_default_color() -> [f64; 4] {
    solid_settings::DEFAULT_COLOR
}

/// English strings of the dialogs (i18n completeness test).
#[cfg(test)]
pub(crate) fn strings() -> Vec<&'static str> {
    [
        comp_settings::STRINGS,
        solid_settings::STRINGS,
        camera_settings::STRINGS,
        light_settings::STRINGS,
        precompose::STRINGS,
        placeholder::STRINGS,
        frame_export::STRINGS,
        interpret_footage::STRINGS,
        unlabeled_alpha::STRINGS,
        layer_time::STRINGS,
        go_to_time::STRINGS,
        project_settings::STRINGS,
        transform_value::STRINGS,
        mask_value::STRINGS,
        slider_value::STRINGS,
        gradient_editor::STRINGS,
        render_output::STRINGS,
        comp_from_selection::STRINGS,
        timeline_import::STRINGS,
        timeline_export::STRINGS,
    ]
    .concat()
}

/// Draws the open motion dialog (registered in `Registry<dyn DialogHost>`).
#[derive(Debug, Default)]
pub struct MotionDialogs;

impl bae_ui::DialogHost for MotionDialogs {
    fn is_open(&self, resources: &Resources) -> bool {
        let session = crate::common::session(resources);
        let s = session.lock();
        // The Timeline's keyframe and marker dialogs are modal too: Return
        // and Esc are theirs, never a shortcut of the panel under them.
        shared(resources).is_open()
            || s.loading_lut.is_some()
            || s.locating.is_some()
            || s.key_dialog.is_some()
            || s.mini_flow.is_some()
    }

    fn ui(&self, ctx: &egui::Context, cx: &mut PanelContext<'_>) {
        if crate::import::locate::poll(ctx, cx) {
            return;
        }
        crate::timeline::navigation::show(ctx, &crate::common::session(cx.resources));
        crate::import::auto_reload::on_focus(ctx, cx);
        if crate::effects::lut::poll(ctx, cx) {
            return;
        }
        let dialogs = shared(cx.resources);
        // Comps New Comp from Selection made, for the Render Queue.
        let queue = std::mem::take(&mut crate::common::session(cx.resources).lock().queue_comps);
        if !queue.is_empty() {
            let rq = crate::render_queue::shared(cx.resources);
            for comp in &queue {
                if let Some(info) = query::comp_info(cx.stage, comp) {
                    rq.lock()
                        .add(&info, &crate::render_queue::default_output_dir());
                }
            }
            cx.open_panel("render_queue");
        }
        // Draw without holding the lock (a dialog may read the memory).
        let open = {
            let mut d = dialogs.lock();
            d.open
                .take()
                .or_else(|| d.waiting.pop_front())
                .or_else(|| d.frame_checks.next_notice())
                .or_else(|| project_fonts::warning(&mut d.pending_fonts))
                .or_else(|| missing_footage::warning(&mut d.pending_footage, ctx, cx))
                .or_else(|| ae_import::ready(&mut d.ae_report))
                .or_else(|| {
                    let (dialog, report) = timeline_import::ready(&mut d.timelines, cx);
                    d.ae_report = report.or(d.ae_report.take());
                    dialog
                })
                .or_else(|| {
                    d.decoder_queue
                        .pop_front()
                        .map(|d| Dialog::Decoder(Box::new(d)))
                })
                .or_else(|| {
                    d.photoshop_queue
                        .pop_front()
                        .map(|job| Dialog::Photoshop(Box::new(job)))
                })
                .or_else(|| {
                    d.unlabeled_queue
                        .pop_front()
                        .map(|job| Dialog::UnlabeledAlpha(Box::new(job)))
                })
        };
        let Some(mut open) = open else { return };
        let session = crate::common::session(cx.resources);
        let keep = match &mut open {
            Dialog::Decoder(d) => d.ui(ctx, cx),
            Dialog::Photoshop(d) => d.ui(ctx, cx),
            Dialog::AudioAnalysis(d) => d.ui(ctx, cx),
            Dialog::AudioOptions(d) => d.ui(ctx),
            Dialog::CompSettings(d) => d.ui(ctx, cx, &session, &dialogs),
            Dialog::SolidSettings(d) => d.ui(ctx, cx, &session, &dialogs),
            Dialog::CameraSettings(d) => d.ui(ctx, cx, &session, &dialogs),
            Dialog::LightSettings(d) => d.ui(ctx, cx, &session, &dialogs),
            Dialog::Precompose(d) => d.ui(ctx, cx, &session, &dialogs),
            Dialog::NewPlaceholder(d) => d.ui(ctx, cx),
            Dialog::FrameExport(d) => d.ui(ctx, cx, &session),
            Dialog::InterpretFootage(d) => d.ui(ctx, cx),
            Dialog::UnlabeledAlpha(d) => d.ui(ctx, cx),
            Dialog::TimeStretch(d) => d.ui(ctx, cx),
            Dialog::AutoOrient(d) => d.ui(ctx, cx),
            Dialog::GoToTime(d) => d.ui(ctx, cx, &session),
            Dialog::ProjectSettings(d) => d.ui(ctx, cx),
            Dialog::EffectManager(d) => d.ui(ctx, cx),
            Dialog::TransformValue(d) => d.ui(ctx, cx),
            Dialog::MaskValue(d) => d.ui(ctx, cx),
            Dialog::SliderValue(d) => d.ui(ctx, cx),
            Dialog::GradientEditor(d) => d.ui(ctx, cx),
            Dialog::RenderSettings(d) => d.ui(ctx, cx),
            Dialog::OutputModule(d) => d.ui(ctx, cx, &session),
            Dialog::RenderTemplates(d) => d.ui(ctx, cx, &session),
            Dialog::CompFromSelection(d) => d.ui(ctx, cx, &session),
            Dialog::Alert { title, message } => alert_ui(ctx, title, message),
            Dialog::AeImportReport(r) => ae_import::ui(ctx, r),
            Dialog::ImportTimeline(d) => d.ui(ctx, cx, &dialogs),
            Dialog::ExportTimeline(d) => d.ui(ctx, cx),
            Dialog::MissingFonts(message) => alert_ui(ctx, bae_ui::tr("Resolve Fonts"), message),
            Dialog::ViewOptions(v) => crate::viewer::view_options::view_options_ui(ctx, cx, v),
            Dialog::BackgroundColor(c) => {
                crate::viewer::view_options::background_color_ui(ctx, cx, *c)
            }
            Dialog::CustomResolution { steps, nested } => {
                crate::viewer::view_options::custom_resolution_ui(ctx, cx, steps, *nested)
            }
            Dialog::SimulateOutput(d) => d.ui(ctx, cx),
            Dialog::PuppetRecordOptions(r) => crate::viewer::puppet_record_options_ui(ctx, cx, r),
            Dialog::AutoTrace(d) => d.ui(ctx, cx),
            Dialog::SceneEdit(d) => d.ui(ctx, cx),
            Dialog::CollectFiles(d) => d.ui(ctx, cx),
            Dialog::PackageProject(d) => d.ui(ctx, cx),
            Dialog::PhotoshopLayers(d) => d.ui(ctx, cx),
            Dialog::DeleteItems(d) => d.ui(ctx, cx),
            Dialog::ReplaceFiles(d) => d.ui(ctx, cx),
            Dialog::LayerPanelTools { never, layer } => {
                layer_panel_tools_ui(ctx, cx, never, layer.as_ref(), &dialogs)
            }
        };
        if keep {
            dialogs.lock().goes_on(open);
        }
    }
}

mod zh;
pub(crate) use zh::ZH;

/// Registers this module's Chinese strings (`MotionUiModule::build`).
pub(crate) fn register(_app: &mut bae_app::AppBuilder) {
    bae_ui::i18n::register(ZH);
    bae_ui::i18n::register(photoshop::ZH);
    bae_ui::i18n::register(ae_import::ZH);
    bae_ui::i18n::register(timeline_import::ZH);
    bae_ui::i18n::register(timeline_export::ZH);
    bae_ui::i18n::register(missing_footage::ZH);
    bae_ui::i18n::register(scene_edit::ZH);
    bae_ui::i18n::register(collect_files::ZH);
    bae_ui::i18n::register(package_project::ZH);
    bae_ui::i18n::register(delete_items::ZH);
    bae_ui::i18n::register(replace_files::ZH);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(d: &Dialogs) -> Option<&str> {
        match &d.open {
            Some(Dialog::Alert { message, .. }) => Some(message),
            _ => None,
        }
    }

    #[test]
    fn a_dialog_that_raises_an_alert_goes_on_after_it() {
        let alert = |message: &str| Dialog::Alert {
            title: "Effect".into(),
            message: message.into(),
        };
        let mut d = Dialogs {
            open: Some(alert("raised")),
            ..Default::default()
        };
        d.goes_on(Dialog::BackgroundColor([1, 2, 3]));
        assert_eq!(text(&d), Some("raised"));
        assert!(d.waiting.len() == 1);
        // Without one it just stays.
        let mut d = Dialogs::default();
        d.goes_on(Dialog::BackgroundColor([1, 2, 3]));
        assert!(matches!(d.open, Some(Dialog::BackgroundColor(_))) && d.waiting.is_empty());
    }
}
