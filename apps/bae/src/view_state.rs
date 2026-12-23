//! Which compositions were open when the project was saved, so opening it shows
//! them again (AE reopens the compositions whose Timeline panels were open, at
//! their current times).
//!
//! The motion workspace keeps this as session state (`bae_ui_motion::Session`:
//! open comps, active comp, current time per comp). On save it is written into
//! `project.json` under `"view"` (the manifest keeps fields it does not know, so
//! older builds preserve it); it is not project data, so it does not go through
//! a command and does not mark the project as changed. On open it is restored;
//! a project without a record (or whose recorded comps are gone) opens its first
//! composition.
//!
//! The shell and the acceptance harness both run file commands through
//! [`run_file_command`] / [`confirm_quit`], so they cannot drift apart.

use bae_app::App;
use bae_model::{PrimPath, Stage, Time};
use bae_motion::query;
use bae_ui::Invocation;
use bae_ui_motion::SharedSession;
use serde::{Deserialize, Serialize};

use crate::document::Document;
use crate::files::{self, FileDialogs, FileOutcome};

/// `project.json` key of the saved view.
pub const MANIFEST_KEY: &str = "view";

/// The saved view.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ViewState {
    /// Open compositions (Timeline tabs) in tab order, with their current times.
    #[serde(default)]
    pub comps: Vec<OpenComp>,
    /// The composition shown in the viewer and the Timeline.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active: Option<PrimPath>,
}

/// One open composition.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct OpenComp {
    pub path: PrimPath,
    /// Current time (comp time, flicks).
    #[serde(default)]
    pub time: Time,
}

/// The motion workspace's view now (`None` without a motion session).
pub fn capture(app: &App) -> Option<ViewState> {
    let session = app.resource::<SharedSession>()?;
    let s = session.lock();
    Some(ViewState {
        comps: s
            .open_comps
            .iter()
            .map(|c| OpenComp {
                path: c.clone(),
                time: s.time(c),
            })
            .collect(),
        active: s.active_comp.clone(),
    })
}

/// A fresh motion view for the open project: the saved view where its comps
/// still exist, otherwise the project's first composition (none for an empty
/// project). The session object stays (with its open audio device).
pub fn restore(app: &mut App, doc: &Document) {
    let stage = doc.stage();
    #[cfg(windows)]
    prepare_project_effects(app, doc);
    read_project_plugins_first(app, stage);
    if let Some(dialogs) = app.resource::<bae_ui_motion::SharedDialogs>() {
        let warn = (doc.location().is_some() || doc.origin().is_some())
            && !app
                .resource::<std::sync::Arc<bae_prefs::PrefsStore>>()
                .is_some_and(|prefs| prefs.current().bool("type.do_not_warn_missing_fonts"));
        dialogs.check_project_fonts(stage, warn);
        // (What an After Effects project misses is in its own report.)
        let own = |place: &std::path::Path| !crate::files::is_ae_project(place);
        dialogs.check_project_footage(doc.location().is_some_and(own));
    }
    let saved = doc
        .manifest_field(MANIFEST_KEY)
        .and_then(|v| serde_json::from_value::<ViewState>(v.clone()).ok());
    let session = match app.resource::<SharedSession>() {
        Some(session) => session.clone(),
        None => {
            let session = SharedSession::default();
            app.insert_resource(session.clone());
            session
        }
    };
    session.replace_project();
    {
        let mut s = session.lock();
        s.footage_project_dir = doc
            .origin()
            .and_then(std::path::Path::parent)
            .map(std::path::Path::to_owned);
        let mut opened = false;
        for comp in saved.iter().flat_map(|v| &v.comps) {
            if let Some(info) = query::comp_info(stage, &comp.path) {
                s.open_comp(&comp.path);
                s.set_time(&info, comp.time);
                opened = true;
            }
        }
        match saved.as_ref().and_then(|v| v.active.clone()) {
            Some(active) if opened && s.open_comps.contains(&active) => s.open_comp(&active),
            _ if opened => {}
            _ => {
                if let Some(first) = first_comp(stage) {
                    s.open_comp(&first);
                }
            }
        }
    }
}

/// The installed AE plug-ins that the project uses are read before the
/// others, also while the user plays.
fn read_project_plugins_first(app: &App, stage: &Stage) {
    let Some(pending) = app.resource::<bae_app::PendingRegistrations>() else {
        return;
    };
    let (pending, read) = (pending.clone(), stage.snapshot_reader());
    let spawned = std::thread::Builder::new()
        .name("bae-project-plugins".into())
        .spawn(move || match read() {
            Ok(stage) => pending.first(effects_used(&stage)),
            Err(error) => tracing::warn!("the project's plug-ins: {error}"),
        });
    if let Err(error) = spawned {
        tracing::warn!("the project's plug-ins: {error}");
    }
}

