//! The desktop shell: one winit window, the shared GPU context, egui on top.
//!
//! * The window's [`GpuContext`] is the process-wide one: it is inserted into the
//!   [`App`] as an `Arc<GpuContext>` resource and the egui renderer, the
//!   compositor and plugins all use its device.
//! * Redraws are event driven ([`ControlFlow::Wait`]): a frame is produced only
//!   for input, egui repaint requests (animations, async work) or window
//!   changes, so an idle window uses ~0% CPU.
//! * `--smoke-test N` renders N frames as fast as possible and exits 0; when the
//!   window cannot present (occluded, headless CI desktop) frames are rendered
//!   offscreen so the test still exercises the full UI path.
//! * File commands (new / open / close / save / save as) run through
//!   [`crate::files`] with the native dialogs ([`dialogs::Native`]); closing the
//!   window or quitting asks about unsaved changes first. `bae <project>` opens a
//!   project at startup.
//!
//! See `docs/spec/app-shell.md`.

mod aex_dialog;
pub(crate) mod builtin_scripts;
#[cfg(any(target_os = "macos", windows))]
mod caps_lock;
mod cep_cut;
#[cfg(any(target_os = "macos", windows))]
mod cep_views;
mod dialogs;
mod floating;
#[cfg(any(target_os = "macos", windows))]
mod font_changes;
#[cfg(any(target_os = "macos", windows, test))]
mod import_options;
#[cfg(target_os = "macos")]
mod mac_cursor;
#[cfg(target_os = "macos")]
mod mac_panels;
#[cfg(target_os = "macos")]
mod mac_quit;
pub(crate) mod menu;
mod native_menus;
mod numpad;
#[cfg(target_os = "macos")]
mod open_documents;
mod play_report;
mod pointer_size;
mod project_read;
#[cfg(any(windows, test))]
mod save_guard;
mod script_bindings;
pub(crate) mod system_color;
mod upkeep;
#[cfg(windows)]
mod win_dpi;
#[cfg(windows)]
mod win_import;
#[cfg(any(windows, test))]
mod win_keys;
#[cfg(windows)]
mod win_menu_colors;
#[cfg(windows)]
mod win_save;
mod window_state;

// The menu acceptance tests check the same labels as the native menu.
#[cfg(all(test, any(target_os = "macos", windows)))]
pub(crate) use menu::undo_redo_text;

use std::process::ExitCode;
use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::i18n::tr;
use anyhow::Context as _;
use bae_app::{App, AppBuilder, AppModule};
use bae_gpu::viewport::{ViewportTextureId, ViewportTextureRegistry};
use bae_gpu::{
    DeviceLostSubscription, GpuContext, GpuContextDescriptor, GpuError, PresentModePreference,
    SurfaceColorPreference, SurfaceOptions, WindowSurface, wgpu,
};
use bae_platform::single_instance::SingleInstanceError;
use bae_platform::{AppDirs, GlobalOptions, SettingsFile, SingleInstance, clipboard, crash};
use winit::application::ApplicationHandler;
use winit::event::WindowEvent;
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopClosed, EventLoopProxy};
use winit::window::{Window, WindowId};

use crate::document::{Document, Outcome};
use crate::files::{self, CommitGate, FileDialogs, NoDialogs};
use crate::ui::{
    self, PendingAlert, PlaceholderViewer, StatusInfo, UiOutput, UiRenderer, Workspace,
};
use bae_ui::Invocation;
use bae_ui::action::ids;
use bae_ui::dialog::{Alert, AlertButton, AlertKind};

/// The status bar's Cancel while a save runs.
const CANCEL_SAVE: &str = "file.cancel_save";
/// The alert after a failed GPU allocation.
pub(crate) const GPU_LOST_NOTICE: &str = "The graphics card stopped responding. BAE reconnected to it; your project is unchanged and cached frames were dropped.";
/// Other programs have the graphics card's memory, and BAE gave some back for them.
pub(crate) const CROWDED_NOTICE: &str = "Other programs have {others} of the graphics card's {total} of memory. BAE takes less for now and is slower.";
/// The same, where the program that has most is known.
pub(crate) const CROWDED_BY_NOTICE: &str = "Other programs have {others} of the graphics card's {total} of memory, {program} the most ({most}). BAE takes less for now and is slower.";
pub(crate) const GPU_MEMORY_NOTICE: &str = "Not enough graphics memory: BAE draws with less at a time, which is slower, and leaves out what it cannot draw. Your project is safe and can be saved.";
use bae_ui::history::HistoryLog;
use window_state::{WindowState, WorkbenchSettings};

/// [`CROWDED_NOTICE`] with its numbers.
fn crowded_notice(crowded: &bae_media::memory::Crowded) -> String {
    let gb = |bytes: u64| format!("{:.1} GB", bytes as f64 / (1u64 << 30) as f64);
    let text = match &crowded.most {
        Some((program, most)) => tr(CROWDED_BY_NOTICE)
            .replace("{program}", program)
            .replace("{most}", &gb(*most)),
        None => tr(CROWDED_NOTICE).to_owned(),
    };
    text.replace("{others}", &gb(crowded.others))
        .replace("{total}", &gb(crowded.total))
}

/// The shell's app module (depends on the GPU module).
#[derive(Debug, Default)]
pub struct ShellModule;

impl AppModule for ShellModule {
    fn name(&self) -> &str {
        "bae-shell"
    }

    fn build(&self, app: &mut AppBuilder) {
        app.add_module(bae_gpu::GpuModule);
        app.add_module(bae_ui::UiModule);
        if app.resource::<bae_ui::files::ProjectFile>().is_none() {
            app.insert_resource(bae_ui::files::ProjectFile::default());
        }
        script_bindings::install(app);
        // Agent panels: tool-call log and proposals (bae-agent, workstream 17).
        // The MCP endpoint agents connect to (started by the shell).
        let audit = Arc::new(bae_agent::AuditLog::new());
        let service = Arc::new(crate::agent_host::AgentService::new(audit.clone()));
        let taken = Arc::new(crate::agent_feed::TakeOvers::default());
        let feed: Arc<dyn bae_ui::agent::AgentFeed> = Arc::new(
            crate::agent_feed::BaeAgentFeed::new(audit.clone())
                .with_endpoint(service.clone())
                .with_take_overs(taken.clone())
                .with_crafts(app.registry::<dyn bae_ui::Craft>()),
        );
        app.insert_resource(taken);
        app.insert_resource(audit);
        app.insert_resource(service);
        app.insert_resource(feed);
        // File ▸ Collaborate: the shared project's state in the toolbar.
        app.insert_resource(crate::collab::SharedSync::default());
        // Whose pointer is where (others on a shared project, agents).
        app.insert_resource(bae_ui::pointers::Pointers::default());
        // The names people go by, for notices, summaries and the panels.
        app.insert_resource(bae_ui::history::AuthorNames::default());
        // The switch that greys what would change a project the user may
        // only read (menus, panel values, viewer tools).
        app.insert_resource(bae_ui::ProjectReadOnly::default());
        let badge: Arc<dyn bae_ui::ToolbarBadge> =
            Arc::new(crate::collab::Badge(app.registry::<dyn bae_ui::Craft>()));
        app.insert_resource(badge);
        // The menus every program has. (A module registers those of its own.)
        bae_ui::menu::register_mnemonics(&[
            ("文件", 'F'),
            ("编辑", 'E'),
            ("视图", 'V'),
            ("帮助", 'H'),
        ]);
    }

    fn finish(&self, app: &mut AppBuilder) {
        // After Effects' script panels and extensions work on compositions.
        let crafts = app.registry::<dyn bae_ui::Craft>();
        if crafts.contains(bae_ui::workspace::MOTION) {
            builtin_scripts::register(app);
            crate::cep::install(app);
        }
        #[cfg(target_os = "macos")]
        let _ = app.register_arc::<dyn bae_gpu::WarmUp>(
            "bae.macos.notifications",
            Arc::new(mac_panels::NotificationWarmUp),
        );
        ui::register_panels(app);
        bae_ui_panels::project::elsewhere::register(app);
        // BAE's own menu entries (History and Agent panels, Agent workspace),
        // registered next to the AE menus the motion workspace contributes.
        let owner = app.current_owner();
        let menu = app.registry::<bae_ui::MenuItemSpec>();
        // Of what this program has: BAI and BPR lack some panels and the workspace.
        let panels = app.registry::<bae_ui::PanelKind>();
        let workspaces = app.registry::<bae_ui::WorkspacePreset>();
        let there = |item: &bae_ui::MenuItemSpec| match item.params["id"].as_str() {
            Some(id) if item.action == ids::OPEN_PANEL => panels.contains(id),
            Some(id) if item.action == ids::SWITCH_WORKSPACE => workspaces.contains(id),
            _ if item.action == crate::updates::CHECK => crate::updates_itself(),
            _ => true,
        };
        menu.batch(|tx| {
            for (id, item) in menu::extra_items() {
                if !tx.contains(id) && there(&item) {
                    let _ = tx.register(owner.clone(), id, item);
                }
            }
        });
    }
}

/// English titles of the shell's menu items and their menu path (i18n test).
#[cfg(test)]
pub fn file_menu_titles() -> Vec<String> {
    menu::extra_items()
        .into_iter()
        .flat_map(|(_, spec)| {
            spec.path
                .iter()
                .cloned()
                .chain([spec.title.clone()])
                .collect::<Vec<_>>()
        })
        .collect()
}

/// What the user has selected in the workspaces of `craft`, for agents (`selection_get`).
fn agent_selection(craft: &str, s: bae_ui::Selection) -> bae_agent::Selection {
    use bae_ui::Part;
    let mut out = bae_agent::Selection {
        time: s.time,
        ..Default::default()
    };
    let mut drawing = bae_agent::DrawingSelection::default();
    let mut sequence = bae_agent::SequenceSelection::default();
    for part in s.parts {
        match part {
            Part::Item(p) => out.project_items.push(p),
            Part::Effect(p) => out.effects.push(p),
            Part::Property(p, attr) => out.properties.push((p, attr)),
            Part::Keyframe(p, attr, time) => out.keyframes.push((p, attr, time)),
            Part::Layer(p) => out.layers.push(p),
            Part::Object(p) => drawing.objects.push(p),
            Part::Artboard(p) => drawing.artboards.push(p),
            Part::Anchor {
                path,
                outline,
                point,
            } => drawing.anchors.push((path, outline, point)),
            Part::Clip(p) => sequence.clips.push(p),
            Part::Edit { clip, end } => sequence.edits.push((clip, end == bae_ui::ClipEnd::Out)),
            Part::Transition(p) => sequence.transitions.push(p),
            Part::Track(p) => sequence.tracks.push(p),
            // Agents have no name for it yet.
            _ => {}
        }
    }
    match craft {
        bae_ui::workspace::DRAW => {
            drawing.path = s.open;
            out.drawing = Some(drawing);
        }
        bae_ui::workspace::EDIT => {
            sequence.path = s.open;
            out.sequence = Some(sequence);
        }
        _ => out.comp = s.open,
    }
    out
}

/// Events delivered to the event loop from other threads.
#[derive(Debug)]
enum UserEvent {
    /// egui asked for a repaint after `delay`.
    Repaint {
        delay: Duration,
    },
    CacheVolume {
        dir: std::path::PathBuf,
        free: u64,
    },
    /// A native menu item was chosen; with the modifiers of the key press when
    /// its key equivalent fired ([`menu::key_equivalent_modifiers`]).
    Menu(muda::MenuEvent, Option<egui::Modifiers>),
    /// The GPU device was lost (not destroyed on purpose).
    DeviceLost,
    /// A screen reader or UI automation client asked for the accessibility
    /// tree or for an action (accesskit).
    AccessKit(egui_winit::accesskit_winit::Event),
    /// Files to open from outside: Finder (double-click, Dock drop, `open`,
    /// see `open_documents`) or a later launch of BAE (Explorer, the command
    /// line), which hands them over and exits. Empty: just come forward.
    OpenFiles(Vec<std::path::PathBuf>),
    #[cfg(target_os = "macos")]
    Render(bae_ui_motion::render_queue::RenderEvent),
    /// macOS wants BAE to quit, and there is something to ask ([`mac_quit`]).
    #[cfg(target_os = "macos")]
    Quit,
    /// An agent's tool calls wait in the MCP mailbox (`agent_host`).
    Agent,
    /// Illustrator's transfer panel wants something of the document.
    Illustrator(crate::illustrator_link::Ask),
    /// The shared folder's link wants a pump (`collab`).
    Sync,
    /// The default app for After Effects projects was read (Preferences ▸
    /// File Association).
    AepDefault(crate::file_association::AepDefault),
    /// There is something new about a new version of BAE ([`crate::updates`]).
    Updates,
    /// Plug-ins and scripts lie where BAE does not look for them.
    Misplaced(crate::misplaced::Misplaced),
    /// The plug-in and script folders were read, or searched again (Preferences).
    Folders(crate::folders::Told),
    AexDialog(Box<Result<bae_aex::effect::dialog::Changes, String>>),
    /// An AE plug-in waits for a script to be run ([`bae_aex::effect::scripts`]): that is
    /// done with the idle time after every event.
    AexScript,
    /// An AE plug-in's answer to a change of the user's, and the undo step of it.
    AexAnswer(
        Box<Result<bae_aex::effect::dialog::Changes, String>>,
        Option<bae_model::UndoGroup>,
    ),
    /// An action from another thread (a script's `app.quit()`).
    Invoke(Invocation),
    /// The recent projects that exist, for File ▸ Open Recent.
    Recent(Vec<std::path::PathBuf>),
    /// The project opened or saved now, for macOS's own list.
    #[cfg(target_os = "macos")]
    NoteRecent(open_documents::Recent),
}

impl From<egui_winit::accesskit_winit::Event> for UserEvent {
    fn from(event: egui_winit::accesskit_winit::Event) -> Self {
        UserEvent::AccessKit(event)
    }
}

pub(crate) fn media_folders(
    p: &bae_prefs::Preferences,
    root: &std::path::Path,
) -> bae_media::conform::CacheFolders {
    let folder = |key| {
        if p.str(key).is_empty() {
            root.to_owned()
        } else {
            std::path::PathBuf::from(p.str(key))
        }
    };
    bae_media::conform::CacheFolders::new(
        &folder("disk.media_cache_database_folder"),
        &folder("disk.media_cache_folder"),
    )
}

/// Quit, then start again in Safe Mode (installed plugins off).
fn restart_in_safe_mode() -> Invocation {
    Invocation::with_params(ids::QUIT, serde_json::json!({ "restart_safe": true }))
}

fn measure_cache_volume(proxy: Proxy, dir: std::path::PathBuf) {
    let _ = std::thread::Builder::new()
        .name("bae-cache-volume".into())
        .spawn(move || {
            if let Some(free) = bae_platform::disk::available_bytes(&dir) {
                let _ = proxy.send_event(UserEvent::CacheVolume { dir, free });
            }
        });
}

/// Looks for plug-ins and scripts in the wrong place, once BAE has started.
fn look_for_misplaced(proxy: Proxy, dirs: AppDirs) {
    let looked = std::thread::Builder::new()
        .name("bae-misplaced".into())
        .spawn(move || {
            std::thread::sleep(Duration::from_secs(3));
            if let Some(found) = crate::misplaced::Misplaced::find_untold(&dirs) {
                let _ = proxy.send_event(UserEvent::Misplaced(found));
            }
        });
    if let Err(e) = looked {
        tracing::warn!("not looked for plug-ins in the wrong place: {e}");
    }
}

/// A smoke test stops as failed if no frame completes for this long.
const SMOKE_STALL_TIMEOUT: Duration = Duration::from_secs(20);
/// Live-resize mode ends this long after the last `Resized` event.
const LIVE_RESIZE_SETTLE: Duration = Duration::from_millis(250);
/// Preferences ▸ Project ▸ Collaboration: how long a collaborator is away
/// before a shared folder's logs of theirs are cleaned up (off: never).
fn apply_collab_prefs(document: &mut Document, prefs: &bae_prefs::Preferences) {
    use bae_prefs::keys;
    let days = prefs.int(keys::DEPARTED_DAYS).max(1) as u64;
    document.set_departed_after(
        prefs
            .bool(keys::CLEAN_DEPARTED)
            .then(|| Duration::from_secs(days * 24 * 3600)),
    );
}

/// Preferences ▸ Project ▸ Version History on the open project's
/// automatic snapshots.
fn apply_version_prefs(document: &Document, prefs: &bae_prefs::Preferences) {
    use bae_prefs::keys;
    document.versions().lock().apply_prefs(
        prefs.bool(keys::AUTO_SNAPSHOTS),
        prefs.int(keys::AUTO_SNAPSHOT_MINUTES).max(1) as u64,
        prefs.str(keys::KEEP_SNAPSHOTS) == "all",
    );
}

/// A shared project's link is pumped at least this often (`collab`).
const SYNC_FALLBACK: Duration = Duration::from_secs(1);
/// Others' edits wait this long for the frame that shows those before them; a
/// window nobody sees draws none.
const SHOWN_WITHIN: Duration = Duration::from_millis(50);
/// A playhead that only moved is sent to the others at most this often.
const PRESENCE_TIME_STEP: Duration = Duration::from_millis(250);
/// How often a pointer that only moved goes out through a hub (25 a second)
/// and into a shared folder (about 3 a second; the others glide between).
const POINTER_STEP_HUB: Duration = Duration::from_millis(40);
const POINTER_STEP_FOLDER: Duration = Duration::from_millis(300);
/// The property last changed counts as being edited this long.
const EDITING_SHOWN_FOR: Duration = Duration::from_secs(10);
/// How long file commands wait for the frame that commits a value being typed
/// before they run anyway (a window that does not redraw, e.g. minimized).
const COMMIT_WAIT: Duration = Duration::from_millis(300);
/// How often device recovery is attempted before giving up.
const MAX_DEVICE_RECOVERIES: u32 = 3;

/// The single-instance lock and channel of the GUI, in the program's own state folder:
/// each program runs once, and all of them at the same time.
const INSTANCE: &str = "bae-gui";

