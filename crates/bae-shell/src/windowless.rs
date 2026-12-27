//! Projects without a window: what `bae render`, `bae mcp`, `bae export-json` and
//! `bae pack` open, and what the scripts `bae mcp` runs open and save.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use bae_agent::{ScriptHost, Served, WorkspaceMut};
use bae_model::loro::VersionVector;
use bae_model::{Project, Stage, SublayerId};
use bae_script::ScriptWindows;
use bae_sync::History;
use bae_ui_motion::script_services::Desktop;
use serde_json::{Value, json};

use crate::agent_render::GpuFrames;
use crate::document::{AepSource, Document};
use crate::files;
use crate::i18n::tr;

/// A project as it was read.
pub struct Opened {
    pub project: Project,
    /// Its named versions, with those of others who have it open. `None`: there are
    /// none, or they do not read.
    pub history: Option<History>,
    /// The After Effects project it is, with AE's settings; it is saved into it again.
    pub ae: Option<AepSource>,
    /// What did not come over from After Effects.
    pub lacks: Option<String>,
}

impl Opened {
    /// A new project.
    pub fn new() -> Self {
        Opened {
            project: Project::new(),
            history: None,
            ae: None,
            lacks: None,
        }
    }
}

/// The project at `path`: BAE's (a shared one with everyone's edits since its last
/// save, sync spec 4.9), or After Effects' own.
pub fn open(path: &Path) -> anyhow::Result<Opened> {
    if files::opens_as_ae(path) {
        let effects = bae_effects::registries::ae_effect_lookup(&bae_app::Resources::default());
        let (opened, (source, report)) = Document::load_ae(path, &effects)?;
        let lacks = (!report.is_clean()).then(|| report.text(tr));
        return Ok(Opened {
            project: opened.project,
            history: None,
            ae: Some(source),
            lacks: lacks.map(|text| first_lines(&text, 40)),
        });
    }
    let mut project = crate::model_cli::open_with_fonts(path)?;
    // A history that does not read is left to who uses it, who says so and keeps it.
    let mut history = bae_agent::load_named_versions(&project).ok();
    crate::collab::read_shared(path, &mut project.stage, history.as_mut())?;
    // What two of them made at once and nobody put together yet would be missing.
    project.stage.join_left_twins();
    Ok(Opened {
        project,
        history,
        ae: None,
        lacks: None,
    })
}

/// [`open`] for a command given a project: an error in the user's words, and what
/// did not come over on stderr.
pub fn open_named(path: &Path) -> anyhow::Result<Opened> {
    let opened = open(path)
        .map_err(|error| anyhow::anyhow!(crate::file_error::describe_open(path, &error)))?;
    if let Some(lacks) = &opened.lacks {
        tracing::warn!("{}: {lacks}", path.display());
    }
    Ok(opened)
}

/// Whether the command's project is After Effects' own, whose effects may be of
/// installed plug-ins.
pub fn is_of_ae(arguments: &clap::ArgMatches) -> bool {
    let project = arguments.get_one::<PathBuf>("project");
    project.is_some_and(|path| files::opens_as_ae(path))
}

fn first_lines(text: &str, most: usize) -> String {
    let lines: Vec<&str> = text.lines().filter(|l| !l.is_empty()).collect();
    let mut out = lines[..lines.len().min(most)].join("\n");
    if lines.len() > most {
        let more = tr("and {n} more").replace("{n}", &(lines.len() - most).to_string());
        out.push('\n');
        out.push_str(&more);
    }
    out
}

/// The project `bae mcp` has open, for the scripts it runs: `app.open()`,
/// `app.newProject()`, `app.project.save()` and `app.project.close()`, which in the app
/// its window does.
pub struct Projects {
    desktop: Desktop,
    windows: ScriptWindows,
    frames: Arc<GpuFrames>,
    /// The project is saved where it is after every edit.
    autosave: bool,
    open: Mutex<Open>,
}