/// The match names of the project's effects, each once.
fn effects_used(stage: &Stage) -> Vec<String> {
    let mut names = Vec::new();
    for path in stage.traverse() {
        let Some(effect) = stage
            .prim(&path)
            .filter(|p| p.is_a(&bae_model::PrimType::EFFECT))
        else {
            continue;
        };
        let name = effect.value("match_name").and_then(|v| v.as_str());
        if let Some(name) = name.map(bae_model::effect::registered_name)
            && !names.iter().any(|n| n == name)
        {
            names.push(name.to_owned());
        }
    }
    names
}

#[cfg(windows)]
pub(crate) fn prepare_project_effects(app: &App, doc: &Document) {
    use bae_gpu::{GpuContext, wgpu};
    let Some(gpu) = app.resource::<std::sync::Arc<GpuContext>>() else {
        return;
    };
    let stage = doc.stage();
    let path = PrimPath::new(bae_motion::project_settings::PROJECT).unwrap();
    let high_precision = stage
        .prim(&path)
        .and_then(|prim| prim.value("bit_depth"))
        .and_then(|value| value.as_str())
        == Some("32");
    let features = wgpu::Features::FLOAT32_FILTERABLE | wgpu::Features::FLOAT32_BLENDABLE;
    let format = if high_precision && gpu.features().contains(features) {
        wgpu::TextureFormat::Rgba32Float
    } else {
        wgpu::TextureFormat::Rgba16Float
    };
    bae_effects::prepare_project(gpu.clone(), stage, format);
}

fn first_comp(stage: &Stage) -> Option<PrimPath> {
    query::comps(stage).into_iter().next()
}

/// Run a file command with the view saved into the project and, when another
/// project is open afterwards, restored from it. A script that asked for the
/// other project goes on.
pub fn run_file_command(
    app: &mut App,
    doc: &mut Document,
    workspace: &mut crate::ui::Workspace,
    dialogs: &mut dyn FileDialogs,
    inv: &Invocation,
) -> Option<FileOutcome> {
    let outcome = file_command(app, doc, workspace, dialogs, inv);
    let script = inv.params.get("script_window").and_then(|v| v.as_u64());
    if let Some(id) = script.filter(|_| inv.id != bae_ui::action::ids::SAVE)
        && let Some(requests) = app.resource::<bae_ui_motion::script_services::Requests>()
    {
        match &outcome {
            Some(FileOutcome::Read(_)) => requests.reading(id),
            // Run again once the save is done, or the question answered.
            Some(FileOutcome::Saving) => {}
            _ if dialogs.waits() => {}
            Some(FileOutcome::Replaced) => requests.finish(id, Ok(true.into())),
            Some(FileOutcome::Cancelled) => requests.finish(id, Ok(false.into())),
            _ => requests.finish(id, Err("could not replace the project".into())),
        }
    }
    outcome
}