/// Runs the GUI until the window closes. Returns the process exit code.
pub fn run(mut app: App, global: &GlobalOptions, prefs: Arc<bae_prefs::PrefsStore>) -> ExitCode {
    // The UI's system fonts load while the window and GPU are being set up.
    bae_ui::theme::prefetch_system_ui_fonts();
    crate::i18n::init_from_env();
    let dirs = app.resource::<AppDirs>().cloned();

    // One GUI per user, except for smoke tests (CI, or next to a running instance).
    let mut instance = match (&dirs, global.smoke_test) {
        (Some(dirs), None) => match SingleInstance::acquire(&dirs.state, INSTANCE) {
            Ok(guard) => Some(guard),
            Err(SingleInstanceError::AlreadyRunning { pid }) => {
                // AE's single instance: the running one opens the projects
                // (asking about its unsaved changes) and comes forward.
                let forwarded = global
                    .open
                    .iter()
                    .map(std::path::absolute)
                    .collect::<std::io::Result<Vec<_>>>()
                    .and_then(|paths| {
                        let paths = crate::elsewhere::with_show(paths, global.show.as_deref());
                        bae_platform::single_instance::forward(&dirs.state, INSTANCE, &paths)
                    });
                return match forwarded {
                    Ok(()) => ExitCode::SUCCESS,
                    Err(error) => {
                        let pid = pid.map(|p| format!(" (pid {p})")).unwrap_or_default();
                        eprintln!(
                            "{} is already running{pid} and did not answer: {error}",
                            bae_platform::product().name
                        );
                        ExitCode::FAILURE
                    }
                };
            }
            Err(error) => {
                tracing::warn!("single-instance check skipped: {error}");
                None
            }
        },
        _ => None,
    };

    let mut builder = EventLoop::<UserEvent>::with_user_event();
    #[cfg(windows)]
    {
        use winit::platform::windows::EventLoopBuilderExtWindows as _;
        builder.with_msg_hook(win_keys::hook());
    }
    let event_loop = match builder.build() {
        Ok(event_loop) => event_loop,
        Err(error) => {
            tracing::error!("cannot create the event loop: {error}");
            eprintln!(
                "{}: cannot open a window: {error}",
                bae_platform::product().binary
            );
            return ExitCode::FAILURE;
        }
    };
    let proxy = event_loop.create_proxy();
    {
        let proxy = proxy.clone();
        muda::MenuEvent::set_event_handler(Some(move |event| {
            let keys = menu::key_equivalent_modifiers();
            let _ = proxy.send_event(UserEvent::Menu(event, keys));
        }));
    }
    // Whether this version is new, waits for a newer one, or has to make room for the old one
    // again: before there is a window. (Not another BAE beside the one that runs.)
    let updates = match (&dirs, &instance) {
        (Some(dirs), Some(_)) if crate::updates_itself() => {
            let proxy = std::sync::Mutex::new(proxy.clone());
            let changed = move || drop(proxy.lock().unwrap().send_event(UserEvent::Updates));
            match crate::updates::Updates::start(
                crate::this_product(),
                dirs,
                prefs.clone(),
                changed,
            ) {
                Ok(updates) => Some(updates),
                Err(crate::updates::GoesBack) => return ExitCode::SUCCESS,
            }
        }
        _ => None,
    };
    if let Some(instance) = &mut instance {
        let proxy = std::sync::Mutex::new(proxy.clone());
        let served = instance.serve(move |paths| {
            let proxy = proxy.lock().unwrap();
            let _ = proxy.send_event(UserEvent::OpenFiles(paths));
        });
        if let Err(error) = served {
            tracing::warn!("projects opened while BAE runs cannot reach it: {error}");
        }
    }
    // After the event loop exists (it registers winit's app delegate class), before
    // `run_app` (so a project double-clicked to launch BAE is not missed).
    #[cfg(target_os = "macos")]
    {
        let render_proxy = proxy.clone();
        app.insert_resource(bae_ui_motion::render_queue::RenderFeedback(Arc::new(
            move |event| {
                let _ = render_proxy.send_event(UserEvent::Render(event));
            },
        )));
        font_changes::watch();
        let quit_proxy = proxy.clone();
        mac_quit::install(move || {
            let _ = quit_proxy.send_event(UserEvent::Quit);
        });
        let proxy = std::sync::Mutex::new(proxy.clone());
        open_documents::install(move |paths| {
            let proxy = proxy.lock().unwrap();
            let _ = proxy.send_event(UserEvent::OpenFiles(paths));
        });
    }

    let window_file = dirs
        .as_ref()
        .map(|dirs| SettingsFile::<WindowState>::new(dirs.state_file(window_state::FILE_NAME)));
    let window_state = window_file
        .as_ref()
        .map(|file| file.load().value)
        .unwrap_or_default();
    // Smoke tests always start from the default layout and never save it.
    let workbench_file = dirs
        .as_ref()
        .filter(|_| global.smoke_test.is_none())
        .map(|dirs| {
            SettingsFile::<WorkbenchSettings>::new(
                dirs.state_file(window_state::WORKBENCH_FILE_NAME),
            )
        });
    let loaded = workbench_file.as_ref().map(|file| file.load());
    let mut workbench_state = loaded.map(|l| l.value.0).unwrap_or_default();
    // The first time: the program's own workspace.
    let own = || bae_platform::product().workspace.to_owned();
    workbench_state.active.get_or_insert_with(own);
    let mut document = Document::new(app.resource::<Arc<HistoryLog>>().cloned());
    document.add_module_commands(&app);
    {
        // A rollback's version made on another thread: applied on the next
        // turn of the event loop (`Shell::poll_restore`).
        let proxy = std::sync::Mutex::new(proxy.clone());
        let wake: Arc<dyn Fn() + Send + Sync> = Arc::new(move || {
            let _ = proxy.lock().unwrap().send_event(UserEvent::Sync);
        });
        document.set_restore_wake(wake.clone());
        // Saving goes on while the user does ([`Shell::poll_save`]).
        if global.smoke_test.is_none() {
            document.save_on_worker(wake.clone());
            // Projects whose last edits an earlier run could not put into their
            // files get them now.
            if let Some(dirs) = app.resource::<AppDirs>() {
                let file = dirs.state_file(crate::document::put_away::FILE_NAME);
                let pending = crate::document::put_away::Pending::in_file(file);
                document.put_away_with(pending, wake);
            }
        }
    }
    // The Version History panel reads the open project's versions.
    app.insert_resource(document.versions().clone());
    if let Some(dirs) = app.resource::<AppDirs>() {
        document.set_blocks_folder(prefs.current().scratch_dir(&dirs.cache));
    }
    if app.resource::<bae_blocks::OpenBlocks>().is_none() {
        app.insert_resource(document.open_blocks());
    }
    apply_version_prefs(&document, &prefs.current());
    // `bae <project>`: open it now. One project at a time, like AE.
    let mut startup_error = None;
    let settings = prefs.current();
    let startup = global.open.first().map(|p| p.as_path()).or_else(|| {
        if global.safe_mode {
            None
        } else {
            files::template_path(&settings)
        }
    });
    // `bae Film.aep` (and double-clicking one): read like File > Open
    // Project, on a worker once the window is up. (Another program's in a package to try, too:
    // the user hears that it is a copy.)
    let startup_ae = global
        .open
        .first()
        .filter(|p| {
            files::opens_as_ae(p) || files::opens_as_premiere(p) || bae_host::files::leaves_alone(p)
        })
        .map(|p| open_files_invocation(std::slice::from_ref(p)));
    if let Some(path) = startup.filter(|_| startup_ae.is_none()) {
        if global.open.len() > 1 {
            tracing::warn!("only the first project is opened: {}", path.display());
        }
        let result = if global.open.is_empty() {
            Document::load_template(path).map(|opened| document.replace(opened))
        } else {
            document.open(path)
        };
        match result {
            Ok(()) => {
                if global.smoke_test.is_none()
                    && let Some(path) = document.location()
                {
                    if let Some(dirs) = app.resource::<AppDirs>() {
                        crate::recent::note(dirs, path);
                    }
                    #[cfg(target_os = "macos")]
                    if let Some(project) = open_documents::recent(path) {
                        open_documents::note_recent(&project);
                    }
                }
                tracing::info!("opened {}", path.display());
                crate::view_state::restore(&app, &document);
            }
            // A missing template at startup: the blank project, without a
            // dialog on every launch (File > New Project says why).
            Err(error) if global.open.is_empty() && global.smoke_test.is_none() => {
                tracing::warn!(
                    "project template not loaded: {}",
                    crate::file_error::describe_open(path, &error)
                );
            }
            Err(error) if global.smoke_test.is_some() => {
                eprintln!(
                    "{}: {}",
                    bae_platform::product().binary,
                    crate::file_error::describe_open(path, &error)
                );
                return ExitCode::FAILURE;
            }
            Err(error) => {
                let message = format!(
                    "{}\n\n{}",
                    crate::i18n::tr("Could not open the project."),
                    crate::file_error::describe_open(path, &error)
                );
                startup_error = Some((path.to_owned(), message));
            }
        }
    }
    prefs.update_capacity(bae_platform::memory::total_bytes(), None);
    app.insert_resource(prefs.clone());
    if let Some(dirs) = dirs.as_ref().filter(|_| global.smoke_test.is_none()) {
        let root = dirs.cache.clone();
        let cache = Arc::new(bae_media::conform::ConformedAudio::new(media_folders(
            &prefs.current(),
            &root,
        )));
        let weak = Arc::downgrade(&cache);
        prefs.subscribe(move |p| {
            if let Some(cache) = weak.upgrade() {
                cache.configure(media_folders(p, &root));
            }
        });
        app.insert_resource(cache);
        measure_cache_volume(
            Proxy::new(proxy.clone()),
            prefs.current().preview_cache_dir(&dirs.cache),
        );
        app.insert_resource(bae_ui_panels::disk_frames::DiskFrames::new(
            dirs.cache.clone(),
            &prefs,
        ));
    }
    app.insert_resource(bae_ui::keylocks::KeyLocks::default());
    let project_file = app
        .resource::<bae_ui::files::ProjectFile>()
        .expect("script project location");
    document.tell(project_file);
    crate::i18n::apply_setting(prefs.current().str(bae_prefs::keys::LANGUAGE));
    bae_ui::settings::apply(&prefs.current());
    document.set_undo_limit(prefs.current().levels_of_undo());
    document.set_display_name(prefs.current().str(bae_prefs::keys::COLLABORATOR_NAME));
    apply_collab_prefs(&mut document, &prefs.current());
    let mut workspace = Workspace::new(&mut app, workbench_state);
    workspace.restore_project_workspace(&document);
    #[cfg(target_os = "macos")]
    workspace.set_standard_system_shortcuts(
        prefs.current().bool("composition.use_system_shortcut_keys"),
    );
    workspace.set_extra_commands(document.command_titles());
    // The last session crashed: Crash Repair Options come first (Home after).
    let mut crash_copy = None;
    if global.smoke_test.is_none()
        && let Some(crash) = app.remove_resource::<crate::emergency::PreviousCrash>()
    {
        crash_copy.clone_from(&crash.copy);
        workspace.offer_crash_repair(crash.copy);
    }
    if startup.is_none() && global.smoke_test.is_none() && !global.safe_mode {
        workspace.start_without_project();
    }

    let folders = crate::folders::Searcher::new(&app, {
        let proxy = Proxy::new(proxy.clone());
        move |told| {
            let _ = proxy.send_event(UserEvent::Folders(told));
        }
    });
    if let Some(folders) = folders.clone() {
        prefs.subscribe(move |p| {
            let now = crate::folders::added(p);
            if now != bae_aex::added_folders() {
                folders.search(now);
            }
        });
    }
    let mut shell = Shell {
        aex_dialog: false,
        folders,
        folders_tried: false,
        aex_questions: None,
        app,
        proxy: Proxy::new(proxy),
        smoke: global.smoke_test.map(SmokeTest::new),
        play_report: play_report::PlayReport::from_env(),
        window_file,
        window_state,
        menu: None,
        workspace,
        workbench_file,
        document,
        startup_error,
        window_title: String::new(),
        pending: Vec::new(),
        viewer: None,
        view: None,
        floats: Default::default(),
        redrawn: false,
        pressed_in: None,
        dragging: false,
        native_menus: Vec::new(),
        native_menu_shown: None,
        repaint_at: None,
        heard: None,
        last_present: None,
        to_show: None,
        last_resize: None,
        recoveries: 0,
        gate: CommitGate::default(),
        gate_deadline: None,
        ui_passes: 0,
        accesskit_active: false,
        exit_code: ExitCode::SUCCESS,
        restart: false,
        restart_safe: false,
        restart_updated: false,
        prefs_generation: prefs.generation(),
        prefs,
        menu_lang: bae_ui::i18n::lang(),
        menu_registry_generation: 0,
        menu_craft: String::new(),
        menu_items: Default::default(),
        menu_made: Default::default(),
        autosave: crate::autosave::AutoSave::default(),
        ask_about_left: false,
        saving: None,
        after_save: None,
        emergency: None,
        agents: None,
        illustrator: None,
        works: Default::default(),
        frame_shown: false,
        turned: None,
        covered: false,
        drawing: Duration::ZERO,
        reading: None,
        join_read: false,
        asked: global.show.as_deref().and_then(|what| {
            let place = std::path::absolute(global.open.first()?).ok()?;
            let what = bae_model::PrimPath::new(what).ok()?;
            Some(crate::elsewhere::Asked::new(what, place))
        }),
        merging: None,
        merge_preview: None,
        lines_menu: None,
        presence_sent: None,
        presence_due: None,
        solo_on_network: false,
        agent_pointers: crate::collab::AgentPointers::default(),
        editing_told: crate::collab::EditingTold::default(),
        editing_notice_at: None,
        plugin_failures: Default::default(),
        misplaced: None,
        collab_client: None,
        #[cfg(any(target_os = "macos", windows))]
        cep: Default::default(),
        #[cfg(any(target_os = "macos", windows))]
        cep_synced: 0,
        #[cfg(any(target_os = "macos", windows))]
        cep_host: None,
        #[cfg(any(target_os = "macos", windows))]
        cep_sessions: Default::default(),
    };
    shell.pending.extend(startup_ae.flatten());
    shell.workspace.updates = updates;
    if let Some(discovery) = shell.app.resource::<Arc<crate::cep::Discovery>>() {
        discovery.log();
    }
    if global.smoke_test.is_none() {
        #[cfg(any(target_os = "macos", windows))]
        {
            let proxy = std::sync::Mutex::new(shell.proxy.clone());
            bae_aex::effect::scripts::run_here(move || {
                let _ = proxy.lock().unwrap().send_event(UserEvent::AexScript);
            });
        }
        let proxy = std::sync::Mutex::new(shell.proxy.clone());
        shell.autosave = crate::autosave::AutoSave::new(crate::autosave::untitled_folder(
            &shell.app,
        ))
        .on_worker(Arc::new(move || {
            let _ = proxy.lock().unwrap().send_event(UserEvent::Sync);
        }));
        if let Some(dirs) = shell.app.resource::<AppDirs>() {
            let note = dirs.state_file(crate::autosave::left::FILE_NAME);
            shell.ask_about_left = crash_copy.is_none();
            crate::autosave::own::noted_in(dirs.state_file(crate::autosave::own::FILE_NAME));
            let ended_badly = crate::session::ended_badly();
            let autosave = std::mem::take(&mut shell.autosave);
            shell.autosave = autosave.noted_in(note, crash_copy, ended_badly);
        }
        if let Some(path) = global.open.first() {
            shell.opened(path);
        }
        // (BAI's and BPR's files are not registered yet.)
        if *bae_platform::product() == bae_platform::BAE {
            crate::file_association::register_open_with();
        }
        if let Some(dirs) = shell.app.resource::<AppDirs>() {
            crate::elsewhere::remember_this(dirs);
            look_for_misplaced(shell.proxy.clone(), dirs.clone());
        }
        shell.start_agent_endpoint();
        // Illustrator's panel puts artwork into a composition.
        if shell.workspace.crafts().contains(bae_ui::workspace::MOTION) {
            shell.start_illustrator_link();
        }
        shell.emergency = Some(crate::emergency::Emergency::install(
            crate::headless::recovery_dir(&shell.app),
        ));
    }
    if let Err(error) = event_loop.run_app(&mut shell) {
        tracing::error!("event loop error: {error}");
        return ExitCode::FAILURE;
    }
    muda::MenuEvent::set_event_handler(None::<fn(muda::MenuEvent)>);
    crate::recent::finish();
    let exit_code = shell.exit_code;
    let updates = shell.workspace.updates.take();
    if shell.restart_updated
        && let Some(updates) = updates.as_ref().filter(|u| u.waits())
    {
        let project = shell.document.location().map(std::path::Path::to_owned);
        let away = shell.document.take_put_away();
        drop(shell);
        // (It waits until this process has ended, with all it still writes.)
        if let Err(problem) = updates.finish(true, project.clone()) {
            tracing::error!("the new version is not installed: {problem:?}");
            rfd::MessageDialog::new()
                .set_title(bae_platform::product().name)
                .set_description(problem.sentence())
                .show();
            drop(instance);
            let again = std::env::current_exe()
                .and_then(|exe| std::process::Command::new(exe).args(project).spawn());
            if let Err(error) = again {
                tracing::error!("cannot start again: {error}");
            }
        }
        away.wait();
        return exit_code;
    }
    if shell.restart || shell.restart_safe {
        let safe = shell.restart_safe;
        let project = shell.document.location().map(std::path::Path::to_owned);
        let away = shell.document.take_put_away();
        drop(shell);
        drop(instance);
        let launched = std::env::current_exe().and_then(|exe| {
            let mut command = std::process::Command::new(exe);
            if safe {
                command.arg("--safe-mode");
            }
            command.args(project).spawn()
        });
        // The window is gone: the system's message box says why.
        if let Err(error) = launched {
            rfd::MessageDialog::new()
                .set_title(if safe {
                    tr("Start in Safe Mode...")
                } else {
                    bae_platform::product().name
                })
                .set_description(error.to_string())
                .show();
            return ExitCode::FAILURE;
        }
        away.wait();
        return exit_code;
    }
    // The windows are gone and BAE can be started again; the edits still go
    // into the project's file, so it holds all of them wherever it is copied
    // to. (A process ended before that leaves them next to the file, for the
    // next one to open it.)
    let away = shell.document.take_put_away();
    drop(shell);
    drop(instance);
    away.wait();
    install_waiting(updates);
    exit_code
}

/// BAE is closed: the new version that waits is there at the next start.
fn install_waiting(updates: Option<crate::updates::Updates>) {
    if let Some(updates) = updates.filter(crate::updates::Updates::waits)
        && let Err(problem) = updates.finish(false, None)
    {
        tracing::warn!("the new version is not installed: {problem:?}");
    }
}

/// Wakes the event loop from anywhere. Clones share winit's own proxy: on
/// macOS each clone of that one wakes the loop and leaves a run loop source
/// behind for good, so the loop never slept while something cloned it in
/// every round.
#[derive(Clone)]
struct Proxy(Arc<std::sync::Mutex<EventLoopProxy<UserEvent>>>);

impl Proxy {
    fn new(proxy: EventLoopProxy<UserEvent>) -> Self {
        Proxy(Arc::new(std::sync::Mutex::new(proxy)))
    }

    fn send_event(&self, event: UserEvent) -> Result<(), EventLoopClosed<UserEvent>> {
        self.0.lock().unwrap().send_event(event)
    }

    /// For AccessKit, once for each window.
    fn for_window(&self) -> EventLoopProxy<UserEvent> {
        self.0.lock().unwrap().clone()
    }
}

struct SmokeTest {
    target: u32,
    rendered: u32,
    offscreen: u32,
    started: Instant,
    last_progress: Instant,
}

impl SmokeTest {
    fn new(target: u32) -> Self {
        let now = Instant::now();
        Self {
            target,
            rendered: 0,
            offscreen: 0,
            started: now,
            last_progress: now,
        }
    }
}

struct Shell {
    aex_dialog: bool,
    /// Preferences ▸ Plug-in & Script Folders.
    folders: Option<crate::folders::Searcher>,
    /// A search there took folders that are not kept yet.
    folders_tried: bool,
    /// The thread that asks AE plug-ins about the user's changes.
    aex_questions: Option<std::sync::mpsc::Sender<aex_dialog::Question>>,
    /// File ▸ Collaborate ▸ Join: share the project being read once it is open.
    join_read: bool,
    /// What another program of the family wants to be seen here.
    asked: Option<crate::elsewhere::Asked>,
    /// The offline merge being summarized on a worker.
    merging: Option<std::sync::mpsc::Receiver<Result<bae_sync::MergeSummary, bae_sync::SyncError>>>,
    /// The merge dialog's preview being worked out.
    merge_preview: Option<crate::collab::MergeJob>,
    /// What File ▸ Branches ▸ Switch To lists: as of this history version
    /// and line.
    lines_menu: Option<(bae_model::loro::VersionVector, bae_sync::Line)>,
    /// The presence last sent to the shared folder and when; a playhead
    /// that only moved waits until `presence_due`.
    presence_sent: Option<(bae_sync::PresenceState, Instant)>,
    presence_due: Option<Instant>,
    /// The AE project open was read from a network volume: the toolbar
    /// says how to edit it together.
    solo_on_network: bool,
    /// Agents' pointers on their way (MCP calls, `bae_ui::pointers`).
    agent_pointers: crate::collab::AgentPointers,
    /// Whom this user was told they are editing the same property as.
    editing_told: crate::collab::EditingTold,
    /// When the notice became “… is editing …”: a change right after it
    /// (the drag that started it ending) does not clear it.
    editing_notice_at: Option<Instant>,
    /// Plug-ins that could not be loaded and the user has not looked at.
    plugin_failures: crate::plugin_failures::PluginFailures,
    /// Plug-ins and scripts in the wrong place that the user was not told of yet.
    misplaced: Option<crate::misplaced::Misplaced>,
    /// This installation's ID in shared folders (read when first sharing).
    collab_client: Option<bae_sync::ClientId>,
    /// Preferences and the generation last applied.
    prefs: Arc<bae_prefs::PrefsStore>,
    prefs_generation: u64,
    autosave: crate::autosave::AutoSave,
    /// The user is still to be asked about the copy a session left that did not
    /// end normally ([`crate::autosave::left`]); after a crash that left a copy,
    /// Crash Repair Options ask.
    ask_about_left: bool,
    /// Since when a save is being written, and whether the status bar says so.
    saving: Option<(Instant, bool)>,
    /// What asked to save first (Close, Open, Quit): runs again once saved.
    after_save: Option<Invocation>,
    /// The crash recovery copy of the open project (not for smoke tests).
    emergency: Option<crate::emergency::Emergency>,
    app: App,
    proxy: Proxy,
    smoke: Option<SmokeTest>,
    play_report: Option<play_report::PlayReport>,
    window_file: Option<SettingsFile<WindowState>>,
    window_state: WindowState,
    menu: Option<menu::AppMenu>,
    /// The UI language the menu bar was built in.
    menu_lang: bae_ui::Lang,
    menu_registry_generation: u64,
    /// Whose menus the menu bar shows ([`bae_ui::Craft`]'s id).
    menu_craft: String,
    /// When the menu bar's items are looked over, and when it is made anew.
    menu_items: upkeep::Upkeep,
    menu_made: upkeep::Upkeep,
    workspace: Workspace,
    workbench_file: Option<SettingsFile<WorkbenchSettings>>,
    document: Document,
    /// `bae <project>` failed; reported once the window is up.
    startup_error: Option<(std::path::PathBuf, String)>,
    /// Title last given to the native window.
    window_title: String,
    /// Invocations collected during the last frame, run in `about_to_wait`.
    pending: Vec<Invocation>,
    viewer: Option<ViewportTextureId>,
    view: Option<WindowView>,
    /// The floating panel windows (`floating`).
    floats: floating::Shared,
    /// A frame was drawn in this turn of the event loop (several windows
    /// asking to redraw draw once).
    redrawn: bool,
    /// The window the mouse button went down in (it hears the pointer until
    /// the button goes up).
    pressed_in: Option<WindowId>,
    /// A mouse button is down.
    dragging: bool,
    /// System menus asked for in the last frame by popups too big for their
    /// floating panel window (`bae_ui::native_menu`), shown in `about_to_wait`.
    native_menus: Vec<bae_ui::native_menu::Request>,
    /// The popup whose system menu was shown, its viewport and the paths of
    /// the menu's lines by id number, until its menu event comes.
    native_menu_shown: Option<(egui::Id, egui::ViewportId, Vec<Vec<usize>>)>,
    repaint_at: Option<Instant>,
    /// When the last frame reached the surface (paces idle repaints).
    last_present: Option<Instant>,
    /// When the oldest pointer event no frame has shown yet came.
    heard: Option<Instant>,
    /// When others' edits were taken in that no frame has shown yet, and how
    /// long this thread was busy with them after.
    to_show: Option<(Instant, Duration)>,
    /// Time of the last `Resized` event while live-resize mode is on.
    last_resize: Option<Instant>,
    recoveries: u32,
    /// Holds file commands and Quit until the edits before them are committed.
    gate: CommitGate,
    /// When held commands run even without the committing frame.
    gate_deadline: Option<Instant>,
    /// UI frames run so far (egui passes, presented or not).
    ui_passes: u64,
    /// A screen reader / automation client is reading the accesskit tree.
    accesskit_active: bool,
    exit_code: ExitCode,
    /// Start again after the window closes (Effect Manager's Restart).
    restart: bool,
    restart_safe: bool,
    /// Again, as the new version that waits.
    restart_updated: bool,
    /// The MCP endpoint agents connect to (not for smoke tests).
    agents: Option<Arc<crate::agent_host::AgentService>>,
    /// Where Illustrator's transfer panel connects (not for smoke tests).
    illustrator: Option<crate::illustrator_link::Link>,
    /// Long changes a few milliseconds of which are done before each frame, and which project
    /// ([`Document::generation`]) they are of.
    works: std::collections::VecDeque<(u64, Box<dyn bae_ui::work::Work>)>,
    /// A frame reached the screen since the last of that.
    frame_shown: bool,
    /// When that was last worked on, since it began.
    turned: Option<Instant>,
    /// No frame followed: the window is covered, and none is waited for.
    covered: bool,
    /// How long the last frame took, without waiting for the screen.
    drawing: Duration,
    /// The project Open Project is reading.
    reading: Option<project_read::ProjectRead>,
    /// The WebViews of open CEP panels (`crate::cep`).
    #[cfg(any(target_os = "macos", windows))]
    cep: cep_views::CepViews,
    /// The UI pass the CEP pages were last placed after (`ui_passes`).
    #[cfg(any(target_os = "macos", windows))]
    cep_synced: u64,
    /// Answers CEP pages' synchronous calls (made with the first page).
    #[cfg(any(target_os = "macos", windows))]
    cep_host: Option<Arc<crate::cep::HostCalls>>,
    /// The ExtendScript session of each open CEP panel's extension.
    #[cfg(any(target_os = "macos", windows))]
    cep_sessions: std::collections::HashMap<bae_ui::PanelId, String>,
}

/// Everything tied to the window and the current GPU device.
struct WindowView {
    window: Arc<Window>,
    #[cfg(target_os = "macos")]
    control_click: bool,
    gpu: Arc<GpuContext>,
    surface: WindowSurface,
    /// [`Self::refresh_rate`], and when it was asked for.
    refresh: Option<(Instant, Option<u32>)>,
    egui_ctx: egui::Context,
    egui_state: egui_winit::State,
    viewport_info: egui::ViewportInfo,
    renderer: UiRenderer,
    status: StatusInfo,
    lost_subscription: DeviceLostSubscription,
    /// Screenshot replies for the next frame's input (the eyedropper).
    screenshots: Vec<egui::Event>,
    held: numpad::Held,
    /// Floating panels are OS windows (`floating::enabled`); everything
    /// below that only they need runs only then.
    native: bool,
    /// Floating windows on: the window was covered as of the last event about
    /// it; the floating windows still ask for frames.
    hidden: bool,
}

impl WindowView {
    /// The refresh rate of the window's screen in millihertz. It is asked again
    /// after a while: the window may have been moved to another one.
    fn refresh_rate(&mut self) -> Option<u32> {
        if let Some((at, rate)) = self.refresh
            && at.elapsed() < Duration::from_secs(2)
        {
            return rate;
        }
        let monitor = self.window.current_monitor();
        let rate = monitor.and_then(|m| m.refresh_rate_millihertz());
        self.refresh = Some((Instant::now(), rate));
        rate
    }
}

/// The time between two pictures of a screen with this refresh rate; of a usual
/// one if it does not say.
fn refresh_interval(millihertz: Option<u32>) -> Duration {
    Duration::from_secs_f64(1000.0 / f64::from(millihertz.unwrap_or(60_000).max(1)))
}

impl Drop for WindowView {
    fn drop(&mut self) {
        self.gpu.remove_device_lost_callback(self.lost_subscription);
    }
}

impl Shell {
    fn create_window(&self, event_loop: &ActiveEventLoop) -> anyhow::Result<Arc<Window>> {
        // `bae-ui` draws its own title bar on macOS; the window keeps native
        // resizing, rounded corners and shadow.
        let attributes = egui_winit::create_winit_window_attributes(
            &egui::Context::default(),
            bae_ui::titlebar::viewport_builder(bae_platform::product().name),
        );
        // Hidden until the accesskit adapter exists (it must be created before
        // the window is first shown); `resumed` shows it.
        let attributes = self
            .window_state
            .apply(attributes, event_loop)
            .with_visible(false);
        #[cfg(target_os = "macos")]
        let attributes = attributes.with_theme(Some(menu::title_theme(bae_ui::theme::is_light())));
        #[cfg(windows)]
        let attributes = {
            let (title, _) = menu::native_themes(bae_ui::theme::is_light());
            with_exe_icon(attributes.with_theme(Some(title)))
        };
        let window = event_loop
            .create_window(attributes)
            .context("cannot create the main window")?;
        Ok(Arc::new(window))
    }

    /// Creates the GPU context, surface, egui state and renderer for `window`.
    fn create_view(&mut self, window: Arc<Window>) -> anyhow::Result<WindowView> {
        let desc = self
            .app
            .resource::<GpuContextDescriptor>()
            .cloned()
            .unwrap_or_default();
        let (gpu, surface) = GpuContext::new_with_surface(desc, window.clone())?;
        let size = window.inner_size();
        let options = SurfaceOptions {
            present_mode: if self.smoke.is_some() {
                PresentModePreference::NoVsync
            } else {
                PresentModePreference::LowLatency
            },
            color: surface_color(&self.prefs.current()),
            ..SurfaceOptions::default()
        };
        #[cfg_attr(not(windows), allow(unused_mut))]
        let mut surface = WindowSurface::new(&gpu, surface, size.width, size.height, options)?;
        #[cfg(windows)]
        if let Some(hwnd) = dialogs::hwnd(&window) {
            surface.of_window(hwnd.0 as isize);
        }
        crash::set_context("gpu", gpu.summary());
        tracing::info!(
            "window surface: {:?}, {:?}",
            surface.format(),
            surface.config().present_mode
        );

        let lost_subscription = {
            let proxy = self.proxy.clone();
            gpu.on_device_lost(move |info| {
                if !info.destroyed {
                    let _ = proxy.send_event(UserEvent::DeviceLost);
                }
            })
        };
        self.app.insert_resource(gpu.clone());
        if let Some(desktop) = self
            .app
            .resource::<bae_ui_motion::script_services::Desktop>()
        {
            desktop.use_gpu(&gpu);
        }
        #[cfg(windows)]
        crate::view_state::prepare_project_effects(&self.app, &self.document);
        if let Some(frames) = self.app.resource::<Arc<crate::agent_render::GpuFrames>>() {
            frames.set_gpu(gpu.clone());
        }
        // The UI thread never waits for the warm-up (see `warm_up`).
        bae_render::set_interactive_thread(true);
        {
            let mut tasks: Vec<Arc<dyn bae_gpu::WarmUp>> = self
                .app
                .get_registry::<dyn bae_gpu::WarmUp>()
                .map(|r| r.snapshot().iter().map(|e| e.item().clone()).collect())
                .unwrap_or_default();
            if let Some(cache) = self
                .app
                .resource::<Arc<bae_media::conform::ConformedAudio>>()
            {
                tasks.push(cache.clone());
            }
            if let Some(disk) = self
                .app
                .resource::<Arc<bae_ui_panels::disk_frames::DiskFrames>>()
            {
                tasks.push(disk.clone());
            }
            if let Some(frames) = self.app.resource::<Arc<crate::agent_render::GpuFrames>>() {
                tasks.push(frames.clone());
            }
            // Frames drawn without something still warming up are incomplete
            // (not remembered by the viewers): repaint when work finishes.
            let proxy = std::sync::Mutex::new(self.proxy.clone());
            bae_gpu::warm_up::set_redraw(move || {
                if let Ok(proxy) = proxy.lock() {
                    let _ = proxy.send_event(UserEvent::Repaint {
                        delay: Duration::ZERO,
                    });
                }
            });
            bae_gpu::warm_up::spawn(gpu.clone(), tasks);
        }

        let egui_ctx = egui::Context::default();
        bae_ui::theme::apply(&egui_ctx);
        // Double-clicks follow the system setting, as in AE (egui's 0.3 s,
        // measured between frames, missed ordinary double-clicks, #735).
        egui_ctx.options_mut(|o| o.input_options.max_double_click_delay = double_click_time());
        // Clicks are counted as the system counts them, across the whole app
        // (egui called select-then-double-click a triple-click).
        bae_ui::clicks::configure(&egui_ctx, double_click_distance());
        // A click shorter than a pass still is a press, then a release.
        bae_ui::clicks::split_passes(&egui_ctx);
        pointer_size::read();
        // Floating panels: OS windows of their own (`floating`), or drawn in
        // the main window.
        let native_floating = floating::enabled() && self.smoke.is_none();
        egui_ctx.set_embed_viewports(!native_floating);
        if native_floating {
            floating::Floats::install(&self.floats);
        }
        {
            // A floating window's pass runs in the main window's: any
            // viewport's repaint is a frame.
            let proxy = self.proxy.clone();
            egui_ctx.set_request_repaint_callback(move |info| {
                if native_floating || info.viewport_id == egui::ViewportId::ROOT {
                    let _ = proxy.send_event(UserEvent::Repaint { delay: info.delay });
                }
            });
        }
        let egui_state = egui_winit::State::new(
            egui_ctx.clone(),
            egui::ViewportId::ROOT,
            &*window,
            Some(window.scale_factor() as f32),
            window.theme(),
            Some(gpu.limits().max_texture_dimension_2d as usize),
        );
        let mut viewport_info = egui::ViewportInfo::default();
        egui_winit::update_viewport_info(&mut viewport_info, &egui_ctx, &window, true);
        let mut renderer = UiRenderer::new(&gpu, surface.sdr_format());
        renderer.set_output(&gpu, surface.format(), surface.color_space());
        tell_screen(&self.app, surface.color_space());

        // Native open panels for modules (File > Import …), owned by the window;
        // none in smoke tests (they must never block).
        if self.smoke.is_none() {
            let picker = bae_ui::files::SharedFilePicker::new(dialogs::NativePicker::new(Some(
                window.clone(),
            )));
            let proxy = std::sync::Mutex::new(self.proxy.clone());
            let actions = bae_ui::Actions::new(move |inv| {
                let _ = proxy.lock().unwrap().send_event(UserEvent::Invoke(inv));
            });
            self.app.insert_resource(actions.clone());
            let proxy = std::sync::Mutex::new(self.proxy.clone());
            let works = bae_ui::work::Works::new(move |work| {
                let ask = crate::illustrator_link::Ask::Paste(work);
                let _ = proxy
                    .lock()
                    .unwrap()
                    .send_event(UserEvent::Illustrator(ask));
            });
            self.app.insert_resource(works);
            for part in bae_ui::shell_part::parts(&self.app) {
                part.in_window(&mut self.app);
            }
            // Scripts' system dialogs in a session (a CEP page's `evalScript`).
            if let Some(desktop) = self
                .app
                .resource::<bae_ui_motion::script_services::Desktop>()
            {
                desktop.use_file_picker(&picker);
                // Scripts' `app.quit()`, `project.close()` and a session's menu
                // commands: run after the script, as from the menu.
                desktop.use_actions(move |inv| actions.send(inv));
            }
            self.app.insert_resource(picker);
        }

        // Placeholder composition until the renderer (workstream 04) publishes one.
        if let Some(registry) = self.app.resource::<Arc<ViewportTextureRegistry>>().cloned() {
            if let Some(old) = self.viewer.take() {
                registry.remove(old);
            }
            self.viewer = ui::publish_placeholder_comp(&gpu, &registry);
            match self.viewer {
                Some(id) => {
                    self.app.insert_resource(PlaceholderViewer(id));
                }
                None => {
                    self.app.remove_resource::<PlaceholderViewer>();
                }
            }
        }

        let status = StatusInfo {
            size_px: [size.width, size.height],
            pixels_per_point: window.scale_factor() as f32,
            ..StatusInfo::default()
        };
        Ok(WindowView {
            #[cfg(target_os = "macos")]
            control_click: false,
            window,
            gpu,
            surface,
            refresh: None,
            egui_ctx,
            egui_state,
            viewport_info,
            renderer,
            status,
            lost_subscription,
            screenshots: Vec::new(),
            held: numpad::Held::default(),
            native: native_floating,
            hidden: false,
        })
    }

