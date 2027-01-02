//! 0.0.1 acceptance suite (macOS run, 2026-11-21): the real workbench, document
//! and file commands driven through egui input, the way the window drives them.
//!
//! [`Gui`] is the shell without winit: the app is assembled like `main.rs`, every
//! frame runs [`Workspace::ui`], and the invocations it returns go through the
//! same [`CommitGate`] and dispatch order as `shell::Shell::run_pending` /
//! `dispatch` (focused panel and workbench first, then Quit / file commands,
//! then the document). Native dialogs are replaced by [`Script`] (queued paths
//! and Save / Don't Save / Cancel answers); native menu clicks by
//! [`Gui::menu`], which reads the same `Registry<MenuItemSpec>` entries (title,
//! enabled state, invocation, keymap chord) `shell::menu::AppMenu` shows.
//!
//! Widgets are found by their accesskit label ([`egui_kittest`]) or, for rows the
//! panels paint themselves (timeline layer names), by the painted text — never
//! by fixed coordinates.
//!
//! Tests that need the global UI language (`BAE_LANG=zh`) or a different `PATH`
//! re-run themselves in a child process ([`in_child`]) so they cannot disturb
//! the other tests of this binary.
// Some helpers are only used by suites that still run on macOS alone.
#![cfg_attr(not(target_os = "macos"), allow(dead_code, unused_imports))]

mod a11y_focus;
mod activity_log;
mod ae_import;
mod ae_moves;
mod ae_pictures;
mod aex_commands;
mod aex_examiner;
mod another_project;
mod appearance_colors;
mod appearance_preferences;
mod audio_preferences;
mod audio_stop;
#[cfg(target_os = "windows")]
mod builtin_scripts;
mod camera_preferences;
mod camera_tracker;
mod cep;
mod classic_effects;
mod collab_faces;
mod comp_navigation;
mod control_centers;
mod corpus;
#[cfg(target_os = "macos")]
mod dialogs;
mod essential_graphics;
mod export_preferences;
mod expression_coverage;
mod expression_preferences;
#[cfg(target_os = "macos")]
mod files_flow;
mod first_use;
#[cfg(target_os = "macos")]
mod i18n_retest;
#[cfg(target_os = "macos")]
mod i18n_scan;
mod import_preferences;
mod layer_creation_preferences;
#[cfg(target_os = "macos")]
mod layers;
#[cfg(any(target_os = "macos", windows))]
mod layout;
mod liquify;
mod marker_label_preferences;
mod market_panels;
mod media_panels;
mod memory_preferences;
#[cfg(any(target_os = "macos", windows))]
mod menus;
mod menus_over_panels;
mod modal_text_edit;
mod monkey;
mod one_undo;
mod panel_parity;
mod plugin_waits;
mod preference_controls;
mod preview_preferences;
mod preview_properties;
mod preview_switches;
mod project_keys;
mod project_memory;
mod project_playback;
mod project_preferences;
mod quick_apply;
mod random_projects;
#[cfg(target_os = "macos")]
mod release_001;
mod render_autosave;
#[cfg(target_os = "macos")]
mod render_queue;
mod render_templates;
#[cfg(any(target_os = "macos", windows))]
mod responsiveness;
mod retention;
mod says_why;
mod script_services;
mod settings;
mod shape_anchor;
#[cfg(feature = "profile-sync")]
mod shared_playback;
mod shortcut_sweep;
#[cfg(any(target_os = "macos", windows))]
mod shortcuts_dialog;
mod silent_commands;
#[cfg(target_os = "macos")]
mod soak;
#[cfg(target_os = "macos")]
mod startup;
#[cfg(target_os = "macos")]
mod stress;
mod switches_respond;
mod text_orientation;
#[cfg(any(target_os = "macos", windows))]
mod timeline;
#[cfg(any(target_os = "macos", windows))]
mod timeline_marquee;
#[cfg(target_os = "macos")]
mod tools;
mod type_preferences;
mod version_history;
mod viewer_clicks;
mod vision;
mod window_import_from_ae;
mod window_workspaces;

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use bae_app::{App, AppBuilder};
use bae_model::{PrimPath, Stage};
use bae_ui::action::ids;
use bae_ui::{Invocation, WorkbenchState};
use egui::{Event, Key, Modifiers, PointerButton, Pos2, Rect};
use egui_kittest::Harness;

use crate::document::{Document, Outcome};
use crate::files::{self, CommitGate, FileDialogs, UnsavedChoice};
use crate::ui::{StatusInfo, Workspace};

/// Window size of the simulated GUI (logical points).
const SIZE: [f32; 2] = [1600.0, 1000.0];

/// Assembles the app exactly like `main.rs` (same modules, same layer sources).
pub(crate) fn build_app() -> App {
    let mut builder = AppBuilder::new();
    builder
        .add_module(bae_platform::PlatformModule)
        .add_module(bae_gpu::GpuModule)
        .add_module(crate::model_cli::ModelCliModule)
        .add_module(crate::mcp_cli::McpCliModule)
        .add_module(crate::pack_cli::PackCliModule)
        .add_module(bae_render::RenderModule)
        .add_module(bae_effects::EffectsModule)
        .add_module(bae_motion::MotionModule)
        .add_module(bae_plugin::PluginModule)
        .add_module(bae_market::MarketModule)
        .add_module(crate::shell::ShellModule)
        .add_module(bae_ui_motion::MotionUiModule)
        .add_module(bae_ui_collab::CollabUiModule)
        .add_module(bae_ui_market::MarketUiModule);
    let _ = builder.register_arc::<dyn bae_render::SourceProvider>(
        bae_vector::SHAPE_PROVIDER,
        Arc::new(bae_vector::render::ShapeProvider::new()),
    );
    let _ = builder.register_arc::<dyn bae_render::SourceProvider>(
        bae_text::TEXT_PROVIDER,
        bae_text::render::TextProvider::shared(),
    );
    let _ = builder.register_arc::<dyn bae_render::SourceProvider>(
        bae_render::PLACEHOLDER_PROVIDER,
        bae_text::render::PlaceholderProvider::shared(),
    );
    let _ = builder.register_arc::<dyn bae_render::SourceProvider>(
        bae_render::VECTOR_FOOTAGE_PROVIDER,
        Arc::new(bae_interop_ai::render::VectorFootageProvider::new()),
    );
    builder.build()
}

