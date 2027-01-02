//! The project, its named versions and the command registry an agent works on.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use bae_model::{AuthorId, CommandRegistry, DynCommand, PrimPath, Project, Time};
use bae_sync::history::HISTORY_FILE;
use bae_sync::{History, Line, Prefer, SyncError};
use parking_lot::Mutex;

/// An open project plus the commands agents may call.
///
/// The stdio server owns one; the desktop app (HTTP transport, later) shares its own
/// through [`SharedWorkspace`].
#[derive(Debug)]
pub struct Workspace {
    pub project: Project,
    pub registry: CommandRegistry,
    /// Named versions (`bae-sync`): metadata next to the stage, not in it. Loaded
    /// from and saved to `history.loro` in the project; in memory until it is
    /// saved.
    pub history: History,
}

/// A workspace shared between the MCP server and the rest of the app.
pub type SharedWorkspace = Arc<Mutex<Workspace>>;

impl Workspace {
    /// A workspace with the built-in model commands, this crate's commands
    /// (`proposal.*`), the packaging commands (`package.*`, `asset.relink`, …) and
    /// `version.revert`.
    pub fn new(project: Project) -> Self {
        Self::with_commands(project, std::iter::empty())
    }

    /// [`Workspace::new`] plus module commands, e.g. everything app modules
    /// published in `bae_app::Registry<dyn DynCommand>` (`bae-motion`'s `comp.create`,
    /// `layer.create` …). A command whose ID is already registered is skipped.
    pub fn with_commands(
        project: Project,
        extra: impl IntoIterator<Item = Arc<dyn DynCommand>>,
    ) -> Self {
        Self::with_registry(project, agent_registry(extra))
    }

    /// A `history.loro` that cannot be read is logged and left as it is: the
    /// workspace starts with no named versions, reads the file again before
    /// listing or saving them, and does not save over it while it cannot be
    /// read ([`WorkspaceMut::save_history`]).
    pub fn with_registry(project: Project, registry: CommandRegistry) -> Self {
        let history = load_named_versions(&project).unwrap_or_else(|e| {
            tracing::warn!(
                "{e}; it is left as it is and read again before versions are listed or saved"
            );
            History::new()
        });
        Workspace {
            project,
            registry,
            history,
        }
    }

    pub fn shared(self) -> SharedWorkspace {
        Arc::new(Mutex::new(self))
    }

    /// The workspace as tool calls see it (`bae mcp`: no user side).
    pub fn view(&mut self) -> WorkspaceMut<'_> {
        WorkspaceMut {
            project: &mut self.project,
            registry: &self.registry,
            history: &mut self.history,
            user: None,
        }
    }
}

/// What one tool call works on: the project, its commands and named versions,
/// borrowed from their owner (a [`Workspace`] for `bae mcp`, the open document
/// in the desktop app).
pub struct WorkspaceMut<'a> {
    pub project: &'a mut Project,
    pub registry: &'a CommandRegistry,
    pub history: &'a mut History,
    /// The desktop app's side: agents that act as the user write with its author.
    pub user: Option<UserSide<'a>>,
}

/// The person at the desktop app (see [`WorkspaceMut::user`]).
pub struct UserSide<'a> {
    /// Their author: undo steps written with it are on their undo stack.
    pub author: &'a AuthorId,
    /// Use the same edit target while keeping an undo history per connected agent.
    pub separate_undo: bool,
    /// Called with an undo label just before the step is written (the app's
    /// History panel labels its next entry with it).
    pub label_next: &'a dyn Fn(&str),
    /// What they have selected (`selection.get`).
    pub selection: &'a dyn Fn() -> Selection,
    /// The line of the project they edit (the history tools list its
    /// versions).
    pub line: Line,
    /// Queues branch work (`branch.*`): the app runs it once the call's
    /// workspace is released, since a switch replaces the stage being edited.
    pub branches: Option<&'a dyn Fn(BranchJob)>,
    /// The saves the call's scripts asked for (`project.save()`): the app does
    /// them once the call's workspace is released, and the reply waits.
    pub saves: Option<Box<dyn Fn() -> Option<SaveResults>>>,
    /// They may only read the project (a shared project they have
    /// read-only access to): nothing done in their app could reach the
    /// others, so agents there cannot change it either (edits, undo, redo,
    /// named versions; the app refuses branch work itself).
    pub read_only: bool,
}

/// How each save went ([`UserSide::saves`]): what the file lacks (empty:
/// nothing), or why it was not saved. Closed after the last one.
pub type SaveResults = std::sync::mpsc::Receiver<Result<String, String>>;