    fn fail(&mut self, event_loop: &ActiveEventLoop, error: &anyhow::Error) {
        tracing::error!("{error:#}");
        eprintln!("{}: {error:#}", bae_platform::product().binary);
        self.exit_code = ExitCode::FAILURE;
        event_loop.exit();
    }

    fn save_window_state(&mut self) {
        let Some(view) = &self.view else { return };
        if self.smoke.is_some() {
            return; // Never let automated runs overwrite the user's layout.
        }
        if let Some(file) = &self.workbench_file
            && let Err(error) = file.save(&WorkbenchSettings(self.workspace.state()))
        {
            tracing::warn!("cannot save the workspace layout: {error}");
        }
        self.window_state = WindowState::capture(&view.window, &self.window_state);
        if let Some(file) = &self.window_file
            && let Err(error) = file.save(&self.window_state)
        {
            tracing::warn!("cannot save window state: {error}");
        }
    }

    fn schedule_repaint(&mut self, delay: Duration) {
        tracing::trace!(?delay, "egui repaint request");
        let delay = delay.max(self.idle_frame_wait());
        if self.view.is_none() {
            return;
        }
        if delay.is_zero() {
            self.request_redraw();
            return;
        }
        if let Some(at) = Instant::now().checked_add(delay) {
            self.repaint_at = Some(self.repaint_at.map_or(at, |current| current.min(at)));
        }
    }

    /// Runs a command id from a menu, shortcut, toolbar or panel: the focused
    /// panel and the workbench first, then the shell's own actions, then the
    /// document (undo/redo and `bae-model` commands).
    fn dispatch(&mut self, event_loop: &ActiveEventLoop, inv: Invocation) {
        self.menu_items.asked();
        // No key of the user's, which the viewer keeps to itself during a drag.
        if inv.id == bae_aex::effect::dialog::ACTION {
            self.open_aex_dialog(inv.params);
            self.request_redraw();
            return;
        }
        let Some(mut inv) = self
            .workspace
            .handle(inv, &self.document, self.app.resources())
        else {
            self.request_redraw();
            return;
        };
        match inv.id.as_str() {
            ids::QUIT => {
                self.quit(event_loop, &inv);
                return;
            }
            ids::ABOUT => self.workspace.show_about(),
            crate::updates::CHECK => self.workspace.check_for_updates(),
            ids::REVEAL_PROJECT => {
                if let Some(path) = self.document.location() {
                    bae_platform::reveal(path);
                }
            }
            ids::OPEN_RECENT => {
                if let Some(dirs) = self.app.resource::<AppDirs>() {
                    self.pending.extend(crate::recent::open_most_recent(dirs));
                }
            }
            bae_ui::settings::ACTION => self
                .workspace
                .show_settings(inv.params.get("page").and_then(|p| p.as_str())),
            crate::plugin_failures::SHOW => {
                self.set_notice(String::new());
                if let Some(alert) = self.plugin_failures.take_alert() {
                    self.workspace.alert(PendingAlert::new(alert));
                }
            }
            crate::plugin_waits::SHOW => {
                if let Some(plugin) = inv.params.get("plugin").and_then(|p| p.as_str()) {
                    bae_aex::windows::show(std::path::Path::new(plugin));
                }
            }
            crate::autosave::FORGET => {
                if let Some(path) = inv.params.get("path").and_then(|p| p.as_str()) {
                    self.autosave.forget(std::path::Path::new(path));
                }
            }
            crate::misplaced::SHOW => {
                self.set_notice(String::new());
                if let Some(folder) = inv.params.get("path").and_then(|p| p.as_str()) {
                    let folder = std::path::Path::new(folder);
                    if let Err(e) = std::fs::create_dir_all(folder) {
                        tracing::warn!("{}: {e}", folder.display());
                    }
                    bae_platform::reveal(folder);
                }
            }
            bae_ui_artwork::unlike::SHOW => {
                self.set_notice(String::new());
                if let Some(alert) = bae_ui_artwork::unlike::shown(&inv.params) {
                    self.workspace.alert(PendingAlert::new(alert));
                }
            }
            CANCEL_SAVE => {
                self.document.cancel_save();
                self.set_notice(String::new());
            }
            id if crate::collab::is_command(id) => self.run_collab(&inv),
            id if crate::collab::is_version_command(id) => self.run_version(&inv),
            id if files::is_file_command(id) => {
                self.run_file_command(&inv);
            }
            ids::MINIMIZE => {
                if let Some(view) = &self.view {
                    view.window.set_minimized(true);
                }
            }
            ids::MAXIMIZE_WINDOW => {
                if let Some(view) = &self.view {
                    view.window.set_maximized(!view.window.is_maximized());
                }
            }
            ids::MAXIMIZE_ON_MAIN_MONITOR => {
                if let Some(view) = &self.view {
                    let window = &view.window;
                    if let Some(main) = window
                        .primary_monitor()
                        .or_else(|| window.available_monitors().next())
                    {
                        // Restored first: a window maximized on another
                        // monitor moves only as its normal size.
                        window.set_maximized(false);
                        window.set_outer_position(main.position());
                        window.set_maximized(true);
                    }
                }
            }
            ids::HELP => self.not_taken(&inv),
            ids::SHOW => self.show_elsewhere(&inv),
            ids::NOTICE => {
                if let Some(text) = inv.params["text"].as_str() {
                    self.say(text.to_owned(), inv.params["log"].as_str());
                    if let Some(view) = &mut self.view {
                        view.status.notice_action = ui::NoticeAction::of(&inv.params);
                        view.status.notice_kept = inv.params["stays"] == true;
                    }
                }
            }
            ids::REVEAL_FILE => {
                self.set_notice(String::new());
                if let Some(path) = inv.params["path"].as_str() {
                    bae_platform::reveal_nearest(path.into());
                }
            }
            ids::SHOW_PANEL => {
                self.set_notice(String::new());
                if let Some(panel) = inv.params["panel"].as_str() {
                    self.workspace.show_panel(panel);
                }
            }
            // Edit ▸ Purge: the motion module empties the memory caches; the
            // undo steps and the disk cache belong to the shell.
            "motion.edit.purge" => self.purge(inv.params.get("what").and_then(|w| w.as_str())),
            _ => match self.run_watched(&mut inv) {
                Outcome::Changed => {
                    let notes = self.document.take_edit_notes();
                    if let Some(taken) = self.app.resource::<Arc<crate::agent_feed::TakeOvers>>() {
                        taken.record(&notes);
                    }
                    let text = crate::ui::edit_notice(
                        &self.app.registry::<dyn bae_ui::Craft>(),
                        self.document.stage(),
                        &notes,
                    );
                    // The drag that started “… is editing …” ending does not
                    // clear it.
                    let editing_notice = self
                        .editing_notice_at
                        .is_some_and(|at| at.elapsed() < Duration::from_secs(6));
                    if !text.is_empty() || !editing_notice {
                        self.set_notice(text);
                    }
                    let action = crate::ui::edit_notice_action(
                        self.document.stage(),
                        &notes,
                        !self.document.read_only(),
                    );
                    if let Some(view) = &mut self.view {
                        view.status.notice_action = action;
                    }
                }
                Outcome::Unchanged => {}
                Outcome::Unknown => self.not_taken(&inv),
                Outcome::ReadOnly if self.document.read_only() => {
                    self.set_notice(tr(crate::document::READ_ONLY_SHARED).to_owned())
                }
                Outcome::ReadOnly => self.set_notice(
                    tr("This version is read-only. Return to the current version to edit.")
                        .to_owned(),
                ),
                Outcome::Failed(error) => {
                    tracing::warn!("command `{}` failed: {error}", inv.id);
                    self.set_notice(ui::failure_notice(&error));
                }
            },
        }
        if let Some(menu) = &mut self.menu {
            menu.set_undo_state(self.document.undo_state());
        }
        self.request_redraw();
    }

    /// A file command (`files::run`), then what follows a save or another
    /// project: recent projects, the auto-save interval, and a project that
    /// was shared opens shared again.
    fn run_file_command(&mut self, inv: &Invocation) -> Option<files::FileOutcome> {
        let before = self.document.location().map(std::path::Path::to_owned);
        // Saves record the open comps; another project restores its own.
        let outcome = self.with_dialogs(inv, |shell, dialogs| {
            crate::view_state::run_file_command(
                &shell.app,
                &mut shell.document,
                &mut shell.workspace,
                dialogs,
                inv,
            )
        });
        if outcome == Some(files::FileOutcome::Saving) {
            self.save_begun(inv);
        }
        if let Some(files::FileOutcome::Read(path)) = &outcome {
            self.join_read = inv.params.get("join").and_then(|j| j.as_bool()) == Some(true);
            self.start_read(path.clone());
        }
        if let (Some(files::FileOutcome::Replaced), Some(hub)) =
            (&outcome, inv.params.get("join_hub"))
        {
            let text = |key: &str| hub[key].as_str().unwrap_or("").to_owned();
            self.start_hub(&text("address"), &text("project"), true);
        }
        // A cancelled or failed save, or Save a Copy, changes nothing.
        let placed = inv.id != ids::SAVE_A_COPY
            && matches!(
                outcome,
                Some(files::FileOutcome::Saved | files::FileOutcome::Replaced)
            );
        self.after_file_command(placed, before.as_deref());
        let notes = self.document.take_save_notes();
        if !notes.is_empty() {
            self.set_notice(notes.join("  "));
        }
        outcome
    }

    /// Has File ▸ Open Recent list the recent projects, `opened` on top
    /// ([`UserEvent::Recent`]), and macOS its own ([`UserEvent::NoteRecent`]).
    fn list_recent(&self, opened: Option<&std::path::Path>) {
        let Some(dirs) = self.app.resource::<AppDirs>() else {
            return;
        };
        let proxy = self.proxy.clone();
        #[cfg(target_os = "macos")]
        let noted = opened.map(std::path::Path::to_owned);
        crate::recent::note_aside(dirs, opened, move |paths| {
            let _ = proxy.send_event(UserEvent::Recent(paths));
            #[cfg(target_os = "macos")]
            if let Some(project) = noted.as_deref().and_then(open_documents::recent) {
                let _ = proxy.send_event(UserEvent::NoteRecent(project));
            }
        });
    }

    /// After a file command or a save written on another thread. `placed`:
    /// the project was opened or saved (`before`: where it was).
    fn after_file_command(&mut self, placed: bool, before: Option<&std::path::Path>) {
        if placed {
            if self.smoke.is_none()
                && let Some(path) = self.document.location()
            {
                self.list_recent(Some(path));
            }
            // A save or another project restarts the auto-save interval (as
            // in After Effects 26).
            self.autosave.reset();
        }
        if let Some(file) = self.app.resource::<bae_ui::files::ProjectFile>() {
            self.document.tell(file);
        }
        // Edited together with whoever else has it open (nothing to share or
        // join).
        if placed {
            // Somewhere else now: not known to be on a NAS (not asked
            // here, on the UI thread).
            if before != self.document.location() {
                self.solo_on_network = false;
            }
            self.join_team();
        }
        self.report_sharing();
        // Another project, or a save that left the shared folder: the badge
        // and the others go with the sharing (#737 F).
        self.publish_collaborators();
        self.publish_sync();
    }

    /// `inv` began a save, or waits for one: it runs again after it unless
    /// it was the save itself.
    fn save_begun(&mut self, inv: &Invocation) {
        self.saving.get_or_insert((Instant::now(), false));
        self.after_save = (!matches!(
            inv.id.as_str(),
            ids::SAVE | ids::SAVE_AS | ids::SAVE_A_COPY | ids::INCREMENT_AND_SAVE
        ))
        .then(|| inv.clone());
    }

    /// A save written on another thread that is done: what follows a save,
    /// or the alert if it failed. Returns when to look again (the status bar
    /// says so when a save takes longer than a moment).
    fn poll_save(&mut self) -> Option<Instant> {
        const SHOWN_AFTER: Duration = Duration::from_millis(400);
        const PROGRESS_EVERY: Duration = Duration::from_millis(250);
        while self.document.is_saving() {
            let before = self.document.location().map(std::path::Path::to_owned);
            let Some(done) = self.document.poll_save() else {
                let (since, shown) = self.saving.get_or_insert((Instant::now(), false));
                let at = *since + SHOWN_AFTER;
                if Instant::now() < at {
                    return Some(at);
                }
                // With how far it is while a file full of footage is copied.
                let text = files::saving_text(self.document.save_progress());
                let same = self
                    .view
                    .as_ref()
                    .is_some_and(|v| v.status.notice == text && v.status.notice_at.is_some());
                if !*shown || !same {
                    *shown = true;
                    self.set_notice(text);
                    if let Some(view) = &mut self.view {
                        view.status.notice_action = Some(ui::NoticeAction {
                            label: tr("Cancel").to_owned(),
                            invocation: Invocation::new(CANCEL_SAVE),
                        });
                    }
                    self.request_redraw();
                } else if let Some(view) = &mut self.view {
                    // Stays up as long as the save goes on.
                    view.status.notice_at = Some(Instant::now());
                }
                return Some(Instant::now() + PROGRESS_EVERY);
            };
            let after = if self.document.is_saving() {
                None
            } else {
                self.after_save.take()
            };
            // Not saved: a script that waits for another project keeps this one.
            let script = after.as_ref().and_then(|inv| {
                let window = inv.params.get("script_window")?.as_u64()?;
                Some(bae_ui_motion::script_services::keep_project(window))
            });
            if done.result.is_err() {
                self.pending.extend(script);
            }
            match done.result {
                Ok(()) => {
                    tracing::info!("saved {}", done.target.display());
                    self.after_file_command(!done.copy, before.as_deref());
                    // Not between the user and what they are closing.
                    let left_out = self.document.take_left_out().filter(|_| after.is_none());
                    if let Some(left_out) = left_out {
                        self.workspace.alert(PendingAlert::new(Alert::ok(
                            AlertKind::Warning,
                            files::left_out_text(&done.target, &left_out),
                        )));
                    }
                    self.pending.extend(after);
                }
                Err(error) if error.is::<crate::document::SaveCanceled>() => {
                    tracing::info!("canceled: {}", done.target.display());
                    self.saving = None;
                    self.set_notice(tr("Save canceled.").to_owned());
                }
                Err(error) => {
                    let message = files::save_error(&done.target, &error);
                    tracing::error!("{message}");
                    self.workspace
                        .alert(PendingAlert::new(Alert::ok(AlertKind::Error, message)));
                }
            }
            if let Some(menu) = &mut self.menu {
                menu.set_undo_state(self.document.undo_state());
            }
            self.request_redraw();
        }
        if self.saving.take().is_some_and(|(_, shown)| shown) {
            self.set_notice(tr("Project saved.").to_owned());
        }
        None
    }

    /// Window ▸ Version History and File ▸ Save Version… (the panel's and
    /// the dialogs' invocations); a new named version of a project on disk
    /// is saved with it.
    fn run_version(&mut self, inv: &Invocation) {
        // A new branch on a hub too old for branches: asked first.
        if let Some(question) = crate::collab::before_new_branch(&self.document, inv) {
            self.workspace.alert(question);
            self.request_redraw();
            return;
        }
        match crate::collab::run_version(&mut self.document, inv) {
            Ok(crate::collab::VersionDone::Save) => {
                self.run_file_command(&Invocation::new(bae_ui::action::ids::SAVE));
            }
            Ok(crate::collab::VersionDone::Changed) => self.set_notice(String::new()),
            Ok(crate::collab::VersionDone::Nothing) => {}
            Err(error) => {
                tracing::warn!("{}: {error:#}", inv.id);
                self.set_notice(crate::collab::version_error(&error));
            }
        }
        if let Some(menu) = &mut self.menu {
            menu.set_undo_state(self.document.undo_state());
        }
        // A switch to another line: the others' marks are of that line.
        self.publish_collaborators();
        self.note_line();
        self.request_redraw();
    }

    /// A rollback begun from Version History (or the activity log), applied
    /// once its version was made on another thread.
    fn poll_restore(&mut self) {
        let Some(applied) = self.document.poll_restore() else {
            return;
        };
        match applied {
            Ok(true) => self.set_notice(String::new()),
            Ok(false) => {}
            Err(error) => {
                tracing::warn!("restore: {error:#}");
                self.set_notice(crate::collab::version_error(&error));
            }
        }
        if let Some(menu) = &mut self.menu {
            menu.set_undo_state(self.document.undo_state());
        }
        self.request_redraw();
    }

    /// The project opens on the branch it was last worked on here.
    fn back_to_last_line(&mut self) {
        let Some((dirs, path)) = self
            .app
            .resource::<AppDirs>()
            .zip(self.document.location().map(std::path::Path::to_owned))
        else {
            return;
        };
        let Some(branch) = crate::last_line::get(dirs, &path) else {
            return;
        };
        let line = bae_sync::Line::Branch(branch);
        let listed = self
            .document
            .versions()
            .lock()
            .history
            .lines()
            .contains(&line);
        if listed && let Err(error) = self.document.switch_line(&line) {
            tracing::warn!("back to the last branch: {error:#}");
        }
    }

    /// Remember the line the project is on (this machine only).
    fn note_line(&self) {
        if let Some(dirs) = self.app.resource::<AppDirs>()
            && let Some(path) = self.document.location()
        {
            crate::last_line::note(dirs, path, &self.document.line());
        }
    }

    /// The status popup's Retry and the hub dialogs. Sharing, joining,
    /// stopping and working offline are no longer offered (a project
    /// folder is edited together as soon as it is open, and stays linked);
    /// they are kept for the hub and for tests.
    fn run_collab(&mut self, inv: &Invocation) {
        match inv.id.as_str() {
            crate::collab::ids::SHARE => {
                // By name: no disk access on the UI thread (#1056).
                if !self
                    .document
                    .location()
                    .is_some_and(crate::collab::is_team_project)
                    && self.run_file_command(&Invocation::new(ids::SAVE_AS))
                        != Some(files::FileOutcome::Saved)
                {
                    return;
                }
                self.start_sharing();
            }
            // Open Project, then sharing once the project is read (the
            // parameter survives the unsaved-changes question's rerun).
            crate::collab::ids::JOIN => {
                self.run_file_command(&Invocation::with_params(
                    ids::OPEN_PROJECT,
                    serde_json::json!({ "join": true }),
                ));
            }
            crate::collab::ids::STOP => {
                let shared = self.document.sharing().is_some();
                self.document.stop_sharing();
                // What the folder or hub did not get stays an unsaved change
                // (spec 7.7): say so now, not only when the project closes.
                if shared && self.document.is_dirty() {
                    self.set_notice(tr(crate::collab::UNSENT_AFTER_STOP).to_owned());
                }
                self.publish_collaborators();
            }
            crate::collab::ids::SHOW_MERGED => {
                bae_ui_collab::show_merge_summary(self.app.resources());
            }
            crate::collab::ids::RETRY => {
                if let Some(connection) =
                    self.document.sharing_mut().and_then(|s| s.connection_mut())
                {
                    connection.retry();
                }
            }
            bae_ui_collab::ids::SHARE_HUB => {
                let text = |key: &str| inv.params[key].as_str().unwrap_or("").to_owned();
                self.start_hub(&text("address"), &text("project"), false);
            }
            // A new project first (after the unsaved-changes question),
            // which joins the hub's once it is open (`run_file_command`).
            bae_ui_collab::ids::JOIN_HUB => {
                self.run_file_command(&Invocation::with_params(
                    ids::NEW_PROJECT,
                    serde_json::json!({ "join_hub": inv.params }),
                ));
            }
            crate::collab::ids::OFFLINE => {
                if self.document.is_offline() {
                    self.document.work_online();
                } else {
                    self.document.work_offline();
                }
                self.publish_collaborators();
            }
            _ => {}
        }
        self.publish_sync();
    }

    /// Another of our programs, open next to this one, may have changed what they have in
    /// common: the language, the user's name.
    fn refresh_common_settings(&self) {
        let (prefs, proxy) = (self.prefs.clone(), self.proxy.clone());
        let _ = std::thread::Builder::new()
            .name("bae-common-settings".into())
            .spawn(move || {
                let before = prefs.generation();
                prefs.refresh_common();
                if prefs.generation() != before {
                    let _ = proxy.send_event(UserEvent::Sync);
                }
            });
    }

    /// This installation's client ID and what wakes the event loop for a
    /// link.
    fn link_parts(&mut self) -> (bae_sync::ClientId, Arc<dyn Fn() + Send + Sync>) {
        let dirs = self.app.resource::<AppDirs>();
        let state = dirs.map(|d| d.common_state.clone());
        let client = self
            .collab_client
            .get_or_insert_with(|| crate::collab::client_id(state.as_deref()))
            .clone();
        let proxy = std::sync::Mutex::new(self.proxy.clone());
        let wake = Arc::new(move || {
            let _ = proxy.lock().unwrap().send_event(UserEvent::Sync);
        });
        (client, wake)
    }

    /// Share the open project as `project` on the hub at `address`, or
    /// (`join`: in the new project of Join Hub Project…) join it, taking the
    /// stack the hub's project was published with; with the token the
    /// dialog left.
    fn start_hub(&mut self, address: &str, project: &str, join: bool) {
        let (client, wake) = self.link_parts();
        let token = self
            .app
            .resource::<Arc<bae_ui_collab::HubLogin>>()
            .and_then(|l| l.take_token());
        if join {
            self.document
                .join_hub(address, project, token, client, wake);
        } else {
            self.document
                .share_hub(address, project, token, client, wake);
        }
        self.forget_presence();
        self.publish_collaborators();
        self.publish_sync();
        self.request_redraw();
    }

    /// The project's file has another name: the panels, scripts and the lists
    /// of recent projects know it by that (the title follows by itself).
    fn project_renamed(&self) {
        let Some(path) = self.document.location().map(std::path::Path::to_owned) else {
            return;
        };
        if self.smoke.is_none() {
            self.list_recent(Some(&path));
        }
        if let Some(file) = self.app.resource::<bae_ui::files::ProjectFile>() {
            file.set(Some(path));
        }
    }

    /// Share the open project's folder; the link wakes the event loop.
    fn start_sharing(&mut self) {
        let (client, wake) = self.link_parts();
        if let Err(error) = self.document.share(client, wake) {
            tracing::warn!("editing together: {error:#}");
            self.set_notice(format!("{error:#}"));
        }
        self.forget_presence();
        self.publish_collaborators();
        self.publish_sync();
    }

    /// The open project joins the others editing it if it is a project
    /// folder or a `.baez` ([`crate::collab::join_team`]). Not one that may not be
    /// written: it opens as it is (a folder on a read-only share without
    /// logs yet); the reason is logged.
    fn join_team(&mut self) {
        if self.smoke.is_some() {
            return;
        }
        let (client, wake) = self.link_parts();
        match crate::collab::join_team(&mut self.document, client, wake) {
            Ok(true) => {
                self.forget_presence();
                self.publish_collaborators();
            }
            Ok(false) => {}
            Err(error) => tracing::warn!("editing together: {error:#}"),
        }
        self.publish_sync();
    }

