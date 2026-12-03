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
    let warn = (doc.location().is_some() || doc.origin().is_some()) && warn_fonts(app);
    let view = PreparedView::read(
        doc.stage(),
        doc.manifest_field(MANIFEST_KEY),
        warn,
        &|_, _, _| Ok(()),
    )
    .expect("infallible observer");
    apply_view(app, doc, view);
}

pub fn warn_fonts(app: &App) -> bool {
    app.resource::<bae_ui_motion::SharedDialogs>().is_some()
        && !app
            .resource::<std::sync::Arc<bae_prefs::PrefsStore>>()
            .is_some_and(|prefs| prefs.current().bool("type.do_not_warn_missing_fonts"))
}

pub struct PreparedView {
    comps: Vec<(query::CompInfo, Time)>,
    active: Option<PrimPath>,
    index: bae_ui_motion::OpenedProjectIndex,
    preview: Option<bae_ui_motion::OpeningPreview>,
}

impl PreparedView {
    pub fn read(
        stage: &Stage,
        saved: Option<&serde_json::Value>,
        warn: bool,
        progress: &bae_model::project::LoadObserver<'_>,
    ) -> std::io::Result<Self> {
        let index = bae_ui_motion::OpenedProjectIndex::read(stage, warn, progress)?;
        progress("Restoring composition tabs", "", None)?;
        let saved = saved
            .and_then(|v| serde_json::from_value::<ViewState>(v.clone()).ok())
            .unwrap_or_default();
        let mut comps = Vec::new();
        let count = saved.comps.len() as u64;
        for (n, c) in saved.comps.into_iter().enumerate() {
            let info = query::comp_info(stage, &c.path);
            progress(
                "Restoring composition tabs",
                info.as_ref().map_or("", |comp| &comp.name),
                Some((n as u64 + 1, count)),
            )?;
            if let Some(info) = info {
                comps.push((info, c.time));
            }
        }
        if comps.is_empty()
            && let Some(info) = index
                .first_comp
                .as_ref()
                .and_then(|p| query::comp_info(stage, p))
        {
            comps.push((info, Time::ZERO));
        }
        Ok(Self {
            comps,
            active: saved.active,
            index,
            preview: None,
        })
    }
    pub fn prepare_preview(
        &mut self,
        stage: &Stage,
        progress: &bae_model::project::LoadObserver<'_>,
    ) -> anyhow::Result<()> {
        if !self.comps.is_empty() {
            progress("Preparing first frame", "", None)?;
            self.preview =
                Some(bae_ui_motion::OpeningPreview::capture(stage).map_err(anyhow::Error::msg)?);
        }
        Ok(())
    }
}

fn apply_view(app: &mut App, doc: &Document, mut view: PreparedView) {
    if let Some(dialogs) = app.resource::<bae_ui_motion::SharedDialogs>() {
        dialogs.set_project_fonts(std::mem::take(&mut view.index.fonts));
    }
    let opening_preview = view.preview.is_some();
    if let Some(preview) = view.preview {
        app.insert_resource(preview);
    } else {
        app.remove_resource::<bae_ui_motion::OpeningPreview>();
    }
    app.insert_resource(view.index);
    #[cfg(windows)]
    prepare_project_effects(app, doc);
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
        for (info, time) in view.comps {
            s.open_comp(&info.path);
            s.set_time(&info, time);
        }
        if let Some(active) = view.active
            && s.open_comps.contains(&active)
        {
            s.open_comp(&active);
        }
        if opening_preview {
            s.await_opening_frame();
        }
    }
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
    if let Some(names) = app
        .resource::<bae_ui_motion::OpenedProjectIndex>()
        .and_then(|index| index.effects_for(stage))
    {
        bae_effects::prepare_project_with_effects(gpu.clone(), names, format);
    } else {
        bae_effects::prepare_project(gpu.clone(), stage, format);
    }
}

/// Run a file command with the view saved into the project and, when another
/// project is open afterwards, restored from it.
pub fn run_file_command(
    app: &mut App,
    doc: &mut Document,
    workspace: &mut crate::ui::Workspace,
    dialogs: &mut dyn FileDialogs,
    inv: &Invocation,
    mode: files::ReadMode,
) -> Option<FileOutcome> {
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
    let outcome = if let Some((_, _, Some(target))) = &script {
        if files::save_target(target) != *target {
            Some(FileOutcome::Failed)
        } else {
            // A script's save replaces an existing file without asking (AE's
            // `Project.save(file)`): nobody is there to answer an alert.
            Some(files::save_picked(doc, dialogs, target.clone(), true))
        }
    } else {
        files::run_with_reads(
            doc,
            dialogs,
            inv,
            prefs.as_deref().and_then(files::template_path),
            mode,
        )
    };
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
/// workspace come back, and the render queue empties (it belongs to the
/// project, AE #231).
pub fn project_opened(app: &mut App, doc: &Document, workspace: &mut crate::ui::Workspace) {
    restore(app, doc);
    finish_workspace(app, doc, workspace);
}

fn finish_workspace(app: &App, doc: &Document, workspace: &mut crate::ui::Workspace) {
    workspace.dismiss_home();
    workspace.restore_project_workspace(doc);
    if let Some(queue) = app.resource::<bae_ui_motion::SharedRenderQueue>() {
        queue.lock().clear();
    }
}

/// Install a fully prepared read after the outgoing project's discard decision.
pub fn install_project(
    app: &mut App,
    doc: &mut Document,
    workspace: &mut crate::ui::Workspace,
    opened: bae_package::OpenedProject,
    origin: Option<std::path::PathBuf>,
    view: PreparedView,
    fonts: bae_text::PreparedProjectFonts,
) -> bae_package::OpenedProject {
    fonts.install();
    let previous = doc.install(opened, origin);
    if let Some(location) = app.resource::<bae_ui::files::ProjectFile>() {
        location.set(doc.location().map(std::path::Path::to_owned));
    }
    apply_view(app, doc, view);
    finish_workspace(app, doc, workspace);
    previous
}

/// The unsaved-changes question before quitting (a Save there keeps the view).
pub fn confirm_quit(
    app: &App,
    doc: &mut Document,
    workspace: &crate::ui::Workspace,
    dialogs: &mut dyn FileDialogs,
) -> bool {
    workspace.remember_project_workspace(doc);
    remember(app, doc);
    files::confirm_discard(doc, dialogs)
}

fn remember(app: &App, doc: &mut Document) {
    if let Some(view) = capture(app) {
        doc.set_manifest_field(MANIFEST_KEY, serde_json::to_value(view).ok());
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