/// Scripted file dialogs: queued answers, and a record of what was asked.
#[derive(Default, Debug)]
pub(crate) struct Script {
    pub open: VecDeque<Option<PathBuf>>,
    pub save: VecDeque<Option<PathBuf>>,
    pub answers: VecDeque<UnsavedChoice>,
    /// Project names the unsaved-changes question was asked about.
    pub asked: Vec<String>,
    /// Suggested names of the save dialogs.
    pub suggested: Vec<String>,
    pub errors: Vec<String>,
    /// Answers to "replace the existing project?" (Save As onto one).
    pub replace: VecDeque<bool>,
    /// Project names that question was asked about.
    pub asked_replace: Vec<String>,
    /// Dialogs that were shown with nothing scripted (a test bug or a surprise).
    pub unexpected: Vec<String>,
    /// Answers for the question before a render is stopped.
    pub stop_rendering: VecDeque<bool>,
}

impl FileDialogs for Script {
    fn pick_project(&mut self) -> Option<PathBuf> {
        self.open.pop_front().unwrap_or_else(|| {
            self.unexpected.push("open dialog".into());
            None
        })
    }

    fn pick_save_path(&mut self, name: &str, _dir: Option<&Path>) -> Option<PathBuf> {
        self.suggested.push(name.to_owned());
        self.save.pop_front().unwrap_or_else(|| {
            self.unexpected.push(format!("save dialog ({name})"));
            None
        })
    }

    fn ask_unsaved(&mut self, name: &str) -> UnsavedChoice {
        self.asked.push(name.to_owned());
        self.answers.pop_front().unwrap_or_else(|| {
            self.unexpected.push(format!("unsaved question ({name})"));
            UnsavedChoice::Cancel
        })
    }

    fn confirm_replace(&mut self, name: &str) -> bool {
        self.asked_replace.push(name.to_owned());
        self.replace.pop_front().unwrap_or_else(|| {
            self.unexpected.push(format!("replace question ({name})"));
            false
        })
    }

    fn confirm_stop_rendering(&mut self, comp: &str) -> bool {
        self.stop_rendering.pop_front().unwrap_or_else(|| {
            self.unexpected
                .push(format!("question about the render of {comp}"));
            false
        })
    }

    fn error(&mut self, message: &str) {
        self.errors.push(message.to_owned());
    }
}

/// The shell without a window (see the module docs).
pub(crate) struct Gui {
    pub app: App,
    pub workspace: Workspace,
    pub doc: Document,
    pub dialogs: Script,
    pending: Vec<Invocation>,
    /// What modules sent through [`bae_ui::Actions`], as the shell's event loop gets it.
    sent: Arc<std::sync::Mutex<Vec<Invocation>>>,
    gate: CommitGate,
    passes: u64,
    status: StatusInfo,
    themed: bool,
    /// Every invocation dispatched, in order (after the commit gate).
    pub dispatched: Vec<Invocation>,
    /// Document outcomes of model commands: `(id, outcome)`.
    pub outcomes: Vec<(String, String)>,
    /// As the shell's.
    step_notice: crate::ui::step_notice::StepNotice,
    /// The merge dialog's preview being worked out (as the shell's).
    merge_preview: Option<crate::collab::MergeJob>,
    /// Quit went through (the window would close).
    pub quit: bool,
    /// Ask the questions and show the errors in AE-style alerts, as the shell
    /// does ([`files::Asking`]), instead of `dialogs`' scripted answers.
    pub alerts: bool,
    /// Preferences (in memory) and the generation last applied.
    pub prefs: Arc<bae_prefs::PrefsStore>,
    prefs_generation: u64,
    autosave: crate::autosave::AutoSave,
}

impl crate::script_commands::Host for Gui {
    fn app(&self) -> &App {
        &self.app
    }
    fn document(&self) -> &Document {
        &self.doc
    }
    fn workspace(&mut self) -> &mut Workspace {
        &mut self.workspace
    }
    fn run(&mut self, inv: &mut Invocation) -> (Outcome, serde_json::Value) {
        self.doc.run_with_output(inv)
    }
    fn dispatch(&mut self, inv: Invocation) {
        Gui::dispatch(self, inv);
    }
    fn later(&mut self, inv: Invocation) {
        self.pending.push(inv);
    }
}

impl Gui {
    pub fn new() -> Self {
        // No test opens the browser, Finder or Explorer.
        bae_platform::record_launches();
        Self::with_app(build_app())
    }

    fn with_app(mut app: App) -> Self {
        let mut doc = Document::new(app.resource::<Arc<bae_ui::history::HistoryLog>>().cloned());
        // As the shell: the Version History panel reads the versions.
        app.insert_resource(doc.versions().clone());
        doc.add_module_commands(&app);
        // Preferences in memory (as the shell's store, never written). Applied
        // after a change only: the stress tests keep the model's deep undo stack
        // (the app starts with Levels of Undo, AE's 99 at most).
        let prefs = Arc::new(bae_prefs::PrefsStore::default());
        // The machine's RAM sets the default reserve, as in the shell: with the
        // 16 GB machine's 6 GB on a 7 GB CI runner, previews had no RAM once
        // the test process held 0.75 GB (no frame was ever cached).
        prefs.update_capacity(bae_platform::memory::total_bytes(), None);
        app.insert_resource(prefs.clone());
        if let Some(desktop) = app.resource::<bae_ui_motion::script_services::Desktop>() {
            desktop.use_preferences(&prefs);
            if let Some(picker) = app.resource::<bae_ui::files::SharedFilePicker>() {
                desktop.use_file_picker(picker);
            }
        }
        let sent = Arc::<std::sync::Mutex<Vec<Invocation>>>::default();
        let queue = sent.clone();
        app.insert_resource(bae_ui::Actions::new(move |inv| {
            queue.lock().unwrap().push(inv);
        }));
        let mut workspace = Workspace::new(&mut app, WorkbenchState::default());
        workspace.set_extra_commands(doc.command_titles());
        Gui {
            prefs_generation: prefs.generation(),
            autosave: crate::autosave::AutoSave::default(),
            prefs,
            app,
            workspace,
            doc,
            dialogs: Script::default(),
            pending: Vec::new(),
            sent,
            gate: CommitGate::default(),
            passes: 0,
            status: StatusInfo::default(),
            themed: false,
            dispatched: Vec::new(),
            outcomes: Vec::new(),
            step_notice: Default::default(),
            merge_preview: None,
            quit: false,
            alerts: false,
        }
    }