    /// A new link starts with the bare presence `Document` gives it: ours
    /// is sent to it again, not compared with what the old link got (#737 J).
    fn forget_presence(&mut self) {
        self.presence_sent = None;
        self.presence_due = None;
    }

    /// Links that finished closing in the background, saves that left the
    /// shared folder: tell the user. A link paused to ask before the project
    /// went away comes back once nothing is asked any more and the project
    /// stayed (not while another one is being read to replace it).
    fn report_sharing(&mut self) {
        self.document.poll_closing_links();
        let notices = self.document.take_sharing_notices();
        for notice in &notices {
            let text = crate::collab::notice_text(notice, &self.document.display_name());
            tracing::info!("editing together: {text}");
            if let crate::document::SharingNotice::Renamed { .. } = notice {
                self.project_renamed();
            }
            self.set_notice(text);
        }
        let resume =
            self.document.is_paused() && !self.workspace.has_alerts() && self.reading.is_none();
        if resume {
            self.document.resume_link();
            self.forget_presence();
        }
        if resume || !notices.is_empty() {
            self.publish_collaborators();
            self.publish_sync();
            self.request_redraw();
        }
    }

    /// Exchange edits with the shared folder; redraw when something came in
    /// or the link's state changed.
    fn pump_sync(&mut self) {
        // One step a frame: what came in last is shown first.
        if self
            .to_show
            .is_some_and(|(at, _)| at.elapsed() < SHOWN_WITHIN)
        {
            return;
        }
        self.to_show = None;
        self.report_sharing();
        self.preview_merge();
        self.publish_presence();
        self.show_merge();
        let Some(pumped) = self.document.pump_sync() else {
            return;
        };
        if !pumped.outcome.events.is_empty() {
            self.to_show = Some((Instant::now(), Duration::ZERO));
        }
        // Names that came with the history, before the notices name anyone.
        if self.publish_names() {
            self.request_redraw();
        }
        if pumped.branch_gone {
            self.note_line();
            self.set_notice(
                tr("The branch you were working on was deleted. You are on the main line now.")
                    .to_owned(),
            );
            self.request_redraw();
        }
        // Someone else's edit met one of ours: the newest says so.
        if let Some(edit) = pumped.notices.last() {
            let mut text = bae_ui_collab::notice_text(
                self.document.stage(),
                edit,
                self.document.author(),
                &bae_ui::history::AuthorNames::of(self.app.resources()),
            );
            if pumped.notices.len() > 1 {
                text.push_str(
                    &tr(" ({n} more)").replace("{n}", &(pumped.notices.len() - 1).to_string()),
                );
            }
            self.set_notice(text);
        }
        if let Some(merge) = pumped.merge {
            self.summarize_merge(merge);
        }
        let outcome = pumped.outcome;
        if !outcome.events.is_empty() {
            for e in self.workspace.crafts().snapshot().iter() {
                e.item()
                    .others_edited(self.document.stage(), &outcome.events, Instant::now());
            }
        }
        if outcome.presence_changed || outcome.status_changed {
            self.publish_collaborators();
        }
        for error in &outcome.errors {
            if matches!(error, bae_sync::SyncError::MessageTooLarge { .. }) {
                tracing::warn!("sync: {error}");
            } else {
                tracing::debug!("sync: {error}");
            }
        }
        if !outcome.events.is_empty()
            || outcome.status_changed
            || outcome.presence_changed
            || !outcome.unknown_docs.is_empty()
        {
            self.request_redraw();
        }
        self.publish_sync();
    }

    /// The merge dialog's preview: worked out on a worker, handed over when
    /// done.
    fn preview_merge(&mut self) {
        if self
            .merge_preview
            .as_ref()
            .is_some_and(|job| job.deliver(&self.document))
        {
            self.merge_preview = None;
            self.request_redraw();
        }
        let proxy = std::sync::Mutex::new(self.proxy.clone());
        let wake = move || {
            let _ = proxy.lock().unwrap().send_event(UserEvent::Sync);
        };
        if let Some(job) =
            crate::collab::start_merge_preview(&self.document, self.merge_preview.as_ref(), wake)
        {
            self.merge_preview = Some(job);
        }
    }

    /// Back online after being offline: what merged is summarized on a
    /// worker (it reads old versions of the project), then said in the
    /// status bar.
    fn summarize_merge(&mut self, merge: bae_sync::DetachedMerge) {
        let (send, receive) = std::sync::mpsc::channel();
        let proxy = std::sync::Mutex::new(self.proxy.clone());
        std::thread::spawn(move || {
            let _ = send.send(merge.summarize());
            let _ = proxy.lock().unwrap().send_event(UserEvent::Sync);
        });
        self.merging = Some(receive);
    }

    /// The offline merge's summary, once the worker has it.
    fn show_merge(&mut self) {
        let Some(result) = self.merging.as_ref().and_then(|r| r.try_recv().ok()) else {
            return;
        };
        self.merging = None;
        match result {
            Ok(summary) if !summary.is_empty() => {
                let text = bae_ui_collab::keep_merge_summary(self.app.resources(), summary);
                self.set_notice(text);
                if let Some(view) = &mut self.view {
                    view.status.notice_action = Some(ui::NoticeAction {
                        label: tr("Show Changes").to_owned(),
                        invocation: Invocation::new(crate::collab::ids::SHOW_MERGED),
                    });
                }
                self.request_redraw();
            }
            Ok(_) => {}
            Err(error) => tracing::warn!("offline merge summary: {error}"),
        }
    }

    /// Tell the others what this user selected, has open and edits, when it
    /// changed (a playhead that only moved at most every
    /// [`PRESENCE_TIME_STEP`]).
    fn publish_presence(&mut self) {
        if self
            .document
            .sharing()
            .and_then(|s| s.connection())
            .is_none()
        {
            // Not shared, or no link (working offline, paused): the next
            // link starts from the bare presence (#737 J).
            self.forget_presence();
            return;
        }
        let Some(client) = self.collab_client.clone() else {
            return;
        };
        let chosen = self
            .prefs
            .current()
            .str(bae_prefs::keys::COLLABORATOR_NAME)
            .trim()
            .to_owned();
        let name = if chosen.is_empty() {
            self.document
                .author()
                .as_str()
                .trim_start_matches("user:")
                .to_owned()
        } else {
            chosen
        };
        let now = Instant::now();
        let presence = crate::collab::local_presence(
            self.document.author(),
            &name,
            crate::collab::color_of(&client),
            self.workspace.craft().as_deref(),
            self.document.edited(EDITING_SHOWN_FOR),
            self.document.edited(crate::collab::EDITING_NOW),
            self.workspace.focused_kind(),
            self.workspace.active_workspace(),
        );
        let share_pointer = self.prefs.current().bool(bae_prefs::keys::SHARE_POINTER);
        let presence = bae_sync::PresenceState {
            line: self.document.line().branch().cloned(),
            pointer: share_pointer
                .then(|| crate::collab::pointer_of(self.workspace.craft().as_deref()))
                .flatten(),
            // The agents working here, for the others too.
            agents: self
                .app
                .resource::<bae_ui::pointers::Pointers>()
                .map(|p| crate::collab::agents_of(&p.of_source("agents")))
                .unwrap_or_default(),
            ..presence
        };
        // Starting to change what someone else is changing: say so, once.
        let others = self
            .app
            .resource::<bae_ui::presence::Collaborators>()
            .map(bae_ui::presence::Collaborators::get)
            .unwrap_or_default();
        if let Some(text) = crate::collab::editing_notice(
            &self.app.registry::<dyn bae_ui::Craft>(),
            self.document.stage(),
            &presence.editing_props,
            &others,
            &mut self.editing_told,
        ) {
            self.set_notice(text);
            self.editing_notice_at = Some(now);
            self.request_redraw();
        }
        // A hub passes a moving pointer on many times a second; each one
        // into a shared folder rewrites a file on the NAS.
        let hub = matches!(
            self.document.sharing().map(|s| &s.place),
            Some(crate::document::SharedPlace::Hub { .. })
        );
        let pointer_step = if hub {
            POINTER_STEP_HUB
        } else {
            POINTER_STEP_FOLDER
        };
        match crate::collab::presence_step_with_pointer(
            self.presence_sent.as_ref(),
            &presence,
            now,
            PRESENCE_TIME_STEP,
            pointer_step,
        ) {
            crate::collab::PresenceStep::Send => {}
            // Also a playhead back where it was sent: nothing is due any
            // more (the event loop would wake for it forever, #737 G).
            crate::collab::PresenceStep::Keep => {
                self.presence_due = None;
                return;
            }
            crate::collab::PresenceStep::Hold(at) => {
                self.presence_due = Some(at);
                return;
            }
        }
        if let Some(connection) = self.document.sharing_mut().and_then(|s| s.connection_mut()) {
            connection.set_presence(presence.clone());
        }
        self.presence_sent = Some((presence, now));
        self.presence_due = None;
    }

    /// The others, for the panels' marks and Window ▸ Collaborators.
    fn publish_collaborators(&self) {
        let Some(collaborators) = self.app.resource::<bae_ui::presence::Collaborators>() else {
            return;
        };
        let peers = self
            .document
            .sharing()
            .and_then(|s| s.connection())
            .map(bae_sync::Connection::presence)
            .unwrap_or_default();
        let versions = self.document.versions().lock();
        let drags: Vec<serde_json::Value> = peers
            .iter()
            .filter(|p| p.state.line.as_ref() == versions.line.branch())
            .filter_map(|p| p.state.extra.get("preview")?.as_array())
            .flatten()
            .take(64)
            .cloned()
            .collect();
        for e in self.workspace.crafts().snapshot().iter() {
            e.item()
                .others_drag(self.document.stage(), &drags, Instant::now());
        }
        if let Some(pointers) = self.app.resource::<bae_ui::pointers::Pointers>() {
            let show = self.prefs.current().bool(bae_prefs::keys::SHOW_POINTERS);
            pointers.set(
                "collaborators",
                if show {
                    crate::collab::pointers_of(&peers, &versions.line)
                } else {
                    Vec::new()
                },
            );
        }
        collaborators.set(
            peers
                .into_iter()
                .map(|p| crate::collab::collaborator(p, &versions.line, &versions.history))
                .collect(),
        );
        drop(versions);
        self.publish_names();
    }

    /// The names people go by ([`bae_ui::history::AuthorNames`]): whether
    /// they changed.
    fn publish_names(&self) -> bool {
        let Some(names) = self.app.resource::<bae_ui::history::AuthorNames>() else {
            return false;
        };
        let online = self
            .app
            .resource::<bae_ui::presence::Collaborators>()
            .map(|c| c.get())
            .unwrap_or_default();
        names.set(crate::collab::author_names(
            &self.document.versions().lock().history,
            &online,
        ))
    }

    /// What the toolbar shows of the shared project, or of a single-file
    /// project edited alone.
    fn publish_sync(&self) {
        let read_only = self.document.read_only();
        if let Some(flag) = self.app.resource::<bae_ui::ProjectReadOnly>() {
            flag.set(read_only);
        }
        let Some(shared) = self.app.resource::<crate::collab::SharedSync>() else {
            return;
        };
        shared.set(crate::collab::sync_view(&self.document));
        let solo = self
            .document
            .location()
            .filter(|l| !crate::collab::is_team_project(l))
            .map(|_| crate::collab::SoloView {
                on_network: self.solo_on_network,
            });
        shared.set_solo(solo);
    }

    /// The white and the format of the windows follow their displays: "SDR content brightness"
    /// in Windows' settings, HDR switched on or off, a window on another display. When to
    /// look again.
    fn look_at_displays(&mut self, now: Instant) -> Option<Instant> {
        if !cfg!(windows) {
            return None;
        }
        let view = self.view.as_mut()?;
        // (Nobody sees a minimized one.)
        if view.window.is_minimized() == Some(true) {
            return None;
        }
        let attentive = view.window.has_focus() || self.floats.borrow().any_focused();
        let changed = view.surface.look_at_display(now, attentive);
        if changed {
            tracing::info!("white of the display is now {}", view.surface.white());
            view.window.request_redraw();
        }
        let (float_changed, floats) = self.floats.borrow_mut().look_at_displays(now, attentive);
        if changed || float_changed {
            follow_displays(&self.app, view, &self.floats.borrow());
        }
        view.surface.look_again_at().into_iter().chain(floats).min()
    }

    /// Preferences changed (OK in the dialog): apply what the shell owns.
    fn sync_prefs(&mut self) {
        let generation = self.prefs.generation();
        if generation == self.prefs_generation {
            return;
        }
        self.prefs_generation = generation;
        let prefs = self.prefs.current();
        crate::i18n::apply_setting(prefs.str(bae_prefs::keys::LANGUAGE));
        bae_ui::settings::apply(&prefs);
        #[cfg(target_os = "macos")]
        {
            let standard = prefs.bool("composition.use_system_shortcut_keys");
            self.workspace.set_standard_system_shortcuts(standard);
            mac_panels::system_shortcuts(standard);
        }
        if let Some(view) = &mut self.view {
            view.surface.set_color(surface_color(&prefs));
            self.floats.borrow_mut().set_color(surface_color(&prefs));
            follow_displays(&self.app, view, &self.floats.borrow());
        }
        self.document.set_undo_limit(prefs.levels_of_undo());
        // Show Collaborators' Pointers may have changed.
        self.publish_collaborators();
        self.document
            .set_display_name(prefs.str(bae_prefs::keys::COLLABORATOR_NAME));
        apply_collab_prefs(&mut self.document, &prefs);
        apply_version_prefs(&self.document, &prefs);
        if let Some(menu) = &mut self.menu {
            menu.set_undo_state(self.document.undo_state());
        }
        self.apply_agent_endpoint();
        self.request_redraw();
    }

    /// Start the MCP endpoint (if Preferences allow it) and let agents' calls
    /// wake the event loop.
    fn start_agent_endpoint(&mut self) {
        let Some(service) = self
            .app
            .resource::<Arc<crate::agent_host::AgentService>>()
            .cloned()
        else {
            return;
        };
        // Frames for agents: the compositor, its GPU given by the warm-up.
        let frames = Arc::new(crate::agent_render::GpuFrames::for_app(
            &self.app,
            self.prefs.clone(),
        ));
        service.set_renderer(frames.clone());
        let tracks = crate::agent_track::AgentTracks::new(&self.app, frames.clone(), true);
        service.set_analyses(Arc::new(tracks));
        self.app.insert_resource(frames);
        let proxy = std::sync::Mutex::new(self.proxy.clone());
        service.set_wake(move || {
            let proxy = proxy.lock().unwrap();
            let _ = proxy.send_event(UserEvent::Agent);
        });
        self.agents = Some(service);
        self.apply_agent_endpoint();
    }

    /// Illustrator's transfer panel reaches this BAE from now on.
    fn start_illustrator_link(&mut self) {
        let Some(dirs) = self.app.resource::<AppDirs>() else {
            return;
        };
        let proxy = std::sync::Mutex::new(self.proxy.clone());
        let desktop = self
            .app
            .resource::<bae_ui_motion::script_services::Desktop>()
            .cloned();
        let draw: crate::illustrator_link::Draw = Box::new(move |stage, comp| {
            let desktop = desktop.as_ref().ok_or("nothing to draw with")?;
            desktop.draw(stage, comp)
        });
        let link = crate::illustrator_link::Link::start(&dirs.state, draw, move |ask| {
            let _ = proxy
                .lock()
                .unwrap()
                .send_event(UserEvent::Illustrator(ask));
        });
        match link {
            Ok(link) => self.illustrator = Some(link),
            Err(error) => tracing::warn!("Illustrator's panel cannot connect: {error}"),
        }
    }

    /// At once, not with the next frame: the window may be behind Illustrator's.
    fn answer_illustrator(&mut self, ask: crate::illustrator_link::Ask) {
        let takes = self.app.get_registry::<dyn bae_ui_artwork::TakesArtwork>();
        let takes = takes.and_then(|all| all.get(self.workspace.craft_id()));
        let work = ask.answer(&mut self.document, takes.as_deref());
        let project = self.document.generation();
        self.works.extend(work.map(|w| (project, w)));
        self.request_redraw();
    }

    /// With no frame for this long the window is taken for covered.
    const UNDRAWN: Duration = Duration::from_millis(50);

    /// Goes on with what takes long, a few milliseconds before each frame.
    fn go_on_with_works(&mut self) {
        let project = self.document.generation();
        self.works.retain_mut(|(of, work)| {
            if *of != project {
                work.give_up();
            }
            *of == project
        });
        let playing = self.workspace.playback().playing;
        let Some((_, work)) = self.works.front_mut() else {
            (self.turned, self.covered) = (None, false);
            return;
        };
        // One turn for each frame. A window that is covered draws none: then without them.
        let drawn = std::mem::take(&mut self.frame_shown);
        if let Some(turned) = self.turned {
            self.covered = !drawn && (self.covered || turned.elapsed() >= Self::UNDRAWN);
            if !drawn && !self.covered {
                return;
            }
        }
        self.turned = Some(Instant::now());
        let frame = self.drawing;
        if !crate::illustrator_link::work(&mut **work, &mut self.document, playing, frame) {
            let said = work.said();
            self.works.pop_front();
            if let Some(said) = said {
                self.set_notice(said.text);
                if let (Some(view), Some(link)) = (&mut self.view, said.link) {
                    view.status.notice_action = Some(link);
                }
            }
            self.turned = None;
            self.covered = false;
            if let Some(menu) = &mut self.menu {
                menu.set_undo_state(self.document.undo_state());
            }
        }
        self.request_redraw();
    }

    /// Preferences > Allow Agents to Connect (MCP): start or stop the endpoint.
    fn apply_agent_endpoint(&self) {
        if let Some(service) = &self.agents {
            let state = self.app.resource::<AppDirs>().map(|d| d.state.clone());
            service.apply(
                self.prefs
                    .current()
                    .bool(bae_prefs::keys::AGENT_MCP_ENDPOINT),
                state.as_deref(),
            );
        }
    }

    /// Run the tool calls agents posted, on the open project as the user would
    /// (one undo step each, "<agent>: <command>" in History and Edit > Undo).
    /// The last change shows as a notice while an agent edits.
    fn run_agent_calls(&mut self) {
        let Some(service) = self.agents.clone() else {
            return;
        };
        let jobs = service.mailbox().take();
        if jobs.is_empty() {
            return;
        }
        let craft = self.workspace.craft();
        let id = self.workspace.craft_id();
        let selection = || {
            craft
                .as_ref()
                .map(|c| agent_selection(id, c.selection()))
                .unwrap_or_default()
        };
        let app = &self.app;
        let ((), labels) = self.document.with_agent_workspace(&selection, |ws| {
            crate::agent_host::await_saves(ws, app);
            for job in jobs {
                job(ws);
            }
        });
        // The agent's pointer goes to what it changed last.
        if let Some(touch) = self.document.take_agent_touch() {
            let time = craft.and_then(|c| c.selection().time).unwrap_or_default();
            for pointer in crate::collab::agent_pointer(
                &self.app.registry::<dyn bae_ui::Craft>(),
                self.document.stage(),
                &touch,
                time,
                labels.last().map(String::as_str),
            ) {
                self.agent_pointers.push(Instant::now(), pointer);
            }
        }
        self.step_agent_pointers();
        if let Some(label) = labels.last() {
            let text = match label.split_once(": ") {
                Some((agent, title)) => format!("{agent}: {}", crate::i18n::tr(title)),
                None => label.clone(),
            };
            self.set_notice(text);
        }
        if let Some(menu) = &mut self.menu {
            menu.set_undo_state(self.document.undo_state());
        }
        // At most one frame per AGENT_REDRAW while calls keep coming: a redraw
        // per call made every call wait for the display's refresh (vsync,
        // 16.7 ms at 60 Hz) before the next one ran.
        self.schedule_repaint(AGENT_REDRAW);
    }

    /// Show the agents' pointers that are due ([`crate::collab::AgentPointers`]),
    /// and look again when the next one is.
    fn step_agent_pointers(&mut self) {
        let now = Instant::now();
        let (shown, next) = self.agent_pointers.step(now);
        if let Some(shown) = shown {
            if let Some(pointers) = self.app.resource::<bae_ui::pointers::Pointers>() {
                pointers.set("agents", shown);
            }
            self.request_redraw();
        }
        if let Some(at) = next {
            self.schedule_repaint(at.saturating_duration_since(now));
        }
    }

    /// Follow both live language previews and changes to registered commands.
    fn sync_menus(&mut self) {
        let lang = bae_ui::i18n::lang();
        let generation = self
            .app
            .get_registry::<bae_ui::MenuItemSpec>()
            .map_or(0, |r| r.generation());
        let other_craft = self.menu_craft != self.workspace.craft_id();
        if lang == self.menu_lang && generation == self.menu_registry_generation && !other_craft {
            return;
        }
        let language_changed = self.menu_lang != lang;
        let now = Instant::now();
        // (Plug-ins are found a few at a time: not a new menu bar for each.)
        if !(language_changed || other_craft)
            && let Some(at) = self.menu_made.later(now)
        {
            self.repaint_at = Some(self.repaint_at.map_or(at, |other| other.min(at)));
            return;
        }
        self.menu_lang = lang;
        bae_motion::names::set_chinese(lang == bae_ui::Lang::Zh);
        if self.menu.is_some() {
            self.build_menu(language_changed);
            self.menu_made.done(now);
            self.menu_items.asked();
        }
        // CEP pages: the host environment (its UI locale) changed, with
        // AE's theme event.
        #[cfg(any(target_os = "macos", windows))]
        if language_changed
            && let Some(extensions) = self.app.resource::<Arc<crate::cep::Extensions>>()
        {
            let extensions = extensions.clone();
            let environment = crate::cep::PageInfo::new(extensions, self.cep_host()).environment();
            self.cep
                .broadcast(|id| bae_cep::bridge::set_environment(&environment, id));
        }
        self.request_redraw();
    }

    /// Edit ▸ Purge ▸ Undo, All Memory (undo steps too) and the cache items
    /// (All Cache..., All Memory & Disk Cache..., All Disk Cache..., All 3D
    /// Cache...: AE's Clear Disk Cache / Clear 3D Cache question first).
    fn purge(&mut self, what: Option<&str>) {
        if matches!(what, Some("undo" | "all_memory" | "memory_and_disk_cache")) {
            self.document.clear_undo();
            if let Some(menu) = &mut self.menu {
                menu.set_undo_state(self.document.undo_state());
            }
        }
        if let Some(purge) = what.and_then(crate::ui::clear_cache::Purge::of) {
            self.workspace.ask_clear_cache(purge);
            self.request_redraw();
        }
    }

    /// A Windows menu bar remains attached for the lifetime of the window.
    fn build_menu(&mut self, _language_changed: bool) {
        let Some(view) = self.view.as_ref() else {
            return;
        };
        self.menu_registry_generation = self
            .app
            .get_registry::<bae_ui::MenuItemSpec>()
            .map_or(0, |r| r.generation());
        self.menu_craft = self.workspace.craft_id().to_owned();
        let contributed = self.workspace.contributed_menus(&self.app);
        let actions = self.workspace.handled_actions(&self.app);
        #[cfg(windows)]
        if let Some(menu) = &mut self.menu {
            if let Err(error) = menu.refresh(contributed, actions, _language_changed) {
                tracing::warn!("cannot update the native menu: {error}");
            }
            return;
        }
        match menu::AppMenu::new(contributed, actions) {
            Ok(mut menu) => {
                menu.set_undo_state(self.document.undo_state());
                self.list_recent(None);
                self.lines_menu = None;
                #[cfg(target_os = "macos")]
                if let Some(old) = self.menu.take() {
                    old.detach();
                }
                menu.attach(&view.window);
                #[cfg(windows)]
                menu.sync_preview_visibility(&view.window, self.workspace.playback().full_screen);
                #[cfg(target_os = "macos")]
                mac_panels::system_shortcuts(
                    self.prefs
                        .current()
                        .bool("composition.use_system_shortcut_keys"),
                );
                self.menu = Some(menu);
            }
            Err(error) => tracing::warn!("native menu unavailable: {error}"),
        }
    }