/// The project's branches as the desktop app keeps them, for agents
/// (`branch.*` tools). Errors are the text the agent gets.
pub trait Branches {
    /// Every line (the main line first) and the one being edited.
    fn branches(&self) -> serde_json::Value;
    /// A branch of the line being edited (of the line a version `from` is on,
    /// as it was then), edited from now on.
    fn create_branch(
        &mut self,
        name: &str,
        note: &str,
        from: Option<&str>,
    ) -> Result<serde_json::Value, String>;
    /// Edit another line (a branch ID, `""` the main line).
    fn switch_branch(&mut self, line: &str) -> Result<serde_json::Value, String>;
    /// Merge `source` into `target` (`None`: the line it branched from),
    /// switching to it: where both changed the same thing, `keep` decides.
    /// The user's Edit ▸ Undo takes it back.
    fn merge_branch(
        &mut self,
        source: &str,
        target: Option<&str>,
        keep: Prefer,
    ) -> Result<serde_json::Value, String>;
}

/// Branch work for [`Branches`] (see [`UserSide::branches`]).
pub type BranchJob = Box<dyn FnOnce(&mut dyn Branches) + Send>;

/// What the user has selected in the desktop app.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Selection {
    /// The comp shown in the Composition panel and the Timeline.
    pub comp: Option<PrimPath>,
    /// Its current time.
    pub time: Option<Time>,
    pub layers: Vec<PrimPath>,
    /// Properties selected in the Timeline (`prim`, attribute).
    pub properties: Vec<(PrimPath, String)>,
    /// Keyframes (`prim`, attribute, time in the prim's time base).
    pub keyframes: Vec<(PrimPath, String, Time)>,
    /// Effects selected in Effect Controls.
    pub effects: Vec<PrimPath>,
    /// Items selected in the Project panel.
    pub project_items: Vec<PrimPath>,
    /// What is selected in BAI.
    pub drawing: Option<DrawingSelection>,
    /// What is selected in BPR.
    pub sequence: Option<SequenceSelection>,
}

/// The selection in a drawing (`selection.get` lists what there is of it).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DrawingSelection {
    /// The drawing in front.
    pub path: Option<PrimPath>,
    /// Paths, groups, text … and whole layers.
    pub objects: Vec<PrimPath>,
    pub artboards: Vec<PrimPath>,
    /// Anchor points: the path, which of its outlines, which point of that.
    pub anchors: Vec<(PrimPath, u32, u32)>,
}

/// The selection in a sequence.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SequenceSelection {
    /// The sequence in front.
    pub path: Option<PrimPath>,
    pub clips: Vec<PrimPath>,
    /// Edit points: the clip, and whether it is its end (else its start).
    pub edits: Vec<(PrimPath, bool)>,
    pub transitions: Vec<PrimPath>,
    pub tracks: Vec<PrimPath>,
}

impl WorkspaceMut<'_> {
    /// The line being edited: the user's in the app, else the main line.
    pub fn line(&self) -> Line {
        self.user.as_ref().map_or(Line::Main, |u| u.line.clone())
    }

    /// The project cannot be changed here ([`UserSide::read_only`]): what
    /// an agent is told when it tries.
    pub fn read_only(&self) -> Result<(), crate::AgentError> {
        if self.user.as_ref().is_some_and(|u| u.read_only) {
            Err(crate::AgentError::Denied(
                "the user may only read this shared project, so it cannot be changed from their app"
                    .into(),
            ))
        } else {
            Ok(())
        }
    }

    /// Writes the named versions into the project (`history.loro` in its file
    /// or `.bae` folder): the versions already there are merged in first,
    /// so it always keeps them. `Ok(false)`: the project is not saved
    /// anywhere, they stay in memory. A `history.loro` that cannot be
    /// read is not written over ([`HistoryError::Unreadable`]); the versions
    /// in memory are written by the first save after it can be read again.
    pub fn save_history(&mut self) -> Result<bool, HistoryError> {
        let Some(dir) = history_dir(self.project) else {
            return Ok(false);
        };
        merge_saved(&dir, self.history)?;
        self.history.save(&dir)?;
        Ok(true)
    }

    /// Merges the named versions in the saved project into the ones in
    /// memory: versions saved there since (by someone else), or all of them
    /// when they could not be read when the project was opened. `Ok(false)`:
    /// the project is not saved anywhere.
    pub fn reload_history(&mut self) -> Result<bool, HistoryError> {
        reload_named_versions(self.project, self.history)
    }
}

