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

#[cfg(target_os = "linux")]
use bae_update::restart_program;
#[cfg(not(target_os = "linux"))]
use std::env::current_exe as restart_program;

mod aex_dialog;
pub(crate) mod builtin_scripts;
mod caps_lock;
#[cfg(any(target_os = "macos", windows))]
mod cep_cut;
#[cfg(any(target_os = "macos", windows))]
mod cep_views;
#[cfg(any(target_os = "macos", windows))]
mod dialog_area;
mod dialogs;
mod floating;
#[cfg(any(target_os = "macos", windows))]
mod font_changes;
mod for_script;
#[cfg(any(target_os = "macos", windows, test))]
mod import_options;
mod leaving;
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
#[cfg(not(any(target_os = "macos", windows)))]
mod plain_menu;
mod play_report;
mod pointer_size;
mod project_read;
#[cfg(any(target_os = "macos", windows))]
mod quick_keys;
mod redraws;
#[cfg(any(windows, test))]
mod save_guard;
mod script_bindings;
mod seen;
pub(crate) mod skin_files;
pub(crate) mod system_color;
mod template;
mod transmit;
mod upkeep;
#[cfg(windows)]
mod win_close;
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
#[cfg(windows)]
pub(crate) use win_save::preset_shortcut;
#[cfg(windows)]
mod win_memory;
#[cfg(windows)]
mod win_stuck;
mod window_state;

static MAIN_STEP: bae_aex::stay::Activity = bae_aex::stay::Activity::idle();

fn watch_main_thread() {
    static WATCH: std::sync::Once = std::sync::Once::new();
    WATCH.call_once(|| {
        if let Err(error) = std::thread::Builder::new()
            .name("bae-main-watch".into())
            .spawn(|| {
                loop {
                    std::thread::sleep(std::time::Duration::from_millis(500));
                    if let Some((phase, name)) = MAIN_STEP.overdue(std::time::Instant::now()) {
                        tracing::warn!("main thread stalled for 3s in {phase} {name:?}");
                    }
                }
            })
        {
            tracing::warn!("cannot watch the main thread: {error}");
        }
    });
}

#[cfg(any(target_os = "macos", windows))]
pub(crate) use dialogs::in_a_window;
#[cfg(not(any(target_os = "macos", windows)))]
use plain_menu as muda;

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
    AdapterSelection, DeviceLostSubscription, GpuContext, GpuContextDescriptor, GpuError,
    PresentModePreference, SurfaceColorPreference, SurfaceOptions, WindowSurface, wgpu,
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

fn save_notice_text(automatic: bool, when: &str, notes: &[String]) -> String {
    if notes.iter().any(|note| note.starts_with(tr("Saved."))) {
        return notes.join("  ");
    }
    let text = if automatic {
        tr("Auto-saved {time}")
    } else {
        tr("Saved {time}")
    };
    let mut text = text.replace("{time}", when);
    for note in notes {
        text.push_str("  ");
        text.push_str(note);
    }
    text
}

#[test]
fn a_save_note_that_reports_success_needs_no_second_confirmation() {
    let note = format!("{} Missing fonts", tr("Saved."));
    assert_eq!(
        save_notice_text(false, "22:21", std::slice::from_ref(&note)),
        note
    );
    assert!(save_notice_text(false, "22:21", &[]).ends_with("22:21"));
    assert!(save_notice_text(false, "22:21", &["Warning".into()]).contains("22:21"));
}

/// The status bar's Cancel while a save runs.
const CANCEL_SAVE: &str = "file.cancel_save";
const CONFIRM_AE_SAVE: &str = "file.confirm_ae_save";
const SHOW_SAVE_AFTER: Duration = Duration::from_millis(300);
/// The alert after a failed GPU allocation.
pub(crate) const GPU_LOST_NOTICE: &str = "The graphics card stopped responding. BAE reconnected to it; your project is unchanged and cached frames were dropped.";
/// `BAE_DEBUG_LOSE_CARD=<file>`: once the file is there the device is removed as by the
/// system; while `gone` is in it no other is found. A .simulate marker instead
/// exercises recoverable device loss without removing the Windows adapter.
const DEBUG_LOSE_CARD: &str = "BAE_DEBUG_LOSE_CARD";
/// BAE ends: the card was lost and cannot be had again. What became of the open project,
/// or that there was none.
pub(crate) const GPU_GONE_KEPT: &str = "The graphics driver stopped. A copy of what was not saved is kept, and can be restored the next time BAE starts.";
pub(crate) const GPU_GONE_NOT_KEPT: &str = "The graphics driver stopped, and BAE has to end. What was changed since the project was last saved could not be kept: {why}";
pub(crate) const GPU_GONE: &str = "The graphics driver stopped, and BAE has to end.";
/// BAE does not start.
pub(crate) const NO_CARD: &str = "BAE found no graphics card it can use and cannot start. Update the graphics driver, or restart the computer.";
/// Windows' software card is old, and draws most layer styles wrong (`bae_gpu::software_card`).
pub(crate) const STYLES_LACK: &str = "No graphics card: some layer styles are not drawn.";
/// Other programs have the graphics card's memory, and BAE gave some back for them.
pub(crate) const CROWDED_NOTICE: &str = "Other programs have {others} of the graphics card's {total} of memory. BAE takes less for now and is slower.";
/// The same, where the program that has most is known.
pub(crate) const CROWDED_BY_NOTICE: &str = "Other programs have {others} of the graphics card's {total} of memory, {program} the most ({most}). BAE takes less for now and is slower.";
/// The card chosen in Preferences was given up (`graphics_card`).
pub(crate) const CARD_NOTICE: &str = "BAE could not start with the graphics card “{card}” and has gone back to Automatic (Preferences > Memory & CPU).";
pub(crate) const GPU_MEMORY_NOTICE: &str = "Not enough graphics memory: BAE draws with less at a time, which is slower, and leaves out what it cannot draw. Your project is safe and can be saved.";
/// Part of what BAE draws with is in the computer's memory ([`bae_media::memory::take_borrowed`]).
pub(crate) const BORROWED_NOTICE: &str = "The graphics card's memory is not enough: BAE uses the computer's memory as well, which is slower.";
use bae_ui::history::HistoryLog;
use window_state::{WindowState, WorkbenchSettings};

/// Environment variable: the window of the first start shows although BAE has a home of its
/// own ([`starts_for_its_user`]).
const FIRST_START_ENV: &str = "BAE_FIRST_START";