    /// Buttons of the Preferences window that need the system.
    fn run_settings_requests(&mut self, event_loop: &ActiveEventLoop) {
        let mut requests = self.workspace.take_settings_requests();
        if self.workspace.take_aep_query() {
            requests.push(crate::file_association::QUERY.to_owned());
        }
        // Cancelled after a search with folders that are not kept.
        if self.folders_tried && !self.workspace.preferences_open() {
            self.folders_tried = false;
            let kept = crate::folders::added(&self.prefs.current());
            if kept != bae_aex::added_folders()
                && let Some(folders) = &self.folders
            {
                folders.search(kept);
            }
        }
        for request in requests {
            if self.run_folders_request(&request) {
                continue;
            }
            #[cfg(windows)]
            let parent = self
                .view
                .as_ref()
                .and_then(|v| dialogs::hwnd(&v.window))
                .map(|h| h.0 as isize);
            #[cfg(not(windows))]
            let parent = None;
            let proxy = self.proxy.clone();
            if crate::file_association::run(&request, parent, move |state| {
                let _ = proxy.send_event(UserEvent::AepDefault(state));
            }) {
                continue;
            }
            if request == "disk.clean_database_and_cache" {
                if let (Some(cache), Some(dirs)) = (
                    self.app
                        .resource::<Arc<bae_media::conform::ConformedAudio>>(),
                    self.app.resource::<AppDirs>(),
                ) {
                    cache.clean(media_folders(self.workspace.settings_draft(), &dirs.cache));
                }
                continue;
            }
            if request == "disk.measure_free_space" {
                if let Some(dirs) = self.app.resource::<AppDirs>() {
                    measure_cache_volume(
                        self.proxy.clone(),
                        self.workspace
                            .settings_draft()
                            .preview_cache_dir(&dirs.cache),
                    );
                }
            } else if let Some((title, body)) =
                crate::ui::hardware_information(&request, self.app.resources())
            {
                let mut alert = Alert::ok(AlertKind::Info, body);
                alert.title = title.to_owned();
                self.workspace.alert(PendingAlert::new(alert));
            } else if request == crate::ui::crash_repair::START_IN_SAFE_MODE {
                // Crash Repair Options: the user chose it, no second question.
                self.quit(event_loop, &restart_in_safe_mode());
            } else if request == "startup_repair.start_in_safe_mode" {
                self.workspace.alert(PendingAlert {
                    alert: Alert::new(
                        AlertKind::Warning,
                        tr("Restart BAE with installed plugins disabled for this session?"),
                        vec![
                            AlertButton::new(tr("OK")).default(),
                            AlertButton::new(tr("Cancel")).cancel(),
                        ],
                    ),
                    then: vec![Some(restart_in_safe_mode()), None],
                });
            } else if request == crate::ui::about::REPORT {
                let report = bae_ui_motion::actions::problem_report(self.app.resources());
                bae_platform::open(std::path::Path::new(&report));
            } else if request == crate::ui::about::LOGS {
                if let Some(dirs) = self.app.resource::<AppDirs>() {
                    bae_platform::open(&dirs.logs);
                }
            } else if request == crate::ui::REVEAL_PREFERENCES {
                if let Some(dirs) = self.app.resource::<AppDirs>() {
                    reveal(&dirs.config_file(bae_prefs::FILE_NAME));
                }
            } else if request == bae_ui::settings::IMPORT_SKIN {
                self.import_skin();
            } else if request == bae_ui::settings::EXPORT_SKIN {
                self.export_skin();
            } else if let Some(key) = request.strip_prefix("choose:") {
                let picked = if key == "project.project_template" {
                    self.dialogs()
                        .pick_project()
                        .map(|p| crate::document::project_path(&p))
                } else {
                    let mut dialog = rfd::FileDialog::new();
                    if let Some(view) = &self.view {
                        dialog = dialog.set_parent(&*view.window);
                    }
                    if matches!(
                        key,
                        "disk.media_cache_database_folder" | "disk.media_cache_folder"
                    ) && let Some(dirs) = self.app.resource::<AppDirs>()
                    {
                        let chosen = self.workspace.settings_draft().str(key);
                        dialog = dialog.set_directory(if chosen.is_empty() {
                            dirs.cache.as_path()
                        } else {
                            std::path::Path::new(chosen)
                        });
                    }
                    dialog.pick_folder()
                };
                if let Some(path) = picked {
                    self.workspace
                        .set_setting(key, path.to_string_lossy().into_owned());
                    self.request_redraw();
                }
            }
        }
    }

    /// Runs `request` if it is one of Preferences ▸ Plug-in & Script Folders. Folders added or
    /// removed count from OK on, or as soon as they are searched.
    fn run_folders_request(&mut self, request: &str) -> bool {
        use crate::folders::{self, ADD, AGAIN, LIST, OPEN, REMOVE};
        let Some(searcher) = self.folders.clone() else {
            return false;
        };
        let draft = self.workspace.settings_draft();
        let changed = match request {
            LIST => None,
            AGAIN => {
                searcher.search(folders::added(draft));
                self.folders_tried = true;
                return true;
            }
            OPEN => {
                if let Some(folder) = self.workspace.chosen_folder() {
                    searcher.open(&folder);
                }
                None
            }
            REMOVE => {
                let folder = self.workspace.chosen_folder();
                folder.map(|f| folders::without(draft, &f))
            }
            ADD => {
                let mut dialog = rfd::FileDialog::new();
                if let Some(view) = &self.view {
                    dialog = dialog.set_parent(&*view.window);
                }
                dialog.pick_folder().map(|f| folders::with(draft, &f))
            }
            _ => return false,
        };
        if let Some(text) = changed {
            self.workspace
                .set_setting(bae_prefs::keys::ADDED_FOLDERS, text);
        }
        searcher.list(folders::added(self.workspace.settings_draft()));
        self.request_redraw();
        true
    }

    /// Preferences ▸ Appearance ▸ Skin ▸ Import…: a skin file becomes a
    /// custom skin (selected in the dialog, kept on OK).
    fn import_skin(&mut self) {
        let mut dialog = rfd::FileDialog::new().add_filter(tr("BAE Skin"), &["toml"]);
        if let Some(view) = &self.view {
            dialog = dialog.set_parent(&*view.window);
        }
        let Some(path) = dialog.pick_file() else {
            return;
        };
        let imported = std::fs::read_to_string(&path)
            .map_err(|e| e.to_string())
            .and_then(|text| self.workspace.import_skin(&text).map_err(|e| e.to_string()));
        if let Err(error) = imported {
            let text = tr("Could not import the skin: {error}").replace("{error}", &error);
            self.workspace
                .alert(PendingAlert::new(Alert::ok(AlertKind::Warning, text)));
        }
        self.request_redraw();
    }

    /// Preferences ▸ Appearance ▸ Skin ▸ Export…: the selected skin as a file.
    fn export_skin(&mut self) {
        let Some((name, text)) = self.workspace.skin_to_export() else {
            return;
        };
        let mut dialog = rfd::FileDialog::new()
            .add_filter(tr("BAE Skin"), &["toml"])
            .set_file_name(format!("{name}.toml"));
        if let Some(view) = &self.view {
            dialog = dialog.set_parent(&*view.window);
        }
        if let Some(path) = dialog.save_file()
            && let Err(error) = std::fs::write(&path, text)
        {
            let text =
                tr("Could not export the skin: {error}").replace("{error}", &error.to_string());
            self.workspace
                .alert(PendingAlert::new(Alert::ok(AlertKind::Warning, text)));
        }
    }

    /// Auto-save (Preferences > Auto-Save); returns when it is due next.
    fn run_autosave(&mut self) -> Option<Instant> {
        if self.smoke.is_some() {
            return None;
        }
        let prefs = self.prefs.current();
        let queue = self.app.resource::<bae_ui_motion::SharedRenderQueue>();
        let failed_before = self.autosave.failures() > 0;
        let result = self
            .autosave
            .tick(Instant::now(), &prefs, &self.document, queue);
        match &result {
            Some(Ok(path)) => tracing::info!("auto-saved {}", path.display()),
            Some(Err(error)) => tracing::warn!("auto-save failed: {error:#}"),
            None => {}
        }
        let told = match &result {
            Some(Ok(path)) if self.autosave.why_away().is_some() => {
                let text = tr(crate::autosave::ON_THIS_COMPUTER);
                let text = text
                    .replace("{error}", self.autosave.why_away().unwrap_or_default())
                    .replace("{path}", &path.display().to_string());
                Some(crate::autosave::Told::Status(text))
            }
            Some(r) => crate::autosave::tell(r, failed_before, self.autosave.failures()),
            None => None,
        };
        self.autosave.settle(&self.document);
        if self.autosave.looked_at_left()
            && std::mem::take(&mut self.ask_about_left)
            && let Some(offer) = self.autosave.newest_left()
        {
            self.offer(offer);
        }
        if told.is_some() {
            self.request_redraw();
        }
        match told {
            Some(crate::autosave::Told::Alert(text)) => self
                .workspace
                .alert(PendingAlert::new(Alert::ok(AlertKind::Warning, text))),
            Some(crate::autosave::Told::Status(text)) => self.set_notice(text),
            None => {}
        }
        self.autosave.deadline(&prefs)
    }

    /// The project at `location` was opened (`opened`), or could not be: asks about
    /// a copy with changes it never got ([`crate::autosave::AutoSave::left_copy`]).
    fn offer_left_copy(&mut self, location: Option<&std::path::Path>, opened: bool) {
        if let Some(offer) = location.and_then(|at| self.autosave.left_copy(at, opened)) {
            self.offer(offer);
        }
    }

    /// The file at `path` is the open project now ([`crate::autosave::AutoSave::opened`]).
    fn opened(&mut self, path: &std::path::Path) {
        if let Some(project) = self.autosave.opened(path, &self.document) {
            self.document.recovered_of(&project);
        }
    }

    fn offer(&mut self, offer: crate::autosave::Offer) {
        self.workspace.alert(offer.alert());
        self.request_redraw();
    }

    /// Plugin problems (a plugin failed to load, crashed or was disabled) in
    /// the status bar; the latest wins. All that failed to load share a line.
    fn show_plugin_notices(&mut self) {
        let Some(runtime) = self.app.resource::<bae_plugin::PluginRuntime>() else {
            return;
        };
        let mut notices = runtime.take_notices();
        if self.plugin_failures.collect(&mut notices) {
            let (text, action) = self.plugin_failures.notice();
            self.set_notice(text);
            if let Some(view) = &mut self.view {
                view.status.notice_action = Some(action);
            }
        } else if let Some(notice) = notices.pop() {
            self.set_notice(ui::plugin_notice(&notice));
        }
    }

    /// The plug-in that waits for the user, whenever nothing else is said.
    fn show_waiting_plugins(&mut self) {
        let waiting = bae_aex::windows::waiting();
        let Some(view) = &mut self.view else {
            return;
        };
        let waits = waiting.first().map(crate::plugin_waits::notice);
        if view.status.say_waiting(waits) {
            // (When the other notice goes nothing else may have BAE draw again.)
            (view.egui_ctx).request_repaint_after(Duration::from_millis(250));
        }
    }

    /// Plug-ins and scripts in the wrong place, once nothing else is said and neither Home nor a
    /// dialog covers it: it is said only once.
    fn show_misplaced(&mut self) {
        let free = self.view.as_ref().is_some_and(|v| v.status.is_free())
            && !self.workspace.modal_open(self.app.resources());
        let Some(found) = self.misplaced.take_if(|_| free) else {
            return;
        };
        let (text, action) = found.notice();
        tracing::info!("{text}");
        self.set_notice(text);
        if let Some(view) = &mut self.view {
            view.status.notice_action = Some(action);
        }
        if let Some(dirs) = self.app.resource::<AppDirs>().cloned() {
            std::thread::spawn(move || found.told(&dirs));
        }
        self.request_redraw();
    }

    /// A GPU allocation failed (once per run): caches already gave memory
    /// back, BAE goes on with the last picture; the user learns why.
    fn show_gpu_memory_notice(&mut self) {
        if bae_media::memory::take_notice() {
            self.set_notice(tr(GPU_MEMORY_NOTICE).to_owned());
        }
        if let Some(crowded) = bae_media::memory::take_crowded() {
            self.set_notice(crowded_notice(&crowded));
        }
    }

    /// Memory is short: what the workspaces in the back keep goes first.
    fn free_memory(&self) {
        if !bae_media::memory::tight() {
            return;
        }
        let crafts = self.workspace.crafts().snapshot();
        let front = |e: &&bae_app::Entry<dyn bae_ui::Craft>| &**e.id() == self.workspace.craft_id();
        let (front, back): (Vec<_>, Vec<_>) = crafts.iter().partition(front);
        let freed: u64 = back.iter().map(|e| e.item().free_memory()).sum();
        if freed == 0 {
            for e in front {
                e.item().free_memory();
            }
        }
    }

    /// A layer with more shapes than can be drawn at a time is not in the picture.
    fn show_undrawn_layer(&mut self) {
        if let Some(layer) = bae_render::source::undrawn_layer() {
            let name = bae_motion::query::display_name_of(self.document.stage(), &layer);
            let text =
                tr("“{layer}” has too many shapes to be drawn: it is missing in the picture.");
            self.set_notice(text.replace("{layer}", &name));
        }
    }

    /// Named versions or branches of the open project that cannot be read
    /// (they are not saved meanwhile), or a save that wrote the project
    /// without them, or once they could be read again.
    fn show_storage_notice(&mut self) {
        match self.document.take_storage_notice() {
            Some(
                crate::document::StorageNotice::Unreadable(text)
                | crate::document::StorageNotice::NotSaved(text)
                | crate::document::StorageNotice::Recovered(text),
            ) => self.set_notice(text),
            None => {}
        }
    }

    /// Show `text` as a notice for a few seconds (empty clears it).
    fn set_notice(&mut self, text: String) {
        self.say(text, None);
    }

    /// Shows `text`, and writes `log` unless it shows already.
    fn say(&mut self, text: String, log: Option<&str>) {
        self.editing_notice_at = None;
        let new = self.view.as_mut().is_none_or(|v| v.status.say(text));
        if let Some(log) = log.filter(|_| new) {
            tracing::info!("{log}");
        }
    }

    /// No workspace here shows it ([`ids::SHOW`]): the program does that is for it.
    fn show_elsewhere(&mut self, inv: &Invocation) {
        let what = inv.params["path"].as_str();
        let what = what.and_then(|p| bae_model::PrimPath::new(p).ok());
        let stage = self.document.stage();
        let program = what
            .as_ref()
            .and_then(|what| crate::elsewhere::program_of(stage, what))
            .filter(|program| *program != bae_platform::product());
        let (Some(what), Some(program)) = (what, program) else {
            self.not_taken(inv);
            return;
        };
        let dirs = self.app.resource::<AppDirs>();
        let place = self.document.location();
        if let Err(why) = crate::elsewhere::open(dirs, program, place, &what) {
            self.workspace.alert(why);
        }
    }

    /// Shows what another program asked for, once it is in the project.
    fn show_asked(&mut self) {
        use crate::elsewhere::Then;
        let Some(asked) = &mut self.asked else {
            return;
        };
        let (open, stage) = (self.document.location(), self.document.stage());
        match asked.now(open, stage, Instant::now()) {
            Then::NotOpen => {}
            Then::Show(what) => {
                let params = serde_json::json!({ "path": what });
                self.pending
                    .push(Invocation::with_params(ids::SHOW, params));
                self.asked = None;
                self.request_redraw();
            }
            Then::Wait => {
                let look = Instant::now() + Duration::from_millis(200);
                self.repaint_at = Some(self.repaint_at.map_or(look, |at| at.min(look)));
            }
            Then::GiveUp => {
                self.asked = None;
                self.set_notice(tr(crate::elsewhere::NOT_THERE).to_owned());
            }
        }
    }

    /// Nothing took `inv`: it did nothing.
    fn not_taken(&mut self, inv: &Invocation) {
        match self.workspace.not_taken(&self.app, inv) {
            Some((text, log)) => self.say(text, Some(&log)),
            None => tracing::debug!("no handler for command `{}`", inv.id),
        }
    }

    /// Mailbox presentation does not wait for vblank, so continuous egui
    /// repaints outside playback (which paces itself by frame deadlines) wait
    /// for the display's next refresh after the last presented frame.
    fn idle_frame_wait(&self) -> Duration {
        let (Some(view), Some(last)) = (&self.view, self.last_present) else {
            return Duration::ZERO;
        };
        let playing = self.workspace.playback().playing;
        if playing || self.smoke.is_some() {
            return Duration::ZERO;
        }
        let millihertz = view
            .window
            .current_monitor()
            .and_then(|m| m.refresh_rate_millihertz());
        let interval = refresh_interval(millihertz);
        (last + interval).saturating_duration_since(Instant::now())
    }

    fn request_redraw(&self) {
        if let Some(view) = &self.view {
            view.window.request_redraw();
            // Floating windows on: a covered or minimized window may not be
            // asked to draw, a floating panel window asks for the frame.
            if view.native
                && (view.hidden || view.window.is_minimized() == Some(true))
                && let Some(window) = self.floats.borrow().windows().next()
            {
                window.request_redraw();
            }
        }
    }

    /// An event of a floating panel window.
    fn float_event(&mut self, event_loop: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
        if matches!(event, WindowEvent::RedrawRequested) {
            self.redraw(event_loop);
            return;
        }
        let Some(view) = self.view.as_mut() else {
            return;
        };
        let floats = self.floats.clone();
        let mut floats = floats.borrow_mut();
        let Some(viewport) = floats.viewport_of(id) else {
            return;
        };
        let Some(f) = floats.get_mut(viewport) else {
            return;
        };
        // As for the main window.
        if let Some(at) = pointer_unsaid(&event, &f.window, &view.egui_ctx) {
            f.state.egui_input_mut().events.push(at);
        }
        #[cfg(target_os = "macos")]
        if matches!(event, WindowEvent::DoubleTapGesture { .. }) {
            bae_ui::gestures::request_smart_zoom(&view.egui_ctx);
        }
        let (response, before) = feed_event(
            &mut f.state,
            &f.window,
            &event,
            &mut f.held,
            #[cfg(windows)]
            f.typing,
        );
        // The app's shortcuts work with a floating panel window in front
        // (AE): its keys reach the main pass too, unless a text field in it
        // has the keyboard.
        if !f.typing
            && matches!(
                event,
                WindowEvent::KeyboardInput { .. } | WindowEvent::ModifiersChanged(_)
            )
        {
            let keys: Vec<egui::Event> = f.state.egui_input().events[before..]
                .iter()
                .filter(|e| matches!(e, egui::Event::Key { .. }))
                .cloned()
                .collect();
            view.egui_state.egui_input_mut().events.extend(keys);
        }
        let window = f.window.clone();
        match event {
            WindowEvent::CloseRequested => floats.close_requested(viewport),
            WindowEvent::Resized(size) => {
                if let Some(f) = floats.get_mut(viewport) {
                    f.surface.resize(size.width, size.height);
                }
                window.request_redraw();
            }
            WindowEvent::ScaleFactorChanged { .. } | WindowEvent::Occluded(false) => {
                window.request_redraw();
            }
            WindowEvent::Moved(_) => {
                if let Some(f) = floats.get_mut(viewport) {
                    f.surface.moved();
                }
            }
            _ => {
                if response.repaint {
                    window.request_redraw();
                }
            }
        }
    }

    /// Runs the invocations collected since the last call: edits first, file
    /// commands and Quit after them — and, while a value is being typed, only
    /// after the frame in which ending the edit commits it ([`CommitGate`]).
    fn run_pending(&mut self, event_loop: &ActiveEventLoop) {
        let batch = std::mem::take(&mut self.pending);
        let editing = self
            .view
            .as_ref()
            .is_some_and(|v| v.egui_ctx.egui_wants_keyboard_input());
        let mut admitted = self.gate.admit(batch, editing, self.ui_passes);
        if admitted.stop_editing {
            if let Some(view) = &self.view {
                // Fields commit when they lose focus (Enter or a click elsewhere).
                view.egui_ctx.memory_mut(|m| m.stop_text_input());
            }
            self.gate_deadline = Instant::now().checked_add(COMMIT_WAIT);
        }
        if self.gate.is_waiting() {
            if self.gate_deadline.is_none_or(|at| Instant::now() >= at) {
                admitted.run.extend(self.gate.release());
            } else {
                self.request_redraw();
            }
        }
        if !self.gate.is_waiting() {
            self.gate_deadline = None;
        }
        for inv in admitted.run {
            self.dispatch(event_loop, inv);
        }
    }

    /// After the frames drawn since the last call: the CEP panels' pages
    /// over their areas.
    #[cfg(any(target_os = "macos", windows))]
    fn sync_cep(&mut self) {
        // Nothing drawn since the last sync: the pages stay as they are (with
        // no placements they would all be hidden).
        if self.ui_passes == self.cep_synced {
            return;
        }
        self.cep_synced = self.ui_passes;
        let (Some(frame), Some(extensions)) = (
            self.app.resource::<Arc<crate::cep::Frame>>().cloned(),
            self.app.resource::<Arc<crate::cep::Extensions>>().cloned(),
        ) else {
            return;
        };
        let drawn = frame.take();
        if drawn.placements.is_empty() && self.cep.is_idle() {
            return;
        }
        // The modal dialog's page stays while it is open.
        let mut open = self.workspace.open_panels();
        open.extend(frame.modal_panel());
        let proxy = self.proxy.clone();
        let wake: std::rc::Rc<dyn Fn()> = std::rc::Rc::new(move || {
            let _ = proxy.send_event(UserEvent::Repaint {
                delay: Duration::ZERO,
            });
        });
        let host = self.cep_host();
        let Some(view) = self.view.as_ref() else {
            return;
        };
        let pages = crate::cep::PageInfo::new(extensions, host);
        // A floating panel's page goes into its window.
        let floats = self.floats.clone();
        let main = view.window.clone();
        let windows = move |id: egui::ViewportId| {
            if id == egui::ViewportId::ROOT {
                Some(main.clone())
            } else {
                floats.borrow().window(id).cloned()
            }
        };
        let closed = self.cep.sync(
            &view.window,
            &windows,
            view.egui_ctx.zoom_factor(),
            drawn.placements,
            &open,
            &pages,
            &wake,
        );
        self.cep.flyouts(drawn.menus, drawn.chosen);
        if self.cep.waiting() {
            view.egui_ctx
                .request_repaint_after(Duration::from_millis(100));
        }
        // A closed panel's own engine (`#targetengine`) goes once no open
        // panel uses it; AE's shared "main" stays.
        for panel in closed {
            frame.forget(&panel);
            if let Some(session) = self.cep_sessions.remove(&panel)
                && session != "main"
                && !self.cep_sessions.values().any(|s| *s == session)
                && let Some(sessions) = self.app.resource::<bae_script::ScriptSessions>()
            {
                sessions.close(&session);
            }
        }
    }

    /// Between the CEP panels and the shell (`crate::cep::install` made it).
    #[cfg(any(target_os = "macos", windows))]
    fn cep_frame(&self) -> Arc<crate::cep::Frame> {
        self.app
            .resource::<Arc<crate::cep::Frame>>()
            .cloned()
            .expect("CEP panels installed")
    }

    /// The handler of CEP pages' synchronous calls, made once.
    #[cfg(any(target_os = "macos", windows))]
    fn cep_host(&mut self) -> Arc<crate::cep::HostCalls> {
        let proxy = self.proxy.clone();
        let dirs = self.app.resource::<bae_platform::AppDirs>();
        let stored = dirs.map(|d| d.state_file("cep-stored.json"));
        self.cep_host
            .get_or_insert_with(|| {
                let proxy = std::sync::Mutex::new(proxy);
                let host = crate::cep::HostCalls::new(move || {
                    let proxy = proxy.lock().unwrap();
                    let _ = proxy.send_event(UserEvent::Repaint {
                        delay: Duration::ZERO,
                    });
                });
                Arc::new(match stored {
                    Some(file) => host.moving_stored(file),
                    None => host,
                })
            })
            .clone()
    }

    /// Idle time for AE plug-ins that asked for it (AEGP idle hooks), with
    /// the active comp and the project's revision; the scripts they run
    /// (AEGP_ExecuteScript) run in ExtendScript's main engine, as in AE.
    /// A plug-in busy rendering gets it on a later tick.
    #[cfg(any(target_os = "macos", windows))]
    fn run_aex_idle(&mut self) {
        let stamp = self.document.stage().revision();
        let crafts = self.workspace.crafts().snapshot();
        let facts = crafts
            .iter()
            .filter_map(|e| e.item().selection().open)
            .find_map(|c| bae_render::eval::comp_facts(self.document.stage(), &c));
        let mut changed = false;
        bae_aex::effect::idle(facts.as_ref(), stamp, &mut |plugin, source| {
            let inv = Invocation::with_params(
                bae_script::RUN_SCRIPT,
                serde_json::json!({ "session": "main", "source": source, "name": plugin }),
            );
            let (outcome, output) = self.document.run_with_output(&inv);
            changed |= matches!(outcome, Outcome::Changed);
            let stamp = self.document.stage().revision();
            let report = match serde_json::from_value::<bae_script::ScriptReport>(output) {
                Ok(report) => report,
                Err(e) => return (Err(e.to_string()), stamp),
            };
            for alert in &report.alerts {
                self.workspace.alert(PendingAlert::new(Alert::ok(
                    AlertKind::Warning,
                    alert.as_str(),
                )));
            }
            let result = match report.error {
                Some(error) => Err(error),
                None => Ok(bae_cep::bridge::eval_result(Ok(&report.result))),
            };
            (result, stamp)
        });
        if changed {
            if let Some(menu) = &mut self.menu {
                menu.set_undo_state(self.document.undo_state());
            }
            self.request_redraw();
        }
    }