    /// Adds the process GPU (render queue, GPU preview). `false` when there is
    /// no adapter (CI without a GPU): the caller skips.
    pub fn with_gpu(&mut self) -> bool {
        match gpu() {
            Some(gpu) => {
                self.app.insert_resource(gpu);
                true
            }
            None => false,
        }
    }

    fn frame(&mut self, ui: &mut egui::Ui) {
        if !self.themed {
            // kittest creates its own context and runs this first pass at once, so the
            // fonts `theme::apply` installs (egui's bundled fonts are off) only take
            // effect from the next pass. Draw nothing and discard the pass: egui reruns
            // it with the fonts, as the app's first frame has them (`create_view`
            // themes the context before it). kittest's first frame has no input.
            bae_ui::theme::apply(ui.ctx());
            bae_ui::clicks::split_passes(ui.ctx());
            self.themed = true;
            ui.ctx().request_discard("bae: UI fonts installed");
            return;
        }
        // Match the shell's pre-layout texture registration without a native surface.
        if let Some(registry) = self
            .app
            .resource::<Arc<bae_gpu::viewport::ViewportTextureRegistry>>()
        {
            for entry in registry.snapshot() {
                if entry.texture.is_some() && entry.display_handle.is_none() {
                    registry.set_display_handle(entry.id, Some(entry.id.raw()));
                }
            }
        }
        let events = ui.input(|i| i.focused.then(|| i.raw.events.clone()));
        self.status.user_is_there(&events.unwrap_or_default());
        let invocations = self
            .workspace
            .ui(ui, &self.status, &self.doc, self.app.resources());
        self.pending.extend(invocations);
        let sent = std::mem::take(&mut *self.sent.lock().unwrap());
        for inv in sent {
            // (Said at once: `dispatched` holds what the user's input ran.)
            match inv.id == ids::NOTICE && inv.params["text"].is_string() {
                true => self.notice(&inv.params),
                false => self.pending.push(inv),
            }
        }
        let queue = self.app.resource::<bae_ui_motion::SharedRenderQueue>();
        if let Some(result) = self.autosave.tick(
            std::time::Instant::now(),
            &self.prefs.current(),
            &self.doc,
            queue,
        ) {
            result.expect("workbench auto-save");
        }
        self.passes += 1;
        // As `Shell::preview_merge` (the dialog repaints while it waits).
        if self
            .merge_preview
            .as_ref()
            .is_some_and(|job| job.deliver(&self.doc))
        {
            self.merge_preview = None;
        }
        if let Some(job) =
            crate::collab::start_merge_preview(&self.doc, self.merge_preview.as_ref(), || {})
        {
            self.merge_preview = Some(job);
        }
        // As `Shell::sync_prefs`.
        let prefs = self.prefs.clone();
        if prefs.generation() != self.prefs_generation {
            self.prefs_generation = prefs.generation();
            crate::i18n::apply_setting(prefs.current().str(bae_prefs::keys::LANGUAGE));
            bae_ui::settings::apply(&prefs.current());
            self.doc.set_undo_limit(prefs.current().levels_of_undo());
        }
    }

    /// Says a notice (`ids::NOTICE`) as the shell does, with what it offers.
    fn notice(&mut self, params: &serde_json::Value) {
        let text = params["text"].as_str().unwrap_or_default();
        self.status.say(text.to_owned());
        self.status.notice_action = crate::ui::NoticeAction::of(params);
        self.status.notice_kept = params["stays"] == true;
    }