struct Open {
    /// The After Effects project it is in.
    ae: Option<AepSource>,
    /// As it was opened, or saved last.
    saved: Versions,
}

type Versions = Vec<(SublayerId, VersionVector)>;

/// How far each layer with something in it is.
fn versions(stage: &Stage) -> Versions {
    let layers = stage
        .layer_stack()
        .iter()
        .filter_map(|id| stage.sublayer(id));
    let layers = layers.filter(|l| !l.is_empty());
    layers.map(|l| (l.id().clone(), l.version())).collect()
}

const NOT_SAVED: &str = "the open project has changes that are not saved: save it first (app.project.save()), or give them up with app.project.close(CloseOptions.DO_NOT_SAVE_CHANGES)";

impl Projects {
    /// Serves scripts of `project`, which `bae mcp` starts with.
    pub fn new(
        desktop: Desktop,
        windows: ScriptWindows,
        frames: Arc<GpuFrames>,
        autosave: bool,
        project: &Project,
        ae: Option<AepSource>,
    ) -> Self {
        desktop.serve_projects();
        let projects = Projects {
            desktop,
            windows,
            frames,
            autosave,
            open: Mutex::new(Open {
                ae: None,
                saved: Versions::new(),
            }),
        };
        projects.is_open(project, ae);
        projects
    }

    /// `project` is the open one, as it is in its file.
    fn is_open(&self, project: &Project, ae: Option<AepSource>) {
        let location = project.location();
        bae_model::asset::project_is_at(location.map(bae_model::asset::Place::of));
        let (converted, file) = match &ae {
            Some(source) => (source.converted().is_some(), Some(source.path())),
            None => (false, location),
        };
        // One of an older After Effects has no file of its own yet.
        let file = file.filter(|_| !converted);
        self.desktop.project_file().set(file.map(Path::to_owned));
        let name = ae.as_ref().filter(|_| converted);
        let name = name.map(|s| PathBuf::from(format!("{}.aep", s.converted_name())));
        self.desktop.project_file().set_name(name);
        self.frames.set_project(project);
        self.open.lock().unwrap().ae = ae;
        self.is_saved(&project.stage);
        self.desktop.project_file().set_dirty(converted);
    }

    /// `stage`, the open project, is in its file as it is now.
    fn is_saved(&self, stage: &Stage) {
        self.open.lock().unwrap().saved = versions(stage);
        self.desktop.project_file().set_dirty(false);
    }

    /// Whether `stage`, the open project, has changes that are in no file.
    pub fn unsaved(&self, stage: &Stage) -> bool {
        self.open.lock().unwrap().saved != versions(stage)
    }

    /// Another project in the open one's place. What to tell of it.
    fn replace(&self, ws: &mut WorkspaceMut<'_>, args: &Value) -> Result<Option<String>, String> {
        let changes = args["changes"].as_str();
        if changes != Some("discard") && self.unsaved(&ws.project.stage) {
            if self.autosave && ws.project.location().is_some() {
                // This script's own changes, which the save after it would write.
                self.save_bae(ws, None)?;
            } else if changes == Some("save") {
                self.save(ws, None)?;
            } else {
                return Err(NOT_SAVED.into());
            }
        }
        let path = match args["how"].as_str() {
            Some("open") => {
                let path = args["path"].as_str().ok_or("name the project to open")?;
                Some(self.desktop.resolve(path))
            }
            _ => None,
        };
        let opened = match &path {
            Some(path) => open(path).map_err(|e| crate::file_error::describe_open(path, &e))?,
            None => Opened::new(),
        };
        *ws.project = opened.project;
        *ws.history = match opened.history {
            Some(history) => history,
            None => bae_agent::named_versions(ws.project),
        };
        // Somebody else may have it open ([`crate::mcp_cli`]).
        if path.is_some() && opened.ae.is_none() {
            ws.project.stage.set_names_apart(true);
        }
        self.is_open(ws.project, opened.ae);
        Ok(opened.lacks)
    }