    /// What CEP pages asked: `evalScript` runs in ExtendScript, events go to
    /// every page, panels open and close; programs' output reaches its page.
    #[cfg(any(target_os = "macos", windows))]
    fn run_cep_messages(&mut self) {
        use bae_cep::bridge::{self, Message};
        use bae_cep::menu;
        let Some(extensions) = self.app.resource::<Arc<crate::cep::Extensions>>().cloned() else {
            return;
        };
        if let Some(host) = &self.cep_host {
            for (panel, script) in host.take_outbox() {
                self.cep.run(&panel, &script);
            }
        }
        let posted = self.cep_host.as_ref().map(|h| h.take_posted());
        for (panel, loaded, message) in self.cep.take(posted.unwrap_or_default()) {
            match message {
                Message::Eval { id, script } => {
                    let result = self.cep_eval(&panel, &loaded, &script);
                    if id != 0 {
                        self.cep.run(&panel, &bridge::reply(id, &result));
                    }
                }
                Message::Event { event } => self.dispatch_cep_event(&extensions, event),
                Message::Stored { items } => {
                    if let Some(host) = &self.cep_host {
                        host.keep_stored(&items);
                    }
                    self.cep.open_page(&panel);
                }
                Message::Open { extension, .. } => match extensions.by_id(&extension) {
                    Some(loaded) if loaded.is_background() => self.cep.start(loaded.clone()),
                    Some(loaded) => self.pending.push(Invocation::with_params(
                        crate::cep::open_action(&loaded.extension),
                        crate::cep::open_params(&loaded.key, &loaded.extension),
                    )),
                    None => {}
                },
                Message::Close => {
                    if self.cep_frame().modal_panel().as_ref() == Some(&panel) {
                        self.cep_frame().close_modal();
                    } else if !self.cep.stop(&panel) {
                        self.pending.push(Invocation::with_params(
                            ids::OPEN_PANEL,
                            serde_json::json!({ "id": panel.as_str(), "toggle": true }),
                        ));
                    }
                }
                Message::Title { title } => self.cep_frame().set_title(&panel, title),
                Message::TextFocus { on } => self.cep.set_text_focus(&panel, on),
                Message::PageError { message } => {
                    tracing::warn!("CEP panel {}: {message}", loaded.extension.id)
                }
                Message::Key(press) => {
                    if let Some(events) = crate::cep::page_key_events(&press)
                        && let Some(view) = self.view.as_mut()
                    {
                        view.egui_state.egui_input_mut().events.extend(events);
                        view.window.request_redraw();
                    }
                }
                Message::Resize { width, height } => self
                    .cep_frame()
                    .resize(&panel, [width as f32, height as f32]),
                Message::Flyout { xml } => match menu::parse_xml(&xml) {
                    Ok(items) => self.cep_frame().set_flyout(&panel, items),
                    Err(error) => {
                        tracing::info!("CEP panel {}: flyout menu: {error}", loaded.extension.id)
                    }
                },
                Message::FlyoutItem {
                    label,
                    enabled,
                    checked,
                } => self
                    .cep_frame()
                    .update_flyout(&panel, &label, enabled, checked),
                Message::ContextMenu { menu, json } => {
                    let items = if json {
                        menu::parse_json(&menu).map_err(|e| e.to_string())
                    } else {
                        menu::parse_xml(&menu).map_err(|e| e.to_string())
                    };
                    match items {
                        Ok(items) => self.cep.set_context_menu(&panel, items),
                        Err(error) => tracing::info!(
                            "CEP panel {}: context menu: {error}",
                            loaded.extension.id
                        ),
                    }
                }
                Message::ContextItem {
                    id,
                    enabled,
                    checked,
                } => self.cep.update_context_menu(&panel, &id, enabled, checked),
                Message::ShowContextMenu => {
                    // In the panel's own window (a floating one's too).
                    let window = match self.cep.viewport_of(&panel) {
                        Some(id) if id != egui::ViewportId::ROOT => {
                            self.floats.borrow().window(id).cloned()
                        }
                        _ => None,
                    }
                    .or_else(|| self.view.as_ref().map(|v| v.window.clone()));
                    if let Some(window) = window {
                        self.cep.show_context_menu(&window, &panel);
                    }
                }
            }
        }
        if let Some(desktop) = self
            .app
            .resource::<bae_ui_motion::script_services::Desktop>()
            .cloned()
        {
            for (kind, data) in desktop.take_cep_events() {
                self.dispatch_cep_event(
                    &extensions,
                    bridge::Event {
                        kind,
                        data,
                        scope: "APPLICATION".into(),
                        app_id: bae_cep::HOST.into(),
                        extension_id: String::new(),
                    },
                );
            }
        }
    }

    #[cfg(any(target_os = "macos", windows))]
    fn dispatch_cep_event(
        &mut self,
        extensions: &crate::cep::Extensions,
        event: bae_cep::bridge::Event,
    ) {
        let script = bae_cep::bridge::dispatch(&event);
        self.cep.broadcast(|_| script.clone());
        for loaded in &extensions.0 {
            if loaded.is_background() && loaded.starts_on(&event.kind) {
                self.cep.start(loaded.clone());
            }
        }
    }

    /// Runs `code` from `loaded`'s page in ExtendScript on the open project
    /// (one undo step, like a script run) and gives the callback's string.
    #[cfg(any(target_os = "macos", windows))]
    fn cep_eval(
        &mut self,
        panel: &bae_ui::PanelId,
        loaded: &crate::cep::Loaded,
        code: &str,
    ) -> String {
        let session = self.cep_session(panel, loaded);
        let inv = Invocation::with_params(
            bae_script::RUN_SCRIPT,
            serde_json::json!({
                "session": session,
                "source": code,
                "name": loaded.extension.id,
                "file": loaded.extension.script_path,
                "time_limit": crate::cep::EVAL_TIME_LIMIT,
            }),
        );
        let (outcome, output) = self.document.run_with_output(&inv);
        if matches!(outcome, Outcome::Changed) {
            if let Some(menu) = &mut self.menu {
                menu.set_undo_state(self.document.undo_state());
            }
            self.request_redraw();
        }
        let report = serde_json::from_value::<bae_script::ScriptReport>(output).ok();
        for alert in report.iter().flat_map(|r| &r.alerts) {
            self.workspace.alert(PendingAlert::new(Alert::ok(
                AlertKind::Warning,
                alert.as_str(),
            )));
        }
        match report {
            Some(report) if report.error.is_none() => {
                bae_cep::bridge::eval_result(Ok(&report.result))
            }
            report => {
                if let Some(error) = report.and_then(|r| r.error) {
                    tracing::info!("CEP panel {}: {error}", loaded.extension.id);
                }
                bae_cep::bridge::eval_result(Err(()))
            }
        }
    }

    /// The ExtendScript session of `panel`'s extension, its host script
    /// (`ScriptPath`) run in it the first time, as AE does when it loads an
    /// extension. Extensions share AE's "main" engine unless the host script
    /// asks for its own with `#targetengine`.
    #[cfg(any(target_os = "macos", windows))]
    fn cep_session(&mut self, panel: &bae_ui::PanelId, loaded: &crate::cep::Loaded) -> String {
        if let Some(session) = self.cep_sessions.get(panel) {
            return session.clone();
        }
        let path = loaded.extension.script_path.as_ref();
        let session = path
            .and_then(|p| std::fs::read_to_string(p).ok())
            .and_then(|source| bae_script::target_engine(&source))
            .unwrap_or_else(|| "main".to_owned());
        if let Some(path) = path {
            let inv = Invocation::with_params(
                bae_script::RUN_SCRIPT,
                serde_json::json!({
                    "session": session,
                    "source": format!("$.evalFile({});", serde_json::json!(path)),
                    "name": loaded.extension.id,
                    "file": path,
                    "time_limit": crate::cep::EVAL_TIME_LIMIT,
                }),
            );
            let (_, output) = self.document.run_with_output(&inv);
            if let Some(error) = serde_json::from_value::<bae_script::ScriptReport>(output)
                .ok()
                .and_then(|r| r.error)
            {
                tracing::warn!("CEP panel {}: host script: {error}", loaded.extension.id);
            }
        }
        self.cep_sessions.insert(panel.clone(), session.clone());
        session
    }

    /// Open Project, the unsaved changes dealt with: read the project on a
    /// worker (the progress window shows meanwhile), [`Shell::finish_read`]
    /// opens it.
    fn start_read(&mut self, path: std::path::PathBuf) {
        self.workspace.project_opening();
        let proxy = self.proxy.clone();
        self.reading = Some(project_read::ProjectRead::start(
            path,
            self.app.resources(),
            move || {
                let _ = proxy.send_event(UserEvent::Repaint {
                    delay: Duration::ZERO,
                });
            },
        ));
        self.request_redraw();
    }

    /// The project is read: it becomes the open project (an After Effects
    /// one untitled, with AE's warnings about what is missing); or the error
    /// is reported and the open project stays.
    fn finish_read(&mut self) {
        let Some(read) = self
            .reading
            .as_ref()
            .and_then(project_read::ProjectRead::poll)
        else {
            return;
        };
        let job = self.reading.take().expect("the read just polled");
        let join = std::mem::take(&mut self.join_read);
        match read {
            Ok((opened, report)) => {
                let (source, report) = report.unzip();
                let source = source.flatten();
                self.autosave.settle(&self.document);
                crate::view_state::open_read_project(
                    &self.app,
                    &mut self.document,
                    &mut self.workspace,
                    &job.path,
                    opened,
                    source,
                );
                self.back_to_last_line();
                // A project folder or `.baez` opens edited together with
                // whoever else has it open, from every way of opening it (a
                // second launch hands its paths over through
                // file.open_project too); an AE project opened from a NAS
                // says how to edit it together.
                self.solo_on_network = job.on_network();
                if join || job.was_shared() {
                    self.start_sharing();
                } else {
                    self.join_team();
                }
                if self
                    .document
                    .location()
                    .is_some_and(|l| !crate::collab::is_team_project(l))
                    && self.solo_on_network
                {
                    self.set_notice(tr(crate::collab::SAVE_AS_FOLDER_TO_SHARE).to_owned());
                }
                if bae_interop_ae::mogrt::is_template(&job.path)
                    && let Some(folder) = self.document.origin().and_then(|p| p.parent())
                {
                    let text = tr("The template’s project was unpacked to “{folder}”.");
                    self.set_notice(text.replace("{folder}", &folder.display().to_string()));
                }
                // Not shared: the old project's badge, collaborators and
                // the one followed go (#737 F).
                self.report_sharing();
                self.publish_collaborators();
                self.publish_sync();
                // (Not a copy: it goes when newer ones come.)
                if self.smoke.is_none() && self.document.recovered().is_none() {
                    // A BAE project by its folder or package, an AE one by its file.
                    let recent = self.document.location().unwrap_or(&job.path).to_owned();
                    self.list_recent(Some(&recent));
                }
                self.autosave.reset();
                self.opened(&job.path);
                let kept = self.document.kept_at().map(std::path::Path::to_owned);
                self.offer_left_copy(kept.as_deref(), true);
                let unread = report.as_ref().map(|r| r.entries.len());
                let told = report.is_some_and(|report| {
                    let parts = bae_ui::shell_part::parts(&self.app);
                    parts.iter().any(|p| p.read_from_ae(&self.app, &report))
                });
                if let Some(n) = unread.filter(|n| *n > 0 && !told) {
                    let text = tr("Not read of the project: {n}. The log says which.");
                    self.set_notice(text.replace("{n}", &n.to_string()));
                }
            }
            Err(error) => {
                let error = files::open_error(&job.path, &error);
                if !crate::view_state::script_opens_nothing(&self.app, &error) {
                    self.workspace
                        .alert(crate::ui::PendingAlert::new(bae_ui::dialog::Alert::ok(
                            bae_ui::dialog::AlertKind::Error,
                            error,
                        )));
                }
                self.offer_left_copy(Some(&job.path), false);
            }
        }
        self.request_redraw();
    }

    /// The file pickers outside the file commands (Preferences' Choose…
    /// buttons): native ones owned by the window, none in smoke tests.
    fn dialogs(&self) -> Box<dyn FileDialogs> {
        if self.smoke.is_some() {
            Box::new(NoDialogs)
        } else {
            Box::new(dialogs::Native::new(
                self.view.as_ref().map(|v| v.window.clone()),
            ))
        }
    }

    /// Runs `run` with the file dialogs for `inv`: none in smoke tests (they
    /// must never block), else the native pickers with AE-style alerts for the
    /// questions and errors ([`files::Asking`]: an unanswered question stops
    /// the run, and the alert's buttons run `inv` again with the answer).
    fn with_dialogs<T>(
        &mut self,
        inv: &Invocation,
        run: impl FnOnce(&mut Self, &mut dyn FileDialogs) -> T,
    ) -> T {
        if self.smoke.is_some() {
            return run(self, &mut NoDialogs);
        }
        let mut pickers = dialogs::Native::new(self.view.as_ref().map(|v| v.window.clone()));
        let mut asking = files::Asking::new(&mut pickers, inv);
        let out = run(self, &mut asking);
        for alert in asking.alerts(inv) {
            self.workspace.alert(alert);
        }
        self.request_redraw();
        out
    }

    /// Quit (menu, Cmd/Ctrl+Q, closing the window) unless the user keeps the
    /// project open at the unsaved-changes question. `{"restart": true}`: then
    /// start again; `{"restart_safe": true}`: again in Safe Mode.
    /// `{"update": true}`: again as the new version, unless something goes on that would be
    /// lost.
    fn quit(&mut self, event_loop: &ActiveEventLoop, inv: &Invocation) {
        let flag = |key: &str| inv.params.get(key).and_then(|v| v.as_bool()) == Some(true);
        let update = flag(crate::updates::RESTART);
        if update && self.busy().is_some() {
            self.request_redraw();
            return;
        }
        if self.smoke.is_none() {
            let go = self.with_dialogs(inv, |shell, dialogs| {
                crate::view_state::confirm_quit(
                    &shell.app,
                    &mut shell.document,
                    &shell.workspace,
                    dialogs,
                )
            });
            if go == files::Discard::Saving {
                self.save_begun(inv);
            }
            if go != files::Discard::Go {
                self.report_sharing();
                return;
            }
        }
        self.save_window_state();
        event_loop.exit();
        self.restart = flag("restart") && event_loop.exiting();
        self.restart_updated = update && event_loop.exiting();
        if flag("restart_safe") {
            self.restart_safe = event_loop.exiting();
        }
    }

    /// What goes on that ending BAE now would break off, for the box about a new version.
    fn busy(&self) -> Option<&'static str> {
        if crate::view_state::rendering(&self.app).is_some() {
            Some(tr(
                "BAE is rendering. It can be restarted when that is done.",
            ))
        } else if self.document.is_saving() || self.document.is_putting_away() {
            Some(tr("BAE is saving. It can be restarted when that is done."))
        } else if bae_platform::background::working() {
            Some(tr(
                "BAE is analyzing footage. It can be restarted when that is done.",
            ))
        } else {
            None
        }
    }

    /// Keeps the native window title in step with the project name and the
    /// unsaved-changes mark (Windows title bar, macOS Window menu and Mission
    /// Control; macOS also gets the "edited" state).
    fn sync_window_title(&mut self) {
        let Some(view) = &self.view else { return };
        let title = self.document.title();
        if title != self.window_title {
            view.window.set_title(&title);
            let dirty = self.document.is_dirty();
            if let Some(file) = self.app.resource::<bae_ui::files::ProjectFile>() {
                file.set_dirty(dirty);
            }
            #[cfg(target_os = "macos")]
            {
                use winit::platform::macos::WindowExtMacOS as _;
                view.window.set_document_edited(dirty);
            }
            self.window_title = title;
        }
    }

    /// Recreates the device after a loss, keeping the window and UI state.
    fn recover_device(&mut self, event_loop: &ActiveEventLoop) {
        let Some(view) = self.view.take() else { return };
        if !view.gpu.is_lost() {
            self.view = Some(view);
            return;
        }
        self.recoveries += 1;
        let info = view.gpu.lost_info();
        tracing::warn!(
            "GPU device lost ({}); recreating (attempt {})",
            info.map(|i| i.message).unwrap_or_default(),
            self.recoveries
        );
        if self.recoveries > MAX_DEVICE_RECOVERIES {
            let _ = crash::run_emergency_saves();
            self.fail(
                event_loop,
                &anyhow::anyhow!("the GPU device was lost repeatedly; giving up"),
            );
            return;
        }
        let window = view.window.clone();
        // The floating windows' surfaces belong to the dead device: the dock
        // opens them again; their pages wait in the main window.
        let closed = self.floats.borrow_mut().clear();
        #[cfg(any(target_os = "macos", windows))]
        for (id, _) in &closed {
            self.cep.move_out(*id, &window);
        }
        drop(closed);
        // The accesskit adapter cannot be created again for a visible window:
        // move it to the new egui state.
        let mut view = view;
        let accesskit = view.egui_state.accesskit.take();
        drop(view); // Release every resource of the dead device first.
        match self.create_view(window) {
            Ok(mut view) => {
                view.egui_state.accesskit = accesskit;
                if self.accesskit_active {
                    view.egui_ctx.enable_accesskit();
                }
                view.window.request_redraw();
                self.view = Some(view);
                // Said once per run; later losses recover silently.
                if self.recoveries == 1 {
                    self.workspace.alert(PendingAlert::new(Alert::ok(
                        AlertKind::Warning,
                        tr(GPU_LOST_NOTICE),
                    )));
                }
            }
            Err(error) => self.fail(event_loop, &error),
        }
    }

    /// Draws and presents the floating windows' passes with the main
    /// window's renderer; true when the GPU device is lost.
    fn present_floats(
        &mut self,
        frames: Vec<(egui::ViewportId, Vec<egui::epaint::ClippedShape>, f32)>,
        background: egui::Color32,
    ) -> bool {
        let Some(view) = self.view.as_mut() else {
            return false;
        };
        let mut floats = self.floats.borrow_mut();
        for (id, shapes, pixels_per_point) in frames {
            let Some(f) = floats.get_mut(id) else {
                continue;
            };
            if !view.renderer.draws(f.surface.format()) {
                tracing::warn!("a floating window's surface is {:?}", f.surface.format());
                continue;
            }
            match f.surface.acquire() {
                Ok(Some(frame)) => {
                    let (width, height) = f.surface.size();
                    view.renderer.set_white(f.surface.white());
                    view.renderer.render(
                        &view.gpu,
                        &view.egui_ctx,
                        UiOutput {
                            shapes,
                            textures_delta: Default::default(),
                            pixels_per_point,
                        },
                        frame.view(),
                        [width, height],
                        background,
                    );
                    f.window.pre_present_notify();
                    let suboptimal = frame.is_suboptimal();
                    frame.present();
                    if suboptimal {
                        f.surface.handle_suboptimal();
                    }
                }
                Ok(None) if cfg!(windows) && f.surface.behind() => f.window.request_redraw(),
                Ok(None) => {}
                Err(GpuError::SurfaceLost) => {
                    match view.gpu.create_surface(f.window.clone()) {
                        Ok(surface) => f.surface.replace_surface(surface),
                        Err(error) => {
                            tracing::error!("cannot recreate a floating surface: {error}")
                        }
                    }
                    f.window.request_redraw();
                }
                Err(GpuError::DeviceLost(_)) => return true,
                Err(error) => tracing::warn!("floating window frame skipped: {error}"),
            }
        }
        false
    }

    fn redraw(&mut self, event_loop: &ActiveEventLoop) {
        // Floating windows on: every window asking draws one frame (it draws
        // them all).
        if self.view.as_ref().is_some_and(|v| v.native)
            && std::mem::replace(&mut self.redrawn, true)
        {
            return;
        }
        if let Some(locks) = self.app.resource::<bae_ui::keylocks::KeyLocks>() {
            locks.set_caps_lock(caps_lock::on());
        }
        self.show_plugin_notices();
        self.free_memory();
        self.show_waiting_plugins();
        self.show_misplaced();
        self.show_undrawn_layer();
        self.show_gpu_memory_notice();
        self.show_storage_notice();
        let Some(view) = self.view.as_mut() else {
            return;
        };
        #[cfg(target_os = "macos")]
        {
            // A backing-scale notification can precede the physical resize event.
            let size = view.window.inner_size();
            if view.surface.size() != (size.width, size.height) {
                view.surface.resize(size.width, size.height);
            }
        }
        let frame_start = Instant::now();
        tracing::trace!(frame = view.status.frames, "redraw");

        egui_winit::update_viewport_info(
            &mut view.viewport_info,
            &view.egui_ctx,
            &view.window,
            false,
        );
        // The panel under files that are dragged over the window shows that it takes them.
        let hovering = !view.egui_state.egui_input().hovered_files.is_empty();
        if hovering && let Some(pos) = pointer_over(&view.window) {
            let moved = egui::Event::PointerMoved(pos / view.egui_ctx.zoom_factor());
            view.egui_state.egui_input_mut().events.push(moved);
            view.egui_ctx.request_repaint();
        }
        let mut input = view.egui_state.take_egui_input(&view.window);
        if input.focused {
            view.status.user_is_there(&input.events);
        }
        input
            .viewports
            .insert(egui::ViewportId::ROOT, view.viewport_info.clone());
        let native_floating = view.native;
        if native_floating {
            carry_drag(view, &self.floats, self.pressed_in, &mut input);
            let mut floats = self.floats.borrow_mut();
            floats.begin(&view.viewport_info, input.time);
            input.viewports.extend(floats.infos());
            drop(floats);
            // A panel being dragged between windows: where the pointer is on
            // the screen (the window it started in may not hear it).
            let pointer = bae_ui::dock::dragging(&view.egui_ctx)
                .then(|| floating::os_pointer(&view.window, view.egui_ctx.zoom_factor()))
                .flatten();
            bae_ui::dock::set_pointer(&view.egui_ctx, pointer);
            bae_ui::dock::set_screens(
                &view.egui_ctx,
                screens(event_loop, view.egui_ctx.zoom_factor()),
            );
        }
        #[cfg(target_os = "macos")]
        control_click_as_secondary(&mut input.events, &mut view.control_click);
        input.events.append(&mut view.screenshots);
        view.viewport_info.events.clear();

        let registry = self.app.resource::<Arc<ViewportTextureRegistry>>().cloned();
        // A RAM upload completed before this redraw can be picked in this
        // pass. Keep the post-layout sync for textures published by panels.
        if let Some(registry) = registry.as_deref() {
            view.renderer.sync_viewports(&view.gpu, registry);
        }
        if self.smoke.is_none()
            && let Some(craft) = self.workspace.craft()
        {
            let refresh = if craft.playback().every_picture {
                view.surface
                    .set_present_mode(PresentModePreference::Ordered);
                view.refresh_rate()
            } else {
                view.surface
                    .set_present_mode(PresentModePreference::LowLatency);
                None
            };
            craft.set_refresh(refresh);
        }
        let workspace = &mut self.workspace;
        let status = &view.status;
        let document = &self.document;
        let resources = self.app.resources();
        let mut invocations = Vec::new();
        let opening = self.reading.as_ref().map(|job| job.path.as_path());
        let events = input.events.len();
        // What a command can be done to changes with a click or a key, not with a move.
        let only_moves = |e: &egui::Event| {
            use egui::Event::{MouseMoved, MouseWheel, PointerGone, PointerMoved, Zoom};
            matches!(
                e,
                PointerMoved(_) | PointerGone | MouseMoved(_) | MouseWheel { .. } | Zoom(_)
            )
        };
        if !input.events.iter().all(only_moves) {
            self.menu_items.asked();
        }
        let heard = self.heard.take();
        let before_ui = Instant::now();
        let output = view.egui_ctx.run_ui(input, |ui| {
            invocations = workspace.ui(ui, status, document, resources);
            // A project dropped where no panel took it opens (#866).
            if let Some(path) = bae_ui::drag::untaken_file(ui.ctx(), files::opens_on_drop) {
                invocations.extend(open_files_invocation(&[path]));
            }
            if let Some(path) = opening {
                project_read::progress(ui.ctx(), path);
            }
        });
        self.ui_passes += 1;
        let ui_took = before_ui.elapsed();
        // The floating windows' passes (run inside the main one).
        let (float_passes, float_textures) = {
            let mut floats = self.floats.borrow_mut();
            invocations.extend(open_files_invocation(&floats.take_dropped()));
            (floats.take_drawn(), floats.take_deltas())
        };
        if native_floating {
            self.native_menus
                .extend(bae_ui::native_menu::take_requests(&view.egui_ctx));
        }
        #[cfg(target_os = "macos")]
        {
            menu::sync_title_theme(&view.window);
            for window in self.floats.borrow().windows() {
                menu::sync_title_theme(window);
            }
        }
        if let Some(menu) = &mut self.menu {
            #[cfg(windows)]
            menu.sync_theme(&view.window);
            let open = workspace.open_panels();
            let focused = workspace.focused_kind();
            let cx = bae_ui::menu::MenuContext::new(
                document.stage(),
                resources,
                workspace.active_workspace(),
            )
            .with_focused(focused.as_deref())
            .with_open_panels(&open);
            // A text field in a floating window counts too.
            let float_typing = self.floats.borrow_mut().focused().is_some_and(|f| f.typing);
            #[cfg(target_os = "macos")]
            let text_focus = view.egui_ctx.text_edit_focused()
                || float_typing
                || key_window(view, &self.floats)
                    .is_some_and(|w| self.cep.page_takes_edit_keys(&w));
            #[cfg(not(target_os = "macos"))]
            let text_focus = view.egui_ctx.text_edit_focused() || float_typing;
            let now = Instant::now();
            match self.menu_items.later(now) {
                None => {
                    menu.sync(workspace.keymap(), &cx, text_focus);
                    self.menu_items.done(now);
                }
                Some(at) => {
                    self.repaint_at = Some(self.repaint_at.map_or(at, |other| other.min(at)));
                }
            }
            #[cfg(windows)]
            win_keys::follow(workspace.keymap());
            menu.sync_recent_presets(resources);
            menu.sync_workspace_titles(workspace);
            // File ▸ Branches ▸ Switch To, when the lines or the edited one changed.
            let versions = document.versions().lock();
            let key = (versions.history.version(), versions.line.clone());
            if self.lines_menu.as_ref() != Some(&key) {
                menu.set_lines(menu::menu_lines(&versions));
                self.lines_menu = Some(key);
            }
            #[cfg(windows)]
            menu.sync_preview_visibility(&view.window, workspace.playback().full_screen);
        }
        let alone = copies(&output.platform_output).then(clipboard::alone);
        let mut platform = output.platform_output;
        settle_cursor(&view.window, &mut platform);
        view.egui_state
            .handle_platform_output_with_event_loop(&view.window, event_loop, platform);
        drop(alone);

        // Root-viewport commands from the UI (custom title bar: drag, minimize,
        // maximize, close …).
        let mut close_requested = false;
        // Screenshots the UI asked for (the color picker's eyedropper): the
        // frame is drawn a second time offscreen and read back below.
        let screenshots: Vec<egui::UserData> = output
            .viewport_output
            .get(&egui::ViewportId::ROOT)
            .map(|root| {
                root.commands
                    .iter()
                    .filter_map(|c| match c {
                        egui::ViewportCommand::Screenshot(u) => Some(u.clone()),
                        _ => None,
                    })
                    .collect()
            })
            .unwrap_or_default();
        let screenshot_shapes = (!screenshots.is_empty()).then(|| output.shapes.clone());
        if let Some(root) = output.viewport_output.get(&egui::ViewportId::ROOT) {
            let cancel = root
                .commands
                .iter()
                .any(|c| matches!(c, egui::ViewportCommand::CancelClose));
            let mut actions = Vec::new();
            egui_winit::process_viewport_commands(
                &view.egui_ctx,
                &mut view.viewport_info,
                root.commands.iter().cloned(),
                &view.window,
                &mut actions,
            );
            close_requested = !cancel
                && view
                    .viewport_info
                    .events
                    .iter()
                    .any(|e| matches!(e, egui::ViewportEvent::Close));
        }

        // Floating windows: their commands and platform output; those no
        // longer shown close, new ones open; the one following the pointer
        // is translucent.
        let mut float_frames = Vec::new();
        let mut closed_floats = Vec::new();
        if native_floating {
            self.floats
                .borrow_mut()
                .set_translucent(bae_ui::dock::translucent_window(&view.egui_ctx));
            let active = view.window.has_focus() || self.floats.borrow().any_focused();
            let options = SurfaceOptions {
                present_mode: PresentModePreference::LowLatency,
                color: surface_color(&self.prefs.current()),
                ..SurfaceOptions::default()
            };
            let mut floats = self.floats.borrow_mut();
            for mut pass in float_passes {
                if let Some(f) = floats.get_mut(pass.id) {
                    f.typing = pass.platform.ime.is_some();
                    settle_cursor(&f.window, &mut pass.platform);
                    let _alone = copies(&pass.platform).then(clipboard::alone);
                    f.state.handle_platform_output_with_event_loop(
                        &f.window,
                        event_loop,
                        pass.platform,
                    );
                    float_frames.push((pass.id, pass.shapes, pass.pixels_per_point));
                }
            }
            closed_floats = floats.finish(
                &view.egui_ctx,
                event_loop,
                &output.viewport_output,
                floating::NewWindows {
                    gpu: &view.gpu,
                    options,
                    owner: &view.window,
                    active,
                    proxy: self.proxy.clone(),
                },
            );
        }

        // (A new one may be on another display.)
        follow_displays(&self.app, view, &self.floats.borrow());
        if let Some(registry) = registry.as_deref() {
            view.renderer.sync_viewports(&view.gpu, registry);
        }
        // Floating windows on: every window's texture changes in pass order
        // (the nested passes ran first), uploaded before any window draws,
        // freed after all. Off: the main frame's, with it.
        let (main_textures, float_textures) = if native_floating {
            let mut textures = float_textures;
            textures.append(output.textures_delta);
            view.renderer.upload_textures(&view.gpu, &mut textures);
            (egui::TexturesDelta::default(), Some(textures))
        } else {
            (output.textures_delta, None)
        };
        let ui_output = UiOutput {
            shapes: output.shapes,
            textures_delta: main_textures,
            pixels_per_point: output.pixels_per_point,
        };
        let craft = self.workspace.craft();
        let (width, height) = view.surface.size();
        let background = view.egui_ctx.global_style().visuals.panel_fill;

        let mut presented = false;
        let mut device_lost = false;
        let mut drew = Duration::ZERO;
        // While the window is covered there is no frame to draw in: the
        // surface asks the window itself each time. The last `Occluded` event
        // is not relied on: if the one that ends it did not come, the old
        // picture would stay for good (#1160).
        let before = Instant::now();
        let frame = view.surface.acquire();
        let waited = before.elapsed();
        match frame {
            Ok(Some(frame)) => {
                view.renderer.set_white(view.surface.white());
                let before = Instant::now();
                view.renderer.render(
                    &view.gpu,
                    &view.egui_ctx,
                    ui_output,
                    frame.view(),
                    [width, height],
                    background,
                );
                view.window.pre_present_notify();
                let suboptimal = frame.is_suboptimal();
                frame.present();
                drew = before.elapsed();
                self.frame_shown = true;
                if let Some(craft) = craft {
                    craft.frame_presented(Instant::now());
                }
                if suboptimal {
                    view.surface.handle_suboptimal();
                }
                presented = true;
            }
            result => {
                match result {
                    Err(GpuError::SurfaceLost) => {
                        match view.gpu.create_surface(view.window.clone()) {
                            Ok(surface) => view.surface.replace_surface(surface),
                            Err(error) => tracing::error!("cannot recreate the surface: {error}"),
                        }
                        view.window.request_redraw();
                    }
                    Err(GpuError::DeviceLost(_)) => device_lost = true,
                    Err(error) => tracing::warn!("frame skipped: {error}"),
                    // (macOS says the same of a window it does not show.)
                    Ok(_) if cfg!(windows) && view.surface.behind() => {
                        tracing::debug!("the GPU is behind: this frame is left out");
                        view.window.request_redraw();
                    }
                    Ok(_) => {}
                }
                // Keep egui's texture state in sync even without a frame; smoke
                // tests render offscreen so they keep exercising the full path.
                if self.smoke.is_some() && !device_lost {
                    let target = view.renderer.offscreen(&view.gpu, [width, height]);
                    view.renderer.render(
                        &view.gpu,
                        &view.egui_ctx,
                        ui_output,
                        &target.create_view(&Default::default()),
                        [width, height],
                        background,
                    );
                    if let Some(smoke) = &mut self.smoke {
                        smoke.offscreen += 1;
                    }
                    presented = true;
                } else if !device_lost {
                    view.renderer
                        .apply_textures(&view.gpu, ui_output.textures_delta);
                }
            }
        }
        if native_floating {
            if !device_lost {
                device_lost = self.present_floats(float_frames, background);
                // Nothing presented to a hidden main window paces the frames:
                // count this one as shown, so idle repaints wait a refresh.
                if !presented {
                    self.last_present = Some(Instant::now());
                }
            }
            if let Some(view) = self.view.as_mut()
                && let Some(textures) = float_textures
            {
                view.renderer.apply_textures(&view.gpu, textures);
            }
            #[cfg(any(target_os = "macos", windows))]
            if let Some(view) = &self.view {
                for (id, _) in &closed_floats {
                    self.cep.move_out(*id, &view.window);
                }
            }
            drop(closed_floats);
        }
        let Some(view) = self.view.as_mut() else {
            return;
        };
        view.gpu.poll();
        if let Some(shapes) = screenshot_shapes
            && (presented || view.surface.behind())
            && !device_lost
        {
            let ppp = output.pixels_per_point;
            if let Some(image) = screenshot(view, shapes, [width, height], ppp, background) {
                let image = Arc::new(image);
                for user_data in screenshots {
                    view.screenshots.push(egui::Event::Screenshot {
                        viewport_id: egui::ViewportId::ROOT,
                        user_data,
                        image: image.clone(),
                    });
                }
                view.window.request_redraw();
            }
        }

        if presented {
            self.last_present = Some(Instant::now());
            if let Some(updates) = &mut self.workspace.updates {
                updates.window_shown(Instant::now());
            }
            let took = frame_start.elapsed();
            self.drawing = took.saturating_sub(waited);
            if let Some((_, busy)) = self.to_show {
                self.document.took_to_show(
                    busy + took.saturating_sub(waited),
                    refresh_interval(view.refresh_rate()),
                );
            }
            let ms = took.as_secs_f32() * 1000.0;
            // `BAE_LOG=bae_frame=debug`: every frame's time, for measuring
            // that the UI never stalls, and how much of it was waiting for
            // the screen or the GPU.
            let waited = waited.as_secs_f32() * 1000.0;
            // `ui`: the panels; `draw`: their picture given to the GPU; `age`: since the
            // oldest move or click it shows.
            let ui = ui_took.as_secs_f32() * 1000.0;
            let draw = drew.as_secs_f32() * 1000.0;
            let age = heard.map_or(0.0, |at| at.elapsed().as_secs_f32() * 1000.0);
            tracing::debug!(target: "bae_frame", ms, waited, ui, draw, age, events);
            let status = &mut view.status;
            status.frame_ms = if status.frames == 0 {
                ms
            } else {
                status.frame_ms * 0.9 + ms * 0.1
            };
            status.frames += 1;
            status.size_px = [width, height];
            status.pixels_per_point = output.pixels_per_point;
        }

        self.to_show = None;

        // Run after the frame (and outside the borrow of the view).
        self.pending.extend(invocations);
        if device_lost {
            self.recover_device(event_loop);
            return;
        }
        if close_requested {
            // Asked (unsaved changes) after the frame, outside the redraw.
            self.pending.push(Invocation::new(ids::QUIT));
            return;
        }
        if presented
            && let Some(report) = &mut self.play_report
            && let Some(craft) = self.workspace.craft()
        {
            let media = bae_render::footage::shared_media_library(&view.gpu);
            match report.next(&mut self.document, &*craft, media.as_deref()) {
                play_report::Next::Wait => {}
                play_report::Next::Press(inv) => self.pending.push(inv),
                play_report::Next::Done(text) => {
                    println!("{text}");
                    tracing::info!("{text}");
                    self.play_report = None;
                    event_loop.exit();
                }
            }
            // Playback paces its own frames; this only keeps looking.
            let look = Instant::now() + Duration::from_millis(200);
            self.repaint_at = Some(self.repaint_at.map_or(look, |at| at.min(look)));
        }
        if presented && let Some(smoke) = &mut self.smoke {
            smoke.rendered += 1;
            smoke.last_progress = Instant::now();
            // `BAE_SMOKE_LOSE_GPU=<frame>`: the device is lost after that
            // frame, and the run passes only if the app recovers.
            if std::env::var("BAE_SMOKE_LOSE_GPU")
                .ok()
                .and_then(|v| v.parse().ok())
                == Some(smoke.rendered)
            {
                view.gpu.simulate_device_loss();
            }
            // Once: a frame may still arrive while the loop exits.
            if smoke.rendered == smoke.target {
                let elapsed = smoke.started.elapsed();
                let summary = format!(
                    "smoke test passed: {} frames in {:.1} ms ({} offscreen) on {}",
                    smoke.rendered,
                    elapsed.as_secs_f64() * 1000.0,
                    smoke.offscreen,
                    view.gpu.summary()
                );
                let errors = view.gpu.uncaptured_error_count();
                if errors > 0 {
                    self.fail(
                        event_loop,
                        &anyhow::anyhow!("smoke test: {errors} wgpu validation errors"),
                    );
                } else {
                    println!("{summary}");
                    tracing::info!("{summary}");
                    event_loop.exit();
                }
            }
        }
    }
}