fn file_command(
    app: &mut App,
    doc: &mut Document,
    workspace: &mut crate::ui::Workspace,
    dialogs: &mut dyn FileDialogs,
    inv: &Invocation,
) -> Option<FileOutcome> {
    // Another project empties the queue. Scripts are not asked, as with
    // unsaved changes.
    use bae_ui::action::ids;
    let replaces = [
        ids::NEW_PROJECT,
        ids::CLOSE_PROJECT,
        ids::OPEN_PROJECT,
        ids::REVERT,
    ];
    if replaces.contains(&inv.id.as_str())
        && inv.params.get("changes").is_none()
        && let Some(comp) = rendering(app)
        && !dialogs.confirm_stop_rendering(&comp)
    {
        return Some(FileOutcome::Cancelled);
    }
    remember(app, doc);
    workspace.remember_project_workspace(doc);
    let prefs = app
        .resource::<std::sync::Arc<bae_prefs::PrefsStore>>()
        .map(|store| store.current());
    let script = inv
        .params
        .get("script_window")
        .and_then(|v| v.as_u64())
        .filter(|_| inv.id == bae_ui::action::ids::SAVE)
        .and_then(|id| {
            let requests = app.resource::<bae_ui_motion::script_services::Requests>()?;
            Some((id, requests.clone(), requests.take_save(id)?))
        });
    let mut outcome = if let Some((_, _, Some(target))) = &script {
        if files::save_target(target) != *target {
            Some(FileOutcome::Failed)
        } else {
            // A script's save replaces an existing file without asking (AE's
            // `Project.save(file)`): nobody is there to answer an alert.
            Some(files::save_picked(doc, dialogs, target.clone(), true))
        }
    } else {
        files::run(
            doc,
            dialogs,
            inv,
            prefs.as_deref().and_then(files::template_path),
        )
    };
    if script.is_some() && outcome == Some(FileOutcome::Saving) {
        // The script goes on once the file is there.
        let saved = std::iter::from_fn(|| doc.wait_save()).last();
        outcome = Some(match saved {
            Some(done) => match done.result {
                Ok(()) => FileOutcome::Saved,
                Err(error) => {
                    dialogs.error(&files::save_error(&done.target, &error));
                    FileOutcome::Failed
                }
            },
            None => FileOutcome::Failed,
        });
    }
    if let Some((id, requests, _)) = script {
        requests.finish(
            id,
            match &outcome {
                Some(FileOutcome::Saved) => Ok(serde_json::Value::Null),
                Some(FileOutcome::Cancelled) => Err("save cancelled".into()),
                _ => Err("could not save the project".into()),
            },
        );
    }
    if let Some(location) = app.resource::<bae_ui::files::ProjectFile>() {
        location.set(doc.location().map(std::path::Path::to_owned));
    }
    if outcome == Some(FileOutcome::Replaced) {
        project_opened(app, doc, workspace);
    }
    outcome
}

/// Another project is open now: Home goes away, the project's view and
/// workspace come back, the render queue empties (it belongs to the
/// project, AE #231), and motion tracking ends.
pub fn project_opened(app: &mut App, doc: &Document, workspace: &mut crate::ui::Workspace) {
    workspace.dismiss_home();
    restore(app, doc);
    workspace.restore_project_workspace(doc);
    if let Some(queue) = app.resource::<bae_ui_motion::SharedRenderQueue>() {
        queue.lock().clear();
    }
    bae_ui_motion::end_tracking(app.resources());
}

/// The project to open could not be read, as `error` says. Whether a script
/// opened it, which goes on with the error.
pub fn script_opens_nothing(app: &App, error: &str) -> bool {
    app.resource::<bae_ui_motion::script_services::Requests>()
        .is_some_and(|requests| requests.read(Err(error.to_owned())))
}

/// Open Project, once the project was read ([`files::read_project`]; the
/// unsaved-changes question came before the read): it becomes the open
/// project. An After Effects one (`from_ae`) opens untitled.
pub fn open_read_project(
    app: &mut App,
    doc: &mut Document,
    workspace: &mut crate::ui::Workspace,
    path: &std::path::Path,
    opened: impl Into<crate::document::ReadProject>,
    from_ae: Option<crate::document::AepSource>,
) {
    remember(app, doc);
    workspace.remember_project_workspace(doc);
    if let Some(source) = from_ae {
        doc.replace_from_ae(opened, source);
    } else {
        doc.replace(opened);
    }
    if let Some(location) = app.resource::<bae_ui::files::ProjectFile>() {
        location.set(doc.location().map(std::path::Path::to_owned));
    }
    project_opened(app, doc, workspace);
    if let Some(requests) = app.resource::<bae_ui_motion::script_services::Requests>() {
        requests.read(Ok(()));
    }
    tracing::info!("opened {}", path.display());
}

/// The questions before quitting (a Save there keeps the view): unsaved
/// changes, or for a shared project the changes that may not have reached
/// it; then links still writing in the background; then a render, which stops
/// and closes its files.
pub fn confirm_quit(
    app: &App,
    doc: &mut Document,
    workspace: &crate::ui::Workspace,
    dialogs: &mut dyn FileDialogs,
) -> files::Discard {
    workspace.remember_project_workspace(doc);
    remember(app, doc);
    if doc.is_saving() {
        return files::Discard::Saving;
    }
    files::wait_for_links(doc);
    match files::discard(doc, dialogs) {
        files::Discard::Go
            if !files::confirm_links_done(doc, dialogs) || !stop_rendering(app, dialogs) =>
        {
            files::Discard::Stay
        }
        answer => answer,
    }
}

/// The name of the composition the render queue renders.
fn rendering(app: &App) -> Option<String> {
    app.resource::<bae_ui_motion::SharedRenderQueue>()?
        .lock()
        .rendering()
}