    /// Saves the project, where it is or to the file a script named. What is not in
    /// the file, for the script (empty: nothing), or why it was not saved.
    fn save(&self, ws: &mut WorkspaceMut<'_>, to: Option<PathBuf>) -> Result<String, String> {
        let file = self.desktop.project_file();
        let here = file.get();
        let target = match to {
            Some(to) => files::place_for_script(to, here.as_deref())?,
            None => here.ok_or_else(|| {
                let open = self.open.lock().unwrap();
                files::no_file(open.ae.as_ref().and_then(AepSource::converted))
            })?,
        };
        if !files::is_ae_project(&target) {
            return self.save_bae(ws, Some(&target));
        }
        let mut open = self.open.lock().unwrap();
        let lacks = crate::document::save_ae(ws.project, &mut open.ae, &target)
            .map_err(|error| files::save_error(&target, &error))?;
        drop(open);
        self.is_saved(&ws.project.stage);
        file.set(Some(target));
        Ok(lacks.join("\n"))
    }

    /// Saves the project as BAE's own to `target`, or where it is.
    fn save_bae(&self, ws: &mut WorkspaceMut<'_>, target: Option<&Path>) -> Result<String, String> {
        let before = ws.project.location().map(Path::to_owned);
        let target = target.or(before.as_deref());
        let target = target.ok_or_else(|| files::no_file(None))?.to_owned();
        let left_out = bae_package::embed::save_as(ws.project, &target)
            .map_err(|error| crate::file_error::describe_save_error(&target, &error))?;
        let place = ws.project.location().map(Path::to_owned);
        if place != before {
            // The named versions go along.
            let named = ws.history.lines();
            if named.iter().any(|l| !ws.history.checkpoints(l).is_empty()) {
                ws.save_history().map_err(|e| e.to_string())?;
            }
            self.frames.set_project(ws.project);
        }
        self.desktop.project_file().set(place);
        self.open.lock().unwrap().ae = None;
        self.is_saved(&ws.project.stage);
        // (Only a project that carries its footage can lack some.)
        let carries = target.extension().is_some_and(|e| e == "baez");
        Ok(match carries && !left_out.is_empty() {
            true => files::left_out_text(&target, &left_out),
            false => String::new(),
        })
    }
}

impl ScriptHost for Projects {
    fn serve(&self, ws: &mut WorkspaceMut<'_>) -> Option<Served> {
        let waiting = self.windows.windows();
        let script = waiting.iter().find(|w| w.tree["type"] == "application")?;
        let args = &script.tree["args"];
        let (mut replaced, mut lacks) = (false, None);
        let done = match script.tree["op"].as_str() {
            Some("save") => {
                let to = self.desktop.save_target(args);
                to.and_then(|to| self.save(ws, to)).map(Value::String)
            }
            Some("replaceProject") => self.replace(ws, args).map(|told| {
                (replaced, lacks) = (true, told);
                json!(true)
            }),
            _ => Err("this needs the application window".into()),
        };
        let event = match done {
            Ok(value) => json!({"value": value}),
            Err(error) => json!({"error": error}),
        };
        Some(Served {
            go_on: json!({"window": script.id, "event": event, "name": &*script.script}),
            replaced,
            told: lacks,
        })
    }

    fn dismiss(&self) -> bool {
        let waiting = self.windows.windows();
        waiting.iter().for_each(|w| self.windows.dismiss(w.id));
        !waiting.is_empty()
    }

    fn saved(&self, ws: &WorkspaceMut<'_>) {
        self.is_saved(&ws.project.stage);
    }

    fn changed(&self, ws: &WorkspaceMut<'_>) {
        let open = self.open.lock().unwrap();
        let converted = open.ae.as_ref().and_then(AepSource::converted).is_some();
        drop(open);
        let unsaved = converted || self.unsaved(&ws.project.stage);
        self.desktop.project_file().set_dirty(unsaved);
    }
}