    /// `shell::Shell::dispatch` without the window.
    pub fn dispatch(&mut self, inv: Invocation) {
        self.dispatched.push(inv.clone());
        let Some(inv) = self.workspace.handle(inv, &self.doc, self.app.resources()) else {
            return;
        };
        match inv.id.as_str() {
            ids::QUIT => {
                let Gui {
                    app,
                    doc,
                    workspace,
                    dialogs,
                    ..
                } = self;
                let quit = if self.alerts {
                    let mut asking = files::Asking::new(dialogs, &inv);
                    let quit = crate::view_state::confirm_quit(app, doc, workspace, &mut asking);
                    for alert in asking.alerts(&inv) {
                        workspace.alert(alert);
                    }
                    quit
                } else {
                    crate::view_state::confirm_quit(app, doc, workspace, dialogs)
                };
                self.quit |= quit == files::Discard::Go;
            }
            ids::ABOUT => self.workspace.show_about(),
            bae_ui::settings::ACTION => self
                .workspace
                .show_settings(inv.params.get("page").and_then(|p| p.as_str())),
            id if files::is_file_command(id) => {
                // As Shell::dispatch, completing the template read immediately.
                let prefs = self.prefs.current();
                let template = files::template_path(&prefs);
                let Gui {
                    app,
                    doc,
                    workspace,
                    dialogs,
                    ..
                } = self;
                let outcome = if self.alerts {
                    let mut asking = files::Asking::new(dialogs, &inv);
                    let outcome = crate::view_state::run_file_command(
                        app,
                        doc,
                        workspace,
                        &mut asking,
                        &inv,
                        template,
                    );
                    for alert in asking.alerts(&inv) {
                        workspace.alert(alert);
                    }
                    outcome
                } else {
                    crate::view_state::run_file_command(
                        app, doc, workspace, dialogs, &inv, template,
                    )
                };
                // As `Shell::start_read` and `finish_read`, read at once.
                if let Some(files::FileOutcome::Read(path)) = outcome {
                    let lookup = bae_ui_motion::ae_effect_lookup(app.resources());
                    match files::read_project(&path, &lookup) {
                        Ok((opened, report)) => crate::view_state::open_read_project(
                            app,
                            doc,
                            workspace,
                            &path,
                            opened,
                            report.map(|(source, _)| source),
                        ),
                        Err(error)
                            if crate::view_state::script_opens_nothing(
                                app,
                                &files::open_error(&path, &error),
                            ) => {}
                        Err(error) if self.alerts => workspace.alert(crate::ui::PendingAlert::new(
                            bae_ui::dialog::Alert::ok(
                                bae_ui::dialog::AlertKind::Error,
                                files::open_error(&path, &error),
                            ),
                        )),
                        Err(error) => {
                            files::FileDialogs::error(dialogs, &files::open_error(&path, &error))
                        }
                    }
                }
            }
            ids::HELP => {}
            ids::NOTICE => self.notice(&inv.params),
            // Sharing needs the shell's event loop to wake it; the document's
            // tests share projects through a folder.
            bae_ui_motion::dialogs::retention::APPLY => {
                if let Err(message) =
                    crate::collab::apply_retention(&mut self.doc, self.app.resources())
                {
                    self.dialogs.errors.push(message);
                }
                crate::collab::publish_retention(&self.doc, self.app.resources(), false);
            }
            id if crate::collab::is_command(id) => {}
            // As `Shell::run_version`.
            id if crate::collab::is_version_command(id) => {
                let ran = crate::collab::run_version(&mut self.doc, &inv);
                // A rollback is applied once its version is made (as
                // `Shell::poll_restore`, on the next turn of its loop).
                let ran = match ran {
                    Ok(_) if self.doc.restoring() => self.doc.finish_restore().map(|changed| {
                        if changed {
                            crate::collab::VersionDone::Changed
                        } else {
                            crate::collab::VersionDone::Nothing
                        }
                    }),
                    ran => ran,
                };
                let outcome = match ran {
                    Ok(done) => format!("{done:?}"),
                    Err(error) => {
                        self.status.notice = crate::collab::version_error(&error);
                        format!("failed: {error}")
                    }
                };
                self.outcomes.push((inv.id.clone(), outcome));
            }
            // As `Shell::purge`.
            "motion.edit.purge" => {
                let what = inv.params.get("what").and_then(|w| w.as_str());
                if matches!(what, Some("undo" | "all_memory" | "memory_and_disk_cache")) {
                    self.doc.clear_undo();
                }
                if let Some(purge) = what.and_then(crate::ui::clear_cache::Purge::of) {
                    self.workspace.ask_clear_cache(purge);
                }
            }
            _ => {
                // As `Shell::dispatch`: a failure is explained in the status bar
                // until the next change.
                let ran = match crate::script_commands::runs_script(&inv) {
                    true => self.run_script(inv.params.clone(), false).0,
                    false => self.doc.run(&inv),
                };
                let outcome = match ran {
                    Outcome::Changed => {
                        // What the step tells its author (a take-over, a
                        // hidden edit), else nothing.
                        let notes = self.doc.take_edit_notes();
                        let text = crate::ui::edit_notice(self.doc.stage(), &notes);
                        self.status.notice = self.step_notice.after(&inv, None).unwrap_or(text);
                        self.status.notice_action = crate::ui::edit_notice_action(
                            self.doc.stage(),
                            &notes,
                            !self.doc.read_only(),
                        );
                        "changed".to_owned()
                    }
                    Outcome::Unchanged => "unchanged".to_owned(),
                    Outcome::Unknown => {
                        if let Some((text, _)) = self.workspace.not_taken(&self.app, &inv) {
                            self.status.say(text);
                        }
                        "unknown".to_owned()
                    }
                    Outcome::ReadOnly => "read-only".to_owned(),
                    Outcome::Failed(error) => {
                        self.workspace.import_failed(&inv, &error);
                        let failure = Some(crate::ui::failure_notice(&error));
                        let text = self.step_notice.after(&inv, failure);
                        self.status.notice = text.unwrap_or_default();
                        self.status.notice_action = None;
                        format!("failed: {error}")
                    }
                };
                self.outcomes.push((inv.id.clone(), outcome));
            }
        }
    }

    /// As `Shell::run_session_script`: `in_page` as an extension's page does it.
    pub fn run_script(
        &mut self,
        params: serde_json::Value,
        in_page: bool,
    ) -> (Outcome, serde_json::Value) {
        let inv = Invocation::with_params(bae_script::RUN_SCRIPT, params);
        crate::script_commands::run(self, inv, in_page)
    }

    /// A native menu click on the contributed item `registry_id` (e.g.
    /// `motion.layer.new.solid`), queued like `UserEvent::Menu`. Disabled items
    /// and commands blocked by a modal dialog return `false`.
    pub fn menu(&mut self, registry_id: &str) -> bool {
        let item = self.menu_item(registry_id);
        if !item.enabled
            || !self
                .workspace
                .accepts_native_menu(self.app.resources(), &item.invocation)
        {
            return false;
        }
        self.pending.push(item.invocation);
        true
    }

    /// What the native menu shows for a contributed item.
    pub fn menu_item(&self, registry_id: &str) -> MenuItemView {
        self.menu_items()
            .into_iter()
            .find(|i| i.id == registry_id)
            .unwrap_or_else(|| panic!("no menu item {registry_id}"))
    }

    /// Every contributed menu item of the active workspace, as
    /// `shell::menu::AppMenu::sync` shows it.
    pub fn menu_items(&self) -> Vec<MenuItemView> {
        let tree = self.workspace.contributed_menus(&self.app);
        let open = self.workspace.open_panels();
        let focused = self.workspace.focused_kind();
        let actions = self.workspace.handled_actions(&self.app);
        let cx = bae_ui::menu::MenuContext::new(
            self.doc.stage(),
            self.app.resources(),
            self.workspace.active_workspace(),
        )
        .with_open_panels(&open)
        .with_focused(focused.as_deref())
        .with_actions(&actions);
        tree.items()
            .into_iter()
            .map(|(id, spec)| MenuItemView {
                id: id.to_owned(),
                path: spec.path.clone(),
                title: spec.title.clone(),
                enabled: spec.is_enabled(&cx),
                chord: self
                    .workspace
                    .keymap()
                    .chord_for_invocation(&spec.invocation())
                    .filter(|c| !c.is_typing_key())
                    .map(|c| c.to_string()),
                invocation: spec.invocation(),
            })
            .collect()
    }

