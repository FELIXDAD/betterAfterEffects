//! The project, its named versions and the command registry an agent works on.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use bae_model::{AuthorId, CommandRegistry, DynCommand, PrimPath, Project, Time};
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
    /// from and saved to `history.loro` in a `.bae` folder; in memory otherwise.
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

    pub fn with_registry(project: Project, registry: CommandRegistry) -> Self {
        let history = named_versions(&project);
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
    /// The project is shared read-only with them (bae-sync `Access::Read`):
    /// nothing they write would reach the others, so agents may query and
    /// render it but not change it or its versions.
    pub read_only: bool,
}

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
}

impl WorkspaceMut<'_> {
    /// The line being edited: the user's in the app, else the main line.
    pub fn line(&self) -> Line {
        self.user.as_ref().map_or(Line::Main, |u| u.line.clone())
    }

    /// [`Workspace::save_history`] for the borrowed parts.
    pub fn save_history(&self) -> Result<bool, SyncError> {
        save_history(self.project, self.history)
    }

    /// The user's project is shared read-only with them ([`UserSide::read_only`]).
    pub fn read_only(&self) -> bool {
        self.user.as_ref().is_some_and(|u| u.read_only)
    }

    /// An error when [`Self::read_only`]: no edit, undo or version is written.
    pub fn require_writable(&self) -> Result<(), crate::AgentError> {
        if self.read_only() {
            return Err(crate::AgentError::Denied(
                "the project is shared read-only with this user; it can be queried and rendered but not changed".into(),
            ));
        }
        Ok(())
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

/// The project's named versions (`history.loro` in its `.bae` folder); empty
/// for an unsaved project, a `.baez` file or an unreadable file.
pub fn named_versions(project: &Project) -> History {
    match history_dir(project) {
        Some(dir) => History::load(&dir).unwrap_or_else(|e| {
            tracing::warn!("named versions in {} unreadable: {e}", dir.display());
            History::new()
        }),
        None => History::new(),
    }
}

fn save_history(project: &Project, history: &History) -> Result<bool, SyncError> {
    match history_dir(project) {
        Some(dir) => history.save(dir).map(|()| true),
        None => Ok(false),
    }
}

/// The `.bae` folder named versions are stored in, if the project has one.
fn history_dir(project: &Project) -> Option<PathBuf> {
    project
        .location()
        .filter(|p| p.is_dir())
        .map(Path::to_path_buf)
}
