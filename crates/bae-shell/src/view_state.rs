//! What was open when the project was saved, so opening it shows it again.
//!
//! Each craft keeps this as its own view state ([`bae_ui::Craft::save_view`]: motion the
//! open comps, the active one and the current time of each). On save it is written into
//! `project.json` under `"view"` (the manifest keeps fields it does not know, so
//! older builds and programs without the craft preserve it); it is not project data, so
//! it does not go through a command and does not mark the project as changed. On open
//! each craft gets it back ([`bae_ui::Craft::project_opened`]).
//!
//! The shell and the acceptance harness both run file commands through
//! [`run_file_command`] / [`confirm_quit`], so they cannot drift apart.

use bae_app::App;
use bae_effects::registries::EffectRegistries;
#[cfg(windows)]
use bae_model::PrimPath;
use bae_model::PrimType;
use bae_model::Stage;
use bae_ui::{Craft, Invocation};
use serde_json::{Map, Value};

use crate::document::Document;
use crate::files::{self, FileDialogs, FileOutcome};

/// `project.json` key of the saved view.
pub const MANIFEST_KEY: &str = "view";

fn crafts(app: &App) -> Vec<std::sync::Arc<dyn Craft>> {
    app.get_registry::<dyn Craft>()
        .map(|r| r.snapshot().iter().map(|e| e.item().clone()).collect())
        .unwrap_or_default()
}

/// The project's saved view, or an empty one.
fn saved_view(doc: &Document) -> Map<String, Value> {
    doc.manifest_field(MANIFEST_KEY)
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default()
}