impl Shell {
    /// Shows the system menu a popup asked for in the last frame
    /// (`bae_ui::native_menu`) in the popup's window; one at a time (the
    /// others close). A choice comes back as its menu event.
    fn show_native_menu(&mut self) {
        let Some(view) = self.view.as_ref() else {
            return;
        };
        // A menu whose choice did not come: closed without one.
        if let Some((owner, viewport, _)) = self.native_menu_shown.take() {
            bae_ui::native_menu::deliver(&view.egui_ctx, owner, None);
            self.redraw_viewport(viewport);
        }
        let Some(view) = self.view.as_ref() else {
            return;
        };
        let mut requests = std::mem::take(&mut self.native_menus);
        let Some(request) = requests.pop() else {
            return;
        };
        for other in requests {
            bae_ui::native_menu::deliver(&view.egui_ctx, other.owner, None);
        }
        let window = self.viewport_window(request.viewport);
        let chosen = window.as_ref().is_some_and(|window| {
            let zoom = view.egui_ctx.zoom_factor();
            let (paths, chosen) =
                native_menus::show(window, &request, zoom, self.workspace.keymap());
            tracing::debug!(at = ?request.at, lines = paths.len(), chosen, "popup shown as a system menu");
            if chosen {
                self.native_menu_shown = Some((request.owner, request.viewport, paths));
            }
            chosen
        });
        if !chosen {
            bae_ui::native_menu::deliver(&view.egui_ctx, request.owner, None);
        }
        self.redraw_viewport(request.viewport);
    }

    /// Line `index` of the popup's system menu was chosen: its popup runs it.
    fn native_menu_chosen(&mut self, index: &str) {
        let Some((owner, viewport, paths)) = self.native_menu_shown.take() else {
            return;
        };
        if let Some(view) = self.view.as_ref() {
            let path = index
                .parse::<usize>()
                .ok()
                .and_then(|i| paths.get(i).cloned());
            tracing::debug!(index, ?path, "popup system menu line chosen");
            bae_ui::native_menu::deliver(&view.egui_ctx, owner, path);
        }
        self.redraw_viewport(viewport);
    }

    /// The OS window drawing `viewport`: the main one or a floating one.
    fn viewport_window(&self, viewport: egui::ViewportId) -> Option<Arc<Window>> {
        if viewport == egui::ViewportId::ROOT {
            return self.view.as_ref().map(|v| v.window.clone());
        }
        self.floats.borrow().window(viewport).cloned()
    }

    /// Redraws `viewport`'s window (and so the frame that draws it).
    fn redraw_viewport(&self, viewport: egui::ViewportId) {
        if let Some(window) = self.viewport_window(viewport) {
            window.request_redraw();
        }
    }
}

/// Floating windows on: something dragged in the UI (an effect, project
/// items: egui's drag and drop) over another of the app's windows than the
/// one it started in: that window hears the pointer, and its release, so it
/// takes the drop (the window the button went down in hears them all).
/// `input` is the main window's for this frame.
fn carry_drag(
    view: &WindowView,
    floats: &floating::Shared,
    pressed_in: Option<WindowId>,
    input: &mut egui::RawInput,
) {
    if !egui::DragAndDrop::has_any_payload(&view.egui_ctx) {
        return;
    }
    let Some(pointer) = floating::os_pointer(&view.window, view.egui_ctx.zoom_factor()) else {
        return;
    };
    let mut floats = floats.borrow_mut();
    let events = |at: egui::Pos2| {
        let mut events = vec![egui::Event::PointerMoved(at)];
        if !pointer.down {
            events.push(egui::Event::PointerButton {
                pos: at,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            });
        }
        events
    };
    // Floating windows are above the main one.
    if let Some((id, at)) = floats.at(&view.egui_ctx, pointer.pos) {
        if let Some(f) = floats.get_mut(id)
            && Some(f.window.id()) != pressed_in
        {
            f.state.egui_input_mut().events.extend(events(at));
        }
        return;
    }
    let ppp = egui_winit::pixels_per_point(&view.egui_ctx, &view.window);
    if let Some(inner) = egui_winit::inner_rect_in_points(&view.window, ppp)
        && inner.contains(pointer.pos)
        && Some(view.window.id()) != pressed_in
    {
        input
            .events
            .extend(events(pointer.pos - inner.min.to_vec2()));
    }
}

/// The window with the keyboard: the main window, or a floating one.
#[cfg(target_os = "macos")]
fn key_window(view: &WindowView, floats: &floating::Shared) -> Option<Arc<Window>> {
    if !view.native || view.window.has_focus() {
        return Some(view.window.clone());
    }
    floats.borrow_mut().focused().map(|f| f.window.clone())
}

/// Whether egui may read the clipboard for `event`: a key of its paste shortcuts (Ctrl+V,
/// Shift+Insert, Paste) was pressed.
fn may_paste(event: &WindowEvent) -> bool {
    use winit::keyboard::{Key, KeyCode, NamedKey, PhysicalKey};
    let WindowEvent::KeyboardInput { event: key, .. } = event else {
        return false;
    };
    let pastes = match &key.logical_key {
        Key::Named(NamedKey::Paste | NamedKey::Insert) => true,
        Key::Character(c) if c.eq_ignore_ascii_case("v") => true,
        _ => key.physical_key == PhysicalKey::Code(KeyCode::KeyV),
    };
    key.state.is_pressed() && pastes
}

/// Whether egui writes to the clipboard when it is given `output`.
fn copies(output: &egui::PlatformOutput) -> bool {
    use egui::OutputCommand::{CopyImage, CopyText};
    let mut commands = output.commands.iter();
    commands.any(|c| matches!(c, CopyText(_) | CopyImage(_)))
}

/// The pointer of a pass, for the system to show: one of BAE's own
/// ([`bae_ui::cursor`]) or one of the system's.
fn settle_cursor(window: &Window, output: &mut egui::PlatformOutput) {
    bae_ui::cursor::settle(output);
    #[cfg(target_os = "macos")]
    {
        let own = output.cursor_image.take();
        if own.is_some() {
            // (What is under it: `None` would hide the pointer.)
            output.cursor_icon = egui::CursorIcon::Default;
        }
        mac_cursor::show(window, own.as_ref(), window.scale_factor() as f32);
    }
    #[cfg(not(target_os = "macos"))]
    let _ = window;
}

/// Where the pointer is at an event that comes without its moves: while the Finder or the
/// Explorer drags files over a window, the window hears of the files and not of the pointer,
/// and the panel under it is the one that takes them. (Nor does macOS say where a trackpad's
/// smart zoom is.)
fn pointer_unsaid(
    event: &WindowEvent,
    window: &Window,
    ctx: &egui::Context,
) -> Option<egui::Event> {
    let unsaid = match event {
        WindowEvent::DroppedFile(_) => true,
        WindowEvent::HoveredFile(_) => cfg!(windows),
        WindowEvent::DoubleTapGesture { .. } => cfg!(target_os = "macos"),
        _ => false,
    };
    let pos = unsaid.then(|| pointer_over(window)).flatten()?;
    Some(egui::Event::PointerMoved(pos / ctx.zoom_factor()))
}

/// The pointer's place in `window` as the system has it, in points.
fn pointer_over(window: &Window) -> Option<egui::Pos2> {
    #[cfg(target_os = "macos")]
    {
        open_documents::pointer_in_view(window)
    }
    #[cfg(windows)]
    {
        use windows::Win32::Foundation::POINT;
        use windows::Win32::UI::WindowsAndMessaging::GetCursorPos;
        let mut at = POINT::default();
        // SAFETY: a plain Win32 query with a valid out pointer.
        unsafe { GetCursorPos(&mut at) }.ok()?;
        let corner = window.inner_position().ok()?;
        let scale = window.scale_factor() as f32;
        let at = egui::vec2((at.x - corner.x) as f32, (at.y - corner.y) as f32) / scale;
        Some(at.to_pos2())
    }
    #[cfg(not(any(target_os = "macos", windows)))]
    {
        let _ = window;
        None
    }
}

/// Gives `event` to a window's egui state, with the shell's key fixes
/// (Shift+numpad keys, numpad keys of their own); returns egui-winit's
/// response and where the event's egui events start in the state's input.
fn feed_event(
    state: &mut egui_winit::State,
    window: &Window,
    event: &WindowEvent,
    held: &mut numpad::Held,
    #[cfg(windows)] typing: bool,
) -> (egui_winit::EventResponse, usize) {
    if let WindowEvent::ModifiersChanged(m) = event {
        held.change(m.state());
    }
    // Windows says nothing of a pointer that stays where it is while a dialog that has closed
    // (answered with a key) held up the window: the window forgot it, and its next click.
    if let WindowEvent::MouseInput { device_id, .. } = event
        && !state.is_pointer_in_window()
        && let Some(at) = pointer_over(window)
    {
        let at = at * window.scale_factor() as f32;
        let moved = WindowEvent::CursorMoved {
            device_id: *device_id,
            position: winit::dpi::PhysicalPosition::new(at.x.into(), at.y.into()),
        };
        let _ = state.on_window_event(window, &moved);
    }
    let before = state.egui_input().events.len();
    // egui reads the clipboard itself when a paste shortcut is pressed.
    #[cfg(not(windows))]
    let reads = may_paste(event);
    #[cfg(windows)]
    let reads = may_paste(event)
        && matches!(event, WindowEvent::KeyboardInput { event: key, .. }
            if win_keys::pastes(held.now, (&key.logical_key, key.physical_key)));
    // What Illustrator copied may be on its way (`artwork::Clipboard::window`): the window does not
    // stand still for its text, which only a text field wants. `restore_paste` has the key.
    #[cfg(windows)]
    let skips = reads && !typing && clipboard::busy();
    #[cfg(not(windows))]
    let skips = false;
    let response = if skips {
        egui_winit::EventResponse {
            consumed: true,
            repaint: true,
        }
    } else {
        let alone = reads.then(clipboard::alone);
        let response = state.on_window_event(window, event);
        drop(alone);
        response
    };
    // (In a text field there is nothing to paste where the clipboard has no text.)
    #[cfg(windows)]
    if !typing
        && let WindowEvent::KeyboardInput {
            event: key,
            is_synthetic: false,
            ..
        } = event
        && key.state.is_pressed()
    {
        let input = state.egui_input_mut();
        let which = (&key.logical_key, key.physical_key);
        win_keys::restore_paste(&mut input.events, before, held.now, which, key.repeat);
    }
    #[cfg(windows)]
    if typing
        && let WindowEvent::KeyboardInput {
            event: key,
            is_synthetic: false,
            ..
        } = event
        && key.state.is_pressed()
    {
        use winit::platform::modifier_supplement::KeyEventExtModifierSupplement;
        let input = state.egui_input_mut();
        win_keys::restore_altgr(
            &mut input.events,
            before,
            held.now,
            key.text_with_all_modifiers(),
        );
    }
    // Shift+numpad navigation keys (Windows drops Shift around them, #468);
    // the numpad Enter is its own key for shortcuts.
    if let WindowEvent::KeyboardInput { event: key, .. } = event
        && let winit::keyboard::PhysicalKey::Code(code) = key.physical_key
    {
        numpad::mark_pad_enter(&mut state.egui_input_mut().events, before, code);
        numpad::restore_shift(
            &mut state.egui_input_mut().events,
            before,
            code,
            &key.logical_key,
            held.shift_up,
        );
    }
    // Numpad keys are their own keys in AE's shortcuts (#261).
    if let WindowEvent::KeyboardInput { event: key, .. } = event
        && let winit::keyboard::PhysicalKey::Code(code) = key.physical_key
        && let Some(pad) = numpad::key(code, &key.logical_key)
    {
        // egui-winit sends no event for numpad `*`: the modifiers held now.
        numpad::rewrite(
            &mut state.egui_input_mut().events,
            before,
            pad,
            key.state.is_pressed(),
            key.repeat,
            held.now,
        );
    }
    (response, before)
}

/// The screens' areas in points, on the global desktop
/// (`bae_ui::dock::set_screens`).
fn screens(event_loop: &ActiveEventLoop, zoom: f32) -> Vec<egui::Rect> {
    event_loop
        .available_monitors()
        .map(|m| screen_rect(m.position(), m.size(), m.scale_factor(), zoom))
        .collect()
}

/// A monitor's area in egui points: its pixels at its own scale, as winit
/// places windows on it.
fn screen_rect(
    position: winit::dpi::PhysicalPosition<i32>,
    size: winit::dpi::PhysicalSize<u32>,
    scale_factor: f64,
    zoom: f32,
) -> egui::Rect {
    let scale = scale_factor as f32 * zoom;
    egui::Rect::from_min_size(
        egui::pos2(position.x as f32 / scale, position.y as f32 / scale),
        egui::vec2(size.width as f32 / scale, size.height as f32 / scale),
    )
}

/// macOS: a Control-click is a right click (`down`: Control was held when
/// the button went down).
#[cfg(target_os = "macos")]
fn control_click_as_secondary(events: &mut [egui::Event], down: &mut bool) {
    for event in events {
        if let egui::Event::PointerButton {
            button,
            pressed,
            modifiers,
            ..
        } = event
            && *button == egui::PointerButton::Primary
        {
            if *pressed {
                *down = modifiers.ctrl;
            }
            if *down {
                *button = egui::PointerButton::Secondary;
            }
            if !*pressed {
                *down = false;
            }
        }
    }
}

/// Shows `path` in Finder / Explorer (Reveal Preferences).
fn reveal(path: &std::path::Path) {
    bae_platform::reveal(path);
}

/// Draws `shapes` (this frame's UI, textures already uploaded) offscreen and
/// reads the pixels back, for `ViewportCommand::Screenshot`. Rare (one click of
/// the eyedropper), so the readback waits for the GPU.
fn screenshot(
    view: &mut WindowView,
    shapes: Vec<egui::epaint::ClippedShape>,
    size: [u32; 2],
    pixels_per_point: f32,
    background: egui::Color32,
) -> Option<egui::ColorImage> {
    let texture = view.renderer.offscreen(&view.gpu, size);
    view.renderer.render(
        &view.gpu,
        &view.egui_ctx,
        UiOutput {
            shapes,
            textures_delta: Default::default(),
            pixels_per_point,
        },
        &texture.create_view(&Default::default()),
        size,
        background,
    );
    let data = bae_gpu::transfer::read_texture(&view.gpu, &texture)
        .map_err(|e| tracing::warn!("screenshot readback failed: {e}"))
        .ok()?;
    let pixels = (0..data.height)
        .flat_map(|y| (0..data.width).map(move |x| (x, y)))
        .map(|(x, y)| view.renderer.color_of(data.pixel(x, y)))
        .collect();
    Some(egui::ColorImage::new(
        [data.width as usize, data.height as usize],
        pixels,
    ))
}

/// The system's double-click interval, seconds (Windows: Mouse settings,
/// 500 ms by default; macOS: Double-click speed). 0.5 s elsewhere.
fn double_click_time() -> f64 {
    #[cfg(windows)]
    {
        // SAFETY: no arguments; reads a per-user system setting.
        let ms = unsafe { windows::Win32::UI::Input::KeyboardAndMouse::GetDoubleClickTime() };
        if ms > 0 {
            return f64::from(ms) / 1000.0;
        }
    }
    #[cfg(target_os = "macos")]
    {
        use objc2::{class, msg_send};
        // SAFETY: `+[NSEvent doubleClickInterval]` returns an NSTimeInterval
        // (double) and has no preconditions.
        let s: f64 = unsafe { msg_send![class!(NSEvent), doubleClickInterval] };
        if s > 0.0 {
            return s;
        }
    }
    0.5
}

/// How far apart (physical pixels, either way) the clicks of a double-click
/// may be: half of Windows' double-click rectangle (4 px by default). macOS
/// has no such setting; egui's click distance applies.
fn double_click_distance() -> Option<f32> {
    #[cfg(windows)]
    {
        use windows::Win32::UI::WindowsAndMessaging::{
            GetSystemMetrics, SM_CXDOUBLECLK, SM_CYDOUBLECLK,
        };
        // SAFETY: reads system metrics; no preconditions.
        let (w, h) = unsafe {
            (
                GetSystemMetrics(SM_CXDOUBLECLK),
                GetSystemMetrics(SM_CYDOUBLECLK),
            )
        };
        if w > 0 && h > 0 {
            return Some(w.max(h) as f32 / 2.0);
        }
    }
    None
}

/// The command for projects Finder asked to open: one project at a time, like AE and
/// like `bae <project>`, so only the first is opened. Goes through the normal
/// `file.open_project` (unsaved-changes question, error dialog).
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
/// Files opened from outside (Finder, Explorer, a later launch): the first
/// project opens, else every file is imported.
/// How often the window redraws while agents' tool calls run.
const AGENT_REDRAW: Duration = Duration::from_millis(33);