/// Whether the user starts BAE, not a script or a test: those give it a home of its own.
fn starts_for_its_user() -> bool {
    let set = |name| std::env::var_os(name).is_some();
    let measures = set("BAE_PLAY_REPORT");
    set(FIRST_START_ENV) || !set(bae_platform::dirs::HOME_ENV) && !measures
}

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
            _ => true,
        };
        menu.batch(|tx| {
            for (id, item) in menu::extra_items() {
                if item.action == crate::updates::CHECK
                    && *bae_platform::product() != bae_platform::BAE
                {
                    continue;
                }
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
    SkinFile(skin_files::Loaded),
    SkinCards(Vec<skin_files::Card>),
    /// Drain extension requests in about_to_wait, without a UI pass.
    #[cfg(any(windows, target_os = "macos"))]
    PanelMessage,
    /// egui asked for a repaint after `delay`.
    Repaint {
        delay: Duration,
    },
    CacheVolume {
        dir: std::path::PathBuf,
        free: u64,
    },
    /// A native menu item was chosen; with the key press when its key
    /// equivalent fired ([`menu::key_equivalent_press`]).
    Menu(muda::MenuEvent, Option<menu::KeyPress>),
    /// Control+Space was pressed, and the system kept it ([`quick_keys::taken`]).
    #[cfg(target_os = "macos")]
    ControlSpace,
    /// A discovered ScriptUI or CEP panel has just been unregistered.
    RetireAePanel(Arc<str>),
    /// The GPU device was lost (not destroyed on purpose).
    DeviceLost,
    /// A screen reader or UI automation client asked for the accessibility
    /// tree or for an action (accesskit).
    AccessKit(egui_winit::accesskit_winit::Event),
    /// Files to open from outside: Finder (double-click, Dock drop, `open`,
    /// see `open_documents`) or a later launch of BAE (Explorer, the command
    /// line), which hands them over and exits. Empty: just come forward.
    OpenFiles(Vec<std::path::PathBuf>),
    Invitation(Option<bae_platform::invitation::Invitation>),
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
    #[cfg_attr(not(any(target_os = "macos", windows)), allow(dead_code))]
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

/// What BAE says when it ends for want of a graphics card, by what became of the project.
fn last_words(outcomes: &[crash::EmergencyOutcome]) -> String {
    match crate::emergency::of_the_project(outcomes) {
        Some(Ok(_)) => tr(GPU_GONE_KEPT).to_owned(),
        Some(Err(why)) => tr(GPU_GONE_NOT_KEPT).replace("{why}", why),
        None => tr(GPU_GONE).to_owned(),
    }
}

/// The one way out on Windows when the graphics card is gone, with the lost device and all that
/// uses it still in place: saves as a crash does, says what happened, and stops the process
/// without taking anything down.
#[cfg(windows)]
fn end_as_it_is(reason: &str) -> ! {
    use windows::Win32::System::Threading::{GetCurrentProcess, TerminateProcess};
    crash::hold_other_crashes();
    win_stuck::hold_other_faults();
    let outcomes = crash::report_fatal(&format!("{}: {reason}", crate::emergency::CARD_GONE));
    win_stuck::say(&last_words(&outcomes));
    // SAFETY: this process ends here; no thread of it goes on.
    let _ = unsafe { TerminateProcess(GetCurrentProcess(), 1) };
    std::process::exit(1)
}

/// [`last_words`] of a crash.
#[cfg(windows)]
fn farewell(outcomes: &[crash::EmergencyOutcome]) {
    win_stuck::say(&last_words(outcomes));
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
/// How long a frame whose extension pages move is waited for: they are to move with it.
#[cfg(any(target_os = "macos", windows))]
const PAGES_WAIT: Duration = Duration::from_millis(30);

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

// Keep preview builds independent while sharing settings. Both the lock and
// the launch-forwarding channel must use the same build-specific name.
fn instance_name(suite: bool, commit: &str) -> String {
    if suite
        && let Some(prefix) = commit.get(..9)
        && prefix.bytes().all(|c| c.is_ascii_hexdigit())
    {
        return format!("{INSTANCE}-{prefix}");
    }
    INSTANCE.to_owned()
}

#[test]
fn only_suite_instances_are_per_commit() {
    assert_eq!(instance_name(false, "0123456789"), INSTANCE);
    assert_eq!(instance_name(true, ""), INSTANCE);
    assert_eq!(instance_name(true, "0123456789"), "bae-gui-012345678");
    assert_ne!(
        instance_name(true, "0123456789"),
        instance_name(true, "abcde12345")
    );
}
/// All non-writing teardown steps share this deadline.
use leaving::CLEANUP;
const ALL_IT_HAD: &str = "what BAE had open";
const OTHER_STARTS: &str = "other starts of BAE";
const NEW_VERSION: &str = "the new version";

/// Runs the GUI until the window closes. Returns the process exit code.
pub fn run(mut app: App, global: &GlobalOptions, prefs: Arc<bae_prefs::PrefsStore>) -> ExitCode {
    // Finish the launch sample before any native dialog or event loop can start.
    let recovering = app
        .remove_resource::<crate::startup::RecoverSkin>()
        .is_some_and(|sample| sample.held());
    // The UI's system fonts load while the window and GPU are being set up.
    bae_ui::theme::prefetch_system_ui_fonts();
    crate::i18n::init_from_env();
    let dirs = app.resource::<AppDirs>().cloned();

    // One GUI per user, except for smoke tests (CI, or next to a running instance).
    let name = instance_name(bae_platform::is_suite(), env!("BAE_BUILD_SHA"));
    let mut instance = match (&dirs, global.smoke_test) {
        (Some(dirs), None) => {
            let paths = match global
                .open
                .iter()
                .map(|path| {
                    if bae_platform::invitation::custom_url(path) {
                        Ok(path.clone())
                    } else {
                        std::path::absolute(path)
                    }
                })
                .collect::<std::io::Result<Vec<_>>>()
            {
                Ok(paths) => paths,
                Err(error) => {
                    eprintln!("cannot resolve the project path: {error}");
                    return ExitCode::FAILURE;
                }
            };
            match SingleInstance::acquire_or_forward(
                &dirs.state,
                &name,
                &crate::elsewhere::with_show(paths, global.show.as_deref()),
                Duration::from_secs(10),
            ) {
                Ok(Some(guard)) => {
                    tracing::info!("GUI instance acquired");
                    Some(guard)
                }
                Ok(None) => {
                    tracing::info!("launch forwarded to the running instance");
                    return ExitCode::SUCCESS;
                }
                Err(SingleInstanceError::AlreadyRunning { pid }) => {
                    tracing::warn!(?pid, "previous instance still holds the lock");
                    let message =
                        tr("The previous BAE instance is still saving. Please try again shortly.");
                    eprintln!("{message}");
                    rfd::MessageDialog::new()
                        .set_title(bae_platform::product().name)
                        .set_description(message)
                        .show();
                    return ExitCode::FAILURE;
                }
                Err(error) => {
                    tracing::warn!("single-instance check skipped: {error}");
                    None
                }
            }
        }
        _ => None,
    };

    let mut builder = EventLoop::<UserEvent>::with_user_event();
    #[cfg(all(feature = "preview-tour", target_os = "macos"))]
    if tour::active() {
        use winit::platform::macos::{ActivationPolicy, EventLoopBuilderExtMacOS};
        builder
            .with_activate_ignoring_other_apps(false)
            .with_activation_policy(ActivationPolicy::Accessory);
    }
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
    #[cfg(any(target_os = "macos", windows))]
    {
        let proxy = proxy.clone();
        muda::MenuEvent::set_event_handler(Some(move |event| {
            let keys = menu::key_equivalent_press();
            menu::picked();
            if proxy.send_event(UserEvent::Menu(event, keys)).is_err() {
                menu::arrived();
                tracing::warn!("menu command not delivered: the window event loop has ended");
            }
        }));
    }
    // Whether this version is new, waits for a newer one, or has to make room for the old one
    // again: before there is a window. (Not another BAE beside the one that runs.)
    let updates = match (&dirs, &instance) {
        (Some(dirs), Some(_)) if *bae_platform::product() == bae_platform::BAE => {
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
            let event = match bae_platform::invitation::incoming(&paths) {
                Some(invite) => UserEvent::Invitation(invite),
                None => UserEvent::OpenFiles(paths),
            };
            let _ = proxy.send_event(event);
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
            let event = match bae_platform::invitation::incoming(&paths) {
                Some(invite) => UserEvent::Invitation(invite),
                None => UserEvent::OpenFiles(paths),
            };
            let _ = proxy.send_event(event);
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
    let first_appearance = !recovering
        && app.resource::<crate::startup::FreshPreferences>().is_some()
        && loaded
            .as_ref()
            .is_some_and(|s| s.status == bae_platform::settings::LoadStatus::Missing)
        && dirs
            .as_ref()
            .is_some_and(|d| crate::ae_import::Records::new(d).last().is_none());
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
    let incoming = bae_platform::invitation::incoming(&global.open);
    let startup = global
        .open
        .first()
        .map(|p| p.as_path())
        .or_else(|| {
            if global.safe_mode {
                None
            } else {
                files::template_path(&settings)
            }
        })
        .filter(|_| incoming.is_none());
    // `bae Film.aep` (and double-clicking one): read like File > Open
    // Project, on a worker once the window is up. (Another program's in a package to try, too:
    // the user hears that it is a copy.)
    let startup_ae = global
        .open
        .first()
        .filter(|p| {
            incoming.is_none() && {
                bae_platform::is_suite()
                    || files::opens_as_ae(p)
                    || files::opens_as_premiere(p)
                    || bae_host::files::leaves_alone(p)
            }
        })
        .map(|p| open_files_invocation(std::slice::from_ref(p)));
    // The smoke test needs a synchronous exit code. Normal startup presents
    // an empty project before attempting the preferred template.
    let template = startup
        .filter(|_| global.open.is_empty() && global.smoke_test.is_none())
        .map(|path| template::Template::new(&document, path.to_owned()));
    if let Some(path) = startup.filter(|_| startup_ae.is_none() && template.is_none()) {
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
    let skin_notice = if recovering {
        bae_ui::settings::apply_classic(&prefs.current());
        Some(tr("Opened with Classic for this session.").to_owned())
    } else {
        let notice = skin_files::restore(app.resource::<AppDirs>(), &prefs.current());
        bae_ui::settings::apply(&prefs.current());
        notice
    };
    document.set_undo_limit(prefs.current().levels_of_undo());
    document.set_display_name(prefs.current().str(bae_prefs::keys::COLLABORATOR_NAME));
    apply_collab_prefs(&mut document, &prefs.current());
    let mut workspace = Workspace::new(&mut app, workbench_state);
    if bae_platform::is_suite()
        && startup.is_none()
        && global.smoke_test.is_none()
        && !global.safe_mode
    {
        match crate::document::demo::load(&mut document, app.resource::<AppDirs>()) {
            Ok(()) => {
                crate::document::demo::show(&document, &mut workspace, None);
                #[cfg(feature = "preview-tour")]
                if tour::active()
                    && let Some(target) = std::env::var_os("BETTER_SAMPLE")
                    && !std::path::Path::new(&target).exists()
                    && let Err(error) = document.save_a_copy(std::path::Path::new(&target))
                {
                    tracing::warn!("Sample project: {error:#}");
                }
            }
            Err(error) => {
                tracing::warn!("Cannot create the preview sample: {error:#}");
                document.new_project();
            }
        }
    }
    if recovering {
        workspace.settings_dialog().recover_skin(&prefs.current());
    }
    if let Some(session) = app.resource::<bae_ui_motion::SharedSession>() {
        session.lock().use_system_clipboard();
    }
    workspace.restore_project_workspace(&document);
    let panels = Proxy::new(proxy.clone());
    workspace.watch_ae_panels(&app, move |key| {
        let _ = panels.send_event(UserEvent::RetireAePanel(key));
    });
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
        workspace.offer_crash_repair(crash.copy, crash.card);
    }
    if incoming.is_none() && startup.is_none() && global.smoke_test.is_none() && !global.safe_mode {
        workspace.start_without_project();
    }
    if global.smoke_test.is_none() && !global.safe_mode && starts_for_its_user() {
        workspace.offer_performance_level(first_appearance);
    }

    let folders = crate::folders::Searcher::new(&app, {
        let proxy = Proxy::new(proxy.clone());
        move |told| {
            let _ = proxy.send_event(UserEvent::Folders(told));
        }
    });
    if let Some(folders) = folders.clone() {
        let refresh_presets = bae_ui_motion::presets_changed(app.resources());
        prefs.subscribe(move |p| {
            let now = crate::folders::added(p);
            let changed = bae_aex::prefer_ae(p.str(bae_prefs::keys::AE_VERSION));
            if changed {
                refresh_presets();
            }
            if changed || now != bae_aex::added_folders() {
                folders.search(now);
            }
        });
    }
    let preview_notice = PreviewNotice::new(app.resource::<AppDirs>());
    let mut shell = Shell {
        loading_skins: None,
        skin_notice,
        instance,
        aex_dialog: false,
        aex_added: Default::default(),
        folders,
        folders_tried: false,
        aex_questions: Default::default(),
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
        #[cfg(not(any(target_os = "macos", windows)))]
        menu_bar: Default::default(),
        native_menu_shown: None,
        repaint_at: None,
        heard: None,
        last_present: None,
        redraws: Default::default(),
        hidden: None,
        passed: None,
        owed: false,
        to_show: None,
        last_resize: None,
        recoveries: 0,
        last_words: None,
        debug_lose_card: std::env::var_os(DEBUG_LOSE_CARD).map(Into::into),
        gate: CommitGate::default(),
        gate_deadline: None,
        ui_passes: 0,
        accesskit_active: false,
        exit_code: 0,
        restart: false,
        restart_safe: false,
        restart_updated: false,
        prefs_generation: prefs.generation(),
        prefs,
        menu_lang: bae_ui::i18n::language_key(),
        menu_registry_generation: 0,
        menu_craft: String::new(),
        menu_items: Default::default(),
        menu_made: Default::default(),
        autosave: crate::autosave::AutoSave::default(),
        ask_about_left: false,
        saving: None,
        auto_save_seconds: None,
        after_save: None,
        emergency: None,
        agents: None,
        illustrator: None,
        works: Default::default(),
        preview_notice,
        frame_shown: false,
        turned: None,
        covered: false,
        drawing: Duration::ZERO,
        reading: None,
        template,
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
        lower_level_offered: false,
        styles_lack_told: false,
        step_notice: Default::default(),
        plugin_failures: Default::default(),
        dismissed_plugin_waits: Default::default(),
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
        #[cfg(any(target_os = "macos", windows))]
        cep_last_caught: Default::default(),
    };
    shell.pending.extend(startup_ae.flatten());
    shell.workspace.updates = updates.map(|mut updates| {
        updates.plug_ins = shell.app.resource::<Arc<bae_ui_market::Service>>().cloned();
        updates
    });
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
        if let Some(invite) = incoming {
            bae_ui_collab::present_invitation(shell.app.resources(), invite);
        } else if let Some(path) = global.open.first() {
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
        #[cfg(windows)]
        {
            let proxy = shell.proxy.clone();
            bae_media::memory::on_low_commit(move || {
                if bae_media::memory::low_commit() {
                    bae_aex::effect::give_memory_back();
                }
                let _ = proxy.send_event(UserEvent::Repaint {
                    delay: Duration::ZERO,
                });
            });
        }
        shell.emergency = Some(crate::emergency::Emergency::install(
            crate::headless::recovery_dir(&shell.app),
        ));
        #[cfg(windows)]
        win_memory::prepare();
    }
    if let Err(error) = event_loop.run_app(&mut shell) {
        tracing::error!("event loop error: {error}");
        return ExitCode::FAILURE;
    }
    #[cfg(any(target_os = "macos", windows))]
    muda::MenuEvent::set_event_handler(None::<fn(muda::MenuEvent)>);
    #[cfg(windows)]
    {
        leaving::step("the windows", CLEANUP);
        leaving::windows_end();
    }
    leaving::step("the list of recent files", CLEANUP);
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    bae_platform::process::end_without_clean_up();
    crate::recent::finish();
    let instance = shell.instance.take();
    let exit_code = shell.exit_code;
    let updates = shell.workspace.updates.take();
    if shell.restart_updated
        && let Some(updates) = updates.as_ref().filter(|u| u.waits())
    {
        let project = shell.document.location().map(std::path::Path::to_owned);
        release_shell(shell);
        leaving::wait_put_away();
        // (It waits until this process has ended, with all it still writes.)
        leaving::step(NEW_VERSION, leaving::STARTS_WITHIN);
        drop(leaving::rest());
        if let Err(problem) = updates.finish(true, project.clone()) {
            // (The BAE that opens again says why, in its box, and offers it again.)
            tracing::error!("the new version is not installed: {problem:?}");
            leaving::step(OTHER_STARTS, CLEANUP);
            drop(instance);
            let again = restart_program()
                .and_then(|exe| std::process::Command::new(exe).args(project).spawn());
            if let Err(error) = again {
                tracing::error!("cannot start again: {error}");
            }
        }
        return ExitCode::from(exit_code);
    }
    if shell.restart || shell.restart_safe {
        let safe = shell.restart_safe;
        let project = shell.document.location().map(std::path::Path::to_owned);
        release_shell(shell);
        leaving::wait_put_away();
        leaving::step(OTHER_STARTS, CLEANUP);
        drop(instance);
        let launched = restart_program().and_then(|exe| {
            let mut command = std::process::Command::new(exe);
            if safe {
                command.arg("--safe-mode");
            }
            command.args(project).spawn()
        });
        // The window is gone: the system's message box says why.
        if let Err(error) = launched {
            leaving::writes("the user reads why");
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
        return ExitCode::from(exit_code);
    }
    // Keep exclusive access through all resource drops and pending edits.
    let last_words = shell.last_words.take();
    release_shell(shell);
    leaving::wait_put_away();
    if let Some(words) = last_words {
        leaving::writes("the user reads why");
        rfd::MessageDialog::new()
            .set_level(rfd::MessageLevel::Error)
            .set_title(bae_platform::product().name)
            .set_description(words)
            .show();
    }
    leaving::step(NEW_VERSION, leaving::STARTS_WITHIN);
    drop(leaving::rest());
    install_waiting(updates);
    // Detached cache and recent-project workers can still be finishing.
    // The OS releases this lock together with the process, even on a crash.
    if let Some(instance) = instance {
        instance.hold_until_exit();
    }
    ExitCode::from(exit_code)
}

/// Keep the usual field order, but tell a blocked driver or plug-in from
/// the time it takes to release the project itself.
fn release_shell(shell: Shell) {
    leaving::step("application resources and plug-ins", CLEANUP);
    drop(shell.app);
    leaving::step("workspace and preview workers", CLEANUP);
    drop(shell.workspace);
    leaving::step("the open project", CLEANUP);
    drop(shell.document);
    leaving::step(ALL_IT_HAD, CLEANUP);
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

/// Show one non-modal reminder when a project first uses suite-only content.
/// Only inspect changed prims after the initial read, even during playback.
struct PreviewNotice {
    marker: std::path::PathBuf,
    checked: Option<(u64, u64)>,
}

impl PreviewNotice {
    fn new(dirs: Option<&AppDirs>) -> Option<Self> {
        if !bae_platform::is_suite() {
            return None;
        }
        let marker = dirs?.state_file("preview-format-notice");
        (!marker.exists()).then_some(Self {
            marker,
            checked: None,
        })
    }

    fn needed(&mut self, doc: &Document) -> bool {
        use bae_model::{PrimType, Value};
        let stage = doc.stage();
        let now = (doc.generation(), stage.revision());
        if self.checked == Some(now) {
            return false;
        }
        // The built-in welcome project is an untitled template. Wait until it is edited.
        if doc.location().is_none() && !doc.is_dirty() {
            return false;
        }
        let preview = |path: &bae_model::PrimPath| {
            stage.prim(path).is_some_and(|prim| {
                prim.is_a(&PrimType::SEQUENCE)
                    || prim.is_a(&PrimType::DRAWING)
                    || prim.is_a(&PrimType::PHOTO)
                    || prim.value("cycles:enabled").and_then(Value::as_bool) == Some(true)
            })
        };
        if let Some((generation, revision)) = self.checked.replace(now)
            && generation == now.0
            && let Some(events) = stage.changes_since(revision)
        {
            for change in events.flat_map(|event| &event.changes) {
                if matches!(change, bae_model::Change::Resynced { .. }) {
                    return stage.traverse().iter().any(preview);
                }
                if preview(change.path()) {
                    return true;
                }
            }
            return false;
        }
        stage.traverse().iter().any(preview)
    }
}

#[test]
fn preview_notice_waits_for_content_and_rechecks_on_open() {
    let dir = tempfile::tempdir().unwrap();
    let mut notice = PreviewNotice {
        marker: dir.path().join("notice"),
        checked: None,
    };
    let mut doc = Document::new(None);
    assert!(!notice.needed(&doc));
    let demo = dir.path().join("native.bpr");
    std::fs::write(
        &demo,
        include_bytes!("../../../../docs/trial/demo/演示.bae"),
    )
    .unwrap();
    doc.open(&demo).unwrap();
    assert!(notice.needed(&doc));
    assert!(!notice.needed(&doc));
    doc.new_project();
    assert!(!notice.needed(&doc));
}

struct Shell {
    // While the worker runs, remember a picker request made after it started.
    loading_skins: Option<bool>,
    skin_notice: Option<String>,
    instance: Option<SingleInstance>,
    aex_dialog: bool,
    aex_added: aex_dialog::Added,
    /// Preferences ▸ Plug-in & Script Folders.
    folders: Option<crate::folders::Searcher>,
    /// A search there took folders that are not kept yet.
    folders_tried: bool,
    /// The threads that ask AE plug-ins about the user's changes, by the effect's match name.
    aex_questions: std::collections::HashMap<String, aex_dialog::Questions>,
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
    /// The notice of too little graphics memory offered a lower performance level.
    lower_level_offered: bool,
    /// The user was told that some layer styles are not drawn ([`STYLES_LACK`]).
    styles_lack_told: bool,
    /// What of the last thing the user did could not be done.
    step_notice: ui::step_notice::StepNotice,
    /// Plug-ins that could not be loaded and the user has not looked at.
    plugin_failures: crate::plugin_failures::PluginFailures,
    /// Waiting plug-in notices the user closed during this session.
    dismissed_plugin_waits: crate::plugin_waits::Dismissed,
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
    auto_save_seconds: Option<u64>,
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
    menu_lang: usize,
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
    /// The menu bar drawn in the window.
    #[cfg(not(any(target_os = "macos", windows)))]
    menu_bar: bae_ui::menu_bar::MenuBar,
    /// The popup whose system menu was shown, its viewport and the paths of
    /// the menu's lines by id number, until its menu event comes.
    native_menu_shown: Option<(egui::Id, egui::ViewportId, Vec<Vec<usize>>)>,
    repaint_at: Option<Instant>,
    /// When the last frame reached the surface (paces idle repaints).
    last_present: Option<Instant>,
    /// When the oldest pointer event no frame has shown yet came.
    heard: Option<Instant>,
    /// Who asks for the pictures.
    redraws: redraws::Redraws,
    /// Whether nobody sees any of the windows, and when they were looked at.
    hidden: Option<(Instant, bool)>,
    /// When the interface's last pass was.
    passed: Option<Instant>,
    /// The windows have not shown the last pass: nobody saw them.
    owed: bool,
    /// When others' edits were taken in that no frame has shown yet, and how
    /// long this thread was busy with them after.
    to_show: Option<(Instant, Duration)>,
    /// Time of the last `Resized` event while live-resize mode is on.
    last_resize: Option<Instant>,
    recoveries: u32,
    /// Why BAE ends, said by the system's message box once its windows are gone.
    last_words: Option<String>,
    /// [`DEBUG_LOSE_CARD`].
    debug_lose_card: Option<std::path::PathBuf>,
    /// Holds file commands and Quit until the edits before them are committed.
    gate: CommitGate,
    /// When held commands run even without the committing frame.
    gate_deadline: Option<Instant>,
    /// UI frames run so far (egui passes, presented or not).
    ui_passes: u64,
    /// A screen reader / automation client is reading the accesskit tree.
    accesskit_active: bool,
    exit_code: u8,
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
    preview_notice: Option<PreviewNotice>,
    frame_shown: bool,
    /// When that was last worked on, since it began.
    turned: Option<Instant>,
    /// No frame followed: the window is covered, and none is waited for.
    covered: bool,
    /// How long the last frame took, without waiting for the screen.
    drawing: Duration,
    /// The project Open Project is reading.
    reading: Option<project_read::ProjectRead>,
    template: Option<template::Template>,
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
    /// A page can ask the same failing question on every timer tick.
    #[cfg(any(target_os = "macos", windows))]
    cep_last_caught: std::collections::HashMap<bae_ui::PanelId, String>,
}

/// Everything tied to the window and the current GPU device.
struct WindowView {
    video: transmit::Video,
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
    /// Floating panels are OS windows; everything
    /// below that only they need runs only then.
    native: bool,
    /// Floating windows on: the window was covered as of the last event about
    /// it; the floating windows still ask for frames.
    hidden: bool,
}

impl WindowView {
    fn apply_interface_size(&mut self, prefs: &bae_prefs::Preferences) {
        let size = self
            .window
            .inner_size()
            .to_logical::<f32>(self.window.scale_factor());
        if let Some(text) = bae_ui::settings::apply_interface_size(
            &self.egui_ctx,
            prefs,
            egui::vec2(size.width, size.height),
        ) {
            self.status.say(text);
        }
    }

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

fn suite_caption() -> bool {
    if !bae_platform::is_suite() {
        return false;
    }
    #[cfg(feature = "preview-tour")]
    if tour::active() && std::env::var_os("BETTER_CAPTION").is_some() {
        return true;
    }
    cfg!(windows) && std::env::var_os("BETTER_NATIVE_FRAME").is_none()
}

impl Shell {
    fn create_window(&self, event_loop: &ActiveEventLoop) -> anyhow::Result<Arc<Window>> {
        // `bae-ui` draws its own title bar on macOS; the window keeps native
        // resizing, rounded corners and shadow.
        let attributes = egui_winit::create_winit_window_attributes(
            &egui::Context::default(),
            bae_ui::titlebar::viewport_builder(&self.document.title()),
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
        let attributes = if suite_caption() {
            attributes.with_decorations(false)
        } else {
            attributes
        };
        let window = event_loop
            .create_window(attributes)
            .context("cannot create the main window")?;
        Ok(Arc::new(window))
    }

    /// Creates the GPU context, surface, egui state and renderer for `window`.
    fn create_view(&mut self, window: Arc<Window>) -> anyhow::Result<WindowView> {
        let mut desc = self
            .app
            .resource::<GpuContextDescriptor>()
            .cloned()
            .unwrap_or_default();
        let (gpu, surface) = match GpuContext::new_with_surface(desc.clone(), window.clone()) {
            // The card the user chose does not work.
            Err(_) if matches!(desc.adapter, AdapterSelection::Named(_)) => {
                if let AdapterSelection::Named(card) = std::mem::take(&mut desc.adapter) {
                    crate::graphics_card::gave_up(&self.prefs, card);
                }
                self.app.insert_resource(desc.clone());
                GpuContext::new_with_surface(desc, window.clone())?
            }
            made => made?,
        };
        crate::graphics_card::sync_skin_level();
        self.workspace.set_graphics_cards(&gpu);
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
            #[cfg(windows)]
            let has_a_user = self.smoke.is_none();
            gpu.on_device_lost(move |info| {
                if !info.destroyed {
                    // Whatever crashes before there is another one crashes because of it.
                    crash::set_context(crate::emergency::CARD, crate::emergency::CARD_STOPPED);
                    #[cfg(windows)]
                    if has_a_user {
                        crash::set_farewell(Some(farewell));
                    }
                    let _ = proxy.send_event(UserEvent::DeviceLost);
                }
            })
        };
        if self.recoveries > 0 {
            crash::set_context(crate::emergency::CARD, "there again");
            crash::set_farewell(None);
        }
        self.app.insert_resource(gpu.clone());
        if let Some(desktop) = self
            .app
            .resource::<bae_ui_motion::script_services::Desktop>()
        {
            desktop.use_gpu(&gpu);
        }
        #[cfg(windows)]
        crate::view_state::prepare_project_effects(&self.app, || {
            self.document.stage().shared_reading_copy()
        });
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
        #[cfg(any(target_os = "macos", windows))]
        {
            let weak = Arc::downgrade(&window);
            bae_ui::dialog::set_work_area(&egui_ctx, move || {
                let window = weak.upgrade()?;
                if window.fullscreen().is_some() {
                    return None;
                }
                dialog_area::work_area(&window)
            });
        }
        bae_ui::theme::apply(&egui_ctx);
        bae_ui::motion::install_policy(|| {
            bae_gpu::level::level() != bae_gpu::level::Level::Low
                && !bae_platform::system::reduced_motion()
        });
        // Double-clicks follow the system setting, as in AE (egui's 0.3 s,
        // measured between frames, missed ordinary double-clicks, #735).
        egui_ctx.options_mut(|o| o.input_options.max_double_click_delay = double_click_time());
        // Clicks are counted as the system counts them, across the whole app
        // (egui called select-then-double-click a triple-click).
        bae_ui::clicks::configure(&egui_ctx, double_click_distance());
        // A click shorter than a pass still is a press, then a release.
        bae_ui::clicks::split_passes(&egui_ctx);
        pointer_size::read();
        // Hidden smoke runs stay in one window. A desktop that cannot open
        // a native window falls back in Floats::finish.
        let native_floating = self.smoke.is_none();
        egui_ctx.set_embed_viewports(!native_floating);
        if native_floating {
            floating::Floats::install(&self.floats);
        }
        if cfg!(any(windows, target_os = "macos")) && self.smoke.is_none() {
            bae_ui::native_menu::shown_everywhere(&egui_ctx);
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
                desktop.use_actions(move |inv| actions.send(for_script::from_page(inv)));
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
        let mut view = WindowView {
            video: transmit::Video::new(&self.prefs.current()),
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
        };
        view.apply_interface_size(&self.prefs.display());
        Ok(view)
    }

    fn fail(&mut self, event_loop: &ActiveEventLoop, error: &anyhow::Error) {
        tracing::error!("{error:#}");
        eprintln!("{}: {error:#}", bae_platform::product().binary);
        self.exit_code = 1;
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

    /// Only user commands reveal the item they create. Sync and agent edits
    /// must keep the active workspace and selection.
    fn show_created(&mut self, inv: &Invocation, output: &serde_json::Value) {
        if !bae_platform::is_suite() {
            return;
        }
        let editor = match inv.id.as_str() {
            "photo.create" | "photo.open" => Some("photo"),
            "drawing.create" | "drawing.open" => Some("draw"),
            "suite.place" | "item.import_scene" => None,
            _ => return,
        };
        if let Some(editor) = editor {
            let target = output
                .get("artboards")
                .and_then(|a| a.get(0))
                .or_else(|| output.get("layer"))
                .unwrap_or(&output["path"]);
            if let Ok(path) = serde_json::from_value::<bae_model::PrimPath>(target.clone())
                && let Some(craft) = self.workspace.crafts().get(editor)
                && craft.show(self.document.stage(), &path, None)
                && let Some(view) = self.view.as_ref()
            {
                bae_ui::suite::clear_copy_row(&view.egui_ctx);
            }
            return;
        }
        if inv.id == "item.import_scene" {
            if let Ok(path) = serde_json::from_value::<bae_model::PrimPath>(output.clone())
                && let Some(craft) = self.workspace.crafts().get("motion")
            {
                craft.show(self.document.stage(), &path, Some(bae_model::Time::ZERO));
            }
            return;
        }
        if let Ok(path) = serde_json::from_value::<bae_model::PrimPath>(output["show"].clone()) {
            self.pending.push(Invocation::with_params(
                ids::SHOW,
                serde_json::json!({"path":path}),
            ));
        }
        if let Some(monitor) = self.app.resource::<bae_ui::suite::SourceMonitor>()
            && let Ok(path) =
                serde_json::from_value::<bae_model::PrimPath>(output["monitor"].clone())
        {
            (monitor.0)(&path);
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
        let mut inv = inv;
        if let Some(suite) = self.app.resource::<bae_ui::suite::Suite>()
            && matches!(
                inv.id.as_str(),
                ids::OPEN_PROJECT | "draw.open" | "photo.open_files"
            )
        {
            let Some(path) = inv.params["path"]
                .as_str()
                .map(std::path::PathBuf::from)
                .or_else(|| self.dialogs().pick_project())
            else {
                return;
            };
            match path
                .extension()
                .and_then(|s| s.to_str())
                .unwrap_or_default()
                .to_ascii_lowercase()
                .as_str()
            {
                "drp" | "edl" | "aaf" => {
                    self.pending.push(Invocation::with_params(ids::NOTICE,serde_json::json!({"text":crate::i18n::tr("Not implemented yet. Export FCP XML or OTIO.")})));
                    self.request_redraw();
                    return;
                }
                "ai" | "psd" | "psb" | "blend" | "glb" | "gltf" | "obj" | "fbx" => {
                    let import = suite.import;
                    self.workspace.suite_open(Some(&path));
                    import(self.app.resources(), path);
                    self.request_redraw();
                    return;
                }
                _ => {
                    inv.id = ids::OPEN_PROJECT.into();
                    inv.params["path"] = serde_json::json!(path);
                }
            }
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
            crate::updates::CHECK if inv.params.as_bool() == Some(true) => {
                if let Some(version) = self
                    .document
                    .sharing()
                    .and_then(|shared| shared.peer.as_ref())
                    .and_then(|peer| peer.version.as_deref())
                {
                    self.workspace.team_release(version);
                }
            }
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
            ids::INTERFACE_LARGER | ids::INTERFACE_SMALLER | ids::INTERFACE_AUTO => {
                if let Some(view) = &mut self.view {
                    let zoom = view.egui_ctx.zoom_factor();
                    match self.workspace.settings_dialog().step_interface_size(
                        &self.prefs,
                        &inv.id,
                        zoom,
                    ) {
                        Ok(Some(message)) => self.set_notice(message.to_owned()),
                        Ok(None) => view.apply_interface_size(&self.prefs.display()),
                        Err(error) => self.pending.push(bae_ui::panel::settings_not_saved(&error)),
                    }
                }
            }
            bae_ui::settings::TRANSMIT_ACTION => self.toggle_video(),
            bae_ui::settings::ACTION => self
                .workspace
                .show_settings(inv.params.get("page").and_then(|p| p.as_str())),
            crate::plugin_failures::MANAGE => {
                self.set_notice(String::new());
                self.show_startup_choices();
            }
            bae_ui::skin::USE => {
                if let Some(skin) = inv.params.get("skin").and_then(|s| s.as_str()) {
                    self.use_skin(skin);
                }
            }
            bae_ui::skin::USE_MOTION => {
                if let Some(id) = inv.params.get("skin").and_then(|v| v.as_str()) {
                    let mut prefs = (*self.prefs.current()).clone();
                    if (matches!(id, "follow" | "default")
                        || bae_ui::skin::by_id(&prefs, id).is_some_and(|s| s.has_motion()))
                        && prefs.set(bae_prefs::keys::MOTION_SKIN, id)
                    {
                        if let Err(error) = self.prefs.set(prefs) {
                            tracing::warn!("could not save motion skin: {error}");
                        }
                        bae_ui::settings::apply(&self.prefs.current());
                        self.request_redraw();
                    }
                }
            }
            crate::plugin_failures::SHOW => {
                self.set_notice(String::new());
                self.plugin_failures = Default::default();
                self.show_startup_choices();
            }
            crate::plugin_waits::CANCEL => {
                if let Some(id) = inv.params.get("task").and_then(|p| p.as_u64()) {
                    bae_aex::windows::cancel(id);
                }
            }
            crate::plugin_waits::SHOW => {
                if let Some(plugin) = inv.params.get("plugin").and_then(|p| p.as_str()) {
                    bae_aex::windows::show(std::path::Path::new(plugin));
                }
            }
            crate::plugin_waits::DISMISS => {
                if let Some(plugin) = inv.params.get("plugin").and_then(|p| p.as_str()) {
                    let says = inv
                        .params
                        .get("says")
                        .and_then(|s| s.as_str())
                        .unwrap_or_default()
                        .to_owned();
                    self.dismissed_plugin_waits
                        .dismiss(std::path::PathBuf::from(plugin), says);
                }
                if let Some(view) = &mut self.view
                    && view.status.notice_stays
                {
                    view.status.say(String::new());
                }
                self.show_waiting_plugins();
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
            CONFIRM_AE_SAVE => {
                self.document.answer_save(inv.params["accept"] == true);
                self.request_redraw();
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
            _ => match self.run_to_its_end(event_loop, &mut inv) {
                (Outcome::Changed, output) => {
                    self.show_created(&inv, &output);
                    if let Some(recent) =
                        self.app.resource::<bae_ui_motion::import::RecentFootage>()
                    {
                        recent.imported(&inv);
                    }
                    let notes = self.document.take_edit_notes();
                    if let Some(taken) = self.app.resource::<Arc<crate::agent_feed::TakeOvers>>() {
                        taken.record(&notes);
                    }
                    let mut text = crate::ui::edit_notice(
                        &self.app.registry::<dyn bae_ui::Craft>(),
                        self.document.stage(),
                        &notes,
                    );
                    if text.is_empty() && inv.id == "layer.unprecompose" {
                        text = bae_ui_motion::unprecompose_notice(&output);
                    }
                    let text = self.step_notice.after(&inv, None).unwrap_or(text);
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
                (Outcome::Unchanged, _) => {}
                (Outcome::Unknown, _) => self.not_taken(&inv),
                (Outcome::ReadOnly, _) if self.document.read_only() => {
                    self.set_notice(tr(crate::document::READ_ONLY_SHARED).to_owned())
                }
                (Outcome::ReadOnly, _) => self.set_notice(
                    tr("This version is read-only. Return to the current version to edit.")
                        .to_owned(),
                ),
                (Outcome::Failed(error), _) => {
                    tracing::warn!("command `{}` failed: {error}", inv.id);
                    self.workspace.import_failed(&inv, &error);
                    let failure = Some(ui::failure_notice(&error));
                    let text = self.step_notice.after(&inv, failure);
                    self.set_notice(text.unwrap_or_default());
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
        // Scripts wait for the requested document. Interactive New can
        // present the blank project after the discard/save question.
        let prefs = self.prefs.current();
        let preferred = files::template_path(&prefs);
        let defer = inv.id == ids::NEW_PROJECT
            && inv.params.get("script_window").is_none()
            && inv.params.get("join_hub").is_none()
            && inv.params.get("template").is_none();
        // Saves record the open comps; another project restores its own.
        let outcome = self.with_dialogs(inv, |shell, dialogs| {
            crate::view_state::run_file_command(
                &shell.app,
                &mut shell.document,
                &mut shell.workspace,
                dialogs,
                inv,
                preferred.filter(|_| !defer && inv.params.get("join_hub").is_none()),
            )
        });
        if outcome == Some(files::FileOutcome::Replaced) {
            self.template = preferred
                .filter(|_| defer)
                .map(|path| template::Template::new(&self.document, path.to_owned()));
        }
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
            self.start_hub(hub, true);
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
        if !matches!(
            inv.id.as_str(),
            ids::SAVE | ids::SAVE_AS | ids::SAVE_A_COPY | ids::INCREMENT_AND_SAVE
        ) {
            self.after_save = Some(inv.clone());
        }
    }

    fn saved_notice(&mut self, automatic: bool, notes: &[String]) {
        let when = chrono::Local::now().format("%H:%M").to_string();
        let text = save_notice_text(automatic, &when, notes);
        self.set_notice(text);
        // Keep warnings up for the full reading time.
        if notes.is_empty()
            && let Some(view) = &mut self.view
        {
            view.status.saved = true;
        }
        self.request_redraw();
    }

    /// A save written on another thread that is done: what follows a save,
    /// or the alert if it failed. Returns when to look again (the status bar
    /// says so when a save takes longer than a moment).
    fn poll_save(&mut self) -> Option<Instant> {
        const PROGRESS_EVERY: Duration = Duration::from_millis(250);
        while self.document.is_saving() {
            let current = self.document.saving_current_project();
            let before = self.document.location().map(std::path::Path::to_owned);
            let Some(done) = self.document.poll_save() else {
                if !current {
                    if self.saving.take().is_some_and(|(_, shown)| shown) {
                        self.set_notice(String::new());
                    }
                    return None;
                }
                if let Some(question) = self.document.save_question() {
                    let reply = |accept: bool| {
                        Some(Invocation::with_params(
                            CONFIRM_AE_SAVE,
                            serde_json::json!({"accept": accept}),
                        ))
                    };
                    self.workspace.alert(PendingAlert {
                        alert: Alert::new(
                            AlertKind::Warning,
                            question,
                            vec![
                                AlertButton::new(tr("Save Anyway")).key('A'),
                                AlertButton::new(tr("Cancel")).cancel().default(),
                            ],
                        ),
                        then: vec![reply(true), reply(false)],
                    });
                    self.request_redraw();
                }
                let (since, shown) = self.saving.get_or_insert((Instant::now(), false));
                let at = *since + SHOW_SAVE_AFTER;
                if Instant::now() < at {
                    return Some(at);
                }
                // With how far it is while a file full of footage is copied.
                let text =
                    files::saving_text(self.document.save_progress(), self.document.save_phase());
                let same = self
                    .view
                    .as_ref()
                    .is_some_and(|v| v.status.notice == text && v.status.notice_at.is_some());
                if !*shown || !same {
                    *shown = true;
                    self.set_notice(text);
                    if self.document.can_cancel_save()
                        && let Some(view) = &mut self.view
                    {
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
                if let Some(view) = &mut self.view {
                    let phase = self.document.save_phase();
                    view.status.save_progress = Some(match self.document.save_progress() {
                        Some((copied, total)) if total > 0 => copied as f32 / total as f32,
                        _ => f32::from(phase.max(1)) / 4.0,
                    });
                }
                return Some(Instant::now() + PROGRESS_EVERY);
            };
            if !current {
                if self.saving.take().is_some_and(|(_, shown)| shown) {
                    self.set_notice(String::new());
                }
                if done.result.is_ok() {
                    continue;
                }
            }
            let after = if done.result.is_ok() && self.document.is_saving() {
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
                if self.saving.take().is_some_and(|(_, shown)| shown) {
                    self.set_notice(String::new());
                }
            }
            match done.result {
                Ok(()) => {
                    tracing::info!("saved {}", done.target.display());
                    self.after_file_command(!done.copy, before.as_deref());
                    let notes = self.document.take_save_notes();
                    if !notes.is_empty() || !self.document.is_saving() {
                        self.saving = None;
                        self.saved_notice(false, &notes);
                    }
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
            bae_ui_motion::dialogs::retention::APPLY => {
                if let Err(message) =
                    crate::collab::apply_retention(&mut self.document, self.app.resources())
                {
                    self.workspace
                        .alert(PendingAlert::new(Alert::ok(AlertKind::Warning, message)));
                }
                crate::collab::publish_retention(&self.document, self.app.resources(), false);
                self.request_redraw();
            }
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
                let mut params = serde_json::json!({"join":true});
                if !inv.params.is_null() {
                    let Some((bae_platform::connections::Place::Folder(folder), project, _)) = self
                        .app
                        .resource::<Arc<bae_ui_collab::HubLogin>>()
                        .and_then(|l| l.take(&inv.params))
                    else {
                        return;
                    };
                    params["path"] = serde_json::json!(folder.join(project));
                }
                self.run_file_command(&Invocation::with_params(ids::OPEN_PROJECT, params));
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
                self.start_hub(&inv.params, false);
            }
            // A new project first (after the unsaved-changes question),
            // which joins the hub's once it is open (`run_file_command`).
            bae_ui_collab::ids::JOIN_HUB => {
                if !self
                    .app
                    .resource::<Arc<bae_ui_collab::HubLogin>>()
                    .is_some_and(|l| l.is_hub_request(&inv.params))
                {
                    return;
                }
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

    /// Connection details never travel through the command stream, even
    /// when the save prompt defers the New Project command.
    fn start_hub(&mut self, request: &serde_json::Value, join: bool) {
        use bae_platform::connections::Place;
        let Some((place, project, token)) = self
            .app
            .resource::<Arc<bae_ui_collab::HubLogin>>()
            .and_then(|l| l.take(request))
        else {
            return;
        };
        let (client, wake) = self.link_parts();
        match place {
            Place::Secure(peer) => self
                .document
                .secure_hub(peer, project, token, client, wake, join),
            Place::Hub(address) if join => self
                .document
                .join_hub(&address, &project, token, client, wake),
            Place::Hub(address) => self
                .document
                .share_hub(&address, &project, token, client, wake),
            Place::Folder(_) => return,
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
            tracing::warn!("could not share the open project");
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
            Err(_) => tracing::warn!("could not join the shared folder"),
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
            tracing::info!("shared project changed");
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

    /// Only a live session earns a place in Teams. In particular a rejected
    /// token must not replace the last known working one.
    fn remember_team(&mut self) {
        use crate::document::SharedPlace;
        use bae_platform::connections::Place;
        let Some(shared) = self.document.sharing_mut() else {
            return;
        };
        if !shared.remember_team || !shared.connection().is_some_and(|link| link.is_online()) {
            return;
        }
        shared.remember_team = false;
        let (place, project, token) = match &shared.place {
            SharedPlace::Hub { address, project } => {
                let Some(bae_sync::Target::Hub { token, .. }) =
                    shared.connection().map(|link| link.target())
                else {
                    return;
                };
                let place = shared
                    .peer
                    .clone()
                    .map_or_else(|| Place::Hub(address.clone()), Place::Secure);
                (place, project.clone(), token.clone())
            }
            SharedPlace::Folder(path) => {
                let (Some(folder), Some(file)) =
                    (path.parent(), path.file_name().and_then(|n| n.to_str()))
                else {
                    return;
                };
                (Place::Folder(folder.to_owned()), file.to_owned(), None)
            }
        };
        if let (Some(login), Some(dirs)) = (
            self.app.resource::<Arc<bae_ui_collab::HubLogin>>(),
            self.app.resource::<AppDirs>(),
        ) {
            let proxy = self.proxy.clone();
            login.remember(
                dirs.clone(),
                place,
                project,
                token,
                Arc::new(move || {
                    let _ = proxy.send_event(UserEvent::Repaint {
                        delay: Duration::ZERO,
                    });
                }),
            );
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
        self.remember_team();
        if self.document.sharing().is_some_and(|s| s.ready_for_setup())
            && let Some(setup) = crate::team_setup::for_join(self.app.resources(), &self.document)
            && bae_ui_collab::present_setup(self.app.resources(), setup)
        {
            if let Some(sharing) = self.document.sharing_mut() {
                sharing.setup_pending = false;
            }
            self.request_redraw();
        }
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
        if pumped.team_changed {
            crate::collab::publish_retention(&self.document, self.app.resources(), false);
            self.request_redraw();
        }
        if outcome.presence_changed || outcome.status_changed {
            self.publish_collaborators();
        }
        for error in &outcome.errors {
            if matches!(error, bae_sync::SyncError::MessageTooLarge { .. }) {
                tracing::warn!("sync: {error}");
            } else {
                tracing::debug!("sync link error");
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
        if self.document.sharing().is_none()
            && let Some(login) = self.app.resource::<Arc<bae_ui_collab::HubLogin>>()
        {
            login.disconnected();
        }
        if let Some(flag) = self.app.resource::<bae_ui::ProjectReadOnly>() {
            flag.set(read_only);
        }
        if let Some(people) = self.app.resource::<bae_ui::presence::Collaborators>() {
            use crate::document::SharedPlace;
            use bae_ui::presence::MemberMenu;
            let menu = match self.document.sharing() {
                Some(s) if matches!(s.place, SharedPlace::Folder(_)) => MemberMenu::Folder,
                Some(s)
                    if !read_only
                        && !s.remember_team
                        && s.peer.as_ref().is_some_and(|p| p.hosted || p.managed)
                        && s.connection().is_some_and(|c| {
                            c.is_online() && c.access() == bae_sync::Access::Write
                        }) =>
                {
                    MemberMenu::Owner(bae_ui_collab::HubLogin::manage_member)
                }
                _ => MemberMenu::Hidden,
            };
            people.set_member_menu(menu);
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
            follow_displays(view, &self.floats.borrow());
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
        crate::graphics_card::sync_skin_level();
        self.workspace.settings_dialog().apply_saved(&prefs);
        #[cfg(target_os = "macos")]
        {
            let standard = prefs.bool("composition.use_system_shortcut_keys");
            self.workspace.set_standard_system_shortcuts(standard);
            mac_panels::system_shortcuts(standard);
        }
        if let Some(view) = &mut self.view {
            view.video.enabled = prefs.bool(bae_prefs::keys::TRANSMIT);
            view.apply_interface_size(&self.prefs.display());
            view.surface.set_color(surface_color(&prefs));
            self.floats.borrow_mut().set_color(surface_color(&prefs));
            follow_displays(view, &self.floats.borrow());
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

    /// Run posted calls on the open project between frames.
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
        // These edits may share the person's author and undo stack.
        let before = self.document.stage().revision();
        let _ = self.document.stage().changes_since(before);
        #[cfg(any(target_os = "macos", windows))]
        let panel = self.cep.before_script(&self.document);
        let ((), labels) = self.document.with_agent_workspace(&selection, |ws| {
            crate::agent_host::await_saves(ws, app);
            for job in jobs {
                job(ws);
            }
        });
        #[cfg(any(target_os = "macos", windows))]
        if let Some(revision) = panel {
            self.cep.after_script(&mut self.document, revision);
        }
        if let Some(session) = self.app.resource::<bae_ui_motion::SharedSession>() {
            session
                .lock()
                .agent_batch(before, self.document.stage().revision());
        }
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
        if bae_platform::is_suite() && self.document.stage().revision() != before {
            self.request_redraw();
            return;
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
    fn menu_identity(&self) -> &str {
        if bae_platform::is_suite() {
            bae_ui::suite::active_face().1
        } else {
            self.workspace.craft_id()
        }
    }
    fn sync_menus(&mut self) {
        let lang = bae_ui::i18n::language_key();
        let generation = self
            .app
            .get_registry::<bae_ui::MenuItemSpec>()
            .map_or(0, |r| r.generation());
        let other_craft = self.menu_craft != self.menu_identity();
        if lang == self.menu_lang && generation == self.menu_registry_generation && !other_craft {
            return;
        }
        let language_changed = self.menu_lang != lang;
        if language_changed && let Some(market) = self.app.resource::<Arc<bae_ui_market::Service>>()
        {
            market.language_changed();
        }
        // (Made anew when somebody sees it, before the first picture: `about_to_wait`.)
        if !language_changed && self.hidden.is_some_and(|(_, hidden)| hidden) {
            return;
        }
        let now = Instant::now();
        // (Plug-ins are found a few at a time: not a new menu bar for each.)
        if !language_changed && let Some(at) = self.menu_made.later(now) {
            self.repaint_at = Some(self.repaint_at.map_or(at, |other| other.min(at)));
            return;
        }
        self.menu_lang = lang;
        bae_motion::names::set_chinese(bae_ui::i18n::lang() == bae_ui::Lang::Zh);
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
            let environment = crate::cep::PageInfo::new(
                extensions,
                self.cep_host(),
                self.prefs.current().str(bae_prefs::keys::AE_VERSION),
            )
            .environment();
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
        self.menu_craft = self.menu_identity().to_owned();
        let contributed = self.workspace.contributed_menus(&self.app);
        if suite_caption() {
            bae_ui::suite::caption::install(&view.egui_ctx, &contributed);
        }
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
            #[cfg(any(windows, target_os = "macos"))]
            if request == crate::ui::AUDIO_HARDWARE {
                #[cfg(windows)]
                let panel = "ms-settings:sound";
                #[cfg(target_os = "macos")]
                let panel = "/System/Applications/Utilities/Audio MIDI Setup.app";
                bae_platform::open(std::path::Path::new(panel));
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
            } else if request == skin_files::LOAD_CARDS || request == bae_ui::skin::LOAD_PLUGGED {
                self.load_skin_cards(request == bae_ui::skin::LOAD_PLUGGED);
            } else if request == bae_ui::settings::IMPORT_SKIN {
                self.import_skin();
            } else if request == crate::ae_import::CHOOSE_FOLDER {
                let _away = dialogs::in_a_window();
                let mut dialog = rfd::FileDialog::new();
                if let Some(view) = &self.view {
                    dialog = dialog.set_parent(&*view.window);
                }
                if let Some(folder) = dialog.pick_folder() {
                    self.workspace.add_ae_folder(&folder);
                }
                self.request_redraw();
            } else if request == bae_ui::settings::EXPORT_SKIN {
                self.export_skin();
            } else if let Some(key) = request.strip_prefix("choose:") {
                let picked = if key == "project.project_template" {
                    self.dialogs()
                        .pick_project()
                        .map(|p| crate::document::project_path(&p))
                } else {
                    let _away = dialogs::in_a_window();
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
            crate::plugin_failures::MANAGE => {
                self.show_startup_choices();
                return true;
            }
            AGAIN => {
                self.folders_tried = self.workspace.preferences_open();
                let added = if self.folders_tried {
                    folders::added(draft)
                } else {
                    folders::added(&self.prefs.current())
                };
                searcher.search(added);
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
                let _away = dialogs::in_a_window();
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

    /// The interface wears the skin `id` from now on, as if it had been chosen in Preferences.
    fn use_skin(&self, id: &str) {
        let mut prefs = (*self.prefs.current()).clone();
        prefs.set(bae_prefs::keys::SKIN, id);
        if let Err(error) = self.prefs.set(prefs) {
            tracing::warn!("the skin is not kept: {error}");
        }
        bae_ui::settings::apply(&self.prefs.current());
        self.request_redraw();
    }

    /// Preferences ▸ Appearance ▸ Skin ▸ Import…: a skin file becomes a
    /// custom skin (selected in the dialog, kept on OK).
    fn import_skin(&mut self) {
        let _away = dialogs::in_a_window();
        let mut dialog = rfd::FileDialog::new().add_filter(tr("BAE Skin"), &["toml", "zip"]);
        if let Some(view) = &self.view {
            dialog = dialog.set_parent(&*view.window);
        }
        let Some(path) = dialog.pick_file() else {
            return;
        };
        let id = bae_ui::skin::new_custom_id(self.workspace.settings_draft());
        match skin_files::Watch::start(self.proxy.clone(), id, path) {
            Ok(watch) => self.workspace.skin_watch = Some(watch),
            Err(error) => self.skin_error(&error.to_string()),
        }
    }

    fn skin_error(&mut self, error: &str) {
        let text = tr("Could not import the skin: {error}").replace("{error}", error);
        self.workspace
            .alert(PendingAlert::new(Alert::ok(AlertKind::Warning, text)));
        self.request_redraw();
    }

    /// Preferences ▸ Appearance ▸ Skin ▸ Export…: the selected skin as a file.
    fn export_skin(&mut self) {
        let Some((name, skin)) = self.workspace.skin_to_export() else {
            return;
        };
        let _away = dialogs::in_a_window();
        let mut dialog = rfd::FileDialog::new()
            .add_filter(tr("BAE Skin"), &[skin.file_extension()])
            .set_file_name(format!("{name}.{}", skin.file_extension()));
        if let Some(view) = &self.view {
            dialog = dialog.set_parent(&*view.window);
        }
        if let Some(path) = dialog.save_file()
            && let Err(error) = skin.export_bytes().and_then(|data| {
                bae_platform::settings::write_atomic(&path, &data).map_err(|e| e.to_string())
            })
        {
            let text = tr("Could not export the skin: {error}").replace("{error}", &error);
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
        let mut next = self.autosave.deadline(&prefs);
        if self.document.is_saving() {
            self.auto_save_seconds = None;
            // The save thread wakes us. Do not spin on an overdue auto-save.
            next = None;
        } else if let Some(started) = self.autosave.running_since(&self.document) {
            let elapsed = started.elapsed();
            let seconds = elapsed.as_secs();
            next = Some(
                started
                    + if elapsed < SHOW_SAVE_AFTER {
                        SHOW_SAVE_AFTER
                    } else {
                        Duration::from_secs(seconds + 1)
                    },
            );
            if elapsed >= SHOW_SAVE_AFTER && self.auto_save_seconds != Some(seconds) {
                self.auto_save_seconds = Some(seconds);
                self.set_notice(
                    tr("Auto-saving... ({seconds}s)")
                        .replace("{seconds}", &format!("{:.1}", elapsed.as_secs_f32())),
                );
                self.request_redraw();
            }
        } else {
            self.auto_save_seconds = None;
            if told.is_none() && matches!(result, Some(Ok(_))) {
                self.saved_notice(true, &[]);
            }
        }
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
        next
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

    fn show_startup_choices(&mut self) {
        if let Some(market) = self.app.resource::<Arc<bae_ui_market::Service>>() {
            market.state().show_ae = true;
            self.pending.push(bae_ui::Invocation::plugin_market());
        }
    }

    /// Plugin problems (a plugin failed to load, crashed or was disabled) in
    /// the status bar; the latest wins. All that failed to load share a line.
    fn show_plugin_notices(&mut self) {
        let Some(runtime) = self.app.resource::<bae_plugin::PluginRuntime>() else {
            return;
        };
        let mut notices = runtime.take_notices();
        // (It is off now: the market shows that, and it is not loaded any more.)
        let off = |n: &bae_plugin::Notice| n.kind == bae_plugin::NoticeKind::TooSlow;
        if notices.iter().any(off)
            && let Some(market) = self.app.resource::<Arc<bae_ui_market::Service>>()
        {
            market.read_again();
        }
        let ordinary = self.plugin_failures.collect(&mut notices);
        let count = self
            .app
            .resource::<Arc<bae_aex::startup::Startup>>()
            .map_or(0, |s| s.take_new_count());
        if count > 0 || ordinary {
            let (text, action) = if count > 0 {
                crate::plugin_failures::PluginFailures::line(count, crate::plugin_failures::MANAGE)
            } else {
                self.plugin_failures.notice()
            };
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
        let waits = self
            .dismissed_plugin_waits
            .first(&waiting)
            .map(crate::plugin_waits::notice_with_dismiss);
        if waits.is_none()
            && let Some(task) = bae_aex::windows::work()
        {
            if view.status.is_free() {
                crate::plugin_waits::progress(&mut view.status, task);
            } else {
                view.egui_ctx
                    .request_repaint_after(Duration::from_millis(250));
            }
        } else if view.status.say_waiting(waits) {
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
        let ram = bae_media::memory::take_low_ram();
        #[cfg(windows)]
        let ram = ram && !bae_media::memory::low_commit();
        if ram {
            self.set_notice(tr("System memory is low, so BAE has paused idle caching and reduced preview memory use.").to_owned());
        }
        let out = bae_media::memory::take_notice();
        let borrowed = bae_media::memory::take_borrowed();
        if out {
            self.set_notice(tr(GPU_MEMORY_NOTICE).to_owned());
        }
        if borrowed {
            self.set_notice(tr(BORROWED_NOTICE).to_owned());
        }
        // Offered once.
        if (out || borrowed)
            && !std::mem::replace(&mut self.lower_level_offered, true)
            && bae_gpu::level::level().lower().is_some()
            && let Some(view) = &mut self.view
        {
            view.status.notice_action = Some(ui::NoticeAction {
                label: tr("Use a Lower Performance Level").to_owned(),
                invocation: Invocation::new(ui::performance::LOWER),
            });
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
        if let Some(layer) = bae_render::source::coarser_layer() {
            let name = bae_motion::query::display_name_of(self.document.stage(), &layer);
            let text = tr(
                "“{layer}” is less sharp here: it needs a larger picture than the graphics card has room for.",
            );
            self.set_notice(text.replace("{layer}", &name));
        }
        // (Said once: it is so for as long as this computer has no graphics card.)
        if bae_render::effect::styles_lacked()
            && !std::mem::replace(&mut self.styles_lack_told, true)
        {
            self.set_notice(tr(STYLES_LACK).to_owned());
        }
        #[cfg(windows)]
        {
            use std::sync::atomic::{AtomicBool, Ordering};
            static SAID: AtomicBool = AtomicBool::new(false);
            if bae_media::memory::low_commit() && !SAID.swap(true, Ordering::Relaxed) {
                self.set_notice(tr("Windows is running low on virtual memory. Close some apps or increase the virtual memory size.").to_owned());
            }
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

    #[track_caller]
    fn request_redraw(&self) {
        self.redraws.asked(std::panic::Location::caller());
        if let Some(view) = &self.view {
            view.window.request_redraw();
            if view.video.running()
                && (self.hidden.is_some_and(|(_, h)| h)
                    || view.hidden
                    || view.window.is_minimized() == Some(true))
            {
                view.video.request_redraw();
            }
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
            WindowEvent::ScaleFactorChanged { .. } => {
                f.fit_after_dpi = true;
                window.request_redraw();
            }
            WindowEvent::Occluded(false) => {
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

    /// The main window was asked to close: a floating panel drawn in it goes instead, where that
    /// one is meant ([`win_close`]); whether one was.
    #[cfg(windows)]
    fn close_floating_panel(&mut self) -> bool {
        let Some(view) = &self.view else {
            return false;
        };
        if view.native || self.workspace.modal_open(self.app.resources()) {
            return false;
        }
        let Some(by) = dialogs::hwnd(&view.window).and_then(win_close::meant) else {
            return false;
        };
        let at = pointer_over(&view.window).map(|at| at / view.egui_ctx.zoom_factor());
        let dock = self.workspace.dock_mut();
        let under = at.and_then(|at| dock.floating_at(&view.egui_ctx, at));
        // (A click in an extension's page is not heard by the dock.)
        let worked_in = dock.floating_with(self.cep.with_keyboard());
        let floating = match by {
            win_close::By::Key => worked_in.or(under),
            win_close::By::Pointer => under.or(worked_in),
        };
        tracing::info!(
            ?by,
            ?under,
            ?worked_in,
            "the main window was asked to close"
        );
        let Some(floating) = floating else {
            return false;
        };
        dock.close_floating(floating);
        view.window.request_redraw();
        true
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
        if drawn.placements.is_empty() && self.cep.is_idle(&extensions) {
            return;
        }
        // The modal dialog's page stays while it is open.
        let mut open = self.workspace.open_panels();
        open.retain(|panel| {
            let keep = !panel.kind().starts_with("extension.cep.")
                || frame.pages.lock().unwrap().contains_key(panel.kind());
            if !keep {
                self.workspace.dock_mut().close(panel);
            }
            keep
        });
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
        if let Some(panel) = drawn.refocus {
            *host.refocus.lock().unwrap() = Some(panel);
        }
        let pages = crate::cep::PageInfo::new(
            extensions,
            host,
            self.prefs.current().str(bae_prefs::keys::AE_VERSION),
        );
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
            &frame,
            &self
                .app
                .resource::<AppDirs>()
                .expect("desktop directories")
                .cache,
            &wake,
            &self.proxy,
        );
        if !self.workspace.has_alerts() {
            let focus = pages.host.refocus.lock().unwrap().take();
            if let Some(panel) = focus
                && !self.cep.refocus(&panel)
            {
                *pages.host.refocus.lock().unwrap() = Some(panel);
            }
        }
        #[cfg(windows)]
        {
            let ended = self.cep.take_ended();
            if !ended.is_empty() {
                view.window.request_redraw();
            }
            frame.set_ended(ended, &open);
        }
        self.cep.flyouts(drawn.menus, drawn.chosen);
        if self.cep.waiting() {
            view.egui_ctx
                .request_repaint_after(Duration::from_millis(100));
        }
        // A closed panel's own engine (`#targetengine`) goes once no open
        // panel uses it; AE's shared "main" stays.
        for panel in closed {
            frame.forget(&panel);
            self.cep_last_caught.remove(&panel);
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

    /// What was asked of BAE before a plug-in's script is done before it, as in AE, where an
    /// item of the menu has done its work once the pick is back. (FX Console on Windows picks
    /// the effect in the Effect menu and counts the layer's; with none more it puts one on
    /// itself, so there were two.) Else what an action asks for waits for a frame.
    #[cfg(any(target_os = "macos", windows))]
    fn finish_for_plug_ins(&mut self, event_loop: &ActiveEventLoop) {
        /// Actions that ask for actions: no more in a row.
        const DEEP: usize = 8;
        if !bae_aex::effect::scripts::waiting() {
            return;
        }
        for _ in 0..DEEP {
            self.pending.extend(self.workspace.take_invocations());
            if self.pending.is_empty() {
                return;
            }
            self.run_pending(event_loop);
        }
    }

    /// What the AE plug-ins that stay go by ([`bae_aex::stay`]), and
    /// idle time for effects that asked for it (AEGP idle hooks), with
    /// the active comp and the project's revision; the scripts they run
    /// (AEGP_ExecuteScript) run in ExtendScript's main engine, as in AE.
    /// A plug-in busy rendering gets it on a later tick.
    ///
    /// The plug-in waits for its script meanwhile, and so for the menu commands the script
    /// chooses ([`crate::script_commands`]). None of them waits for the plug-in: its dialogs and
    /// what it is asked about a change have a process and a thread of their own
    /// ([`Shell::ask_aex`], [`Shell::open_aex_dialog`]), a command of its own in the menus is only
    /// sent to it (`bae_aex::stay::choose`), and a frame that needs it is planned again after a
    /// moment. Its time limit begins anew after a script.
    #[cfg(any(target_os = "macos", windows))]
    fn run_aex_idle(&mut self, event_loop: &ActiveEventLoop) {
        let _step = MAIN_STEP.enter("plug-in updates", "");
        // (Before [`Self::finish_for_plug_ins`] could see to it. Its event brings us back here.)
        if menu::on_the_way() {
            return;
        }
        let active = self
            .app
            .resource::<bae_ui_motion::SharedSession>()
            .and_then(|s| s.lock().active_comp.clone());
        let stamp = self.document.stage().revision();
        let facts = active
            .as_ref()
            .and_then(|c| bae_render::eval::comp_facts(self.document.stage(), c));
        let front = (self.view.as_ref()).is_some_and(|v| v.window.has_focus())
            || self.floats.borrow().any_focused()
            || bae_platform::process::is_in_front();
        if self.smoke.is_none()
            && self.view.is_some()
            && let Some(owner) = self.owner_window()
        {
            bae_aex::stay::keep_keys(quick_keys::kept(&self.workspace));
            let selected = || {
                use std::hash::{DefaultHasher, Hash as _, Hasher as _};
                let mut hash = DefaultHasher::new();
                if let Some(session) = self.app.resource::<bae_ui_motion::SharedSession>() {
                    let s = session.lock();
                    (&s.selected_layers, &s.selected_props, &s.selected_groups).hash(&mut hash);
                    (&s.selected_effects, &s.selected_items).hash(&mut hash);
                }
                hash.finish()
            };
            bae_aex::stay::tell(owner, front, facts.as_ref(), stamp, selected);
            bae_ui_motion::plugin_menus::check_usage(self.document.stage());
            #[cfg(windows)]
            win_stuck::look_after_those_that_stay(owner);
            if bae_aex::stay::take_menu_change() {
                self.menu_items.asked();
                self.request_redraw();
            }
            if let Some(menu) = self.app.get_registry::<bae_ui::MenuItemSpec>() {
                let owner = bae_app::Owner::plugin("bae-aex");
                bae_ui_motion::plugin_menus::refresh(&menu, &owner);
            }
        }
        let plays = (self.app.resource::<bae_ui_motion::SharedSession>())
            .is_some_and(|s| s.lock().is_playing());
        let drags =
            (self.view.as_ref()).is_some_and(|v| v.egui_ctx.input(|i| i.pointer.any_down()));
        // (Who is at a window of a plug-in's while BAE plays would wait there.)
        bae_aex::effect::scripts::set_busy(drags || plays && front);
        let mut changed = false;
        bae_aex::effect::idle(facts.as_ref(), stamp, &mut |plugin, asked| {
            let _script = MAIN_STEP.enter("plug-in script", plugin);
            if let Some(query) = asked.source.strip_prefix("/*BAE*//*column:") {
                let mut fields = query.trim_end_matches("*/").split(',');
                let id = fields.next().and_then(|s| s.parse::<u32>().ok());
                let slot = fields.next().and_then(|s| s.parse::<usize>().ok());
                let change = fields.next();
                let stage = self.document.stage();
                let result = if let (Some(id), Some(slot @ 0..=1), Some(change @ ("0" | "1" | "?"))) =
                    (id, slot, change)
                    && let Some(comp) = bae_motion::query::comps(stage)
                        .into_iter()
                        .find(|p| stage.persistent_id(p) == i64::from(id))
                    && let Some(session) = self.app.resource::<bae_ui_motion::SharedSession>()
                {
                    let set = (change != "?").then_some(change == "1");
                    let value = session.lock().plugin_column(&comp, slot, set);
                    if set.is_some() {
                        self.workspace.show_panel("timeline");
                        self.request_redraw();
                    }
                    Ok(value.map_or_else(String::new, |v| u8::from(v).to_string()))
                } else {
                    Err("unknown timeline or column".into())
                };
                return (result, self.document.stage().revision());
            }
            if asked.source == "/*BAE*/app.project.save()" {
                let before = self.document.location().map(std::path::Path::to_owned);
                let result = crate::view_state::save_for_effect(
                    &mut self.app,
                    &mut self.document,
                    &mut self.workspace,
                );
                if result.is_ok() {
                    self.after_file_command(true, before.as_deref());
                    self.request_redraw();
                }
                return (result, self.document.stage().revision());
            }
            if plays
                && let Some(session) = self.app.resource::<bae_ui_motion::SharedSession>()
                && let Some(time) = session
                    .lock()
                    .plugin_preview(&asked.source, |p| self.document.stage().persistent_id(p))
            {
                return (Ok(time), self.document.stage().revision());
            }
            let mut source = asked.source.clone();
            if let Some(step) = asked.step.as_ref().filter(|step| !step.name.is_empty()) {
                // (It names the step the user undoes.)
                let name = serde_json::json!(step.name);
                source.insert_str(0, &format!("app.beginUndoGroup({name}); "));
            }
            let mut params = serde_json::json!({
                "session": "main", "name": plugin, "for_plugin": !asked.source.starts_with("/*BAE*/")
            });
            params["source"] = serde_json::Value::String(source);
            if let Some(step) = &asked.step {
                let group = bae_aex::effect::scripts::undo_group(plugin, step);
                params[bae_model::UNDO_GROUP] = serde_json::json!(group);
            }
            let (edited, report) = self.run_session_script(event_loop, params, None);
            changed |= edited;
            let stamp = self.document.stage().revision();
            let result = report.and_then(|report| match report.error {
                Some(error) => Err(error),
                None => match report.result {
                    serde_json::Value::String(text) => Ok(text),
                    value => Ok(bae_cep::bridge::eval_result(Ok(&value))),
                },
            });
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
    fn run_cep_messages(&mut self, event_loop: &ActiveEventLoop) {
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
                    let result = self.cep_eval(event_loop, &panel, &loaded, id, &script);
                    if id != 0 {
                        let reply = if tracing::enabled!(target: "bae_cep_calls", tracing::Level::DEBUG)
                        {
                            bridge::traced_reply(id, &result)
                        } else {
                            bridge::reply(id, &result)
                        };
                        self.cep.run(&panel, &reply);
                    }
                }
                Message::Callback { id, found, threw } => {
                    tracing::debug!(target: "bae_cep_calls", panel = panel.as_str(), id, found, threw, "CEP callback");
                }
                Message::Event { event } => self.dispatch_cep_event(&extensions, event),
                Message::Stored { items } => {
                    if let Some(host) = &self.cep_host {
                        host.keep_stored(&items);
                    }
                    self.cep.open_page(&panel);
                }
                Message::Open { extension, .. } => {
                    let target = extensions.requested_by(&extension, &loaded);
                    tracing::debug!(target: "bae_cep_calls", panel = panel.as_str(),
                        found = target.is_some(), background = target.as_ref().is_some_and(|t| t.is_background()),
                        "CEP requestOpenExtension");
                    match target {
                        Some(loaded) if loaded.is_background() => {
                            self.cep.start(loaded, &extensions)
                        }
                        Some(loaded) => self.pending.push(Invocation::with_params(
                            crate::cep::open_action(&loaded.extension),
                            crate::cep::open_params(&loaded.key, &loaded.extension),
                        )),
                        None => {}
                    }
                }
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
                    let message = bae_cep::quiet::quiet(&message);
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
        for loaded in extensions.all() {
            if loaded.is_background() && loaded.starts_on(&event.kind) {
                self.cep.start(loaded, extensions);
            }
        }
    }

    /// Runs `code` from `loaded`'s page in ExtendScript on the open project
    /// (one undo step, like a script run) and gives the callback's string.
    #[cfg(any(target_os = "macos", windows))]
    fn cep_eval(
        &mut self,
        event_loop: &ActiveEventLoop,
        panel: &bae_ui::PanelId,
        loaded: &crate::cep::Loaded,
        id: u64,
        code: &str,
    ) -> String {
        // BAE_LOG=info,bae_cep_calls=debug. No script, result or exception text.
        tracing::debug!(target: "bae_cep_calls", panel = panel.as_str(), id, "CEP eval started");
        let session = self.cep_session(event_loop, panel, loaded);
        let params = serde_json::json!({
            "session": session,
            "source": code,
            "name": loaded.extension.id,
            "file": loaded.extension.script_path,
            "time_limit": crate::cep::EVAL_TIME_LIMIT,
        });
        let (changed, report) =
            self.run_session_script(event_loop, params, Some((panel, !loaded.is_background())));
        if changed {
            if let Some(menu) = &mut self.menu {
                menu.set_undo_state(self.document.undo_state());
            }
            self.request_redraw();
        }
        if tracing::enabled!(target: "bae_cep_calls", tracing::Level::DEBUG) {
            let outcome = match &report {
                Err(_) => "host error",
                Ok(r) if r.error.is_some() => "script error",
                Ok(r) if r.error_at.is_some() => "caught",
                Ok(_) => "returned",
            };
            let property_type = report.as_ref().is_ok_and(|r| {
                r.error
                    .iter()
                    .chain(&r.error_at)
                    .any(|s| s.contains("propertyType"))
            });
            tracing::debug!(target: "bae_cep_calls", panel = panel.as_str(), id, outcome, property_type, changed, "CEP eval finished");
        }
        match report.ok() {
            Some(report) if report.error.is_none() => {
                if let Some(at) = report.error_at
                    && self.cep_last_caught.get(panel) != Some(&at)
                {
                    let where_ = bae_cep::quiet::quiet(&at);
                    tracing::info!("CEP panel {}: caught {where_}", loaded.extension.id);
                    self.cep_last_caught.insert(panel.clone(), at);
                }
                bae_cep::bridge::eval_result(Ok(&report.result))
            }
            report => {
                let located = report.as_ref().is_some_and(|r| r.error_at.is_some());
                if let Some(error) = report.and_then(said_where) {
                    // (What the page asked for: the functions are the host script's. Cut
                    // after its keys are out: a part of one is none to be told by.)
                    use bae_cep::quiet::quiet;
                    let error = quiet(&error);
                    if located {
                        tracing::info!("CEP panel {}: {error}", loaded.extension.id);
                    } else {
                        let asked: String = code.chars().take(600).collect();
                        let asked: String = quiet(&asked).chars().take(120).collect();
                        tracing::info!(
                            "CEP panel {}: {error}, asked for {asked}",
                            loaded.extension.id
                        );
                    }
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
    fn cep_session(
        &mut self,
        event_loop: &ActiveEventLoop,
        panel: &bae_ui::PanelId,
        loaded: &crate::cep::Loaded,
    ) -> String {
        if let Some(session) = self.cep_sessions.get(panel) {
            return session.clone();
        }
        let path = loaded.extension.script_path.as_ref();
        let session = path
            .and_then(|p| bae_script::read_file(p).ok())
            .and_then(|source| bae_script::target_engine(&source))
            .unwrap_or_else(|| "main".to_owned());
        if let Some(path) = path {
            let params = serde_json::json!({
                "session": session,
                "source": format!("$.evalFile({});", serde_json::json!(path)),
                "name": loaded.extension.id,
                "file": path,
                "time_limit": crate::cep::EVAL_TIME_LIMIT,
            });
            let (_, report) =
                self.run_session_script(event_loop, params, Some((panel, !loaded.is_background())));
            if let Some(error) = report.ok().and_then(said_where) {
                let error = bae_cep::quiet::quiet(&error);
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
                if (join || self.solo_on_network)
                    && let Some(shared) = self.document.sharing_mut()
                {
                    shared.remember_team = true;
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
                if let Some(report) = report
                    && let Some(shared) = self.app.resource::<bae_ui_motion::SharedDialogs>()
                {
                    let changed = report.changed_footage.clone();
                    bae_ui_motion::check_opened_footage(self.app.resources(), changed);
                    shared.ae_project_opened(report, self.app.resources());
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
        let owner = for_script::owner(inv);
        #[cfg(any(target_os = "macos", windows))]
        let parent = owner
            .as_ref()
            .and_then(|p| self.cep.viewport_of(p))
            .and_then(|id| self.viewport_window(id));
        #[cfg(not(any(target_os = "macos", windows)))]
        let parent = None;
        let mut pickers =
            dialogs::Native::new(parent.or_else(|| self.view.as_ref().map(|v| v.window.clone())));
        let mut asking = files::Asking::new(&mut pickers, inv);
        let out = run(self, &mut asking);
        for alert in asking.alerts(inv) {
            self.workspace.alert_from(alert, owner.clone());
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
        if update && self.document.is_saving() {
            self.save_begun(inv);
            return;
        }
        let updates = self.workspace.updates.as_ref().filter(|_| update);
        let is_free = updates.is_none_or(|updates| updates.may_restart());
        if update && (self.busy().is_some() || !is_free) {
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
                tracing::info!("quitting: waiting for the project save");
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

    /// BAE was quit: its windows go at once, whatever else there is to do.
    fn take_windows_away(&self) {
        if self.smoke.is_some() {
            return;
        }
        let main = self.view.as_ref().map(|view| view.window.clone());
        let floats: Vec<_> = self.floats.borrow().windows().cloned().collect();
        for window in main.iter().chain(&floats) {
            // (winit closes one only with the next message, and none is read any more.)
            #[cfg(windows)]
            if let Some(window) = dialogs::hwnd(window) {
                leaving::off_the_screen(window);
            }
            #[cfg(not(windows))]
            window.set_visible(false);
        }
    }

    /// What is done for the user even where taking BAE down stands still: the version that waits
    /// takes its place, and starts where BAE was restarted for it.
    fn what_is_left(&self) -> Option<Box<dyn FnOnce() + Send>> {
        let finish = self.workspace.updates.as_ref()?.to_finish()?;
        let restart = self.restart_updated;
        let project = self.document.location().map(std::path::Path::to_owned);
        Some(Box::new(move || {
            if let Err(problem) = finish(restart, project.filter(|_| restart)) {
                tracing::error!("the new version is not installed: {problem:?}");
            }
        }))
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
        // Windows took the device away, and gives no other while anything in this process
        // holds it. Taken down under the threads that work with it BAE crashes, before
        // anything is saved: so nothing is touched, and what is not saved comes first.
        #[cfg(windows)]
        if self.smoke.is_none()
            && let Some(reason) = view.gpu.removed_reason()
        {
            self.view = Some(view);
            end_as_it_is(&reason);
        }
        self.app.remove_resource::<bae_ui_motion::transmit::Feed>();
        // sync_viewports runs before panels can notice the replacement device.
        // Old views (including inactive tabs) cannot be bound on the new GPU.
        if self
            .app
            .resource::<Arc<ViewportTextureRegistry>>()
            .is_some()
        {
            self.app
                .insert_resource(Arc::new(ViewportTextureRegistry::new()));
        }
        self.recoveries += 1;
        let info = view.gpu.lost_info();
        tracing::warn!(
            "GPU device lost ({}); recreating (attempt {})",
            info.map(|i| i.message).unwrap_or_default(),
            self.recoveries
        );
        if self.recoveries > MAX_DEVICE_RECOVERIES {
            self.end_without_gpu(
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
            self.cep.move_out(*id, &window, self.cep_host.as_deref());
        }
        drop(closed);
        // The accesskit adapter cannot be created again for a visible window:
        // move it to the new egui state.
        let mut view = view;
        let accesskit = view.egui_state.accesskit.take();
        drop(view); // Release every resource of the dead device first.
        // DXGI allows just one flip chain per HWND. Retire completed submissions
        // that still hold its back buffers, without waiting for any presenter.
        #[cfg(windows)]
        if let Some(old) = self.app.resource::<Arc<GpuContext>>() {
            old.poll();
        }
        let gone = self.debug_lose_card.as_ref().is_some_and(|file| {
            std::fs::read_to_string(file).is_ok_and(|text| text.contains("gone"))
        });
        let made = if gone {
            Err(anyhow::anyhow!("no graphics card ({DEBUG_LOSE_CARD})"))
        } else {
            self.create_view(window)
        };
        match made {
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
            Err(error) => self.end_without_gpu(event_loop, &error),
        }
    }

    /// Ends BAE because there is no GPU to go on with. What is not saved is kept as
    /// after a crash, and the next launch offers it; once the windows are gone the
    /// system's message box says so ([`run`]).
    fn end_without_gpu(&mut self, event_loop: &ActiveEventLoop, error: &anyhow::Error) {
        if self.smoke.is_none() {
            #[cfg(windows)]
            end_as_it_is(&format!("{error:#}"));
            #[cfg(not(windows))]
            {
                let outcomes =
                    crash::report_fatal(&format!("{}: {error:#}", crate::emergency::CARD_GONE));
                self.last_words = Some(last_words(&outcomes));
            }
        }
        self.fail(event_loop, error);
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

    /// Whether nobody sees the editor or its floating panels ([`seen`]).
    fn is_hidden(&mut self, now: Instant) -> bool {
        // A tour drives this window behind other applications. It needs the
        // normal visible frame path for playback, notices and capture.
        #[cfg(feature = "preview-tour")]
        if tour::active() {
            return false;
        }
        // (Those count the pictures that come to the screen.)
        let Some(view) = &self.view else {
            return false;
        };
        // (Windows shows a window empty that has not been drawn yet.)
        let empty = cfg!(windows) && self.last_present.is_none();
        if self.smoke.is_some() || (self.play_report.is_some() && !view.video.running()) || empty {
            return false;
        }
        let fresh = |at: Instant| now.saturating_duration_since(at) < seen::LOOK;
        if self.hidden.is_none_or(|(at, _)| !fresh(at)) {
            let hidden = seen::hidden(&view.window)
                && self.floats.borrow().windows().all(|w| seen::hidden(w));
            tracing::debug!(target: "bae_why", hidden, looked_us = now.elapsed().as_micros());
            self.hidden = Some((now, hidden));
        }
        self.hidden.is_some_and(|(_, hidden)| hidden)
    }

    /// Where nobody sees the windows: the interface has no other pass before this.
    fn next_hidden_pass(&self) -> Option<Instant> {
        self.hidden.filter(|(_, hidden)| *hidden)?;
        if self.view.as_ref().is_some_and(|v| v.video.running()) {
            return None;
        }
        Some(self.passed? + seen::PACE)
    }

    fn redraw(&mut self, event_loop: &ActiveEventLoop) {
        let _step = MAIN_STEP.enter("redraw", "");
        // Floating windows on: every window asking draws one frame (it draws
        // them all).
        if self
            .view
            .as_ref()
            .is_some_and(|v| v.native || v.video.running())
            && std::mem::replace(&mut self.redrawn, true)
        {
            return;
        }
        // Nobody sees it: what goes on in the interface goes on, a few times a second and
        // without a picture. (A command may wait for the pass, `CommitGate`.)
        let now = Instant::now();
        let editor_hidden = self.is_hidden(now);
        // Keep painting the viewer when the only visible window is video.
        // With no editor surface to present, the preview follows its timer.
        let hidden = editor_hidden && !self.view.as_ref().is_some_and(|v| v.video.running());
        if hidden
            && !self.gate.is_waiting()
            && let Some(at) = self.next_hidden_pass().filter(|at| now < *at)
        {
            self.repaint_at = Some(self.repaint_at.map_or(at, |other| other.min(at)));
            return;
        }
        if self.owed && !hidden {
            // The first picture after a while that nobody saw has the menu bar as it is now.
            self.menu_items.asked();
        }
        (self.passed, self.owed) = (Some(now), hidden);
        if let Some(session) = self.app.resource::<bae_ui_motion::SharedSession>() {
            session.lock().set_window_seen(!editor_hidden);
        }
        if let Some(locks) = self.app.resource::<bae_ui::keylocks::KeyLocks>() {
            locks.set_caps_lock(caps_lock::on());
        }
        self.show_plugin_notices();
        if !hidden
            && let Some(check) = self.preview_notice.as_mut()
            && let Some(view) = self.view.as_mut()
            && view.status.is_free()
            && !view.status.notice_stays
            && check.needed(&self.document)
        {
            view.status
                .say(tr("Preview build. Keep a backup of important projects.").to_owned());
            let _ = std::fs::File::create_new(&check.marker);
            self.preview_notice = None;
        }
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
        let watching = bae_ui::dock::gesture::watching(&view.egui_ctx);
        let pointer = (watching || (native_floating && bae_ui::dock::dragging(&view.egui_ctx)))
            .then(|| floating::os_pointer(&view.window, view.egui_ctx.zoom_factor()))
            .flatten();
        if watching
            && bae_ui::dock::gesture::sample(&view.egui_ctx, pointer, self.pressed_in.is_some())
        {
            self.pressed_in = None;
        }
        if native_floating {
            carry_drag(view, &self.floats, self.pressed_in, &mut input);
            let mut floats = self.floats.borrow_mut();
            let zoom = view.egui_ctx.zoom_factor();
            floats.begin(
                &view.egui_ctx,
                &view.viewport_info,
                input.time,
                zoom,
                screens(event_loop, view.window.scale_factor(), zoom),
            );
            input.viewports.extend(floats.infos());
            drop(floats);
            // A panel being dragged between windows: where the pointer is on
            // the screen (the window it started in may not hear it).
            bae_ui::dock::set_pointer(&view.egui_ctx, pointer);
        }
        #[cfg(target_os = "macos")]
        control_click_as_secondary(&mut input.events, &mut view.control_click);
        input.events.append(&mut view.screenshots);
        #[cfg(feature = "preview-tour")]
        if tour::active() {
            tour::drive(&view.egui_ctx, &mut input);
        }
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
            bae_ui::motion::preview(craft.playback().playing);
            let refresh = if craft.playback().every_picture {
                view.surface
                    .set_present_mode(PresentModePreference::Ordered);
                if editor_hidden {
                    None
                } else {
                    view.refresh_rate()
                }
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
        // Not during a full-screen preview, as on Windows.
        #[cfg(not(any(target_os = "macos", windows)))]
        let (mut menu_bar, mut chosen) = {
            let preview = resources
                .get::<bae_ui_motion::SharedSession>()
                .is_some_and(|session| session.lock().fullscreen_preview());
            let menu = self.menu.as_ref().filter(|_| !preview);
            (menu.map(|menu| (menu, &mut self.menu_bar)), None)
        };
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
        bae_ui::keymap::note_presses(&view.egui_ctx, &input.events);
        #[cfg(any(target_os = "macos", windows))]
        let cep_frame = self.app.resource::<Arc<crate::cep::Frame>>().cloned();
        #[cfg(any(target_os = "macos", windows))]
        if let Some(frame) = &cep_frame {
            frame.begin();
        }
        use bae_render::view_timing::{Phase, span};
        let ui_time = span(Phase::Ui);
        let mut output = view.egui_ctx.run_ui(input, |ui| {
            #[cfg(not(any(target_os = "macos", windows)))]
            if let Some((menu, bar)) = &mut menu_bar {
                let (strip, mut below) = bae_ui::menu_bar::row(ui);
                let shown = bar.show(ui, strip, *menu);
                chosen = chosen.take().or(shown.chosen);
                invocations = bar.rest(&ui.ctx().clone(), || {
                    workspace.ui(&mut below, status, document, resources)
                });
            } else {
                invocations = workspace.ui(ui, status, document, resources);
            }
            #[cfg(any(target_os = "macos", windows))]
            {
                invocations = workspace.ui(ui, status, document, resources);
            }
            #[cfg(feature = "preview-tour")]
            if tour::active()
                && let Some(p) = ui.ctx().pointer_hover_pos()
            {
                let down = ui.input(|i| i.pointer.primary_down() || i.pointer.primary_clicked());
                let painter = ui.ctx().layer_painter(egui::LayerId::new(
                    egui::Order::Tooltip,
                    egui::Id::new("tour.pointer"),
                ));
                painter.circle_filled(p, 4., egui::Color32::from_black_alpha(140));
                painter.circle_stroke(
                    p,
                    if down { 10. } else { 5. },
                    egui::Stroke::new(
                        1.7,
                        if down {
                            egui::Color32::LIGHT_BLUE
                        } else {
                            egui::Color32::WHITE
                        },
                    ),
                );
            }
            // A project dropped where no panel took it opens (#866).
            if let Some(path) = bae_ui::drag::untaken_file(ui.ctx(), files::opens_on_drop) {
                invocations.extend(open_files_invocation(&[path]));
            }
            if let Some(path) = opening {
                project_read::progress(ui.ctx(), path);
            }
            if native_floating {
                bae_ui::color_picker::aim_in_window(ui.ctx());
            }
            bae_ui::motion::finish(ui.ctx());
        });
        drop(ui_time);
        #[cfg(feature = "preview-tour")]
        if tour::active() {
            tour::inspect(
                &view.egui_ctx,
                &output,
                document,
                status,
                workspace.active_workspace(),
                workspace.craft().as_deref(),
            );
            if let Some(path) = tour::take_open(&view.egui_ctx) {
                invocations.extend(open_files_invocation(&[path]));
            }
        }
        #[cfg(not(any(target_os = "macos", windows)))]
        if let Some(id) = chosen {
            let id = muda::MenuId::new(id);
            let event = UserEvent::Menu(muda::MenuEvent { id }, None);
            menu::picked();
            if self.proxy.send_event(event).is_err() {
                menu::arrived();
            }
        }
        self.ui_passes += 1;
        let ui_took = before_ui.elapsed();
        let causes = view.egui_ctx.repaint_causes();
        let session = self.app.resource::<bae_ui_motion::SharedSession>();
        // (A pass nobody sees is no picture.)
        let works = hidden
            || session.is_some_and(|s| s.lock().is_playing())
            || crate::view_state::rendering(&self.app).is_some();
        let now = Instant::now();
        if let Some(told) = self.redraws.drawn(now, &causes, events, works) {
            tracing::info!("{told}");
        }
        // The floating windows' passes (run inside the main one).
        let (mut float_passes, float_textures) = {
            let mut floats = self.floats.borrow_mut();
            invocations.extend(open_files_invocation(&floats.take_dropped()));
            (floats.take_drawn(), floats.take_deltas())
        };
        if native_floating && let Some(line) = bae_ui::dock::gesture::Guide::take(&view.egui_ctx) {
            line.append(&view.egui_ctx, egui::ViewportId::ROOT, &mut output.shapes);
            for pass in &mut float_passes {
                line.append(&view.egui_ctx, pass.id, &mut pass.shapes);
            }
        }
        self.native_menus
            .extend(bae_ui::native_menu::take_requests(&view.egui_ctx));
        #[cfg(any(target_os = "macos", target_os = "linux"))]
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
            // Where nobody sees the windows it waits until they are seen again, but for what
            // a command changed: macOS shows the menu bar of a minimized window too.
            let waits = hidden && !self.menu_items.is_asked();
            match self.menu_items.later(now) {
                _ if waits => {}
                None => {
                    if let Some(items) = self.app.get_registry::<bae_ui::MenuItemSpec>()
                        && bae_ui_motion::menus::sync_font_axes(&items, &cx)
                    {
                        view.window.request_redraw();
                    }
                    menu.sync(workspace.keymap(), &cx, text_focus);
                    self.menu_items.done(now);
                }
                Some(at) => {
                    self.repaint_at = Some(self.repaint_at.map_or(at, |other| other.min(at)));
                }
            }
            #[cfg(windows)]
            win_keys::follow(workspace.keymap());
            menu.sync_recent_footage(resources);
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
        let screenshots = screenshots_asked(&output.viewport_output, egui::ViewportId::ROOT);
        #[cfg(feature = "preview-tour")]
        let capture = tour::take_capture(&view.egui_ctx);
        #[cfg(feature = "preview-tour")]
        let tour_requested = capture.is_some();
        #[cfg(not(feature = "preview-tour"))]
        let tour_requested = false;
        let screenshot_shapes =
            (tour_requested || !screenshots.is_empty()).then(|| output.shapes.clone());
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
                    native: &mut view.native,
                    gpu: &view.gpu,
                    options,
                    owner: &view.window,
                    active,
                    proxy: self.proxy.clone(),
                },
            );
        }

        // The same of floating windows: what each shows and who asked.
        let float_screenshots: Vec<_> = float_frames
            .iter()
            .filter_map(|(id, shapes, ppp)| {
                let asked = screenshots_asked(&output.viewport_output, *id);
                (!asked.is_empty()).then(|| (*id, shapes.clone(), *ppp, asked))
            })
            .collect();

        // (A new one may be on another display.)
        follow_displays(view, &self.floats.borrow());
        if let Some(registry) = registry.as_deref() {
            view.renderer.sync_viewports(&view.gpu, registry);
        }
        // Floating windows on: every window's texture changes in pass order
        // (the nested passes ran first), uploaded before any window draws,
        // freed after all. Off: the main frame's, with it.
        let (main_textures, float_textures) = if native_floating {
            let mut textures = float_textures;
            textures.append(output.textures_delta);
            if bae_platform::is_suite() {
                view.renderer
                    .retain_transition_images(&output.shapes, &mut textures);
            }
            view.renderer.upload_textures(&view.gpu, &mut textures);
            (egui::TexturesDelta::default(), Some(textures))
        } else {
            if bae_platform::is_suite() {
                view.renderer
                    .retain_transition_images(&output.shapes, &mut output.textures_delta);
            }
            (output.textures_delta, None)
        };
        let ui_output = UiOutput {
            shapes: output.shapes,
            textures_delta: main_textures,
            pixels_per_point: output.pixels_per_point,
        };
        // Set: the panels that are open, where the page of a closed one is still seen.
        #[cfg(any(target_os = "macos", windows))]
        let pages_idle = (self.app.resource::<Arc<crate::cep::Extensions>>())
            .is_none_or(|extensions| self.cep.is_idle(extensions));
        #[cfg(any(target_os = "macos", windows))]
        let page_closed = if pages_idle {
            None
        } else {
            let mut open = self.workspace.open_panels();
            if let Some(frame) = self.app.resource::<Arc<crate::cep::Frame>>() {
                open.extend(frame.modal_panel());
            }
            self.cep.any_closed(&open).then_some(open)
        };
        // Where this frame has the extensions' pages, and the windows they are in.
        #[cfg(any(target_os = "macos", windows))]
        let mut pages = cep_frame
            .filter(|_| !hidden && !pages_idle)
            .map(|frame| frame.placements())
            .filter(|placements| !placements.is_empty());
        #[cfg(any(target_os = "macos", windows))]
        let page_windows = {
            let (main, floats) = (view.window.clone(), self.floats.clone());
            move |id: egui::ViewportId| match id {
                egui::ViewportId::ROOT => Some(main.clone()),
                id => floats.borrow().window(id).cloned(),
            }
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
        let frame = if editor_hidden {
            Ok(None)
        } else {
            view.surface.acquire()
        };
        let waited = before.elapsed();
        match frame {
            Ok(Some(frame)) => {
                view.renderer.set_white(view.surface.white());
                let before = Instant::now();
                let window_time = span(Phase::Window);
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
                // The page goes as the frame comes: that one is ready first.
                #[cfg(any(target_os = "macos", windows))]
                if let Some(open) = page_closed {
                    let _ = view.gpu.wait_idle_at_most(Duration::from_millis(250));
                    self.cep.hide_closed(&open);
                }
                #[cfg(any(target_os = "macos", windows))]
                if let Some(placements) = pages.take() {
                    let (began, zoom) = (Instant::now(), view.egui_ctx.zoom_factor());
                    let mut ready = began;
                    let pages = self.cep.follow(&page_windows, zoom, &placements, || {
                        let _ = view.gpu.wait_idle_at_most(PAGES_WAIT);
                        ready = Instant::now();
                    });
                    if pages > 0 {
                        let (waited, moved) = (ready - began, ready.elapsed());
                        tracing::debug!(pages, ?waited, ?moved, "pages go with the frame");
                    }
                }
                drop(window_time);
                let present_time = span(Phase::Present);
                frame.present();
                drop(present_time);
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
                    Ok(_) if cfg!(windows) && !hidden && view.surface.behind() => {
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
        if !device_lost
            && view.video.running()
            && let Some(feed) = self.app.resource::<bae_ui_motion::transmit::Feed>()
        {
            view.video.submit(feed);
        }
        // (No frame of the main window's: covered, or behind.)
        #[cfg(any(target_os = "macos", windows))]
        if let Some(placements) = pages.take() {
            let zoom = view.egui_ctx.zoom_factor();
            self.cep.follow(&page_windows, zoom, &placements, || {});
        }
        if native_floating {
            if !device_lost && !hidden {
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
                    self.cep
                        .move_out(*id, &view.window, self.cep_host.as_deref());
                }
            }
            drop(closed_floats);
        }
        let Some(view) = self.view.as_mut() else {
            return;
        };
        view.gpu.poll();
        if let Some(shapes) = screenshot_shapes
            && (tour_requested || presented || view.surface.behind())
            && !hidden
            && !device_lost
        {
            let ppp = output.pixels_per_point;
            if let Some(image) = screenshot(view, shapes, [width, height], ppp, background) {
                #[cfg(feature = "preview-tour")]
                if let Some(path) = capture {
                    if let Err(e) = tour::capture(&path, &image) {
                        tracing::warn!("tour screenshot: {e}");
                    } else if !presented
                        && self.play_report.is_none()
                        && let Some(craft) = self.workspace.craft()
                        && craft.playback().every_picture
                    {
                        // A covered window has no drawable on macOS. In a tour,
                        // the PNG consumer saw this picture, so ordered playback
                        // can advance. Never count it in the native play report.
                        craft.frame_presented(Instant::now());
                        tracing::debug!("tour consumed a preview frame offscreen");
                    }
                }
                answer_screenshots(view, egui::ViewportId::ROOT, screenshots, image);
            }
        }
        for (id, shapes, ppp, asked) in float_screenshots {
            let size = (self.floats.borrow_mut().get_mut(id)).map(|f| f.surface.size());
            if let Some((width, height)) = size
                && !device_lost
                && let Some(image) = screenshot(view, shapes, [width, height], ppp, background)
            {
                answer_screenshots(view, id, asked, image);
            }
        }

        let took = frame_start.elapsed();
        bae_render::view_timing::finish_frame(took, waited, presented);
        if presented {
            if self.last_present.is_none()
                && let Some(card) = crate::graphics_card::started()
            {
                self.editing_notice_at = None;
                (view.status).say(tr(CARD_NOTICE).replace("{card}", &card));
            }
            self.last_present = Some(Instant::now());
            if let Some(updates) = &mut self.workspace.updates {
                updates.window_shown(Instant::now());
            }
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
        if self.recoveries == 0
            && let Some(file) = &self.debug_lose_card
            && file.exists()
        {
            if file.extension().is_some_and(|ext| ext == "simulate") {
                view.gpu.simulate_device_loss();
            } else {
                view.gpu.remove_device();
            }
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
        #[cfg(any(target_os = "macos", windows))]
        if let Some((index, pos)) = bae_ui::suite::caption::take_menu(&view.egui_ctx)
            && let Some(menu) = &self.menu
        {
            menu.show_heading(&view.window, index, pos, view.egui_ctx.zoom_factor());
            return;
        }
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
    #[cfg(feature = "preview-tour")]
    if tour::active() {
        // A tour's synthetic press is local to this window. The desktop mouse
        // belongs to somebody else and must not release that drag.
        return;
    }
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

/// Opens Quick Apply with Control+Space also where the system changes the input method with it,
/// as FX Console does in After Effects. (A text field leaves it to that, but for the one of what it
/// opens, `console`, which it closes.)
#[cfg(target_os = "macos")]
fn look_for_control_space(
    event: &WindowEvent,
    view: &WindowView,
    workspace: &Workspace,
    console: bool,
    proxy: &Proxy,
) {
    use winit::keyboard::{KeyCode, ModifiersState, PhysicalKey};
    match event {
        WindowEvent::KeyboardInput { event: key, .. }
            if key.physical_key == PhysicalKey::Code(KeyCode::Space) =>
        {
            quick_keys::taken::came();
        }
        WindowEvent::Focused(false) => quick_keys::taken::away(),
        WindowEvent::ModifiersChanged(m) if m.state() == ModifiersState::CONTROL => {
            let mut own = bae_ui::Chord::key(egui::Key::Space);
            own.mac_ctrl = true;
            let bound = quick_keys::opens(workspace).any(|c| c == own);
            if bound && (console || !view.egui_ctx.text_edit_focused()) {
                let proxy = proxy.clone();
                quick_keys::taken::look(move || {
                    let _ = proxy.send_event(UserEvent::ControlSpace);
                });
            }
        }
        _ => {}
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
    let at_click = || {
        #[cfg(windows)]
        if let WindowEvent::MouseInput {
            button: winit::event::MouseButton::Left,
            state,
            ..
        } = event
            && let Some(hwnd) = dialogs::hwnd(window)
            && let Some([x, y]) = win_keys::take_button(hwnd.0 as usize, state.is_pressed())
        {
            return Some(winit::dpi::PhysicalPosition::new(
                f64::from(x),
                f64::from(y),
            ));
        }
        let at = pointer_over(window)? * window.scale_factor() as f32;
        Some(winit::dpi::PhysicalPosition::new(at.x.into(), at.y.into()))
    };
    if let WindowEvent::MouseInput { device_id, .. } = event
        && !state.is_pointer_in_window()
        && let Some(position) = at_click()
    {
        let moved = WindowEvent::CursorMoved {
            device_id: *device_id,
            position,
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
        && let Some(pad) = numpad::key(code, &key.logical_key, numpad::insert_is_the_pads(held))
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
    // egui-winit leaves this to egui (`bae_ui::keymap::note_presses`).
    if let WindowEvent::KeyboardInput { event: key, .. } = event {
        for event in state.egui_input_mut().events.iter_mut().skip(before) {
            if let egui::Event::Key { repeat, .. } = event {
                *repeat = key.repeat;
            }
        }
    }
    (response, before)
}

/// The screens' areas in points, on the global desktop
/// (`bae_ui::dock::set_screens`); on Windows in those of the main window, whose
/// scale is `main` (`floating::desktop_unit`).
fn screens(event_loop: &ActiveEventLoop, main: f64, zoom: f32) -> Vec<egui::Rect> {
    let monitors = event_loop.available_monitors();
    #[cfg(windows)]
    return monitors
        .filter_map(|m| {
            let r = win_dpi::monitor_info(&m)?.monitorInfo.rcMonitor;
            Some(screen_rect(
                winit::dpi::PhysicalPosition::new(r.left, r.top),
                winit::dpi::PhysicalSize::new((r.right - r.left) as u32, (r.bottom - r.top) as u32),
                main,
                zoom,
            ))
        })
        .collect();
    #[cfg(not(windows))]
    {
        let _ = main;
        monitors
            .map(|m| screen_rect(m.position(), m.size(), m.scale_factor(), zoom))
            .collect()
    }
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

/// Who asked for a picture of the window `id` in this frame.
fn screenshots_asked(
    outputs: &egui::OrderedViewportIdMap<egui::ViewportOutput>,
    id: egui::ViewportId,
) -> Vec<egui::UserData> {
    let commands = outputs.get(&id).into_iter().flat_map(|v| &v.commands);
    commands
        .filter_map(|c| match c {
            egui::ViewportCommand::Screenshot(u) => Some(u.clone()),
            _ => None,
        })
        .collect()
}

/// Gives the picture of the window `id` to those who asked, with the main window's next input.
fn answer_screenshots(
    view: &mut WindowView,
    id: egui::ViewportId,
    asked: Vec<egui::UserData>,
    image: egui::ColorImage,
) {
    let image = Arc::new(image);
    for user_data in asked {
        view.screenshots.push(egui::Event::Screenshot {
            viewport_id: id,
            user_data,
            image: image.clone(),
        });
    }
    view.window.request_redraw();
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

/// The error of an extension's script as the log has it: with the line it was in.
#[cfg(any(target_os = "macos", windows))]
fn said_where(report: bae_script::ScriptReport) -> Option<String> {
    let Some(error) = report.error else {
        return report.error_at;
    };
    Some(match report.error_at {
        Some(at) => format!("{error} ({at})"),
        None => error,
    })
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

#[cfg(feature = "preview-tour")]
mod tour;

fn open_paths_invocation(app: &App, paths: &[std::path::PathBuf]) -> Option<Invocation> {
    // A project opens (an After Effects one too, as in AE); other files are
    // imported.
    if let Some(project) = paths.iter().find(|p| {
        (bae_platform::is_suite()
            && p.extension().and_then(|v| v.to_str()).is_some_and(|s| {
                matches!(
                    s.to_ascii_lowercase().as_str(),
                    "ai" | "psd"
                        | "psb"
                        | "blend"
                        | "glb"
                        | "gltf"
                        | "obj"
                        | "fbx"
                        | "drp"
                        | "edl"
                        | "aaf"
                )
            }))
            || bae_model::project::is_named_project_or_package(p)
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
        watch_main_thread();
        let _step = MAIN_STEP.enter("opening window", "");
        if let Some(view) = &mut self.view {
            view.video.resumed();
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
                    self.set_notice(tr("BAE found no graphics card it can use: the processor draws, which is much slower. If this computer has one, update its driver.").to_owned());
                }
                if let Some(text) = self.skin_notice.take() {
                    self.set_notice(text);
                }
                #[cfg(target_os = "linux")]
                if self.smoke.is_none() && !crate::i18n::chinese_fonts() {
                    self.set_notice(tr("Chinese fonts are missing. Install Noto Sans CJK (Ubuntu: fonts-noto-cjk) and restart BAE.").to_owned());
                }
                if self.menu.is_none() {
                    self.menu_lang = bae_ui::i18n::language_key();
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
            Err(error) => {
                if self.smoke.is_none() {
                    self.last_words = Some(format!("{}\n\n{error:#}", tr(NO_CARD)));
                }
                self.fail(event_loop, &error);
            }
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
        let _step = MAIN_STEP.enter("window event", "");
        if self.video_event(event_loop, id, &event) {
            return;
        }
        if matches!(event, WindowEvent::Focused(true)) {
            pointer_size::read();
            if let Some(market) = self.app.resource::<Arc<bae_ui_market::Service>>() {
                market.check_ae();
            }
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
        if matches!(
            event,
            WindowEvent::Focused(_)
                | WindowEvent::Occluded(_)
                | WindowEvent::Resized(_)
                | WindowEvent::Moved(_)
        ) {
            self.hidden = None;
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
        if let WindowEvent::MouseInput {
            state,
            button: winit::event::MouseButton::Left,
            ..
        } = &event
        {
            self.pressed_in = state.is_pressed().then_some(id);
        } else if matches!(event, WindowEvent::Focused(false)) && self.pressed_in == Some(id) {
            // Clear before carry_drag can synthesize a drop in a different window.
            egui::DragAndDrop::clear_payload(&view.egui_ctx);
            self.pressed_in = None;
        }
        #[cfg(any(windows, target_os = "macos"))]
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
        #[cfg(target_os = "macos")]
        {
            let console = bae_ui_motion::quick_apply_console_is_open(self.app.resources());
            look_for_control_space(&event, view, &self.workspace, console, &self.proxy);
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
                #[cfg(windows)]
                if self.close_floating_panel() {
                    return;
                }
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
                view.apply_interface_size(&self.prefs.display());
                view.window.request_redraw();
            }
            WindowEvent::Occluded(covered) if view.native || view.video.running() => {
                view.hidden = covered;
                view.window.request_redraw();
            }
            WindowEvent::ScaleFactorChanged { .. } | WindowEvent::Occluded(false) => {
                view.apply_interface_size(&self.prefs.display());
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
        let _step = MAIN_STEP.enter("user event", "");
        match event {
            UserEvent::Repaint { delay } => self.schedule_repaint(delay),
            #[cfg(any(windows, target_os = "macos"))]
            UserEvent::PanelMessage => {}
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
            UserEvent::Folders(crate::folders::Told::List(folders)) => {
                self.workspace.set_folders(&folders);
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
            UserEvent::SkinFile(loaded) => self.accept_skin_file(loaded),
            UserEvent::SkinCards(cards) => self.accept_skin_cards(cards),
            UserEvent::CacheVolume { dir, mut free } => {
                if self
                    .app
                    .resource::<AppDirs>()
                    .is_some_and(|d| self.prefs.current().preview_cache_dir(&d.cache) == dir)
                {
                    if let Some(cache) = self
                        .app
                        .resource::<Arc<bae_ui_motion::disk_frames::DiskFrames>>()
                    {
                        free = free.saturating_add(cache.stored_bytes());
                    }
                    self.prefs.update_capacity(None, Some(free));
                }
                self.workspace.cache_free_space(&dir, free);
                self.request_redraw();
            }
            #[cfg(target_os = "macos")]
            UserEvent::ControlSpace => {
                let params = serde_json::json!({"console": true});
                let inv = Invocation::with_params(bae_ui_motion::QUICK_APPLY, params);
                let main = self.view.as_ref().is_some_and(|v| v.window.has_focus());
                let front = main || self.floats.borrow().any_focused();
                if front && bae_ui_motion::quick_apply_console_is_open(self.app.resources()) {
                    bae_ui_motion::close_quick_apply_console(self.app.resources());
                    self.request_redraw();
                } else if front
                    && self
                        .workspace
                        .accepts_native_menu(self.app.resources(), &inv)
                {
                    self.pending.push(inv);
                    self.request_redraw();
                }
            }
            UserEvent::Menu(event, keys) => {
                menu::arrived();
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
                let view = self.view.as_ref();
                let typing = view.is_some_and(|v| v.egui_ctx.text_edit_focused());
                let asks = bae_ui_motion::quick_apply_asks_for_a_key(self.app.resources());
                if let Some(press) = menu::key_press_for_ui(chord, keys, typing, asks)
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
                    tracing::warn!(action = %inv.id, "menu command blocked by a modal dialog");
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
                if let Some(view) = self.view.as_mut()
                    && menu::field_takes(
                        &inv.id,
                        keys.is_some() && bae_ui::keymap::repeats_lines(&view.egui_ctx),
                    )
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
                self.pending.push(if keys.is_none() {
                    bae_ui_motion::menus::clicked(inv, self.view.as_ref().map(|v| &v.egui_ctx))
                } else {
                    inv
                });
            }
            UserEvent::AexDialog(result) => self.finish_aex_dialog(event_loop, *result),
            UserEvent::AexAnswer(result, step) => self.apply_aex_answer(*result, step),
            UserEvent::RetireAePanel(key) => {
                self.workspace.retire_ae_panel(&key);
                self.request_redraw();
            }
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
            UserEvent::Invitation(invite) => {
                if let Some(view) = &self.view {
                    view.window.set_minimized(false);
                    dialogs::to_front(&view.window);
                }
                self.workspace.project_opening();
                bae_ui_collab::present_invitation(self.app.resources(), invite);
                self.request_redraw();
            }
            UserEvent::OpenFiles(paths) => {
                if let Some(view) = &self.view {
                    view.window.set_minimized(false);
                    dialogs::to_front(&view.window);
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
        let _step = MAIN_STEP.enter("before waiting", "");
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
            let drawn = self.ui_passes != self.cep_synced;
            self.sync_cep();
            self.run_panel_messages(event_loop, drawn);
            self.run_cep_messages(event_loop);
            self.finish_for_plug_ins(event_loop);
            self.run_aex_idle(event_loop);
        }
        self.run_pending(event_loop);
        self.go_on_with_works();
        self.finish_read();
        self.poll_template();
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
        self.document.release_closed_view(|| {
            self.workspace
                .open_panels()
                .iter()
                .any(|p| p.kind() == "version_history")
        });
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
        #[cfg(feature = "preview-tour")]
        if tour::active() {
            if self.view.as_ref().is_some_and(|v| tour::due(&v.egui_ctx)) {
                self.redraw(event_loop);
            }
            event_loop.set_control_flow(ControlFlow::WaitUntil(
                Instant::now() + Duration::from_millis(4),
            ));
            return;
        }
        // Sleep until the earliest pending deadline (egui repaint, end of live
        // resize); with none pending, sleep until the next event.
        let now = Instant::now();
        let video = self.sync_video(event_loop, now);
        let mut deadline = self.look_at_displays(now).into_iter().chain(video).min();
        if let Some(at) = self
            .template
            .as_ref()
            .and_then(template::Template::deadline)
        {
            deadline = Some(deadline.map_or(at, |d| d.min(at)));
        }
        if self.workspace.updates.is_some() {
            let busy = self.busy();
            if self.workspace.busy != busy {
                self.workspace.busy = busy;
                if self.workspace.shows_updates() {
                    self.request_redraw();
                }
            }
            let front = (self.view.as_ref()).is_some_and(|v| v.window.has_focus());
            let look = self.workspace.updates.as_mut();
            let next = look.and_then(|updates| updates.tick(now, front));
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
        // Not every system says that a window is seen again.
        if self.owed {
            if self.is_hidden(now) {
                let at = now + seen::LOOK_AGAIN;
                deadline = Some(deadline.map_or(at, |d| d.min(at)));
            } else {
                self.sync_menus();
                self.request_redraw();
            }
        }
        event_loop.set_control_flow(deadline.map_or(ControlFlow::Wait, ControlFlow::WaitUntil));
    }

    fn exiting(&mut self, _event_loop: &ActiveEventLoop) {
        if let Some(instance) = &mut self.instance {
            instance.stop_serving();
        }
        #[cfg(any(target_os = "macos", windows))]
        bae_aex::effect::scripts::shutdown();
        self.save_window_state();
        self.take_windows_away();
        leaving::begins(self.what_is_left());
        // What is still to send to the shared folder or hub goes out first
        // (Quit closed the link and asked already; this is every other way
        // out). Links quitting waited for are not waited for again.
        leaving::writes("the project's edits");
        // Ordinary Quit already waits in confirm_quit. Also protect a save
        // when the OS ends the event loop by another route.
        if self.document.is_saving() {
            tracing::info!("quitting: waiting for the project save");
            while let Some(done) = self.document.wait_save() {
                if let Err(error) = done.result {
                    tracing::error!("project save on exit: {error:#}");
                }
            }
        }
        self.autosave.finish(&self.document);
        if self.document.has_closing_links() || self.document.is_putting_away() {
            tracing::info!("quitting: waiting for project edits to reach their files");
        }
        self.document.close_project_links();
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
        leaving::puts_away(self.document.take_put_away());
        crate::session::end();
        leaving::step("the agents' connections", CLEANUP);
        if let Some(service) = &self.agents {
            service.shutdown();
        }
        leaving::step("the connection to Illustrator", CLEANUP);
        self.illustrator = None;
        // Drop GPU objects while the window still exists.
        leaving::step("the graphics card", CLEANUP);
        self.view = None;
        // From the Dock: nothing after the event loop runs, so what is done there is done here.
        #[cfg(target_os = "macos")]
        if mac_quit::ends() {
            crate::recent::finish();
            leaving::wait_put_away();
            leaving::step(NEW_VERSION, leaving::STARTS_WITHIN);
            drop(leaving::rest());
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
fn follow_displays(view: &mut WindowView, floats: &floating::Floats) {
    let main = (view.surface.format(), view.surface.color_space());
    let mut extended = std::iter::once(main)
        .chain(floats.outputs())
        .filter(|(_, space)| extended_display(*space).is_some());
    let first = extended.next();
    let windows = usize::from(first.is_some()) + extended.count();
    let (format, space) = first
        .or_else(|| {
            view.video
                .formats()
                .find(|(_, space)| extended_display(*space).is_some())
        })
        .unwrap_or(main);
    view.renderer.set_output(&view.gpu, format, space);
    view.renderer.set_windows(windows);
    if bae_ui_motion::set_extended_display(extended_display(space)) {
        view.window.request_redraw();
    }
}

/// The viewers' frames for a window surface in `space`: float frames in the
/// display's extended range, 8-bit otherwise.
fn extended_display(space: wgpu::SurfaceColorSpace) -> Option<bae_ui::shell_part::ExtendedDisplay> {
    use bae_ui::shell_part::ExtendedDisplay;
    match space {
        wgpu::SurfaceColorSpace::ExtendedSrgbLinear => Some(ExtendedDisplay::LinearSrgb),
        wgpu::SurfaceColorSpace::ExtendedDisplayP3 => Some(ExtendedDisplay::DisplayP3),
        _ => None,
    }
}

fn tell_screen(app: &App, space: wgpu::SurfaceColorSpace) {
    let extended = extended_display(space);
    for part in bae_ui::shell_part::parts(app) {
        part.screen(extended);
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