/// A fresh view of the open project, in every craft: the saved one where what it names
/// still exists.
pub fn restore(app: &App, doc: &Document) {
    let stage = doc.stage();
    #[cfg(windows)]
    prepare_project_effects(app, doc);
    read_project_plugins_first(app, stage);
    let view = saved_view(doc);
    let project = bae_ui::Opened {
        resources: app.resources(),
        stage,
        place: doc.location(),
        view: &view,
        from: doc.origin(),
    };
    for craft in crafts(app) {
        craft.project_opened(&project);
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

/// Run a file command with the view saved into the project and, when another
/// project is open afterwards, restored from it. A script that asked for the
/// other project goes on.
pub fn run_file_command(
    app: &App,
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
    app: &App,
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
    let outcome = match script_save(app, inv) {
        Some(save) => {
            let (outcome, text) =
                files::save_for_script(doc, dialogs, save.path.as_deref(), save.user_waits());
            let result = match outcome {
                FileOutcome::Saved => Ok(text),
                _ => Err(text),
            };
            // Nobody waits for it: the user hears why it was not saved.
            if let Some(Err(error)) = save.tell(result)
                && outcome == FileOutcome::Failed
            {
                dialogs.error(&error);
            }
            Some(outcome)
        }
        None => files::run(
            doc,
            dialogs,
            inv,
            prefs.as_deref().and_then(files::template_path),
        ),
    };
    if let Some(location) = app.resource::<bae_ui::files::ProjectFile>() {
        location.set(doc.location().map(std::path::Path::to_owned));
    }
    if outcome == Some(FileOutcome::Replaced) {
        project_opened(app, doc, workspace);
    }
    outcome
}

/// The save a script asked for with `inv`.
fn script_save(app: &App, inv: &Invocation) -> Option<bae_ui_motion::script_services::ScriptSave> {
    use bae_ui_motion::script_services::{Desktop, Requests};
    if inv.id != bae_ui::action::ids::SAVE {
        return None;
    }
    if let Some(id) = inv.params.get("script_window").and_then(|v| v.as_u64()) {
        return app.resource::<Requests>()?.take_save(id);
    }
    inv.params.get("after_script")?;
    app.resource::<Desktop>()?.take_save()
}

/// Another project is open now: Home goes away, the project's view and
/// workspace come back, and the render queue empties (it belongs to the
/// project, AE #231).
pub fn project_opened(app: &App, doc: &Document, workspace: &mut crate::ui::Workspace) {
    workspace.dismiss_home();
    restore(app, doc);
    workspace.restore_project_workspace(doc);
    if let Some(queue) = app.resource::<bae_ui_motion::SharedRenderQueue>() {
        queue.lock().clear();
    }
}

/// The project to open could not be read, as `error` says. Whether a script
/// opened it, which goes on with the error.
pub fn script_opens_nothing(app: &App, error: &str) -> bool {
    app.resource::<bae_ui_motion::script_services::Requests>()
        .is_some_and(|requests| requests.read(Err(error.to_owned())))
}

/// Open Project, once the project was read ([`files::read_project`]; the
/// unsaved-changes question came before the read): it becomes the open
/// project. An After Effects one (`from_ae`) opens untitled, and so does a Premiere one.
pub fn open_read_project(
    app: &App,
    doc: &mut Document,
    workspace: &mut crate::ui::Workspace,
    path: &std::path::Path,
    opened: impl Into<crate::document::ReadProject>,
    from_ae: Option<crate::document::AepSource>,
) {
    remember(app, doc);
    workspace.remember_project_workspace(doc);
    doc.replace_read(opened, from_ae);
    if let Some(location) = app.resource::<bae_ui::files::ProjectFile>() {
        location.set(doc.location().map(std::path::Path::to_owned));
    }
    project_opened(app, doc, workspace);
    if let Some(requests) = app.resource::<bae_ui_motion::script_services::Requests>() {
        requests.read(Ok(()));
    }
    if bae_host::files::leaves_alone(path) {
        workspace.alert(crate::ui::PendingAlert::new(copied(path)));
    }
    if !bae_platform::product().ae_plug_ins {
        let effects = app.resource::<EffectRegistries>();
        let knows = |name: &str| effects.is_some_and(|e| e.def(name).is_some());
        let names = of_ae_plug_ins(doc.stage(), &knows);
        if !names.is_empty() {
            workspace.alert(crate::ui::PendingAlert::new(not_loaded(path, &names)));
        }
    }
    tracing::info!("opened {}", path.display());
}

/// What a package to try says when it opened another program's project.
fn copied(path: &std::path::Path) -> bae_ui::dialog::Alert {
    let file = path.file_name().unwrap_or(path.as_os_str());
    let text = crate::i18n::tr("{name} is here to be tried and leaves BAE projects as they are. A copy of “{file}” is open; Save asks for a place of its own.")
        .replace("{name}", bae_platform::product().name)
        .replace("{file}", &file.to_string_lossy());
    bae_ui::dialog::Alert::ok(bae_ui::dialog::AlertKind::Info, text)
}

/// The effects in a project that AE's plug-ins make, each once by its match name. `knows`: those
/// the program has itself.
fn of_ae_plug_ins(stage: &Stage, knows: &dyn Fn(&str) -> bool) -> Vec<String> {
    let mut names = std::collections::BTreeSet::new();
    for path in stage.traverse() {
        let Some(prim) = stage.prim(&path).filter(|p| p.is_a(&PrimType::EFFECT)) else {
            continue;
        };
        let name = prim.value("match_name").and_then(|v| v.as_str());
        // (With a slash it is of a plug-in for BAE, and these are loaded.)
        let of_ae = |name: &&str| {
            !name.contains('/') && !knows(name) && bae_model::effect::left_out(name).is_none()
        };
        names.extend(name.filter(of_ae).map(str::to_owned));
    }
    names.into_iter().collect()
}

/// How many of them are named.
const NAMED: usize = 5;

/// What a program that does not load AE's plug-ins says of a project that has effects of theirs.
fn not_loaded(path: &std::path::Path, names: &[String]) -> bae_ui::dialog::Alert {
    let file = path.file_name().unwrap_or(path.as_os_str());
    let mut named = names[..names.len().min(NAMED)].join(", ");
    if names.len() > NAMED {
        named.push_str(", …");
    }
    let has = crate::i18n::tr(
        "“{file}” has effects of After Effects plug-ins: {names}. Their settings stay as they are.",
    )
    .replace("{file}", &file.to_string_lossy())
    .replace("{names}", &named);
    let text = format!("{has}\n\n{}", crate::i18n::tr(bae_platform::NO_AE_PLUG_INS));
    bae_ui::dialog::Alert::ok(bae_ui::dialog::AlertKind::Info, text)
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
    let crafts = crafts(app);
    if crafts.is_empty() {
        return;
    }
    let mut view = saved_view(doc);
    for craft in crafts {
        craft.save_view(&mut view);
    }
    doc.set_manifest_field(MANIFEST_KEY, Some(Value::Object(view)));
}

#[cfg(test)]
mod tests {
    use bae_model::{PrimPath, Time};
    use bae_motion::query;
    use bae_ui_motion::SharedSession;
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
        restore(&app, &doc);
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

    /// Where AE's plug-ins are not loaded: their effects are named, not those the program has
    /// itself or a plug-in for BAE makes, and nobody is told to install anything.
    #[test]
    fn effects_of_ae_plug_ins_are_named() {
        let (_, mut doc) = app_and_doc();
        for (path, name) in [
            ("/a", "Vendor Glow"),
            ("/b", "Vendor Glow"),
            ("/c", "ADBE Gaussian Blur 2"),
            ("/d", "com.example.pack/spark"),
            ("/e", "Another"),
        ] {
            let new = json!({"path": path, "prim_type": "Effect"});
            run(&mut doc, "prim.create", new);
            let value = json!({"type": "string", "value": name});
            let set = json!({"path": path, "attr": "match_name", "value": value});
            run(&mut doc, "attr.set", set);
        }
        let names = of_ae_plug_ins(doc.stage(), &|name| name == "ADBE Gaussian Blur 2");
        assert_eq!(names, ["Another", "Vendor Glow"]);
        let said = not_loaded(std::path::Path::new("/x/Film.bae"), &names).message;
        for part in [
            "Film.bae",
            "Another, Vendor Glow",
            bae_platform::NO_AE_PLUG_INS,
        ] {
            assert!(said.contains(part), "{said}");
        }
        assert!(!said.to_lowercase().contains("install") && !said.contains("missing"));
        let loads = |p: &bae_platform::Product| p.ae_plug_ins;
        let all = [
            &bae_platform::BAE,
            &bae_platform::BAI,
            &bae_platform::BPR,
            &bae_platform::BPS,
        ];
        assert_eq!(all.map(loads), [true, false, true, false]);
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

        let (app2, mut doc2) = app_and_doc();
        doc2.open(&path).unwrap();
        restore(&app2, &doc2);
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

        let (app, mut doc) = app_and_doc();
        let held = app.resource::<SharedSession>().unwrap().clone();
        held.lock().preview.profiles[0].repeat = false;
        doc.open(&path).unwrap();
        restore(&app, &doc);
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

        let (app2, mut doc2) = app_and_doc();
        doc2.open(&baez).unwrap();
        restore(&app2, &doc2);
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
        let (app, mut doc) = app_and_doc();
        // Empty project: nothing to open.
        restore(&app, &doc);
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
        let (app2, mut doc2) = app_and_doc();
        doc2.open(&path).unwrap();
        restore(&app2, &doc2);
        assert_eq!(active(&app2).as_deref(), Some("/comps/First"));
        // A view naming a comp that no longer exists.
        doc.set_manifest_field(
            MANIFEST_KEY,
            Some(json!({"comps": [{"path": "/comps/Gone", "time": 0}], "active": "/comps/Gone"})),
        );
        doc.save().unwrap();
        doc2.open(&path).unwrap();
        restore(&app2, &doc2);
        assert_eq!(active(&app2).as_deref(), Some("/comps/First"));
        // A malformed view is ignored the same way.
        doc.set_manifest_field(MANIFEST_KEY, Some(json!("not a view")));
        doc.save().unwrap();
        doc2.open(&path).unwrap();
        restore(&app2, &doc2);
        assert_eq!(active(&app2).as_deref(), Some("/comps/First"));
    }
}