    /// Queues an invocation as if a panel produced it this frame.
    pub fn invoke(&mut self, inv: Invocation) {
        self.pending.push(inv);
    }

    pub fn stage(&self) -> &Stage {
        self.doc.stage()
    }

    pub fn session(&self) -> bae_ui_motion::SharedSession {
        self.app
            .resource::<bae_ui_motion::SharedSession>()
            .cloned()
            .expect("session resource")
    }

    pub fn render_queue(&self) -> bae_ui_motion::SharedRenderQueue {
        self.app
            .resource::<bae_ui_motion::SharedRenderQueue>()
            .cloned()
            .expect("render queue resource")
    }

    /// Active comp of the motion session.
    pub fn active_comp(&self) -> Option<PrimPath> {
        self.session().lock().active_comp.clone()
    }

    /// Layers of the active comp, top first.
    pub fn layers(&self) -> Vec<PrimPath> {
        self.active_comp()
            .map(|c| bae_motion::query::comp_layers(self.stage(), &c))
            .unwrap_or_default()
    }

    /// Display name of a prim.
    pub fn name(&self, path: &PrimPath) -> String {
        bae_motion::query::display_name_of(self.stage(), path)
    }

    pub fn layer_names(&self) -> Vec<String> {
        self.layers().iter().map(|l| self.name(l)).collect()
    }

    pub fn selected_layers(&self) -> Vec<PrimPath> {
        self.session().lock().selected_layers.clone()
    }

    /// Current time of the active comp.
    pub fn now(&self) -> bae_model::Time {
        let comp = self.active_comp().expect("active comp");
        self.session().lock().time(&comp)
    }

    pub fn is_playing(&self) -> bool {
        self.session().lock().is_playing()
    }

    /// Ids of the model commands the document ran, in order.
    pub fn model_commands(&self) -> Vec<String> {
        self.outcomes.iter().map(|(id, _)| id.clone()).collect()
    }
}

/// A contributed menu item as the native menu shows it.
#[derive(Debug, Clone)]
pub(crate) struct MenuItemView {
    pub id: String,
    pub path: Vec<String>,
    pub title: String,
    pub enabled: bool,
    /// The chord shown next to the item (AE keymap, `Cmd+Y` notation).
    pub chord: Option<String>,
    pub invocation: Invocation,
}

pub(crate) type Ui = Harness<'static, Gui>;

/// An open panel that answers once.
pub(crate) struct PickOnce(pub(crate) std::sync::Mutex<Vec<std::path::PathBuf>>);

impl bae_ui::files::FilePicker for PickOnce {
    fn open(&self, _: &bae_ui::files::OpenRequest) -> Vec<std::path::PathBuf> {
        std::mem::take(&mut *self.0.lock().unwrap())
    }
}

#[derive(Debug)]
struct DroppedFile(std::path::PathBuf);

impl egui::DroppedFile for DroppedFile {
    fn path(&self) -> &std::path::Path {
        &self.0
    }
    fn bytes(&self) -> Result<Vec<u8>, String> {
        std::fs::read(&self.0).map_err(|e| e.to_string())
    }
}

/// A harness around a fresh [`Gui`].
pub(crate) fn gui() -> Ui {
    gui_with(Gui::new())
}

pub(crate) fn gui_with(gui: Gui) -> Ui {
    gui_sized(gui, egui::vec2(SIZE[0], SIZE[1]))
}

/// A harness with a window client area of `size` logical points.
pub(crate) fn gui_sized(gui: Gui, size: egui::Vec2) -> Ui {
    gui_scaled(gui, size, 1.0)
}

/// A harness with a window client area of `size` logical points on a display
/// with `pixels_per_point` (2.0: Retina).
pub(crate) fn gui_scaled(gui: Gui, size: egui::Vec2, pixels_per_point: f32) -> Ui {
    let mut h = Harness::builder()
        .with_size(size)
        .with_pixels_per_point(pixels_per_point)
        .with_max_steps(64)
        // A 60 Hz display: double-clicks and playback see real frame times.
        .with_step_dt(1.0 / 60.0)
        .build_ui_state(|ui, gui: &mut Gui| gui.frame(ui), gui);
    pump(&mut h);
    settle(&mut h);
    h
}

/// After a frame: run the collected invocations through the commit gate, like
/// `Shell::run_pending` (the gate's 300 ms fallback is not needed: the next
/// frame always comes).
pub(crate) fn pump(h: &mut Ui) {
    let editing = h.ctx.egui_wants_keyboard_input();
    let stop = {
        let g = h.state_mut();
        // The harness has consumed this UI frame. Only the picture actually
        // drawn in that pass can advance Skip 0, just as after native present.
        g.session()
            .lock()
            .frame_presented(std::time::Instant::now());
        let batch = std::mem::take(&mut g.pending);
        let admitted = g.gate.admit(batch, editing, g.passes);
        for inv in admitted.run {
            g.dispatch(inv);
        }
        admitted.stop_editing
    };
    if stop {
        h.ctx.memory_mut(|m| m.stop_text_input());
    }
}

/// One step of the harness (a frame per queued event) and the dispatch after it.
pub(crate) fn frame(h: &mut Ui) {
    let (began, had) = (std::time::Instant::now(), cpu_time());
    h.step();
    pump(h);
    let took = began.elapsed();
    if took >= SLOW {
        SLOW_FRAMES.with_borrow_mut(|all| all.push((took, cpu_time().saturating_sub(had))));
    }
}

/// The interface stands still for longer than this: the user notices.
pub(crate) const SLOW: std::time::Duration = std::time::Duration::from_millis(100);