/// How long quitting waits for a stopped render: the frames under way and the
/// end of the movie, without which no player opens it.
const RENDER_STOPS: std::time::Duration = std::time::Duration::from_secs(30);

/// Asks before a render is stopped, then waits until its files are closed.
/// `false`: it goes on.
fn stop_rendering(app: &App, dialogs: &mut dyn FileDialogs) -> bool {
    let Some(comp) = rendering(app) else {
        return true;
    };
    if !dialogs.confirm_stop_rendering(&comp) {
        return false;
    }
    if let Some(queue) = app.resource::<bae_ui_motion::SharedRenderQueue>() {
        queue.lock().stop();
        let deadline = std::time::Instant::now() + RENDER_STOPS;
        while queue.lock().is_running() && std::time::Instant::now() < deadline {
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
    }
    true
}

fn remember(app: &App, doc: &mut Document) {
    if let Some(view) = capture(app) {
        doc.set_manifest_field(MANIFEST_KEY, Some(serde_json::to_value(view).unwrap()));
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::document::Outcome;

    fn app_and_doc() -> (App, Document) {
        let mut builder = bae_app::AppBuilder::new();
        builder.add_module(bae_ui_motion::MotionUiModule);
        let app = builder.build();
        let mut doc = Document::new(None);
        doc.add_module_commands(&app);
        (app, doc)
    }

    fn run(doc: &mut Document, id: &str, params: serde_json::Value) {
        assert!(matches!(
            doc.run(&Invocation::with_params(id, params)),
            Outcome::Changed
        ));
    }

    /// Opened while the plug-ins are still being read, and all others wait: the
    /// one the project uses is read.
    #[test]
    fn the_plugins_a_project_uses_are_read_first() {
        let (mut app, mut doc) = app_and_doc();
        run(
            &mut doc,
            "prim.create",
            json!({"path": "/fuse", "prim_type": "Effect"}),
        );
        run(
            &mut doc,
            "attr.set",
            json!({"path": "/fuse", "attr": "match_name",
                "value": {"type": "string", "value": "Vendor Fuse"}}),
        );
        let (pending, scanner) = bae_app::PendingRegistrations::start();
        app.insert_resource(pending);
        restore(&mut app, &doc);
        let (read, reads) = std::sync::mpsc::channel();
        let quit = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let (told, wait) = (std::sync::atomic::Ordering::Relaxed, quit.clone());
        let scan = std::thread::spawn(move || {
            let entries = ["Vendor Glow", "Vendor Fuse"].map(|name| {
                let read = read.clone();
                (vec![name.to_owned()], move |wanted| {
                    read.send((name, wanted)).unwrap();
                })
            });
            scanner.run_paced(entries, 1, move |_| !wait.load(told));
        });
        let next = || reads.recv_timeout(std::time::Duration::from_secs(5));
        assert_eq!(next(), Ok(("Vendor Fuse", true)));
        quit.store(true, told);
        assert_eq!(next(), Ok(("Vendor Glow", false)));
        scan.join().unwrap();
    }

    fn active(app: &App) -> Option<String> {
        let s = app.resource::<SharedSession>().unwrap().lock();
        s.active_comp.as_ref().map(ToString::to_string)
    }

    #[test]
    fn saved_comps_and_times_come_back() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("View.bae");
        let (app, mut doc) = app_and_doc();
        for name in ["A", "B", "C"] {
            run(&mut doc, "comp.create", json!({"name": name, "fps": 30}));
        }
        let (a, b): (PrimPath, PrimPath) =
            ("/comps/A".parse().unwrap(), "/comps/B".parse().unwrap());
        {
            let session = app.resource::<SharedSession>().unwrap().clone();
            let mut s = session.lock();
            let info = query::comp_info(doc.stage(), &b).unwrap();
            s.open_comp(&b);
            s.set_time(&info, Time(Time::FLICKS_PER_SECOND));
            s.open_comp(&a);
        }
        remember(&app, &mut doc);
        doc.save_as(&path).unwrap();
        assert!(!doc.is_dirty(), "the view is not project data");

        let (mut app2, mut doc2) = app_and_doc();
        doc2.open(&path).unwrap();
        restore(&mut app2, &doc2);
        let s = app2.resource::<SharedSession>().unwrap().lock();
        assert_eq!(s.open_comps, [b.clone(), a.clone()]);
        assert_eq!(s.active_comp.as_ref(), Some(&a));
        assert_eq!(s.time(&b), Time(Time::FLICKS_PER_SECOND));
    }

    /// Opening a project keeps the session that the script host and the audio
    /// warm-up hold (and with it the audio device opened at startup).
    #[test]
    fn opening_a_project_keeps_the_session_and_its_audio_device() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("Audio.bae");
        let (_, mut doc) = app_and_doc();
        run(&mut doc, "comp.create", json!({"name": "Main", "fps": 30}));
        doc.save_as(&path).unwrap();

        let (mut app, mut doc) = app_and_doc();
        let held = app.resource::<SharedSession>().unwrap().clone();
        held.lock().preview.profiles[0].repeat = false;
        doc.open(&path).unwrap();
        restore(&mut app, &doc);
        let s = held.lock();
        assert_eq!(
            s.active_comp.as_ref().map(ToString::to_string).as_deref(),
            Some("/comps/Main")
        );
        assert!(!s.preview.profiles[0].repeat, "loop is the user's setting");
        drop(s);
        assert_eq!(active(&app).as_deref(), Some("/comps/Main"));
    }

    /// Issue #131: `.bae` → `bae pack` → `.baez` → open: the same comps, tab
    /// order, active comp and current times.
    #[test]
    fn packing_keeps_the_open_comps() {
        let dir = tempfile::tempdir().unwrap();
        let bae = dir.path().join("打包 视图.bae");
        let baez = dir.path().join("打包 视图.baez");
        let (app, mut doc) = app_and_doc();
        for name in ["A", "B", "C"] {
            run(&mut doc, "comp.create", json!({"name": name, "fps": 30}));
        }
        let comp = |n: &str| -> PrimPath { format!("/comps/{n}").parse().unwrap() };
        let sec = Time::FLICKS_PER_SECOND;
        {
            let session = app.resource::<SharedSession>().unwrap().clone();
            let mut s = session.lock();
            for (name, t) in [("B", sec), ("C", 2 * sec), ("A", 0)] {
                let info = query::comp_info(doc.stage(), &comp(name)).unwrap();
                s.open_comp(&comp(name));
                s.set_time(&info, Time(t));
            }
            s.open_comp(&comp("C"));
        }
        remember(&app, &mut doc);
        doc.save_as(&bae).unwrap();
        crate::pack_cli::pack(
            &bae,
            &baez,
            &bae_package::PackOptions::default(),
            bae_package::WriteOptions::default(),
        )
        .unwrap();

        let (mut app2, mut doc2) = app_and_doc();
        doc2.open(&baez).unwrap();
        restore(&mut app2, &doc2);
        let s = app2.resource::<SharedSession>().unwrap().lock();
        assert_eq!(s.open_comps, [comp("B"), comp("C"), comp("A")], "tab order");
        assert_eq!(s.active_comp.as_ref(), Some(&comp("C")));
        assert_eq!(s.time(&comp("B")), Time(sec));
        assert_eq!(s.time(&comp("C")), Time(2 * sec));
        assert_eq!(s.time(&comp("A")), Time(0));
    }

    #[test]
    fn no_record_or_missing_comps_open_the_first_comp() {
        let dir = tempfile::tempdir().unwrap();
        let (mut app, mut doc) = app_and_doc();
        // Empty project: nothing to open.
        restore(&mut app, &doc);
        assert_eq!(active(&app), None);
        run(&mut doc, "comp.create", json!({"name": "First", "fps": 30}));
        run(
            &mut doc,
            "comp.create",
            json!({"name": "Second", "fps": 30}),
        );
        // Saved without a view (e.g. by an agent or an older build).
        let path = dir.path().join("Plain.bae");
        doc.save_as(&path).unwrap();
        let (mut app2, mut doc2) = app_and_doc();
        doc2.open(&path).unwrap();
        restore(&mut app2, &doc2);
        assert_eq!(active(&app2).as_deref(), Some("/comps/First"));
        // A view naming a comp that no longer exists.
        doc.set_manifest_field(
            MANIFEST_KEY,
            Some(json!({"comps": [{"path": "/comps/Gone", "time": 0}], "active": "/comps/Gone"})),
        );
        doc.save().unwrap();
        doc2.open(&path).unwrap();
        restore(&mut app2, &doc2);
        assert_eq!(active(&app2).as_deref(), Some("/comps/First"));
        // A malformed view is ignored the same way.
        doc.set_manifest_field(MANIFEST_KEY, Some(json!("not a view")));
        doc.save().unwrap();
        doc2.open(&path).unwrap();
        restore(&mut app2, &doc2);
        assert_eq!(active(&app2).as_deref(), Some("/comps/First"));
    }
}