/// Runs tool calls against the workspace on the thread that owns it. The
/// desktop app queues them for its UI thread; a [`SharedWorkspace`] runs them
/// at once under its lock.
pub trait Host: Send + Sync {
    /// Run `job` with exclusive access to the workspace (now or later, on any
    /// thread); `Err` when it cannot run at all (the app is closing, …).
    fn run(&self, job: Job) -> Result<(), HostError>;
}

/// A tool call's work, run by a [`Host`].
pub type Job = Box<dyn FnOnce(&mut WorkspaceMut<'_>) + Send>;

/// Why a [`Host`] could not run a job.
#[derive(Debug, Clone, thiserror::Error)]
#[error("{0}")]
pub struct HostError(pub String);

impl Host for Mutex<Workspace> {
    fn run(&self, job: Job) -> Result<(), HostError> {
        job(&mut self.lock().view());
        Ok(())
    }
}

/// The commands agents may call: the built-in model commands, this crate's
/// (`proposal.*`), the packaging commands (`package.*`, `asset.relink`, …),
/// `version.revert` and `extra` (a command whose ID is already registered is
/// skipped).
pub fn agent_registry(extra: impl IntoIterator<Item = Arc<dyn DynCommand>>) -> CommandRegistry {
    let mut registry = CommandRegistry::with_builtins();
    crate::register_commands(&mut registry);
    bae_package::register_commands(&mut registry);
    bae_sync::register_commands(&mut registry);
    for cmd in extra {
        let id = cmd.info().id.clone();
        if registry.register_dyn(cmd).is_err() {
            tracing::debug!("module command {id} is already registered");
        }
    }
    registry
}

/// Named versions that could not be read or written.
#[derive(Debug, thiserror::Error)]
pub enum HistoryError {
    /// `history.loro` is there but cannot be read (I/O error, no permission,
    /// not a Loro document). Saving the versions in memory over it would lose
    /// every version in it, so it is not written.
    #[error("the named versions in {path} cannot be read: {source}")]
    Unreadable {
        path: PathBuf,
        #[source]
        source: SyncError,
    },
    #[error(transparent)]
    Sync(#[from] SyncError),
}

/// The project's named versions (`history.loro` in its file or `.bae`
/// folder). Empty for an unsaved project or one without any; ones that are
/// there but cannot be read are [`HistoryError::Unreadable`].
pub fn load_named_versions(project: &Project) -> Result<History, HistoryError> {
    match history_dir(project) {
        Some(dir) => load_from(&dir),
        None => Ok(History::new()),
    }
}

/// [`load_named_versions`], empty (and logged) when the file cannot be read.
/// Whoever saves that empty history over the file loses every version in it:
/// prefer [`load_named_versions`] (the desktop app still calls this one).
pub fn named_versions(project: &Project) -> History {
    load_named_versions(project).unwrap_or_else(|e| {
        tracing::warn!("{e}");
        History::new()
    })
}

/// Merges the named versions in the saved project into `history`
/// (a CRDT merge: nothing in `history` is lost): the versions saved there
/// since it was read, or all of them when the file could not be read then.
/// `Ok(false)`: the project is not saved. [`WorkspaceMut::reload_history`]
/// for the agent, the desktop app before it saves versions it could not read.
pub fn reload_named_versions(
    project: &Project,
    history: &mut History,
) -> Result<bool, HistoryError> {
    let Some(dir) = history_dir(project) else {
        return Ok(false);
    };
    merge_saved(&dir, history)?;
    Ok(true)
}

fn load_from(dir: &Path) -> Result<History, HistoryError> {
    History::load(dir).map_err(|source| HistoryError::Unreadable {
        path: if dir.is_dir() {
            dir.join(HISTORY_FILE)
        } else {
            dir.to_owned()
        },
        source,
    })
}

/// Imports the versions saved in `dir` into `history` (a CRDT merge: nothing
/// in memory is lost, saving the same file twice changes nothing).
fn merge_saved(dir: &Path, history: &mut History) -> Result<(), HistoryError> {
    let saved = load_from(dir)?;
    history.import(&saved.export_snapshot()?)?;
    Ok(())
}

/// The project's file or `.bae` folder, which named versions are stored in.
fn history_dir(project: &Project) -> Option<PathBuf> {
    project
        .location()
        .filter(|p| p.exists())
        .map(Path::to_path_buf)
}