thread_local! {
    /// Frames of this thread that took longer than [`SLOW`], and how much of it
    /// was work of its own: the rest it waited, or other programs ran.
    pub(crate) static SLOW_FRAMES: std::cell::RefCell<Vec<(std::time::Duration, std::time::Duration)>> =
        const { std::cell::RefCell::new(Vec::new()) };
}

fn cpu_time() -> std::time::Duration {
    bae_platform::process::thread_cpu_time().unwrap_or_default()
}

/// A few frames: enough for commands to run and the session to pick up what
/// they created (selection of a new layer, comp opened in the timeline).
pub(crate) fn settle(h: &mut Ui) {
    for _ in 0..4 {
        frame(h);
    }
}

/// Brings `panel` to the front of its frame (as clicking its tab does): Add to
/// Render Queue opens the Render Queue in front of the Timeline (AE).
pub(crate) fn to_front(h: &mut Ui, panel: &str) {
    h.state_mut().dispatch(Invocation::with_params(
        bae_ui::action::ids::OPEN_PANEL,
        serde_json::json!({ "id": panel }),
    ));
    settle(h);
}

/// One input event in its own frame, then the dispatch: what the shell does
/// for an event that arrives on its own (`about_to_wait` after each redraw).
/// A native menu click on the contributed item `registry_id` as
/// `shell::Shell` takes it (`UserEvent::Menu`): Cut, Copy, Paste, Select
/// All, Undo and Redo go to a focused text field, also in a modal dialog
/// (`shell::menu::native_menu_runs`); anything else is queued unless a modal
/// dialog holds it, as [`Gui::menu`]. `clipboard`: the text Paste pastes.
/// `false`: the command did not run.
pub(crate) fn native_menu(h: &mut Ui, registry_id: &str, clipboard: &str) -> bool {
    use crate::shell::menu;
    let focused = h.ctx.text_edit_focused();
    let item = h.state().menu_item(registry_id);
    let id = item.invocation.id.clone();
    let text = focused && menu::field_takes(&id, false);
    // `AppMenu::sync` keeps these enabled while a text field has the keyboard.
    if !item.enabled && !text {
        return false;
    }
    let g = h.state_mut();
    if !menu::native_menu_runs(&id, focused, || {
        g.workspace
            .accepts_native_menu(g.app.resources(), &item.invocation)
    }) {
        return false;
    }
    if text {
        send(h, menu::text_edit_event(&id, || clipboard.to_owned()));
    } else {
        let inv = bae_ui_motion::menus::clicked(item.invocation, Some(&h.ctx));
        h.state_mut().pending.push(inv);
    }
    true
}

pub(crate) fn send(h: &mut Ui, event: Event) {
    h.input_mut().events.push(event);
    frame(h);
}

/// Several input events in one frame (a busy frame: events piled up).
pub(crate) fn send_batch(h: &mut Ui, events: Vec<Event>) {
    h.input_mut().events.extend(events);
    frame(h);
}

pub(crate) fn key_events(modifiers: Modifiers, key: Key) -> [Event; 4] {
    let k = |pressed| Event::Key {
        key,
        physical_key: Some(key),
        pressed,
        repeat: false,
        modifiers,
    };
    [
        Event::ModifiersChanged(modifiers),
        k(true),
        k(false),
        Event::ModifiersChanged(Modifiers::NONE),
    ]
}

/// A key press (modifiers down, key down, key up, modifiers up), one frame per
/// event, without settling.
pub(crate) fn press(h: &mut Ui, modifiers: Modifiers, key: Key) {
    for e in key_events(modifiers, key) {
        send(h, e);
    }
}

/// A key press, then a few frames.
pub(crate) fn key(h: &mut Ui, modifiers: Modifiers, key: Key) {
    press(h, modifiers, key);
    settle(h);
}

pub(crate) fn cmd(key_: Key) -> (Modifiers, Key) {
    (Modifiers::COMMAND, key_)
}

pub(crate) fn type_text(h: &mut Ui, text: &str) {
    send(h, Event::Text(text.to_owned()));
    settle(h);
}

/// A full IME composition (macOS Pinyin: marked text growing, then dismissed
/// and the chosen characters committed), as egui-winit 0.36 turns winit's
/// `Ime::Preedit` / `Ime::Commit` into egui events.
pub(crate) fn ime_compose(h: &mut Ui, preedit: &[&str], commit: &str) {
    for p in preedit {
        send(
            h,
            Event::Ime(egui::ImeEvent::Preedit {
                text: (*p).to_owned(),
                active_range_chars: Some(0..p.chars().count()),
            }),
        );
    }
    send(
        h,
        Event::Ime(egui::ImeEvent::Preedit {
            text: String::new(),
            active_range_chars: None,
        }),
    );
    send(h, Event::Ime(egui::ImeEvent::Commit(commit.to_owned())));
    settle(h);
}

/// Press the primary button, drag across six frames and release.
pub(crate) fn drag(h: &mut Ui, from: Pos2, to: Pos2, modifiers: Modifiers) {
    send(h, Event::PointerMoved(from));
    send(h, Event::ModifiersChanged(modifiers));
    send(
        h,
        Event::PointerButton {
            pos: from,
            button: PointerButton::Primary,
            pressed: true,
            modifiers,
        },
    );
    for i in 1..=6 {
        let t = i as f32 / 6.0;
        send(h, Event::PointerMoved(from + (to - from) * t));
    }
    send(
        h,
        Event::PointerButton {
            pos: to,
            button: PointerButton::Primary,
            pressed: false,
            modifiers,
        },
    );
    send(h, Event::ModifiersChanged(Modifiers::NONE));
    settle(h);
}

/// Pointer click at `pos` (move, press, release).
pub(crate) fn click_at(h: &mut Ui, pos: Pos2) {
    click_at_mods(h, pos, Modifiers::NONE);
}

pub(crate) fn click_at_mods(h: &mut Ui, pos: Pos2, modifiers: Modifiers) {
    send(h, Event::PointerMoved(pos));
    send(h, Event::ModifiersChanged(modifiers));
    for pressed in [true, false] {
        send(
            h,
            Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed,
                modifiers,
            },
        );
    }
    send(h, Event::ModifiersChanged(Modifiers::NONE));
    settle(h);
}