fn open_paths_invocation(app: &App, paths: &[std::path::PathBuf]) -> Option<Invocation> {
    // A project opens (an After Effects one too, as in AE); other files are
    // imported.
    if let Some(project) = paths.iter().find(|p| {
        bae_model::project::is_named_project_or_package(p)
            || p.file_name().is_some_and(|n| n == "project.json")
            || crate::files::opens_as_ae(p)
            || crate::files::opens_as_premiere(p)
    }) {
        open_files_invocation(std::slice::from_ref(project))
    } else if paths.is_empty() {
        None
    } else {
        let parts = bae_ui::shell_part::parts(app);
        parts.iter().find_map(|part| part.import(paths))
    }
}

pub(crate) fn open_files_invocation(paths: &[std::path::PathBuf]) -> Option<Invocation> {
    let (first, rest) = paths.split_first()?;
    if !rest.is_empty() {
        tracing::warn!("only the first project is opened: {}", first.display());
    }
    Some(Invocation::with_params(
        ids::OPEN_PROJECT,
        serde_json::json!({ "path": first.to_string_lossy() }),
    ))
}

/// Window and taskbar icon from the icon group linked into `bae.exe`
/// (`apps/windows_resources.rs`, `assets/icons/app/bae.res`).
#[cfg(windows)]
fn with_exe_icon(attributes: winit::window::WindowAttributes) -> winit::window::WindowAttributes {
    use winit::platform::windows::{IconExtWindows as _, WindowAttributesExtWindows as _};
    /// `GROUP_ICON_ID` in `xtask/src/icon.rs`.
    const APP_ICON_RESOURCE: u16 = 1;
    match winit::window::Icon::from_resource(APP_ICON_RESOURCE, None) {
        Ok(icon) => attributes
            .with_window_icon(Some(icon.clone()))
            .with_taskbar_icon(Some(icon)),
        Err(error) => {
            tracing::warn!("app icon resource not found: {error}");
            attributes
        }
    }
}

impl ApplicationHandler<UserEvent> for Shell {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.view.is_some() {
            return;
        }
        let window = match self.create_window(event_loop) {
            Ok(window) => window,
            Err(error) => return self.fail(event_loop, &error),
        };
        match self.create_view(window) {
            Ok(mut view) => {
                // Screen readers (VoiceOver, Narrator) and UI automation read the
                // labelled widgets through accesskit (issue #116).
                view.egui_state
                    .init_accesskit(event_loop, &view.window, self.proxy.for_window());
                #[cfg(not(windows))]
                {
                    view.window.set_visible(true);
                    view.window.request_redraw();
                }
                #[cfg(windows)]
                if let Some(hwnd) = dialogs::hwnd(&view.window) {
                    font_changes::watch(hwnd);
                    win_dpi::watch(hwnd);
                }
                let software = view.gpu.capabilities().software;
                self.view = Some(view);
                if software
                    && self.smoke.is_none()
                    && self
                        .prefs
                        .current()
                        .bool("startup_repair.show_system_compatibility_issues")
                {
                    self.set_notice(tr("BAE is using software rendering. Check that a hardware GPU driver is available.").to_owned());
                }
                if self.menu.is_none() {
                    self.menu_lang = bae_ui::i18n::lang();
                    self.build_menu(false);
                }
                // Finish sizing the native menu bar before the first visible frame.
                #[cfg(windows)]
                if let Some(view) = &self.view {
                    view.window.set_visible(true);
                    view.window.request_redraw();
                }
                if let Some((path, message)) = self.startup_error.take() {
                    tracing::error!("{message}");
                    self.workspace
                        .alert(PendingAlert::new(Alert::ok(AlertKind::Error, message)));
                    self.offer_left_copy(Some(&path), false);
                }
                // `bae <project>` on a folder that was shared joins it again.
                if self.smoke.is_none() && self.document.sharing().is_none() {
                    self.join_team();
                    let kept = self.document.kept_at().map(std::path::Path::to_owned);
                    self.offer_left_copy(kept.as_deref(), true);
                }
            }
            Err(error) => self.fail(event_loop, &error),
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
        if matches!(event, WindowEvent::Focused(true)) {
            pointer_size::read();
        }
        if let WindowEvent::Focused(front) = event
            && let Some(all) = self.app.get_registry::<dyn bae_ui_artwork::TakesArtwork>()
        {
            all.snapshot().iter().for_each(|t| t.item().window(front));
        }
        // During a Windows sizing loop several WM_SIZE/WM_PAINT pairs can
        // arrive before about_to_wait. A frame for the previous size cannot
        // satisfy the next paint, even though all viewports draw together.
        #[cfg(windows)]
        if matches!(event, WindowEvent::Resized(_)) {
            self.redrawn = false;
        }
        // The user is at work: a shared folder's large compaction waits
        // (#1110).
        if matches!(
            event,
            WindowEvent::KeyboardInput { .. }
                | WindowEvent::MouseInput { .. }
                | WindowEvent::MouseWheel { .. }
                | WindowEvent::CursorMoved { .. }
        ) {
            self.document.note_activity();
        }
        if matches!(
            event,
            WindowEvent::MouseInput { .. } | WindowEvent::CursorMoved { .. }
        ) {
            self.heard.get_or_insert_with(Instant::now);
        }
        // Moving the pointer alone holds nothing back.
        match &event {
            WindowEvent::MouseInput { state, .. } => {
                self.dragging = state.is_pressed();
                bae_gpu::warm_up::note_input();
            }
            WindowEvent::CursorMoved { .. } if !self.dragging => {}
            WindowEvent::KeyboardInput { .. }
            | WindowEvent::MouseWheel { .. }
            | WindowEvent::CursorMoved { .. } => bae_gpu::warm_up::note_input(),
            _ => {}
        }
        let Some(view) = self.view.as_mut() else {
            return;
        };
        if view.native
            && let WindowEvent::MouseInput { state, .. } = &event
        {
            self.pressed_in = state.is_pressed().then_some(id);
        }
        #[cfg(windows)]
        if let WindowEvent::MouseInput {
            state: winit::event::ElementState::Pressed,
            ..
        } = &event
        {
            let viewport = if view.window.id() == id {
                Some(egui::ViewportId::ROOT)
            } else {
                self.floats.borrow().viewport_of(id)
            };
            if let Some(viewport) = viewport {
                self.cep.give_back_keyboard(viewport);
            }
        }
        if view.native && view.window.id() != id {
            self.float_event(event_loop, id, event);
            return;
        }
        if matches!(event, WindowEvent::RedrawRequested) {
            // Not an input event: egui-winit answers it with `repaint: true`, and
            // honouring that would redraw forever (no idle).
            self.redraw(event_loop);
            return;
        }
        if let Some(at) = pointer_unsaid(&event, &view.window, &view.egui_ctx) {
            view.egui_state.egui_input_mut().events.push(at);
        }
        #[cfg(windows)]
        let typing =
            matches!(event, WindowEvent::KeyboardInput { .. }) && view.egui_ctx.text_edit_focused();
        let (response, _) = feed_event(
            &mut view.egui_state,
            &view.window,
            &event,
            &mut view.held,
            #[cfg(windows)]
            typing,
        );
        tracing::trace!(
            event = egui_winit::short_window_event_description(&event),
            repaint = response.repaint,
            "window event"
        );
        if response.repaint {
            view.window.request_redraw();
        }
        match event {
            #[cfg(target_os = "macos")]
            WindowEvent::DoubleTapGesture { .. } => {
                bae_ui::gestures::request_smart_zoom(&view.egui_ctx);
                view.window.request_redraw();
            }
            WindowEvent::CloseRequested => {
                // Through the dispatch: unsaved changes are asked about first.
                self.pending.push(Invocation::new(ids::QUIT));
            }
            WindowEvent::Resized(size) => {
                // A minimize also arrives as a zero-size resize; that is not a
                // live resize.
                if size.width > 0 && size.height > 0 && self.smoke.is_none() {
                    view.surface.set_live_resize(true);
                    self.last_resize = Some(Instant::now());
                }
                view.surface.resize(size.width, size.height);
                view.window.request_redraw();
            }
            WindowEvent::Occluded(covered) if view.native => {
                view.hidden = covered;
                view.window.request_redraw();
            }
            WindowEvent::ScaleFactorChanged { .. } | WindowEvent::Occluded(false) => {
                view.window.request_redraw();
            }
            WindowEvent::Moved(_) => view.surface.moved(),
            WindowEvent::Focused(true) => {
                self.workspace.window_focused();
                view.window.request_redraw();
                self.refresh_common_settings();
            }
            _ => {}
        }
    }

    fn user_event(&mut self, event_loop: &ActiveEventLoop, event: UserEvent) {
        match event {
            UserEvent::Repaint { delay } => self.schedule_repaint(delay),
            UserEvent::Agent => self.run_agent_calls(),
            UserEvent::Illustrator(ask) => self.answer_illustrator(ask),
            // `about_to_wait` is next: once, also after several of these.
            UserEvent::Sync | UserEvent::AexScript => {}
            // Said by the idle time that is next, or when nothing else is.
            UserEvent::Misplaced(found) => self.misplaced = Some(found),
            UserEvent::AepDefault(state) => {
                self.workspace.set_aep_default(&state);
                self.request_redraw();
            }
            UserEvent::Updates => {
                if self.workspace.shows_updates() {
                    self.request_redraw();
                }
            }
            UserEvent::Folders(crate::folders::Told::List(folders, unused)) => {
                self.workspace.set_folders(&folders, &unused);
                self.request_redraw();
            }
            UserEvent::Folders(crate::folders::Told::Searched(text)) => {
                self.set_notice(text);
                // (How many there are now.)
                if self.workspace.preferences_open() {
                    self.run_folders_request(crate::folders::LIST);
                }
                self.request_redraw();
            }
            #[cfg(target_os = "macos")]
            UserEvent::NoteRecent(project) => open_documents::note_recent(&project),
            UserEvent::Recent(paths) => {
                if let Some(menu) = &mut self.menu {
                    menu.set_recent(paths);
                }
            }
            UserEvent::CacheVolume { dir, free } => {
                if self
                    .app
                    .resource::<AppDirs>()
                    .is_some_and(|d| self.prefs.current().preview_cache_dir(&d.cache) == dir)
                {
                    self.prefs.update_capacity(None, Some(free));
                }
                self.workspace.cache_free_space(&dir, free);
                self.request_redraw();
            }
            UserEvent::Menu(event, keys) => {
                let id = event.id.as_ref();
                if let Some(index) = id.strip_prefix(native_menus::POPUP) {
                    self.native_menu_chosen(index);
                    return;
                }
                #[cfg(any(target_os = "macos", windows))]
                if let Some(index) = id.strip_prefix(cep_views::CONTEXT_MENU) {
                    self.cep.context_menu_chosen(index);
                    return;
                }
                // The key equivalent fired on a chord with more modifiers than
                // its own (⌃⌥8 on the ⌃8 item): the UI's keymap gets that press.
                let chord = self.menu.as_ref().and_then(|m| m.contributed_chord(id));
                if let Some(press) = menu::key_press_for_ui(chord, keys)
                    && let Some(view) = self.view.as_mut()
                {
                    view.egui_state.egui_input_mut().events.push(press);
                    view.window.request_redraw();
                    return;
                }
                let inv = self
                    .menu
                    .as_ref()
                    .and_then(|m| m.contributed_invocation(id))
                    .unwrap_or_else(|| menu::invocation(id));
                // Cut, Copy, Paste, Select All, Undo and Redo edit a focused
                // text field also in a modal dialog; every other command waits
                // for the dialog.
                let text_focused = self
                    .view
                    .as_ref()
                    .is_some_and(|v| v.egui_ctx.text_edit_focused())
                    || self.floats.borrow_mut().focused().is_some_and(|f| f.typing);
                if !menu::native_menu_runs(&inv.id, text_focused, || {
                    self.workspace
                        .accepts_native_menu(self.app.resources(), &inv)
                }) {
                    return;
                }
                // A CEP page with the keyboard gets them (macOS: the menu
                // takes their keys first).
                #[cfg(target_os = "macos")]
                if menu::TEXT_EDIT_ACTIONS.contains(&inv.id.as_str())
                    && self
                        .view
                        .as_ref()
                        .and_then(|v| key_window(v, &self.floats))
                        .is_some_and(|w| self.cep.page_takes_edit_keys(&w))
                {
                    cep_views::page_edit(&inv.id);
                    return;
                }
                // Undo / Redo, Cut / Copy / Paste and Select All (their native
                // key equivalents too) while a text field is focused edit the
                // text, as in any Mac / Windows app.
                let floats = self.floats.clone();
                let mut floats = floats.borrow_mut();
                let typing_float = floats.focused().filter(|f| f.typing);
                if menu::TEXT_EDIT_ACTIONS.contains(&inv.id.as_str())
                    && let Some(view) = self.view.as_mut()
                    && (view.egui_ctx.text_edit_focused() || typing_float.is_some())
                {
                    let event = menu::text_edit_event(&inv.id, || {
                        let _alone = clipboard::alone();
                        view.egui_state.clipboard_text().unwrap_or_default()
                    });
                    // The text field's window: a floating one with the
                    // keyboard, else the main window.
                    match typing_float {
                        Some(f) => {
                            f.state.egui_input_mut().events.push(event);
                            f.window.request_redraw();
                        }
                        None => {
                            view.egui_state.egui_input_mut().events.push(event);
                            view.window.request_redraw();
                        }
                    }
                    return;
                }
                drop(floats);
                // Queued behind the edits the last frame produced (about_to_wait
                // runs them in order), not ahead of them.
                self.pending.push(inv);
            }
            UserEvent::AexDialog(result) => self.finish_aex_dialog(event_loop, *result),
            UserEvent::AexAnswer(result, step) => self.apply_aex_answer(*result, step),
            UserEvent::Invoke(inv) => {
                self.pending.push(inv);
                self.request_redraw();
            }
            UserEvent::DeviceLost => self.recover_device(event_loop),
            #[cfg(target_os = "macos")]
            UserEvent::Render(event) => mac_panels::render_event(
                event,
                self.prefs
                    .current()
                    .bool("export.auto_enable_render_notifications"),
            ),
            #[cfg(target_os = "macos")]
            UserEvent::Quit => {
                if let Some(view) = &self.view {
                    view.window.set_minimized(false);
                    view.window.focus_window();
                }
                self.pending.push(Invocation::new(ids::QUIT));
            }
            UserEvent::OpenFiles(paths) => {
                if let Some(view) = &self.view {
                    view.window.set_minimized(false);
                    view.window.focus_window();
                }
                let (mut paths, what) = crate::elsewhere::take_show(paths);
                self.asked = what
                    .zip(paths.first().cloned())
                    .map(|(what, place)| crate::elsewhere::Asked::new(what, place));
                let open = self.document.location();
                if self.asked.as_ref().is_some_and(|asked| asked.is_in(open)) {
                    paths.clear();
                }
                // A file command like File > Open: `dispatch` runs it through
                // `view_state::run_file_command`, so the project's comps are restored.
                // Home goes now, not a frame later.
                if !paths.is_empty() {
                    self.workspace.project_opening();
                }
                if let Some(inv) = open_paths_invocation(&self.app, &paths) {
                    self.pending.push(inv);
                }
            }
            UserEvent::AccessKit(event) => {
                use egui_winit::accesskit_winit::WindowEvent as A;
                let Some(view) = self.view.as_mut() else {
                    return;
                };
                // A floating panel window's: its actions go to it; the main
                // window turns the tree on and off.
                if view.native && event.window_id != view.window.id() {
                    let mut floats = self.floats.borrow_mut();
                    if let Some(f) = floats.by_window(event.window_id) {
                        match event.window_event {
                            A::InitialTreeRequested => {
                                self.accesskit_active = true;
                                view.egui_ctx.enable_accesskit();
                            }
                            A::ActionRequested(request) => {
                                f.state.on_accesskit_action_request(request);
                            }
                            A::AccessibilityDeactivated => {}
                        }
                        f.window.request_redraw();
                    }
                    return;
                }
                match event.window_event {
                    A::InitialTreeRequested => {
                        self.accesskit_active = true;
                        view.egui_ctx.enable_accesskit();
                    }
                    A::ActionRequested(request) => {
                        view.egui_state.on_accesskit_action_request(request);
                    }
                    A::AccessibilityDeactivated => {
                        self.accesskit_active = false;
                        view.egui_ctx.disable_accesskit();
                    }
                }
                view.window.request_redraw();
            }
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        self.redrawn = false;
        // Playing counts as busy too (#1110).
        let playing = self.workspace.playback().playing;
        if playing {
            self.document.note_activity();
        }
        bae_gpu::warm_up::set_playing(playing);
        let busy = self.busy().is_some();
        if let Some(updates) = &self.workspace.updates {
            updates.hold(playing || busy);
        }
        #[cfg(target_os = "macos")]
        mac_quit::hold(self.document.is_dirty() || busy);
        // macOS: floating panel windows float above the main window while
        // the app is in front.
        if let Some(view) = self.view.as_ref().filter(|v| v.native) {
            let active = view.window.has_focus() || self.floats.borrow().any_focused();
            self.floats.borrow_mut().set_above(active);
        }
        self.step_agent_pointers();
        self.pump_sync();
        self.show_asked();
        self.show_native_menu();
        #[cfg(any(target_os = "macos", windows))]
        {
            self.sync_cep();
            self.run_cep_messages();
            self.run_aex_idle();
        }
        self.run_pending(event_loop);
        self.go_on_with_works();
        self.finish_read();
        self.sync_prefs();
        self.sync_menus();
        self.run_settings_requests(event_loop);
        // OK in Keyboard Shortcuts: save the shortcuts now, not only at exit.
        if self.workspace.take_save_request() {
            self.save_window_state();
        }
        self.document.save_new_footage();
        let save_at = self.poll_save();
        let autosave_at = self.run_autosave();
        let snapshot_at = self.document.tick_versions(Instant::now());
        self.document.prepare_versions();
        self.document.poll_blocks();
        self.poll_restore();
        if let Some(emergency) = self.emergency.as_mut() {
            emergency.track(&self.document, &self.prefs.current());
        }
        // Every project change goes through the dispatch above.
        self.sync_window_title();
        if let Some((at, busy)) = &mut self.to_show
            && busy.is_zero()
        {
            *busy = at.elapsed();
        }
        if let Some(smoke) = &self.smoke {
            if smoke.last_progress.elapsed() > SMOKE_STALL_TIMEOUT {
                let rendered = smoke.rendered;
                self.fail(
                    event_loop,
                    &anyhow::anyhow!("smoke test stalled after {rendered} frames"),
                );
                return;
            }
            if let Some(view) = &self.view {
                view.window.request_redraw();
            }
            event_loop.set_control_flow(ControlFlow::Poll);
            return;
        }
        // Sleep until the earliest pending deadline (egui repaint, end of live
        // resize); with none pending, sleep until the next event.
        let now = Instant::now();
        let mut deadline: Option<Instant> = self.look_at_displays(now);
        if self.workspace.updates.is_some() {
            let busy = self.busy();
            if self.workspace.busy != busy {
                self.workspace.busy = busy;
                if self.workspace.shows_updates() {
                    self.request_redraw();
                }
            }
            let look = self.workspace.updates.as_mut();
            let next = look.and_then(|updates| updates.tick(now));
            deadline = deadline.into_iter().chain(next).min();
        }
        if let Some(last) = self.last_resize {
            let settle = last + LIVE_RESIZE_SETTLE;
            if now >= settle {
                self.last_resize = None;
                if let Some(view) = &mut self.view {
                    view.surface.set_live_resize(false);
                }
            } else {
                deadline = Some(deadline.map_or(settle, |d| d.min(settle)));
            }
        }
        if let Some(at) = self.gate_deadline {
            deadline = Some(deadline.map_or(at, |d| d.min(at)));
        }
        if !self.works.is_empty() {
            let turned = self.turned.filter(|_| !self.covered);
            let at = turned.map_or(now, |t| t + Self::UNDRAWN);
            deadline = Some(deadline.map_or(at, |d| d.min(at)));
        }
        for at in autosave_at.into_iter().chain(save_at) {
            deadline = Some(deadline.map_or(at, |d| d.min(at)));
        }
        if let Some(at) = snapshot_at {
            deadline = Some(deadline.map_or(at, |d| d.min(at)));
        }
        // A shared project's link is pumped at least once a second, also
        // when no frame is drawn (minimized window): the link's own wake-ups
        // come through `UserEvent::Sync`.
        // Links closing in the background are looked at as often (their
        // own wake-up when done comes through `UserEvent::Sync` too).
        if self.document.sharing().is_some()
            || self.document.has_closing_links()
            || self.document.is_putting_away()
        {
            let at = self.presence_due.map_or(now + SYNC_FALLBACK, |due| {
                due.max(now).min(now + SYNC_FALLBACK)
            });
            deadline = Some(deadline.map_or(at, |d| d.min(at)));
        }
        if let Some((at, _)) = self.to_show {
            let at = at + SHOWN_WITHIN;
            deadline = Some(deadline.map_or(at, |d| d.min(at)));
        }
        if let Some(at) = self.workspace.playback().next {
            if at <= now {
                self.request_redraw();
            } else {
                deadline = Some(deadline.map_or(at, |d| d.min(at)));
            }
        }
        if let Some(at) = self.repaint_at {
            if at <= now {
                self.repaint_at = None;
                self.request_redraw();
            } else {
                deadline = Some(deadline.map_or(at, |d| d.min(at)));
            }
        }
        event_loop.set_control_flow(deadline.map_or(ControlFlow::Wait, ControlFlow::WaitUntil));
    }

    fn exiting(&mut self, _event_loop: &ActiveEventLoop) {
        self.autosave.settle(&self.document);
        if let Some(service) = &self.agents {
            service.shutdown();
        }
        self.illustrator = None;
        // What is still to send to the shared folder or hub goes out first
        // (Quit closed the link and asked already; this is every other way
        // out). Links quitting waited for are not waited for again.
        self.document.stop_sharing();
        let deadline = Instant::now() + files::LINK_WAIT;
        self.document.wait_own_link(deadline);
        self.document.wait_other_links(deadline);
        for notice in self.document.take_sharing_notices() {
            tracing::warn!("{notice:?}");
        }
        for place in self.document.others_closing() {
            tracing::warn!("{place}: edits still being written at exit");
        }
        if self.document.own_link_closing() {
            tracing::warn!("the project's edits still being written at exit");
        }
        self.save_window_state();
        // Drop GPU objects while the window still exists.
        self.view = None;
        crate::session::end();
        // From the Dock: nothing after the event loop runs, so what is done there is done here.
        #[cfg(target_os = "macos")]
        if mac_quit::ends() {
            crate::recent::finish();
            self.document.take_put_away().wait();
            install_waiting(self.workspace.updates.take());
        }
    }
}

/// Preferences ▸ Video ▸ Enable Extended Display Range / High Dynamic Range
/// Previews (When Available): the display's extended range when it has one.
fn surface_color(prefs: &bae_prefs::Preferences) -> SurfaceColorPreference {
    if prefs.bool("video.enable_hdr_previews") {
        SurfaceColorPreference::Hdr
    } else {
        SurfaceColorPreference::Sdr
    }
}

/// One renderer draws all windows, each as the display it is on wants it, and the viewers'
/// frames are the same in all: in floats as soon as one of the windows can show more than
/// white. The others show of them what they can.
fn follow_displays(app: &App, view: &mut WindowView, floats: &floating::Floats) {
    let main = (view.surface.format(), view.surface.color_space());
    let mut extended = std::iter::once(main)
        .chain(floats.outputs())
        .filter(|(_, space)| extended_display(*space).is_some());
    let first = extended.next();
    let windows = usize::from(first.is_some()) + extended.count();
    let (format, space) = first.unwrap_or(main);
    view.renderer.set_output(&view.gpu, format, space);
    view.renderer.set_windows(windows);
    if tell_screen(app, space) {
        view.window.request_redraw();
    }
}

/// The viewers' frames are for a window surface in `space`: float frames in the
/// display's extended range, 8-bit otherwise. Whether that is new.
fn tell_screen(app: &App, space: wgpu::SurfaceColorSpace) -> bool {
    let extended = extended_display(space);
    let mut new = false;
    for part in bae_ui::shell_part::parts(app) {
        new |= part.screen(extended);
    }
    new
}

fn extended_display(space: wgpu::SurfaceColorSpace) -> Option<bae_ui::shell_part::ExtendedDisplay> {
    use bae_ui::shell_part::ExtendedDisplay;
    match space {
        wgpu::SurfaceColorSpace::ExtendedSrgbLinear => Some(ExtendedDisplay::LinearSrgb),
        wgpu::SurfaceColorSpace::ExtendedDisplayP3 => Some(ExtendedDisplay::DisplayP3),
        _ => None,
    }
}

#[cfg(test)]
mod screen_tests {
    use super::screen_rect;
    use winit::dpi::{PhysicalPosition, PhysicalSize};

    /// Two monitors at different scales, the second left of and above the
    /// main one (negative desktop coordinates): each in its own points.
    #[test]
    fn monitors_in_points() {
        let main = screen_rect(
            PhysicalPosition::new(0, 0),
            PhysicalSize::new(3024, 1964),
            2.0,
            1.0,
        );
        assert_eq!(
            main,
            egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1512.0, 982.0))
        );
        let left = screen_rect(
            PhysicalPosition::new(-1920, -300),
            PhysicalSize::new(1920, 1080),
            1.0,
            1.0,
        );
        assert_eq!(
            left,
            egui::Rect::from_min_size(egui::pos2(-1920.0, -300.0), egui::vec2(1920.0, 1080.0))
        );
        // The UI's zoom is in the points too.
        let zoomed = screen_rect(
            PhysicalPosition::new(0, 0),
            PhysicalSize::new(3024, 1964),
            2.0,
            1.25,
        );
        assert_eq!(zoomed.size(), egui::vec2(1209.6, 785.6));
    }
}