pub(crate) fn double_click_at(h: &mut Ui, pos: Pos2) {
    // A user pauses between actions: without it the first click of this pair
    // would pair up with a click a few frames earlier.
    pause(h);
    send(h, Event::PointerMoved(pos));
    for pressed in [true, false, true, false] {
        send(
            h,
            Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            },
        );
    }
    settle(h);
}

/// Idle frames worth half a second (egui's double-click window is 0.3 s).
pub(crate) fn pause(h: &mut Ui) {
    for _ in 0..30 {
        frame(h);
    }
}

/// The control labeled `label`; when panels behind the dialog use the same
/// label (the timeline's Zoom), the one nearest the window center, where
/// dialogs open.
pub(crate) fn dialog_control(h: &Ui, label: &str) -> egui::Rect {
    use egui_kittest::kittest::{NodeT as _, Queryable as _};
    let center = egui::pos2(SIZE[0] / 2.0, SIZE[1] / 2.0);
    h.query_all_by_label(label)
        .map(|n| n.rect())
        .min_by(|a, b| {
            let (da, db) = (a.center().distance(center), b.center().distance(center));
            da.total_cmp(&db)
        })
        .unwrap_or_else(|| panic!("no control labeled {label:?}"))
}

/// The control `what` ("Stop", "Remove", "Show in Finder" …) of Render Queue item
/// `number` (1-based): its accessible name is "Render Item N “Comp” · what".
pub(crate) fn queue_control<'a>(
    h: &'a Ui,
    number: usize,
    what: &str,
) -> Option<egui_kittest::Node<'a>> {
    use egui_kittest::kittest::Queryable as _;
    let prefix = format!("Render Item {number} “");
    let suffix = format!("” · {what}");
    h.query_by(move |n| {
        n.label()
            .is_some_and(|l| l.starts_with(&prefix) && l.ends_with(&suffix))
    })
}

/// Chooses `what` ("Remove", "Render Again", "Show in Finder" …) from the
/// right-click menu of Render Queue item `number` (1-based); `false` when the
/// entry is missing or disabled (the menu is closed again).
pub(crate) fn queue_menu(h: &mut Ui, number: usize, what: &str) -> bool {
    use egui_kittest::kittest::{NodeT as _, Queryable as _};
    let row = format!("Render Item {number} “");
    h.query_by(|n| {
        n.label()
            .is_some_and(|l| l.starts_with(&row) && l.ends_with('”') && !l.contains(" · "))
    })
    .unwrap_or_else(|| panic!("no Render Item {number} row"))
    .click_secondary();
    settle(h);
    let entry = h
        .query_all_by_role_and_label(egui::accesskit::Role::Button, bae_ui::tr(what))
        .rfind(|n| !n.accesskit_node().is_disabled());
    let found = match entry {
        Some(entry) => {
            entry.click();
            true
        }
        None => false,
    };
    if !found {
        key(h, Modifiers::NONE, Key::Escape);
    }
    settle(h);
    found
}

/// Where the text `text` was painted in the last frame (first match, inside its
/// clip rect). Finds rows the panels paint themselves (timeline layer names).
/// The Timeline's name column header: "Source Name" (AE's default) or
/// "Layer Name" (after clicking it).
pub(crate) fn timeline_header(h: &Ui) -> Option<Rect> {
    find_text(h, "Source Name").or_else(|| find_text(h, "Layer Name"))
}

pub(crate) fn find_text(h: &Ui, text: &str) -> Option<Rect> {
    find_texts(h, |t| t == text).into_iter().next()
}

/// A panel's anchor text: [`FITTED`] finds the Composition viewer's fitted
/// magnification ("(50%)"), anything else is [`find_text`].
pub(crate) fn find_anchor(h: &Ui, anchor: &str) -> Option<Rect> {
    if anchor == FITTED {
        // The popup shows "47.2 %" like AE; its accessible name says fitted.
        use egui_kittest::kittest::{NodeT as _, Queryable as _};
        return h
            .query_all_by_role(egui::accesskit::Role::ComboBox)
            .find(|n| {
                n.accesskit_node()
                    .label()
                    .is_some_and(|l| l.starts_with('(') && l.ends_with("%)"))
            })
            .map(|n| n.rect());
    }
    find_text(h, anchor)
}

/// The Composition viewer's anchor: its magnification popup while fitted.
pub(crate) const FITTED: &str = "(%)";

/// Every painted text matching `pred`, as visible rects.
pub(crate) fn find_texts(h: &Ui, pred: impl Fn(&str) -> bool) -> Vec<Rect> {
    fn walk(shape: &egui::Shape, clip: Rect, pred: &dyn Fn(&str) -> bool, out: &mut Vec<Rect>) {
        match shape {
            egui::Shape::Text(t) => {
                if pred(t.galley.text()) {
                    let rect = t.galley.rect.translate(t.pos.to_vec2()).intersect(clip);
                    if rect.is_positive() {
                        out.push(rect);
                    }
                }
            }
            egui::Shape::Vec(v) => {
                for s in v {
                    walk(s, clip, pred, out);
                }
            }
            _ => {}
        }
    }
    let mut out = Vec::new();
    for clipped in &h.output().shapes {
        walk(&clipped.shape, clipped.clip_rect, &pred, &mut out);
    }
    out
}

/// Every painted text of the last frame (debugging aid for failures).
pub(crate) fn painted_texts(h: &Ui) -> Vec<String> {
    let mut out = Vec::new();
    visit_painted_text(h, |_, text| out.push(text.galley.text().to_owned()));
    out
}

fn visit_painted_text<State>(
    h: &Harness<'_, State>,
    mut visit: impl FnMut(Rect, &egui::epaint::TextShape),
) {
    fn walk(
        shape: &egui::Shape,
        clip: Rect,
        visit: &mut impl FnMut(Rect, &egui::epaint::TextShape),
    ) {
        match shape {
            egui::Shape::Text(t) => visit(clip, t),
            egui::Shape::Vec(v) => v.iter().for_each(|s| walk(s, clip, visit)),
            _ => {}
        }
    }
    for clipped in &h.output().shapes {
        walk(&clipped.shape, clipped.clip_rect, &mut visit);
    }
}

/// How long a test waits for a picture, a render or a script that draws. The
/// tests share one GPU: Windows' software adapter prepares a large shader for
/// half a minute the first time, and who draws meanwhile waits as long.
pub(crate) const PATIENCE: std::time::Duration = std::time::Duration::from_secs(180);

/// The process-wide GPU for tests (`None` without an adapter), shared with every
/// other GPU test in this binary (#154).
pub(crate) fn gpu() -> Option<Arc<bae_gpu::GpuContext>> {
    bae_gpu::testing::shared_context()
}

/// Whether a motion dialog (Composition Settings …) is open.
pub(crate) fn dialog_open(h: &Ui) -> bool {
    h.state()
        .app
        .resource::<bae_ui_motion::SharedDialogs>()
        .is_some_and(|d| d.is_open())
}

/// New Composition the AE way: Cmd+N opens Composition Settings, Enter (OK)
/// creates the comp with the dialog's settings and opens it.
pub(crate) fn new_comp(h: &mut Ui) {
    let (m, k) = cmd(Key::N);
    key(h, m, k);
    assert!(dialog_open(h), "Cmd+N opened no Composition Settings");
    key(h, Modifiers::NONE, Key::Enter);
    assert!(!dialog_open(h), "Enter did not close Composition Settings");
}

/// OK (Enter) in the motion dialog when one is open: Layer > New > Solid asks
/// for Solid Settings first.
pub(crate) fn confirm_dialog(h: &mut Ui) {
    if dialog_open(h) {
        key(h, Modifiers::NONE, Key::Enter);
        assert!(!dialog_open(h), "Enter did not close the dialog");
    }
}

/// New Solid the AE way: Cmd+Y opens Solid Settings, Enter (OK) creates the
/// solid with the dialog's settings.
pub(crate) fn new_solid(h: &mut Ui) {
    let (m, k) = cmd(Key::Y);
    key(h, m, k);
    assert!(dialog_open(h), "Cmd+Y opened no Solid Settings");
    confirm_dialog(h);
}

/// New comp (Cmd+N, OK) with one layer from `Layer > New > <registry id>`
/// (OK in Solid Settings); returns the harness settled.
pub(crate) fn comp_with(h: &mut Ui, layers: &[&str]) {
    new_comp(h);
    assert!(h.state().active_comp().is_some(), "Cmd+N opened no comp");
    for id in layers {
        assert!(add_layer(h, id), "{id} disabled with a comp open");
        settle(h);
        confirm_dialog(h);
    }
}

/// Adds a layer through the menu item `id`, or, for `shape:rect` /
/// `shape:ellipse`, a shape layer with that path (what BAE's old Layer ▸ New ▸
/// Rectangle / Ellipse made; AE has no such menu items, it draws them with the
/// shape tools). Returns `false` when the menu item is greyed.
pub(crate) fn add_layer(h: &mut Ui, id: &str) -> bool {
    match id.strip_prefix("shape:") {
        Some(shape) => {
            h.state_mut().invoke(Invocation::with_params(
                "motion.new_layer",
                serde_json::json!({ "kind": "shape", "shape": shape }),
            ));
            true
        }
        None => h.state_mut().menu(id),
    }
}

/// Runs this test's body in a child process with `env` set (global UI language,
/// `PATH`), so it cannot disturb the other tests of the binary. In the child
/// (`BAE_ACC_CHILD` set) returns `true` and the caller runs the body.
pub(crate) fn in_child(test: &str, env: &[(&str, &str)]) -> bool {
    in_child_at(test, env, None)
}

/// [`in_child`] with the child's working directory set to `cwd`.
pub(crate) fn in_child_at(test: &str, env: &[(&str, &str)], cwd: Option<&Path>) -> bool {
    if std::env::var_os("BAE_ACC_CHILD").is_some() {
        return true;
    }
    let exe = std::env::current_exe().expect("test executable");
    let mut command = std::process::Command::new(exe);
    if let Some(cwd) = cwd {
        command.current_dir(cwd);
    }
    command
        .args([
            test,
            "--exact",
            "--nocapture",
            "--test-threads=1",
            "--include-ignored",
        ])
        .env("BAE_ACC_CHILD", "1");
    for (k, v) in env {
        command.env(k, v);
    }
    let output = output_within(&mut command, child_limit());
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        output.status.success() && stdout.contains("1 passed"),
        "child test {test} failed:\n{stdout}\n{stderr}"
    );
    false
}

/// How long a child may take: ten minutes where eight threads run at once, longer in
/// proportion on a smaller machine. (On GitHub's Intel Mac, four slow cores, the four
/// parts of the menu's test needed more than ten.)
fn child_limit() -> std::time::Duration {
    let threads = std::thread::available_parallelism().map_or(4, |n| n.get() as u64);
    std::time::Duration::from_secs(600 * 8 / threads.clamp(2, 8))
}

/// `Command::output` (stdin closed, output captured) that fails the test, and
/// kills the process, if it has not exited within `limit`: a hang then fails
/// with a message instead of holding the CI job until its own limit.
pub(crate) fn output_within(
    command: &mut std::process::Command,
    limit: std::time::Duration,
) -> std::process::Output {
    use std::process::Stdio;
    let child = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap_or_else(|e| panic!("run {command:?}: {e}"));
    let pid = child.id();
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(child.wait_with_output());
    });
    match rx.recv_timeout(limit) {
        Ok(output) => output.unwrap_or_else(|e| panic!("wait for {command:?}: {e}")),
        Err(_) => {
            let _ = std::process::Command::new("kill")
                .args(["-9", &pid.to_string()])
                .status();
            panic!("{command:?} still running after {limit:?}");
        }
    }
}

/// A path under the temp dir with spaces and Chinese characters.
pub(crate) fn tricky_dir(root: &Path) -> PathBuf {
    let dir = root.join("验收 测试 folder").join("工程 文件");
    std::fs::create_dir_all(&dir).unwrap();
    dir
}
