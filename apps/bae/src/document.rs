//! The open project and the command path into it.
//!
//! Everything that changes project data arrives here as a command id: undo/redo
//! go to `Stage::undo/redo` for the local author, every other id is run through
//! the `bae-model` command registry as one undo step (ARCHITECTURE §2 rule 1).
//!
//! The document also owns the project's place on disk: new, open (`.bae` folder or
//! `.baez` file, read through `bae-package` so embedded assets are found in place),
//! save and save as. Saving only serializes the stage; it never changes project
//! data. "Unsaved changes" is not a flag kept next to the model: it compares the
//! version of every sublayer (Loro's version vector, advanced by every committed
//! change, undo, redo and remote import) and the layer stack with the ones recorded
//! when the project was last opened or saved.
//!
//! The project's history of versions (named versions and automatic snapshots,
//! `history.loro` in a `.bae` folder) is loaded and saved with it; while a
//! version is shown read-only, [`Document::stage`] is that version and no
//! command runs.
//!
//! A project in a `.bae` folder can be shared (File ▸ Collaborate): the
//! document then keeps a `bae_sync::Connection` to the folder, and while it
//! is shared the folder is where the project is saved, so "unsaved changes"
//! are only the local edits not yet in the folder.

mod aep;
pub use aep::{AeRead, AepSource};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Instant, SystemTime};

use anyhow::Context as _;
use bae_model::loro::VersionVector;
use bae_model::{AuthorId, BaezAsset, CommandError, CommandRegistry, Project, Stage, SublayerId};
use bae_package::{AssetLocator, OpenedProject};
use bae_sync::{
    Access, ClientId, Closing, ConcurrentEdit, ConflictConfig, ConflictTracker, Connection,
    ConnectionConfig, ConnectionOutcome, DetachedMerge, DocKey, Target,
};
use bae_sync::{BranchId, CheckpointId, Line, Lines, ProjectDocs, RevertScope, VersionView};
use bae_ui::Invocation;
use bae_ui::action::ids;
use bae_ui::history::HistoryLog;
use bae_ui_collab::SharedVersions;

use crate::i18n::tr;
use bae_model::UNDO_GROUP;

/// File name inside a `.bae` folder that identifies it (open dialogs that cannot
/// pick folders let the user choose this file instead).
const MANIFEST: &str = "project.json";
/// Extension of the single-file package.
const BAEZ: &str = bae_model::project::BAEZ_EXTENSION;

/// The open project (an untitled one until a file is opened or saved).
pub struct Document {
    project: Project,
    /// Where the project's asset files are: its base directory and, for a `.baez`,
    /// the embedded files (`bae-package`).
    assets: AssetLocator,
    commands: CommandRegistry,
    module_commands: Option<Arc<bae_app::Registry<dyn bae_model::DynCommand>>>,
    author: AuthorId,
    /// Each line's sublayer versions when the project was last opened or
    /// saved.
    saved: Vec<(Line, SavePoint)>,
    /// The lines of the project not being edited (`project.stage` is the
    /// one that is: [`Versions::line`](bae_ui_collab::Versions)).
    lines: Lines,
    /// What [`Document::watch_history`] subscribed to the stage being edited.
    watching: Vec<bae_model::SubscriptionId>,
    history: Option<Arc<HistoryLog>>,
    /// Names of command variants ("New Solid" for `layer.create` with a solid), which
    /// label undo steps and History entries (#140).
    variants: Option<Arc<bae_app::Registry<bae_ui::CommandVariant>>>,
    /// Preferences > General > Levels of Undo, applied to every project opened.
    undo_limit: usize,
    /// What agents connected over MCP may call (`agent_host`), built when first
    /// needed for this generation of the module commands.
    agent_commands: Option<(u64, Arc<CommandRegistry>)>,
    /// The project's named versions and automatic snapshots (an app
    /// resource too: the Version History panel reads it).
    versions: SharedVersions,
    /// The version shown read-only in place of the project.
    viewing: Option<Viewing>,
    /// The source and baseline used for the next AE project save.
    aep: Option<AepSource>,
    /// The connection to the project's shared folder.
    sharing: Option<Sharing>,
    /// The property the local user changed last, and when (what a shared
    /// project tells the others they are editing).
    edited: Arc<std::sync::Mutex<Option<(bae_model::PrimPath, String, std::time::Instant)>>>,
    /// While shared: the local events since the last pump (the conflict
    /// tracker reads them in the same frame).
    local_events: Arc<std::sync::Mutex<Option<Vec<bae_model::StageEvent>>>>,
    /// Links closing in the background (Stop Sharing, Work Offline, another
    /// project, sharing again, a save that left the shared folder): what
    /// they still had to send goes out on their own threads. The shell
    /// reports the ones that fail ([`Document::reap_closings`]) and waits
    /// for them before quitting ([`Document::wait_closings`]).
    closings: Vec<Leaving>,
    /// The close of the open project's link failed after the project was
    /// last saved: some edits may be only here, so the project has unsaved
    /// changes until it is saved again (spec 7.7).
    closed_unsynced: bool,
    /// Saves that moved the project out of the folder it was shared through
    /// ([`Document::take_left`]): the shell tells the user.
    left: Vec<LeftFolder>,
}

/// A link closing in the background ([`Document::keep_closing`]).
struct Leaving {
    /// The project it belonged to, for the message if it fails.
    name: String,
    closing: Closing,
    /// It is the open project's link and nothing saved the project since:
    /// a failure leaves the project with unsaved changes.
    open: bool,
    /// [`Document::wait_closings`] already gave it its time: quitting does
    /// not wait for it again (the user was told it was still writing).
    waited: bool,
}

/// Before a save marks it saved: what working offline kept from the shared
/// folder.
#[derive(Clone, Copy, Default)]
struct OfflineUnsent {
    edits: bool,
    versions: bool,
}

/// A save that moved a shared project out of its folder: the project at its
/// new place is not shared, the others go on in `folder`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LeftFolder {
    pub folder: PathBuf,
    /// Some edits may not have reached `folder`: the link's close listed
    /// them ([`Closing::unsynced`]) or the project was working offline. They
    /// are in the saved project (its versions only in a project folder).
    pub unsent: bool,
    /// Versions `folder` did not get are not in the saved project either: a
    /// `.baez` or an AE project keeps no versions.
    pub versions_dropped: bool,
}

/// Where a project is shared.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SharedPlace {
    /// Its `.bae` folder (on a NAS or any share).
    Folder(PathBuf),
    /// A project on a hub (`services/bae-hub`): `host:port` and the ID.
    Hub { address: String, project: String },
}

/// A shared project's link to its folder or hub.
pub struct Sharing {
    pub place: SharedPlace,
    /// What [`Sharing::place`] is connected through (a hub's token too).
    target: Target,
    /// `None` while working offline (File ▸ Collaborate ▸ Work Offline).
    connection: Option<Connection>,
    client: ClientId,
    wake: Arc<dyn Fn() + Send + Sync>,
    /// Others' edits meeting ours, online and after a reconnect (spec 6.4).
    conflicts: ConflictTracker,
    /// An online hub can skip a document while the others continue to sync.
    pub pending_download: bool,
    pub upload_too_large: bool,
    /// The link was online at the last pump.
    online: bool,
    /// What a link of this share last granted (not [`Access::Unknown`]):
    /// kept while working offline and while a new link connects (spec 7.3).
    last_access: Access,
}

impl Sharing {
    /// What the link grants; while it does not know yet (connecting, Work
    /// Online) or working offline, what a link of this share last granted.
    pub fn access(&self) -> Access {
        match self.connection.as_ref().map(Connection::access) {
            Some(access) if access != Access::Unknown => access,
            _ => self.last_access,
        }
    }

    /// The link to the folder, unless working offline.
    pub fn connection(&self) -> Option<&Connection> {
        self.connection.as_ref()
    }

    pub fn connection_mut(&mut self) -> Option<&mut Connection> {
        self.connection.as_mut()
    }
}

/// The link to a shared folder or hub; others see `author` online.
fn connect(
    target: &Target,
    client: ClientId,
    wake: Arc<dyn Fn() + Send + Sync>,
    author: &AuthorId,
) -> Connection {
    let mut config = ConnectionConfig::new(client, wake);
    // share() creates updates/ before connecting. A remount must not silently
    // turn an offline folder into a new local project.
    config.folder.rejoin = true;
    // Who is here (names and colors come with the collaborator list).
    config.presence = Some(bae_sync::PresenceState {
        user: Some(author.clone()),
        name: author.as_str().trim_start_matches("user:").to_owned(),
        ..Default::default()
    });
    Connection::start(target.clone(), config)
}

/// What one [`Document::pump_sync`] brought.
pub struct SyncPump {
    pub outcome: ConnectionOutcome,
    /// Our recent edits someone else's met.
    pub notices: Vec<ConcurrentEdit>,
    /// Back online and caught up after being offline: what merged, to
    /// summarize on another thread ([`DetachedMerge::summarize`]).
    pub merge: Option<DetachedMerge>,
    /// Someone deleted the branch being edited: the main line is edited now.
    pub branch_gone: bool,
}

/// A version shown read-only (Version History ▸ View).
struct Viewing {
    /// As the Version History panel lists it.
    name: String,
    view: VersionView,
}

/// What [`Document::run`] did with an invocation.
#[derive(Debug)]
pub enum Outcome {
    /// The project changed.
    Changed,
    /// Recognized but nothing to do (empty undo stack, …).
    Unchanged,
    /// No such command.
    Unknown,
    /// The command failed.
    Failed(CommandError),
    /// A version is shown read-only: nothing changes it.
    ReadOnly,
    /// The project is shared read-only with this user (spec 7.5): nothing
    /// changes it here, since the others would never get it.
    SharedReadOnly,
}

/// The layer stack with every sublayer's version vector, strongest first.
#[derive(Debug, PartialEq)]
struct SavePoint(Vec<(SublayerId, VersionVector)>);

impl SavePoint {
    fn of(stage: &Stage) -> Self {
        SavePoint(
            stage
                .layer_stack()
                .iter()
                .filter_map(|id| stage.sublayer(id).map(|l| (id.clone(), l.version())))
                .collect(),
        )
    }
}

impl Document {
    /// A new untitled project; changes are attributed to the local user. Every
    /// stage event is recorded in `history` (the History panel's data).
    pub fn new(history: Option<Arc<HistoryLog>>) -> Self {
        let project = Project::new();
        let mut doc = Document {
            saved: vec![(Line::Main, SavePoint::of(&project.stage))],
            project,
            lines: Lines::new(),
            watching: Vec::new(),
            assets: AssetLocator::default(),
            commands: {
                // Model commands plus the agent proposal commands (accept / reject).
                let mut commands = CommandRegistry::with_builtins();
                bae_agent::register_commands(&mut commands);
                commands
                    .register(bae_package::commands::SetAssetFiles)
                    .expect("asset.set_files is unique");
                commands
            },
            author: local_author(),
            module_commands: None,
            history,
            variants: None,
            undo_limit: bae_model::DEFAULT_UNDO_LIMIT,
            agent_commands: None,
            versions: SharedVersions::default(),
            viewing: None,
            aep: None,
            sharing: None,
            edited: Arc::default(),
            local_events: Arc::default(),
            closings: Vec::new(),
            closed_unsynced: false,
            left: Vec::new(),
        };
        doc.watch_history();
        doc
    }

    /// Add the commands app modules published in `Registry<dyn DynCommand>` (domain
    /// command crates such as `bae-motion`). Built-in ids are kept.
    pub fn add_module_commands(&mut self, app: &bae_app::App) {
        self.variants = app.get_registry::<bae_ui::CommandVariant>();
        self.module_commands = app.get_registry::<dyn bae_model::DynCommand>();
    }

    /// `(id, English title)` of every model command (for the shortcut editor).
    pub fn command_titles(&self) -> Vec<(String, String)> {
        let modules = self.module_commands.as_ref().map(|r| r.snapshot());
        self.commands
            .infos()
            .chain(
                modules
                    .iter()
                    .flat_map(|s| s.iter())
                    .filter(|e| self.commands.get(e.id()).is_none())
                    .map(|e| e.item().info()),
            )
            .map(|i| (i.id.clone(), i.title.clone()))
            .collect()
    }

    /// The project, or the version shown read-only.
    pub fn stage(&self) -> &Stage {
        self.viewing
            .as_ref()
            .map_or(&self.project.stage, |v| v.view.stage())
    }

    /// The project's versions (insert it as an app resource for the Version
    /// History panel).
    pub fn versions(&self) -> &SharedVersions {
        &self.versions
    }

    pub fn author(&self) -> &AuthorId {
        &self.author
    }

    /// Active file or project folder. Untitled projects have no location.
    pub fn location(&self) -> Option<&Path> {
        self.origin().or_else(|| self.project.location())
    }

    /// A top-level field of `project.json` that is not project data (e.g. the
    /// saved view, `view_state`).
    pub fn manifest_field(&self, key: &str) -> Option<&serde_json::Value> {
        self.project.manifest.extra.get(key)
    }

    /// Set (`None`: remove) such a field; it is written with the next save and
    /// does not count as an unsaved change.
    pub fn set_manifest_field(&mut self, key: &str, value: Option<serde_json::Value>) {
        match value {
            Some(v) => {
                self.project.manifest.extra.insert(key.to_owned(), v);
            }
            None => {
                self.project.manifest.extra.remove(key);
            }
        }
    }

    /// Whether the project or its versions have unsaved changes.
    /// While connected, this tracks local edits waiting to be pumped or
    /// flagged as unsynced. The link may still be writing accepted edits.
    /// Otherwise it compares with the last open, save or synced close, and a
    /// close that failed since counts ([`Document::reap_closings`]).
    pub fn is_dirty(&self) -> bool {
        match &self.sharing {
            Some(Sharing {
                connection: Some(c),
                ..
            }) => {
                c.status().unsynced
                    || self
                        .local_events
                        .lock()
                        .unwrap()
                        .as_ref()
                        .is_some_and(|events| !events.is_empty())
            }
            _ => self.closed_unsynced || self.project_changed() || self.versions.lock().unsaved(),
        }
    }

    fn project_changed(&self) -> bool {
        let line = self.line();
        let lines = self
            .lines
            .lines()
            .filter_map(|l| Some((l, self.lines.stage(l)?)));
        std::iter::once((&line, &self.project.stage))
            .chain(lines)
            .any(|(l, stage)| {
                !self
                    .saved
                    .iter()
                    .any(|(s, at)| s == l && *at == SavePoint::of(stage))
            })
    }

    /// Every line is as it is on disk (or in the shared folder). A link
    /// still closing no longer decides whether there are unsaved changes.
    fn mark_saved(&mut self) {
        let lines = self
            .lines
            .lines()
            .filter_map(|l| Some((l.clone(), SavePoint::of(self.lines.stage(l)?))));
        self.saved = std::iter::once((self.line(), SavePoint::of(&self.project.stage)))
            .chain(lines)
            .collect();
        self.closed_unsynced = false;
        for leaving in &mut self.closings {
            leaving.open = false;
        }
    }

    /// After the link closed: what it took is in the shared folder or on
    /// the hub, so the project and its versions are as they are there. What
    /// [`Closing::unsynced`] lists did not get there (edits made offline,
    /// while connecting or read-only, too large, not written: spec 7.7) and
    /// stays an unsaved change for Save, auto-save and the question before
    /// closing. The project's lines and its versions (`@history`) are
    /// decided apart.
    fn mark_synced(&mut self, unsynced: &[DocKey]) {
        if unsynced.iter().all(|doc| *doc == DocKey::History) {
            self.mark_saved();
        }
        if !unsynced.contains(&DocKey::History) {
            self.versions.lock().mark_saved();
        }
    }

    /// The line being edited.
    pub fn line(&self) -> Line {
        self.versions.lock().line.clone()
    }

    /// The main line's stage (the one in the project unless a branch is
    /// being edited).
    fn main_stage(&self) -> &Stage {
        self.lines.stage(&Line::Main).unwrap_or(&self.project.stage)
    }

    /// Run `f` on the project with the main line's stage in it: the project
    /// files are the main line's; branches are saved under `branches/`.
    fn with_main<R>(&mut self, f: impl FnOnce(&mut Project) -> R) -> R {
        let Some(main) = self.lines.stage_mut(&Line::Main) else {
            return f(&mut self.project);
        };
        std::mem::swap(&mut self.project.stage, main);
        let r = f(&mut self.project);
        std::mem::swap(&mut self.project.stage, main);
        r
    }

    /// Project name: the file name (the `.aep` it was opened from until it is
    /// saved), or "Untitled Project".
    pub fn display_name(&self) -> String {
        self.location()
            .and_then(|p| p.file_name())
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| tr("Untitled Project").to_owned())
    }

    /// The active AE project, if any.
    pub fn origin(&self) -> Option<&Path> {
        self.aep.as_ref().map(|s| s.path.as_path())
    }

    /// Window title: project name, with AE's `*` after it while there are unsaved
    /// changes ("BAE - MyFilm.bae *").
    /// A version shown read-only follows ("… - Version 2 (Read Only)").
    pub fn title(&self) -> String {
        let mark = if self.is_dirty() { " *" } else { "" };
        let branch = {
            let v = self.versions.lock();
            v.line
                .branch()
                .and_then(|b| v.history.branch(b))
                .map_or_else(String::new, |b| {
                    format!(" - {}", tr("Branch “{name}”").replace("{name}", &b.name))
                })
        };
        let viewing = self.viewing.as_ref().map_or_else(String::new, |v| {
            format!(" - {}", tr("{name} (Read Only)").replace("{name}", &v.name))
        });
        format!(
            "{} - {}{mark}{branch}{viewing}",
            bae_platform::APP_NAME,
            self.display_name()
        )
    }

    /// Labels for the Edit menu: `(can_undo, undo label, can_redo, redo label)`.
    pub fn undo_state(&self) -> (Option<String>, Option<String>) {
        if self.shared_read_only() {
            return (None, None);
        }
        let stage = &self.project.stage;
        let undo = stage
            .can_undo(&self.author)
            .then(|| shown_label(stage.undo_label(&self.author).unwrap_or_default()));
        let redo = stage
            .can_redo(&self.author)
            .then(|| shown_label(stage.redo_label(&self.author).unwrap_or_default()));
        (undo, redo)
    }

    /// Run a command id: undo/redo or a registered model command.
    pub fn run(&mut self, inv: &Invocation) -> Outcome {
        self.run_with_output(inv).0
    }

    /// [`Self::run`], with what the command returned (`null` for undo and
    /// redo, and when it did not run).
    pub fn run_with_output(&mut self, inv: &Invocation) -> (Outcome, serde_json::Value) {
        let command = self.command(&inv.id);
        let edits = command.is_some() || is_undo(&inv.id);
        // Shared read-only (spec 7.5): scripts still run but write nothing, so
        // their windows, panels and requests keep answering. A dialog's live
        // preview can still be taken back (Cancel): its steps were made while
        // the access was not known yet, or already reached the others.
        let read_only = self.shared_read_only();
        let guarded = read_only && inv.id == bae_script::RUN_SCRIPT;
        // Before anything is labelled for History. Read-only first: going
        // back to the current version would not make it editable.
        if edits && read_only && !guarded {
            return (Outcome::SharedReadOnly, serde_json::Value::Null);
        }
        if self.viewing.is_some() && edits {
            return (Outcome::ReadOnly, serde_json::Value::Null);
        }
        let stage = &mut self.project.stage;
        let label = |text: Option<&str>| {
            if let (Some(log), Some(text)) = (&self.history, text) {
                log.label_next(text);
            }
        };
        let mut output = serde_json::Value::Null;
        let changed = match inv.id.as_str() {
            ids::UNDO => {
                label(stage.undo_label(&self.author));
                stage.undo(&self.author).is_some()
            }
            ids::REDO => {
                label(stage.redo_label(&self.author));
                stage.redo(&self.author).is_some()
            }
            ids::REVERT_PREVIEW => {
                let Some(group) = bae_model::take_undo_group(&mut inv.params.clone()) else {
                    return (Outcome::Unchanged, output);
                };
                if let (Some(log), Some(id)) = (&self.history, inv.params[UNDO_GROUP].as_u64()) {
                    log.revert_next(id);
                }
                stage.revert_group(&self.author, group).is_some()
            }
            id => {
                let Some(cmd) = command else {
                    return (Outcome::Unknown, output);
                };
                let mut params = if inv.params.is_null() {
                    serde_json::json!({})
                } else {
                    inv.params.clone()
                };
                // A dialog's live preview: one step with the others of its group
                // (and one History entry).
                let group_id = params[UNDO_GROUP].as_u64();
                let group = bae_model::take_undo_group(&mut params);
                // The variant's name ("New Solid") when one matches, else the title.
                // It becomes the undo label (Edit > Undo) and the History entry.
                let variants = self.variants.as_ref().map(|r| r.snapshot());
                let text = variants
                    .as_ref()
                    .and_then(|v| {
                        bae_ui::action::variant_title(v.iter().map(|e| &**e.item()), id, &params)
                    })
                    .unwrap_or(&cmd.info().title)
                    .to_owned();
                if !guarded {
                    label(Some(&text));
                    if let (Some(log), Some(id), Some(_)) = (&self.history, group_id, group) {
                        log.group_next(id);
                    }
                }
                let run = |tx: &mut bae_model::Transaction<'_>| {
                    if let Some(group) = group {
                        tx.join_undo_group(group);
                    }
                    cmd.run_json(tx, params)
                };
                // `CommandRegistry::execute` with our label (same transaction, same
                // lock and write checks inside `Stage::transact`); a script on a
                // read-only share may write to no sublayer.
                let ran = if guarded {
                    stage.transact_guarded(&self.author, &text, &|_| false, run)
                } else {
                    stage.transact(&self.author, &text, run)
                };
                match ran {
                    Ok((value, event)) => {
                        output = value;
                        !event.is_empty()
                    }
                    Err(CommandError::Model(bae_model::ModelError::WriteDenied(_))) if guarded => {
                        return (Outcome::SharedReadOnly, output);
                    }
                    Err(error) => return (Outcome::Failed(error), output),
                }
            }
        };
        let outcome = if changed {
            Outcome::Changed
        } else {
            Outcome::Unchanged
        };
        (outcome, output)
    }

    fn command(&self, id: &str) -> Option<Arc<dyn bae_model::DynCommand>> {
        self.commands
            .get(id)
            .cloned()
            .or_else(|| self.module_commands.as_ref()?.get(id))
    }

    // ---- versions ----

    /// Name the project as it is now (File ▸ Save Version…).
    pub fn create_version(&self, name: &str, note: &str) -> anyhow::Result<()> {
        self.ensure_writable()?;
        let mut versions = self.versions.lock();
        let line = versions.line.clone();
        versions
            .history
            .create_checkpoint(&line, &self.project.stage, &self.author, name, note)?;
        Ok(())
    }

    /// Rename a version; an automatic snapshot becomes a named version
    /// (under a new ID).
    pub fn rename_version(
        &mut self,
        id: &CheckpointId,
        name: &str,
        note: &str,
    ) -> anyhow::Result<()> {
        self.ensure_writable()?;
        let mut versions = self.versions.lock();
        let renamed = versions
            .history
            .rename_checkpoint(id, &self.author, name, Some(note))?;
        if versions.viewing.as_ref() == Some(id) {
            versions.viewing = Some(renamed);
            if let Some(v) = &mut self.viewing {
                v.name = name.to_owned();
            }
        }
        drop(versions);
        self.save_versions()
    }

    pub fn delete_version(&mut self, id: &CheckpointId) -> anyhow::Result<()> {
        self.ensure_writable()?;
        if self.versions.lock().viewing.as_ref() == Some(id) {
            self.return_to_current();
        }
        self.versions
            .lock()
            .history
            .delete_checkpoint(id, &self.author)?;
        self.save_versions()
    }

    /// Show a version read-only in place of the project.
    pub fn view_version(&mut self, id: &CheckpointId, name: &str) -> anyhow::Result<()> {
        let mut versions = self.versions.lock();
        let view = versions.history.view(&self.project.stage, id)?;
        versions.viewing = Some(id.clone());
        self.viewing = Some(Viewing {
            name: name.to_owned(),
            view,
        });
        Ok(())
    }

    /// Back from a read-only version to the project.
    pub fn return_to_current(&mut self) {
        self.viewing = None;
        self.versions.lock().viewing = None;
    }

    /// Put the project back to a version (`History::revert_to`): one
    /// undoable step.
    pub fn restore_version(&mut self, id: &CheckpointId) -> anyhow::Result<bool> {
        self.ensure_writable()?;
        self.return_to_current();
        if let Some(log) = &self.history {
            log.label_next(tr("Restore Version"));
        }
        let event = self.versions.lock().history.revert_to(
            &mut self.project.stage,
            &self.author,
            id,
            &RevertScope::Project,
        )?;
        Ok(!event.is_empty())
    }

    // ---- branches ----

    /// A branch of the line being edited as it is now, or of the line a
    /// version `from` is on as it was then; edited from now on (File ▸
    /// Branches ▸ New Branch…).
    pub fn create_branch(
        &mut self,
        name: &str,
        note: &str,
        from: Option<&CheckpointId>,
    ) -> anyhow::Result<Line> {
        self.ensure_writable()?;
        let mut versions = self.versions.lock();
        let (base, stack, source) = match from {
            Some(id) => {
                let cp = versions
                    .history
                    .checkpoint(id)
                    .with_context(|| format!("no version {id}"))?;
                (cp.version, cp.layer_stack, cp.line)
            }
            None => (
                bae_sync::ProjectVersion::current(&self.project.stage),
                self.project.stage.layer_stack().to_vec(),
                versions.line.clone(),
            ),
        };
        let forked = if source == versions.line {
            bae_sync::fork(&self.project.stage, &base, &stack)?
        } else {
            let read = self
                .lines
                .snapshot_reader(&source, &versions.history)
                .context("that version's branch is gone")?;
            bae_sync::fork(&read()?, &base, &stack)?
        };
        let branch = versions.history.create_branch(
            &self.author,
            name,
            note,
            &source,
            from,
            &base,
            &stack,
        )?;
        drop(versions);
        let line = Line::Branch(branch.id);
        self.lines.insert(line.clone(), forked);
        self.switch_line(&line)?;
        Ok(line)
    }

    /// Edit `to` instead of the line being edited. Each line keeps its undo
    /// steps; the History panel starts over, and so do a shared project's
    /// conflict notices (an offline summary waiting is dropped).
    pub fn switch_line(&mut self, to: &Line) -> anyhow::Result<()> {
        if self.line() == *to {
            return Ok(());
        }
        self.return_to_current();
        self.unwatch();
        let switched = {
            let mut guard = self.versions.lock();
            let versions = &mut *guard;
            let mut line = versions.line.clone();
            let r = self
                .lines
                .switch(&mut self.project.stage, &mut line, to, &versions.history);
            versions.switch_line(line);
            r
        };
        self.watch_history();
        switched?;
        self.project.stage.set_undo_limit(self.undo_limit);
        // A line never edited before is as it was opened or synced.
        if !self.saved.iter().any(|(l, _)| l == to) {
            self.saved
                .push((to.clone(), SavePoint::of(&self.project.stage)));
        }
        if let Some(log) = &self.history {
            log.clear();
        }
        if let Some(sharing) = &mut self.sharing {
            sharing.conflicts =
                ConflictTracker::new(&self.project.stage, ConflictConfig::default());
        }
        Ok(())
    }

    pub fn rename_branch(&self, id: &BranchId, name: &str, note: &str) -> anyhow::Result<()> {
        self.ensure_writable()?;
        self.versions
            .lock()
            .history
            .rename_branch(id, &self.author, name, Some(note))?;
        self.save_versions()
    }

    /// Delete a branch and its versions (the main line is edited if it was
    /// the one).
    pub fn delete_branch(&mut self, id: &BranchId) -> anyhow::Result<()> {
        self.ensure_writable()?;
        if self.line() == Line::Branch(id.clone()) {
            self.switch_line(&Line::Main)?;
        }
        let mut guard = self.versions.lock();
        let versions = &mut *guard;
        versions.history.delete_branch(id, &self.author)?;
        self.lines
            .refresh(&versions.history, &versions.line, &mut self.project.stage)?;
        drop(guard);
        self.save_versions()
    }

    /// Copies of two lines pinned now, built on the caller's thread: what a
    /// merge preview reads ([`bae_sync::prepare_merge`]).
    pub fn line_readers(&self, lines: [&Line; 2]) -> anyhow::Result<[LineReader; 2]> {
        let versions = self.versions.lock();
        let reader = |line: &Line| -> anyhow::Result<LineReader> {
            if *line == versions.line {
                let read = self.project.stage.snapshot_reader();
                return Ok(Box::new(move || Ok(read()?)));
            }
            self.lines
                .snapshot_reader(line, &versions.history)
                .context("that branch is gone")
        };
        Ok([reader(lines[0])?, reader(lines[1])?])
    }

    /// Merge a prepared merge (its preview was shown) into `target`, which
    /// is edited from now on: Edit ▸ Undo takes the merge back.
    pub fn merge(
        &mut self,
        prepared: bae_sync::PreparedMerge,
        target: &Line,
        source_name: &str,
    ) -> anyhow::Result<()> {
        self.ensure_writable()?;
        self.switch_line(target)?;
        let mut guard = self.versions.lock();
        let versions = &mut *guard;
        bae_sync::apply_merge(
            &mut self.project.stage,
            &versions.line,
            &mut versions.history,
            prepared,
            &self.author,
            &tr("Before merging “{name}”").replace("{name}", source_name),
        )?;
        Ok(())
    }

    /// Make an automatic snapshot when one is due (Preferences ▸ Project ▸
    /// Version History); returns when one may be due next.
    pub fn tick_versions(&self, now: Instant) -> Option<Instant> {
        // Spec 7.5: a read-only member's snapshots would never reach the
        // others and would leave the project unsaved for good. The whole
        // tick waits (it also prunes the snapshots this client made).
        if self.shared_read_only() {
            return None;
        }
        let made = {
            let mut guard = self.versions.lock();
            let v = &mut *guard;
            v.auto.tick(
                &mut v.history,
                &self.project.stage,
                &self.author,
                SystemTime::now(),
                now,
            )
        };
        match made {
            Ok(Some(_)) => {
                if let Err(error) = self.save_versions() {
                    tracing::warn!("automatic snapshot not saved: {error:#}");
                }
            }
            Ok(None) => {}
            Err(error) => tracing::warn!("automatic snapshot failed: {error}"),
        }
        self.versions.lock().auto.due_at().filter(|at| *at > now)
    }

    /// Write the versions now when the project on disk is the one they name
    /// (a `.bae` folder without unsaved changes); otherwise they are written
    /// with the next save.
    pub fn save_versions(&self) -> anyhow::Result<()> {
        if self.project_changed() {
            return Ok(());
        }
        let Some(dir) = self.location().filter(|p| p.is_dir()).map(Path::to_owned) else {
            return Ok(());
        };
        self.save_history(&dir)
            .with_context(|| dir.display().to_string())?;
        self.versions.lock().mark_saved();
        Ok(())
    }

    /// Write the versions and the branches into the `.bae` folder `dir`.
    fn save_history(&self, dir: &Path) -> anyhow::Result<()> {
        let versions = self.versions.lock();
        versions.history.save(dir)?;
        self.lines
            .save(dir, &versions.history, &versions.line, &self.project.stage)?;
        Ok(())
    }

    /// Run `f` on the project as an agent connected over MCP sees it: every
    /// command the app has, the project's named versions, and the user's side
    /// (steps an agent writes as the user go on the user's undo stack and into
    /// History; `selection` tells what they selected). Returns `f`'s result
    /// and the undo labels written.
    pub fn with_agent_workspace<R>(
        &mut self,
        selection: &dyn Fn() -> bae_agent::Selection,
        f: impl FnOnce(&mut bae_agent::WorkspaceMut<'_>) -> R,
    ) -> (R, Vec<String>) {
        let read_only = self.shared_read_only();
        let registry = self.agent_registry();
        let shared = self.versions.clone();
        let mut versions = shared.lock();
        let before = versions.history.version();
        let written = std::cell::RefCell::new(Vec::new());
        // Branch work waits until the workspace is released (it swaps stages).
        let queued: std::cell::RefCell<Vec<bae_agent::BranchJob>> = Default::default();
        let queue = |job| queued.borrow_mut().push(job);
        let line = versions.line.clone();
        let log = self.history.clone();
        let label_next = |label: &str| {
            if let Some(log) = &log {
                // "claude-code: Create Layer": History shows the command's name
                // in the UI language.
                log.label_next(match label.split_once(": ") {
                    Some((agent, title)) => format!("{agent}: {}", tr(title)),
                    None => tr(label).to_owned(),
                });
            }
            written.borrow_mut().push(label.to_owned());
        };
        let result = f(&mut bae_agent::WorkspaceMut {
            project: &mut self.project,
            registry: &registry,
            history: &mut versions.history,
            user: Some(bae_agent::UserSide {
                author: &self.author,
                label_next: &label_next,
                selection,
                line,
                branches: Some(&queue),
                read_only,
            }),
        });
        let changed = versions.history.version() != before;
        drop(versions);
        for job in queued.into_inner() {
            job(self);
        }
        if changed && let Err(error) = self.save_versions() {
            tracing::warn!("versions an agent changed not saved: {error:#}");
        }
        (result, written.into_inner())
    }

    /// The model, agent, packaging and version commands plus the module commands.
    fn agent_registry(&mut self) -> Arc<CommandRegistry> {
        let generation = self.module_commands.as_ref().map_or(0, |r| r.generation());
        if let Some((built, registry)) = &self.agent_commands
            && *built == generation
        {
            return registry.clone();
        }
        let modules = self.module_commands.as_ref().map(|r| r.snapshot());
        let registry = Arc::new(bae_agent::agent_registry(
            modules
                .iter()
                .flat_map(|s| s.iter())
                .map(|e| e.item().clone()),
        ));
        self.agent_commands = Some((generation, registry.clone()));
        registry
    }

    // ---- files ----

    /// Read a project without replacing the open one (so a broken file is reported
    /// before anything is asked or discarded). `path` is a `.bae` folder, a `.baez`
    /// file, or the `project.json` inside a `.bae` folder.
    pub fn load(path: &Path) -> anyhow::Result<OpenedProject> {
        let path = project_path(path);
        let opened = bae_package::open_project(&path).map_err(|error| {
            // Name the file unless the error already does.
            let shown = path.display().to_string();
            if error.to_string().contains(&shown) {
                anyhow::Error::new(error)
            } else {
                anyhow::Error::new(error).context(shown)
            }
        })?;
        if path.is_dir() {
            crate::file_association::mark_project_folder(&path);
        }
        Ok(opened)
    }

    /// Adopt the exact bytes and model loaded by the Open Project worker.
    pub fn replace_from_ae(&mut self, opened: OpenedProject, source: AepSource) {
        self.replace(opened);
        self.aep = Some(source);
        // Every layer is a new operation to encode: do it before the user saves.
        self.project.encode_ahead();
    }

    /// Replace the open project with a loaded one (unsaved changes are dropped:
    /// ask first). A shared project stops being shared.
    pub fn replace(&mut self, opened: OpenedProject) {
        let closing = self.close_link();
        self.keep_closing(closing, false);
        // A package's own fonts win over installed ones (workstream 21).
        bae_text::add_project_fonts(opened.font_data());
        self.aep = None;
        self.project = opened.project;
        self.project.stage.set_undo_limit(self.undo_limit);
        self.assets = opened.assets;
        self.viewing = None;
        self.watching.clear();
        let mut versions = self.versions.lock();
        versions.reset(bae_agent::named_versions(&self.project));
        let dir = self
            .project
            .location()
            .filter(|p| p.is_dir())
            .map(Path::to_owned);
        self.lines = match dir {
            Some(dir) => Lines::load(&dir, &versions.history, &mut self.project.stage)
                .unwrap_or_else(|error| {
                    tracing::warn!("branches of {}: {error}", dir.display());
                    Lines::new()
                }),
            None => Lines::new(),
        };
        drop(versions);
        self.mark_saved();
        if let Some(log) = &self.history {
            log.clear();
        }
        self.watch_history();
    }

    /// Edit ▸ Purge ▸ Undo (and All Memory): no undo or redo steps left; the
    /// History panel empties too.
    pub fn clear_undo(&mut self) {
        self.project.stage.clear_undo();
        if let Some(log) = &self.history {
            log.clear();
        }
    }

    /// Undo steps kept (Preferences > General > Levels of Undo), now and for every
    /// project opened later.
    pub fn set_undo_limit(&mut self, limit: usize) {
        self.undo_limit = limit;
        self.project.stage.set_undo_limit(limit);
    }

    /// Open a project in place of the current one ([`Document::load`] +
    /// [`Document::replace`]).
    pub fn open(&mut self, path: &Path) -> anyhow::Result<()> {
        if crate::files::is_ae_project(path) {
            // Headless: effects BAE has are matched by the registries the
            // effect crates published.
            let (opened, (source, _)) =
                Self::load_ae(path, &bae_ui_motion::ae_effect_lookup(&Default::default()))?;
            self.replace_from_ae(opened, source);
            return Ok(());
        }
        let opened = Self::load(path)?;
        self.replace(opened);
        Ok(())
    }

    /// Keep the template's stage, manifest and asset locator in an untitled document.
    pub fn load_template(path: &Path) -> anyhow::Result<OpenedProject> {
        let opened = Self::load(path)?;
        let mut project = Project::from_stage(opened.project.stage);
        project.manifest = opened.project.manifest;
        // The new document has no base directory. Point loose media at the
        // template's actual files. Embedded media travels with its package.
        if let Some(base) = opened.assets.base_dir() {
            let mut relinks = Vec::new();
            for path in project.stage.traverse() {
                let Some(mut file) = project
                    .stage
                    .prim(&path)
                    .filter(|prim| prim.is_a(&bae_model::PrimType::ASSET))
                    .and_then(|prim| bae_model::AssetFile::from_prim(&prim))
                else {
                    continue;
                };
                let Some(rel) = &file.relative else { continue };
                if opened.assets.package().is_some_and(|pkg| pkg.contains(rel)) {
                    continue;
                }
                let media = base.join(rel);
                if media.is_file() {
                    file.original = bae_model::asset::to_slash(&fs::canonicalize(media)?);
                    file.relative = None;
                    relinks.push(bae_package::Relink { path, file });
                }
            }
            if !relinks.is_empty() {
                let mut commands = CommandRegistry::new();
                commands.register(bae_package::commands::SetAssetFiles)?;
                commands.execute(
                    &mut project.stage,
                    &AuthorId::system(),
                    "asset.set_files",
                    serde_json::json!({"assets": relinks}),
                )?;
            }
        }
        Ok(OpenedProject {
            project,
            assets: opened.assets,
        })
    }

    /// Replace the open project with a new untitled one.
    pub fn new_project(&mut self) {
        self.replace(OpenedProject {
            project: Project::new(),
            assets: AssetLocator::default(),
        });
    }

    /// Save to the current location (`Err` for an untitled project: use
    /// [`Document::save_as`]).
    pub fn save(&mut self) -> anyhow::Result<()> {
        let location = self
            .location()
            .map(Path::to_owned)
            .context("the project has not been saved yet")?;
        self.write(&location)
    }

    /// Save as a native folder, package or AE project and adopt its location.
    pub fn save_as(&mut self, path: &Path) -> anyhow::Result<()> {
        self.write(path)
    }

    /// Save a Copy: write the project to `path` (a `.bae` folder, or `.baez`)
    /// without changing its location or unsaved state. Files embedded in a
    /// `.baez` the project came from go with a `.bae` copy.
    pub fn save_a_copy(&self, path: &Path) -> anyhow::Result<()> {
        if crate::files::is_ae_project(path) {
            anyhow::ensure!(
                !path.exists(),
                "{}",
                tr("“{file}” already exists. Choose another name.")
                    .replace("{file}", &path.display().to_string())
            );
            self.write_aep(path)?;
            return Ok(());
        }
        let mut copy = self.detached_copy()?;
        copy.save_as(path)
            .with_context(|| path.display().to_string())?;
        if path.is_dir() {
            self.save_history(path)
                .with_context(|| path.display().to_string())?;
            if let Some(pkg) = self.assets.package() {
                for entry in pkg.entries() {
                    pkg.extract_entry(&entry.name, &path.join(native(&entry.name)))?;
                }
            }
            crate::file_association::mark_project_folder(path);
        }
        Ok(())
    }

    /// Save As over another existing `.bae` project folder (issue #126): the
    /// project is written to a temporary folder next to it first, then swapped
    /// in; if anything fails, the existing project is left as it was. Files
    /// embedded in a `.baez` the project came from are extracted with it.
    /// Never over a folder that is or was shared: its `updates/` holds the
    /// others' edits and versions (`files::save_picked` says so first).
    pub fn save_as_replacing(&mut self, target: &Path) -> anyhow::Result<()> {
        anyhow::ensure!(
            !crate::collab::was_shared(target),
            "{} is a shared project folder",
            target.display()
        );
        let offline = self.offline_unsent();
        let written = self.replace_at(target);
        self.leave_moved_folder(offline);
        written
    }

    fn replace_at(&mut self, target: &Path) -> anyhow::Result<()> {
        self.write_copy(target, true)?;
        let context = || target.display().to_string();
        self.with_main(|p| p.save_as(target))
            .with_context(context)?;
        crate::file_association::mark_project_folder(target);
        self.aep = None;
        self.mark_saved();
        self.versions.lock().mark_saved();
        self.assets = AssetLocator::for_project(&self.project).with_context(context)?;
        Ok(())
    }

    /// What the panic hook needs to write a recovery copy of the project
    /// ([`crate::emergency`]): no export now, only the document handles and
    /// versions, so it can be taken after every change.
    pub fn crash_snapshot(&self) -> CrashSnapshot {
        CrashSnapshot {
            read: self.main_stage().snapshot_reader(),
            manifest: self.project.manifest.clone(),
        }
    }

    /// Auto-save: a copy of the project's own files, written next to the
    /// previous one and then swapped in. Files embedded in a `.baez` stay in
    /// the package (AE's auto-save never copies footage): extracting them into
    /// every version stalled the UI and multiplied the disk use.
    pub fn save_copy(&self, target: &Path) -> anyhow::Result<()> {
        self.write_copy(target, false)
    }

    /// Writes an independent copy to `target` through a temporary folder next
    /// to it, then replaces what was there; `with_package` also extracts the
    /// files embedded in the `.baez` the project came from.
    fn write_copy(&self, target: &Path, with_package: bool) -> anyhow::Result<()> {
        let context = || target.display().to_string();
        let tmp = sibling(target, "saving");
        let backup = sibling(target, "replaced");
        if let Some(parent) = tmp.parent().filter(|p| !p.as_os_str().is_empty()) {
            fs::create_dir_all(parent).with_context(context)?;
        }
        // Left over from an earlier attempt whose cleanup failed.
        let _ = fs::remove_dir_all(&tmp);
        let _ = fs::remove_dir_all(&backup);
        fs::create_dir(&tmp).with_context(context)?;
        let written = (|| -> anyhow::Result<()> {
            let mut copy = self.detached_copy()?;
            copy.save_as(&tmp)?;
            self.save_history(&tmp)?;
            if with_package && let Some(pkg) = self.assets.package() {
                for entry in pkg.entries() {
                    pkg.extract_entry(&entry.name, &tmp.join(native(&entry.name)))?;
                }
            }
            Ok(())
        })();
        if let Err(error) = written {
            let _ = fs::remove_dir_all(&tmp);
            return Err(error.context(context()));
        }
        let replacing = target.exists();
        if replacing && let Err(error) = fs::rename(target, &backup) {
            let _ = fs::remove_dir_all(&tmp);
            return Err(anyhow::Error::new(error).context(context()));
        }
        if let Err(error) = fs::rename(&tmp, target) {
            let _ = fs::remove_dir_all(&tmp);
            if replacing {
                fs::rename(&backup, target).with_context(context)?;
            }
            return Err(anyhow::Error::new(error).context(context()));
        }
        // The new copy is in place: a backup that will not go away is only
        // worth a log line, not a failed save.
        if replacing && let Err(error) = fs::remove_dir_all(&backup) {
            tracing::warn!("could not remove {}: {error}", backup.display());
        }
        Ok(())
    }

    /// The project as an independent copy (same sublayers and manifest, no
    /// location), for writing somewhere without touching the open one.
    fn detached_copy(&self) -> anyhow::Result<Project> {
        let stage = self.main_stage();
        let mut layers = Vec::with_capacity(stage.layer_stack().len());
        for id in stage.layer_stack() {
            let layer = stage
                .sublayer(id)
                .with_context(|| format!("sublayer {id} is missing"))?;
            layers.push(bae_model::Sublayer::from_snapshot(
                id.clone(),
                &layer.export_snapshot()?,
            )?);
        }
        let mut copy = Project::from_stage(Stage::from_sublayers(layers)?);
        copy.manifest = self.project.manifest.clone();
        Ok(copy)
    }

    /// Serialize the project to `target`. Files embedded in the `.baez` the project
    /// came from stay reachable under the same `assets/…` names: they are copied
    /// into a `.baez` target and extracted into a `.bae` target (whose folder is
    /// the base of relative paths).
    fn write(&mut self, target: &Path) -> anyhow::Result<()> {
        // Edits made offline reached no folder; known before the write marks
        // them saved.
        let offline = self.offline_unsent();
        let written = self.write_to(target);
        self.leave_moved_folder(offline);
        written
    }

    fn write_to(&mut self, target: &Path) -> anyhow::Result<()> {
        if crate::files::is_ae_project(target) {
            self.aep = Some(self.write_aep(target)?);
            self.mark_saved();
            self.versions.lock().mark_saved();
            return Ok(());
        }
        let context = || target.display().to_string();
        let package = self.assets.package().cloned();
        let embedded: Vec<String> = package
            .iter()
            .flat_map(|p| p.entries().map(|e| e.name.clone()))
            .collect();
        let same_place = self.location().is_some_and(|l| same_path(l, target));
        if is_baez(target) {
            // Copy the embedded files out first: `target` may be the very package
            // they are read from.
            let mut assets = Vec::with_capacity(embedded.len());
            let staging = match &package {
                Some(pkg) if !embedded.is_empty() => {
                    let staging = Staging::next_to(target).with_context(context)?;
                    for name in &embedded {
                        let source = staging.path().join(native(name));
                        pkg.extract_entry(name, &source).with_context(context)?;
                        assets.push(BaezAsset {
                            name: name.clone(),
                            source,
                        });
                    }
                    Some(staging)
                }
                _ => None,
            };
            if !same_place {
                // Sets the location; writes the project data once more below
                // when files must go in with it.
                self.with_main(|p| p.save_as(target))
                    .with_context(context)?;
            }
            if same_place || !assets.is_empty() {
                // One atomic write (temporary file + rename).
                self.with_main(|p| p.write_baez(target, &assets))
                    .with_context(context)?;
            }
            drop(staging);
        } else {
            self.with_main(|p| p.save_as(target))
                .with_context(context)?;
            self.save_history(target).with_context(context)?;
            if let Some(pkg) = &package {
                for name in &embedded {
                    pkg.extract_entry(name, &target.join(native(name)))
                        .with_context(context)?;
                }
            }
            crate::file_association::mark_project_folder(target);
        }
        self.aep = None;
        self.mark_saved();
        // A `.baez` package has no place for them: they stay with the session.
        self.versions.lock().mark_saved();
        // New base directory, or new entry offsets in a rewritten `.baez`.
        self.assets = AssetLocator::for_project(&self.project).with_context(context)?;
        Ok(())
    }

    // ---- sharing ----

    /// Share the project with everyone who opens its `.bae` folder: edits
    /// go out to the folder and come in from it as they happen. `wake` is
    /// called on a background thread whenever [`Document::pump_sync`] should
    /// run soon.
    pub fn share(
        &mut self,
        client: ClientId,
        wake: Arc<dyn Fn() + Send + Sync>,
    ) -> anyhow::Result<()> {
        let folder = self
            .location()
            .filter(|p| p.is_dir())
            .map(Path::to_owned)
            .context(tr(
                "Only a project folder (.bae) can be shared. Save the project as a .bae folder first.",
            ))?;
        // Sharing again: the new link sends what the old one did not get.
        let closing = self.close_link();
        self.keep_closing(closing, false);
        // The mark of a shared folder, made now (with the save before it)
        // rather than by the connection's thread: quitting right after
        // sharing still opens shared next time.
        let updates = folder.join("updates");
        fs::create_dir_all(&updates).with_context(|| updates.display().to_string())?;
        let target = Target::Folder(folder.clone());
        self.start_sharing(SharedPlace::Folder(folder), target, client, wake);
        Ok(())
    }

    /// Share the project as `project` on the hub at `address` (`host:port`,
    /// over ws://): the hub gets what it does not have, and everyone on that
    /// project gets the edits as they happen. In a new project this joins
    /// it. `token`: the hub's, if it asks for one.
    pub fn share_hub(
        &mut self,
        address: &str,
        project: &str,
        token: Option<String>,
        client: ClientId,
        wake: Arc<dyn Fn() + Send + Sync>,
    ) {
        let closing = self.close_link();
        self.keep_closing(closing, false);
        let target = Target::Hub {
            url: format!("ws://{address}/projects/{project}"),
            token,
        };
        let place = SharedPlace::Hub {
            address: address.to_owned(),
            project: project.to_owned(),
        };
        self.start_sharing(place, target, client, wake);
    }

    fn start_sharing(
        &mut self,
        place: SharedPlace,
        target: Target,
        client: ClientId,
        wake: Arc<dyn Fn() + Send + Sync>,
    ) {
        let connection = connect(&target, client.clone(), wake.clone(), &self.author);
        self.sharing = Some(Sharing {
            place,
            target,
            connection: Some(connection),
            client,
            wake,
            conflicts: ConflictTracker::new(&self.project.stage, ConflictConfig::default()),
            online: false,
            pending_download: false,
            upload_too_large: false,
            last_access: Access::Unknown,
        });
        *self.local_events.lock().unwrap() = Some(Vec::new());
    }

    /// The shared folder's link, while the project is shared.
    pub fn sharing(&self) -> Option<&Sharing> {
        self.sharing.as_ref()
    }

    /// The project is shared read-only with this user ([`Sharing::access`]
    /// is [`Access::Read`]; `Unknown` is not, spec 7.5): commands, undo,
    /// redo, versions, branches and automatic snapshots are refused.
    pub fn shared_read_only(&self) -> bool {
        self.sharing
            .as_ref()
            .is_some_and(|s| s.access() == Access::Read)
    }

    /// An error ([`crate::collab::ReadOnlyShare`]) when
    /// [`Document::shared_read_only`].
    fn ensure_writable(&self) -> anyhow::Result<()> {
        if self.shared_read_only() {
            return Err(crate::collab::ReadOnlyShare.into());
        }
        Ok(())
    }

    pub fn sharing_mut(&mut self) -> Option<&mut Sharing> {
        self.sharing.as_mut()
    }

    /// File ▸ Collaborate ▸ Work Offline: the link closes (what is left
    /// goes out, [`Closing::wait`] for it at exit); edits stay here until
    /// [`Document::work_online`], which reconnects and summarizes what
    /// merged meanwhile.
    pub fn work_offline(&mut self) -> Option<Closing> {
        let sharing = self.sharing.as_mut()?;
        // Read-only stays read-only while offline (spec 7.3).
        sharing.last_access = sharing.access();
        let connection = sharing.connection.take()?;
        let mut guard = self.versions.lock();
        let versions = &mut *guard;
        let closing = connection.close(&mut ProjectDocs::with_lines(
            &mut self.project.stage,
            &mut versions.history,
            &versions.line,
            &mut self.lines,
        ));
        drop(guard);
        sharing.conflicts.connection_lost(&self.project.stage);
        sharing.online = false;
        sharing.pending_download = false;
        sharing.upload_too_large = false;
        // From here on edits are only here; what the link did not take
        // already is too.
        self.mark_synced(closing.unsynced());
        Some(closing)
    }

    /// Back from working offline: the link reconnects.
    pub fn work_online(&mut self) {
        let author = self.author.clone();
        if let Some(sharing) = self.sharing.as_mut()
            && sharing.connection.is_none()
        {
            sharing.connection = Some(connect(
                &sharing.target,
                sharing.client.clone(),
                sharing.wake.clone(),
                &author,
            ));
        }
    }

    /// Shared, and working offline.
    pub fn is_offline(&self) -> bool {
        self.sharing
            .as_ref()
            .is_some_and(|s| s.connection.is_none())
    }

    /// Stop sharing: what is still to send goes out on a background thread
    /// ([`Document::keep_closing`] it). What did not get to the folder or hub
    /// ([`Closing::unsynced`], or every edit since Work Offline) stays an
    /// unsaved change.
    pub fn stop_sharing(&mut self) -> Option<Closing> {
        let closing = self.close_link();
        // Working offline there was no link: the saved state Work Offline
        // left stays (the edits since are only here).
        if let Some(closing) = &closing {
            self.mark_synced(closing.unsynced());
        }
        closing
    }

    /// The project is not shared any more: its link (if not working
    /// offline) closes, what is still to send going out on a background
    /// thread. What counts as saved is left as it is.
    fn close_link(&mut self) -> Option<Closing> {
        let sharing = self.sharing.take()?;
        *self.local_events.lock().unwrap() = None;
        let mut guard = self.versions.lock();
        let versions = &mut *guard;
        sharing.connection.map(|connection| {
            connection.close(&mut ProjectDocs::with_lines(
                &mut self.project.stage,
                &mut versions.history,
                &versions.line,
                &mut self.lines,
            ))
        })
    }

    /// Keep a closing link until it is done: [`Document::reap_closings`]
    /// tells when it fails, [`Document::wait_closings`] waits for it before
    /// quitting. `open`: it is the open project's link, so a failure leaves
    /// the project with unsaved changes (until it is saved).
    pub fn keep_closing(&mut self, closing: Option<Closing>, open: bool) {
        let name = self.display_name();
        self.keep_closing_as(closing, name, open);
    }

    /// [`Document::keep_closing`] under the name of the project it belonged
    /// to.
    fn keep_closing_as(&mut self, closing: Option<Closing>, name: String, open: bool) {
        if let Some(closing) = closing {
            self.closings.push(Leaving {
                name,
                closing,
                open,
                waited: false,
            });
        }
    }

    /// Some link is still closing.
    pub fn has_closings(&self) -> bool {
        !self.closings.is_empty()
    }

    /// Wait until every closing link is done, at most until `deadline` (one
    /// deadline for all of them). Each link is waited for once: a link
    /// quitting already waited for (and asked about) is not waited for again
    /// when Quit runs again with the answer, nor at exit.
    pub fn wait_closings(&mut self, deadline: Instant) {
        for leaving in self.closings.iter_mut().filter(|l| !l.waited) {
            leaving
                .closing
                .wait(deadline.saturating_duration_since(Instant::now()));
            leaving.waited = true;
        }
    }

    /// The open project's own link is still closing and nothing saved the
    /// project since: its last edits may not have arrived yet (they are
    /// still here).
    pub fn open_closing(&self) -> bool {
        self.closings.iter().any(|l| l.open)
    }

    /// The projects whose links are still closing.
    pub fn closing_names(&self) -> Vec<String> {
        self.closings.iter().map(|l| l.name.clone()).collect()
    }

    /// Drop the links that are done; a message for each that failed (spec
    /// 7.7: the last edits may not have arrived). A failure of the open
    /// project's link leaves it with unsaved changes: the title shows `*`,
    /// auto-save keeps a copy and closing asks to save.
    pub fn reap_closings(&mut self) -> Vec<String> {
        let mut failed = Vec::new();
        let mut unsaved = false;
        self.closings
            .retain_mut(|leaving| match leaving.closing.try_result() {
                None => true,
                Some(Ok(())) => false,
                Some(Err(error)) => {
                    tracing::warn!("closing the shared link of {}: {error}", leaving.name);
                    unsaved |= leaving.open;
                    failed.push(tr(crate::collab::CLOSE_FAILED).replace("{file}", &leaving.name));
                    false
                }
            });
        self.closed_unsynced |= unsaved;
        failed
    }

    /// Saves that moved the project out of its shared folder since the last
    /// call.
    pub fn take_left(&mut self) -> Vec<LeftFolder> {
        std::mem::take(&mut self.left)
    }

    /// After a save: if it moved the project out of the folder it is shared
    /// through (Save As, Increment and Save, Save As over another project,
    /// an AE project), the project at its new place is not shared and its
    /// link to the old folder closes, so edits from now on are not sent to
    /// the others (and the new folder gets them only when saved, as any
    /// project). What counts as saved is left as the save made it. A hub
    /// link and a save into the same folder keep sharing.
    fn leave_moved_folder(&mut self, offline: OfflineUnsent) {
        let Some(SharedPlace::Folder(folder)) = self.sharing.as_ref().map(|s| s.place.clone())
        else {
            return;
        };
        if self.location().is_some_and(|l| same_path(l, &folder)) {
            return;
        }
        let closing = self.close_link();
        let unsynced = closing.as_ref().map_or(&[][..], Closing::unsynced);
        let unsent = offline.edits || !unsynced.is_empty();
        let versions_unsent = offline.versions || unsynced.contains(&DocKey::History);
        // Only a project folder has a place for versions.
        let versions_dropped = versions_unsent && !self.location().is_some_and(Path::is_dir);
        // Named after the folder it went to, not the project's new name.
        let name = folder.file_name().map_or_else(
            || folder.display().to_string(),
            |n| n.to_string_lossy().into_owned(),
        );
        self.keep_closing_as(closing, name, false);
        self.left.push(LeftFolder {
            folder,
            unsent,
            versions_dropped,
        });
    }

    /// What working offline kept from the shared folder, read before a save
    /// marks it saved.
    fn offline_unsent(&self) -> OfflineUnsent {
        if !self.is_offline() {
            return OfflineUnsent::default();
        }
        OfflineUnsent {
            edits: self.is_dirty(),
            versions: self.versions.lock().unsaved(),
        }
    }

    /// Exchange edits with the shared folder (call when woken, and about
    /// once a second). A sublayer a collaborator created joins the stack at
    /// its bottom (stacks are not shared, spec 2.5).
    ///
    /// Our edits since the last pump go to the conflict tracker first; after
    /// the pump it says which of them someone else's met. Leaving `Online`
    /// marks the project offline; once back online and caught up, the merge
    /// of what happened meanwhile comes out to be summarized.
    pub fn pump_sync(&mut self) -> Option<SyncPump> {
        let sharing = self.sharing.as_mut()?;
        let events = self
            .local_events
            .lock()
            .unwrap()
            .as_mut()
            .map(std::mem::take)
            .unwrap_or_default();
        let mut notices = Vec::new();
        for event in &events {
            notices.extend(sharing.conflicts.observe(&self.project.stage, event));
        }
        let Some(connection) = sharing.connection.as_mut() else {
            // Working offline: the edits wait for the summary.
            return Some(SyncPump {
                outcome: ConnectionOutcome::default(),
                notices,
                merge: None,
                branch_gone: false,
            });
        };
        // Every line of the project and its versions (named and automatic,
        // everyone's).
        let mut guard = self.versions.lock();
        let versions = &mut *guard;
        let mut docs = ProjectDocs::with_lines(
            &mut self.project.stage,
            &mut versions.history,
            &versions.line,
            &mut self.lines,
        );
        let mut outcome = connection.pump(&mut docs);
        if connection.access() != Access::Unknown {
            sharing.last_access = connection.access();
        }
        let online = connection.is_online();
        let hub = online && matches!(sharing.place, SharedPlace::Hub { .. });
        let pending = hub && !connection.behind(&docs).is_empty();
        let too_large = hub && !connection.session().too_large(&docs).is_empty();
        outcome.status_changed |=
            pending != sharing.pending_download || too_large != sharing.upload_too_large;
        sharing.pending_download = pending;
        sharing.upload_too_large = too_large;
        if sharing.online && !online {
            sharing.conflicts.connection_lost(&self.project.stage);
        }
        sharing.online = online;
        let caught_up = online
            && sharing.conflicts.offline_since().is_some()
            && connection.session().is_caught_up(&ProjectDocs::with_lines(
                &mut self.project.stage,
                &mut versions.history,
                &versions.line,
                &mut self.lines,
            ));
        // Branches someone made or deleted, sublayers added to them.
        let refreshed =
            self.lines
                .refresh(&versions.history, &versions.line, &mut self.project.stage);
        drop(guard);
        let branch_gone = match refreshed {
            Ok(r) => r.active_removed,
            Err(error) => {
                tracing::warn!("branches: {error}");
                false
            }
        };
        let mut merge = None;
        if caught_up && let Some(done) = sharing.conflicts.caught_up_detached(&self.project.stage) {
            notices.extend(done.notices);
            merge = Some(done.merge);
        } else {
            notices.extend(sharing.conflicts.check(&self.project.stage));
        }
        for doc in &outcome.unknown_docs {
            if let DocKey::Sublayer(id) = doc
                && self.project.stage.sublayer(id).is_none()
                && let Err(error) = self
                    .project
                    .stage
                    .insert_sublayer(bae_model::Sublayer::new(id.clone()), usize::MAX)
            {
                tracing::warn!("collaborator's sublayer {id}: {error}");
            }
        }
        if branch_gone && let Err(error) = self.switch_line(&Line::Main) {
            tracing::warn!("back to the main line: {error:#}");
        }
        Some(SyncPump {
            outcome,
            notices,
            merge,
            branch_gone,
        })
    }

    /// Subscribe the History panel, the conflict tracker's queue and the
    /// last edited property to the stage being edited.
    fn watch_history(&mut self) {
        let stage = &mut self.project.stage;
        if let Some(log) = self.history.clone() {
            self.watching
                .push(stage.subscribe(move |event| log.record(event)));
        }
        // Local edits, undo and redo for the conflict tracker (while shared).
        let queue = self.local_events.clone();
        self.watching.push(stage.subscribe(move |event| {
            if event.origin != bae_model::EventOrigin::Remote
                && event.origin != bae_model::EventOrigin::Stack
                && let Some(events) = queue.lock().unwrap().as_mut()
            {
                events.push(event.clone());
            }
        }));
        let edited = self.edited.clone();
        let me = self.author.clone();
        self.watching.push(stage.subscribe(move |event| {
            if event.origin == bae_model::EventOrigin::Remote || event.author.as_ref() != Some(&me)
            {
                return;
            }
            let last = event.changes.iter().rev().find_map(|c| match c {
                bae_model::Change::AttrChanged { path, attr, .. } => Some((path, attr)),
                _ => None,
            });
            if let Some((path, attr)) = last {
                *edited.lock().unwrap() =
                    Some((path.clone(), attr.clone(), std::time::Instant::now()));
            }
        }));
    }

    /// Undo [`Document::watch_history`] (the stage goes idle).
    fn unwatch(&mut self) {
        for id in self.watching.drain(..) {
            self.project.stage.unsubscribe(id);
        }
    }

    /// The property the local user changed within `within`.
    pub fn edited(&self, within: std::time::Duration) -> Option<(bae_model::PrimPath, String)> {
        self.edited
            .lock()
            .unwrap()
            .as_ref()
            .filter(|(.., at)| at.elapsed() <= within)
            .map(|(path, attr, _)| (path.clone(), attr.clone()))
    }
}

/// The project's branches for agents (`branch.*` over MCP).
impl bae_agent::Branches for Document {
    fn branches(&self) -> serde_json::Value {
        let v = self.versions.lock();
        let lines: Vec<serde_json::Value> = std::iter::once(serde_json::json!({
            "id": "",
            "name": bae_ui_collab::line_name(&v.history, &Line::Main),
        }))
        .chain(v.history.branches().into_iter().map(|b| {
            serde_json::json!({
                "id": b.id.as_str(),
                "name": b.name,
                "note": b.note,
                "author": b.author.as_str(),
                "created_ms": b.created_ms,
                "from": b.from.branch().map_or("", BranchId::as_str),
                "from_version": b.from_checkpoint.map(|c| c.0),
            })
        }))
        .collect();
        let merges: Vec<serde_json::Value> = v
            .history
            .merges()
            .into_iter()
            .map(|m| {
                serde_json::json!({
                    "source": m.source.branch().map_or("", BranchId::as_str),
                    "target": m.target.branch().map_or("", BranchId::as_str),
                    "author": m.author.as_str(),
                    "at_ms": m.at_ms,
                    "before": m.before.0,
                })
            })
            .collect();
        serde_json::json!({
            "editing": v.line.branch().map_or("", BranchId::as_str),
            "lines": lines,
            "merges": merges,
        })
    }

    fn create_branch(
        &mut self,
        name: &str,
        note: &str,
        from: Option<&str>,
    ) -> Result<serde_json::Value, String> {
        let from = from.map(|id| CheckpointId(id.to_owned()));
        let line = Document::create_branch(self, name, note, from.as_ref())
            .map_err(|e| format!("{e:#}"))?;
        Ok(serde_json::json!({ "branch": line.branch().map(BranchId::as_str), "editing": true }))
    }

    fn switch_branch(&mut self, line: &str) -> Result<serde_json::Value, String> {
        let to = crate::collab::line_of(line).map_err(|e| format!("{e:#}"))?;
        if !self.versions.lock().history.lines().contains(&to) {
            return Err(format!("no branch {line}; see branch_list"));
        }
        self.switch_line(&to).map_err(|e| format!("{e:#}"))?;
        Ok(serde_json::json!({ "editing": line }))
    }

    fn merge_branch(
        &mut self,
        source: &str,
        target: Option<&str>,
        keep: bae_sync::Prefer,
    ) -> Result<serde_json::Value, String> {
        let error = |e: anyhow::Error| format!("{e:#}");
        let source = crate::collab::line_of(source).map_err(error)?;
        let (target, name) = {
            let v = self.versions.lock();
            let target = match target {
                Some(t) => crate::collab::line_of(t).map_err(error)?,
                None => source
                    .branch()
                    .and_then(|b| v.history.branch(b))
                    .map(|b| b.from)
                    .ok_or("give target: the main line did not branch from anything")?,
            };
            for line in [&source, &target] {
                if !v.history.lines().contains(line) {
                    return Err("no such branch; see branch_list".into());
                }
            }
            (target, bae_ui_collab::line_name(&v.history, &source))
        };
        if source == target {
            return Err("source and target are the same line".into());
        }
        let [theirs, ours] = self.line_readers([&source, &target]).map_err(error)?;
        let (theirs, ours) = (
            theirs().map_err(|e| e.to_string())?,
            ours().map_err(|e| e.to_string())?,
        );
        let label = format!("{MERGE_LABEL}“{name}”");
        let prepared = bae_sync::prepare_merge(&theirs, &source, &ours, keep, &self.author, &label)
            .map_err(|e| e.to_string())?;
        if prepared.is_empty() {
            return Ok(serde_json::json!({ "merged": false, "why": "nothing new to merge" }));
        }
        let report = prepared.report.clone();
        self.merge(prepared, &target, &name).map_err(error)?;
        let conflicts: Vec<serde_json::Value> = report
            .conflicts
            .iter()
            .map(|c| {
                let (kind, attr) = match &c.kind {
                    bae_sync::ConflictKind::Value { attr, .. } => ("value", Some(attr.as_str())),
                    bae_sync::ConflictKind::Moved { .. } => ("moved", None),
                    bae_sync::ConflictKind::RemovedOnTarget => ("deleted_in_target", None),
                    bae_sync::ConflictKind::RemovedOnSource => ("deleted_in_source", None),
                };
                serde_json::json!({
                    "path": c.path.as_str(),
                    "attr": attr,
                    "kind": kind,
                    "kept": match c.kept {
                        bae_sync::Prefer::Source => "source",
                        bae_sync::Prefer::Target => "target",
                    },
                })
            })
            .collect();
        Ok(serde_json::json!({
            "merged": true,
            "editing": target.branch().map_or("", BranchId::as_str),
            "changed_prims": report.changes.len(),
            "conflicts": conflicts,
            "added_sublayers": report.added_sublayers.iter().map(|s| s.as_str()).collect::<Vec<_>>(),
        }))
    }
}

/// An undo label as the Edit menu shows it: a restored version's ("revert
/// to <name>", `bae-sync`'s) as "Restore “<name>”".
fn shown_label(label: &str) -> String {
    if let Some(name) = label.strip_prefix(MERGE_LABEL) {
        return tr("Merge “{name}”").replace("{name}", name.trim_matches(['“', '”']));
    }
    match label.strip_prefix("revert to ") {
        Some(rest) if rest.starts_with("automatic snapshot ") => {
            tr("Restore Automatic Snapshot").to_owned()
        }
        Some(name) => tr("Restore “{name}”").replace("{name}", name),
        None => label.to_owned(),
    }
}

/// Start of a merge's undo label (`merge “<source>”`; the Edit menu shows
/// it localized).
pub const MERGE_LABEL: &str = "merge ";

/// A pinned copy of a line, built on the thread that calls it.
pub type LineReader = Box<dyn FnOnce() -> Result<Stage, bae_sync::SyncError> + Send>;

fn is_undo(id: &str) -> bool {
    id == ids::UNDO || id == ids::REDO
}

/// The project as of a [`Document::crash_snapshot`], to be written on any
/// thread.
pub struct CrashSnapshot {
    read: Box<dyn FnOnce() -> bae_model::Result<Stage> + Send>,
    manifest: bae_model::ProjectManifest,
}

impl CrashSnapshot {
    /// Writes the project to `target` (a `.bae` folder; one already there is
    /// replaced).
    pub fn save(self, target: &Path) -> anyhow::Result<()> {
        let context = || target.display().to_string();
        let mut project = Project::from_stage((self.read)()?);
        project.manifest = self.manifest;
        if let Some(dir) = target.parent().filter(|d| !d.as_os_str().is_empty()) {
            fs::create_dir_all(dir).with_context(context)?;
        }
        let _ = fs::remove_dir_all(target);
        project.save_as(target).with_context(context)?;
        Ok(())
    }
}

/// The project a path names: the folder of a `project.json` picked inside a `.bae`
/// folder, otherwise the path itself.
pub fn project_path(path: &Path) -> PathBuf {
    match path.parent() {
        Some(dir) if path.file_name().is_some_and(|n| n == MANIFEST) && path.is_file() => {
            dir.to_owned()
        }
        _ => path.to_owned(),
    }
}

/// Whether `path` names a single-file package (the model's rule: exactly the
/// `.baez` extension; `files` lower-cases chosen extensions first).
pub(crate) fn is_baez(path: &Path) -> bool {
    path.extension().is_some_and(|e| e == BAEZ)
}

/// Two paths name the same file or folder (symlinks and `..` resolved).
pub(crate) fn same_path(a: &Path, b: &Path) -> bool {
    a == b
        || matches!(
            (fs::canonicalize(a), fs::canonicalize(b)),
            (Ok(a), Ok(b)) if a == b
        )
}

/// A hidden sibling of `target` for temporary work (`.<name>.<what>-<pid>`).
fn sibling(target: &Path, what: &str) -> PathBuf {
    let name = target
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    target.with_file_name(format!(".{name}.{what}-{}", std::process::id()))
}

/// A `/`-separated entry name as a relative native path.
fn native(name: &str) -> PathBuf {
    name.split('/').collect()
}

/// A scratch folder next to a save target (same volume), removed when dropped.
struct Staging(PathBuf);

impl Staging {
    fn next_to(target: &Path) -> std::io::Result<Self> {
        let name = target
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let dir = target.with_file_name(format!(".{name}.saving-{}", std::process::id()));
        fs::create_dir_all(&dir)?;
        Ok(Staging(dir))
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for Staging {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// `user:<login>` from the environment, `user:local` if unknown.
fn local_author() -> AuthorId {
    let login = std::env::var("USER")
        .or_else(|_| std::env::var("USERNAME"))
        .unwrap_or_default();
    AuthorId::new(&format!("user:{login}"))
        .ok()
        .filter(|_| !login.is_empty())
        .unwrap_or_else(|| AuthorId::new("user:local").unwrap_or_else(|_| AuthorId::system()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn create(doc: &mut Document, path: &str) {
        let inv = Invocation::with_params(
            "prim.create",
            serde_json::json!({ "path": path, "prim_type": "Comp" }),
        );
        match doc.run(&inv) {
            Outcome::Changed => {}
            other => panic!("prim.create {path}: {other:?}"),
        }
    }

    fn has(doc: &Document, path: &str) -> bool {
        doc.stage().prim(&path.parse().unwrap()).is_some()
    }

    /// Pumps both shared documents until `done` (a minute at most).
    fn sync_until(a: &mut Document, b: &mut Document, done: impl Fn(&Document, &Document) -> bool) {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
        while !done(a, b) {
            assert!(
                std::time::Instant::now() < deadline,
                "the shared documents did not converge"
            );
            a.pump_sync();
            b.pump_sync();
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
    }

    fn rename(doc: &mut Document, path: &str, name: &str) {
        let inv = Invocation::with_params(
            "attr.set",
            serde_json::json!({"path": path, "attr": "name",
                "value": {"type": "string", "value": name}}),
        );
        assert!(matches!(doc.run(&inv), Outcome::Changed));
    }

    fn name_of(doc: &Document, path: &str) -> String {
        bae_motion::query::display_name_of(doc.stage(), &path.parse().unwrap())
    }

    /// Two people change the same property at the same time: one is told
    /// their value was replaced, the other that theirs is used.
    #[test]
    fn simultaneous_edits_are_told_to_both() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("Shared.bae");
        let wake: Arc<dyn Fn() + Send + Sync> = Arc::new(|| {});
        let mut alice = Document::new(None);
        create(&mut alice, "/Comp1");
        alice.save_as(&path).unwrap();
        alice
            .share(ClientId::new("alice").unwrap(), wake.clone())
            .unwrap();
        let mut bob = Document::new(None);
        bob.open(&path).unwrap();
        bob.share(ClientId::new("bob").unwrap(), wake).unwrap();
        sync_until(&mut alice, &mut bob, |a, b| {
            a.sharing().unwrap().connection().unwrap().is_online()
                && b.sharing().unwrap().connection().unwrap().is_online()
        });

        rename(&mut alice, "/Comp1", "Alice's");
        rename(&mut bob, "/Comp1", "Bob's");
        let mut outcomes = Vec::new();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
        while outcomes.len() < 2 || name_of(&alice, "/Comp1") != name_of(&bob, "/Comp1") {
            assert!(
                std::time::Instant::now() < deadline,
                "no notices: {outcomes:?}"
            );
            for doc in [&mut alice, &mut bob] {
                let pumped = doc.pump_sync().unwrap();
                for edit in &pumped.notices {
                    let text = bae_ui_collab::notice_text(doc.stage(), edit, doc.author());
                    assert!(!text.is_empty());
                    outcomes.push(edit.outcome);
                }
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        outcomes.sort_by_key(|o| format!("{o:?}"));
        assert_eq!(
            outcomes,
            [
                bae_sync::ConflictOutcome::Kept,
                bae_sync::ConflictOutcome::Overridden
            ]
        );
        for doc in [&mut alice, &mut bob] {
            doc.stop_sharing()
                .unwrap()
                .wait(std::time::Duration::from_secs(10));
        }
    }

    #[test]
    fn working_online_does_not_recreate_a_missing_share() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("Shared.bae");
        let mut doc = Document::new(None);
        doc.save_as(&path).unwrap();
        doc.share(ClientId::new("alice").unwrap(), Arc::new(|| {}))
            .unwrap();
        let mut other = Document::new(None);
        let online = |d: &Document| d.sharing().unwrap().connection().unwrap().is_online();
        sync_until(&mut doc, &mut other, |d, _| online(d));
        let mut closing = doc.work_offline().unwrap();
        assert!(matches!(
            closing.wait(std::time::Duration::from_secs(10)),
            Some(Ok(()))
        ));
        std::fs::rename(&path, dir.path().join("Unmounted.bae")).unwrap();
        std::fs::create_dir(&path).unwrap();
        doc.work_online();
        sync_until(&mut doc, &mut other, |d, _| {
            let state = d.sharing().unwrap().connection().unwrap().status().state;
            assert!(!online(d));
            matches!(state, bae_sync::ConnectionState::Offline { .. })
        });
        assert!(std::fs::read_dir(&path).unwrap().next().is_none());
        doc.stop_sharing()
            .unwrap()
            .wait(std::time::Duration::from_secs(10));
    }

    /// Work Offline, edit, Work Online: what merged meanwhile is
    /// summarized (Alice's offline rename kept, Bob's rename merged).
    #[test]
    fn working_offline_then_online_summarizes_the_merge() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("Shared.bae");
        let wake: Arc<dyn Fn() + Send + Sync> = Arc::new(|| {});
        let mut alice = Document::new(None);
        create(&mut alice, "/Comp1");
        create(&mut alice, "/Comp2");
        alice.save_as(&path).unwrap();
        alice
            .share(ClientId::new("alice").unwrap(), wake.clone())
            .unwrap();
        let mut bob = Document::new(None);
        bob.open(&path).unwrap();
        bob.share(ClientId::new("bob").unwrap(), wake.clone())
            .unwrap();
        let online = |d: &Document| d.sharing().unwrap().connection().unwrap().is_online();
        sync_until(&mut alice, &mut bob, |a, b| online(a) && online(b));

        let mut closing = alice.work_offline().unwrap();
        assert!(matches!(
            closing.wait(std::time::Duration::from_secs(10)),
            Some(Ok(()))
        ));
        assert!(alice.is_offline() && !alice.is_dirty());
        rename(&mut alice, "/Comp1", "Alice offline");
        assert!(alice.is_dirty());
        rename(&mut bob, "/Comp2", "Bob's");

        // Bob's link can accept the rename before its I/O thread publishes it.
        // Wait for a peer to read it from the folder before Alice's first scan.
        let mut carol = Document::new(None);
        carol.open(&path).unwrap();
        carol.share(ClientId::new("carol").unwrap(), wake).unwrap();
        sync_until(&mut bob, &mut carol, |b, c| {
            !b.is_dirty() && name_of(c, "/Comp2") == "Bob's"
        });
        assert_eq!(name_of(&alice, "/Comp2"), "Comp2");

        alice.work_online();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
        let merge = loop {
            assert!(
                std::time::Instant::now() < deadline,
                "no merge after Work Online"
            );
            bob.pump_sync();
            if let Some(merge) = alice.pump_sync().unwrap().merge {
                break merge;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        };
        let summary = merge.summarize().unwrap();
        assert!(
            summary
                .kept
                .iter()
                .any(|e| e.path.as_str() == "/Comp1" && e.attr == "name"),
            "{summary:?}"
        );
        assert!(
            summary
                .merged
                .iter()
                .any(|d| d.path.as_str() == "/Comp2" && d.attrs.iter().any(|a| a == "name")),
            "{summary:?}"
        );
        assert_eq!(name_of(&alice, "/Comp2"), "Bob's");
        sync_until(&mut alice, &mut bob, |_, b| {
            name_of(b, "/Comp1") == "Alice offline"
        });
        for doc in [&mut alice, &mut bob, &mut carol] {
            doc.stop_sharing()
                .unwrap()
                .wait(std::time::Duration::from_secs(10));
        }
    }

    /// On a shared project everyone sees everyone's named versions and
    /// automatic snapshots; restoring one is one undo step; a version can
    /// be looked at read-only.
    #[test]
    fn shared_versions_reach_everyone_and_restore_in_one_step() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("Shared.bae");
        let wake: Arc<dyn Fn() + Send + Sync> = Arc::new(|| {});
        let mut alice = Document::new(None);
        create(&mut alice, "/Comp1");
        alice.save_as(&path).unwrap();
        alice
            .share(ClientId::new("alice").unwrap(), wake.clone())
            .unwrap();
        let mut bob = Document::new(None);
        bob.open(&path).unwrap();
        bob.share(ClientId::new("bob").unwrap(), wake).unwrap();

        create(&mut alice, "/Comp2");
        alice.create_version("Client v1", "first cut").unwrap();
        create(&mut alice, "/Comp3");
        let named = |d: &Document| d.versions().lock().history.named_checkpoints(&Line::Main);
        sync_until(&mut alice, &mut bob, |_, b| {
            has(b, "/Comp3") && named(b).len() == 1
        });
        let v1 = named(&bob).remove(0);
        assert_eq!(
            (v1.name.as_str(), v1.note.as_str()),
            ("Client v1", "first cut")
        );
        assert_eq!(&v1.author, alice.author());

        bob.view_version(&v1.id, "Client v1").unwrap();
        assert!(has(&bob, "/Comp2") && !has(&bob, "/Comp3"));
        assert!(bob.title().contains("Client v1"));
        let edit = Invocation::with_params(
            "prim.create",
            serde_json::json!({ "path": "/Nope", "prim_type": "Comp" }),
        );
        assert!(matches!(bob.run(&edit), Outcome::ReadOnly));
        bob.return_to_current();
        assert!(has(&bob, "/Comp3"));

        assert!(bob.restore_version(&v1.id).unwrap());
        assert!(!has(&bob, "/Comp3"));
        assert_eq!(bob.undo_state().0.as_deref(), Some("Restore “Client v1”"));
        assert!(matches!(
            bob.run(&Invocation::new(ids::UNDO)),
            Outcome::Changed
        ));
        assert!(has(&bob, "/Comp3"));

        // Bob's automatic snapshot reaches Alice.
        bob.versions().lock().auto.interval = std::time::Duration::ZERO;
        bob.tick_versions(std::time::Instant::now());
        create(&mut bob, "/Comp4");
        bob.tick_versions(std::time::Instant::now());
        sync_until(&mut alice, &mut bob, |a, _| {
            !a.versions()
                .lock()
                .history
                .auto_snapshots(&Line::Main)
                .is_empty()
        });
        for doc in [&mut alice, &mut bob] {
            let mut closing = doc.stop_sharing().unwrap();
            assert!(matches!(
                closing.wait(std::time::Duration::from_secs(10)),
                Some(Ok(()))
            ));
        }
    }

    /// A project's versions are saved with it and read back when it opens.
    #[test]
    fn versions_are_saved_with_the_project() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("Film.bae");
        let mut doc = Document::new(None);
        create(&mut doc, "/Comp1");
        doc.save_as(&path).unwrap();
        doc.create_version("Before notes", "").unwrap();
        assert!(doc.is_dirty());
        doc.save().unwrap();
        assert!(!doc.is_dirty());
        let mut reopened = Document::new(None);
        reopened.open(&path).unwrap();
        let named = reopened
            .versions()
            .lock()
            .history
            .named_checkpoints(&Line::Main);
        assert_eq!(named.len(), 1);
        assert_eq!(named[0].name, "Before notes");
    }

    /// Work out a merge as the merge dialog's worker does.
    fn prepare(
        doc: &Document,
        source: &Line,
        target: &Line,
        name: &str,
    ) -> bae_sync::PreparedMerge {
        let [theirs, ours] = doc.line_readers([source, target]).unwrap();
        let label = format!("{MERGE_LABEL}“{name}”");
        bae_sync::prepare_merge(
            &theirs().unwrap(),
            source,
            &ours().unwrap(),
            bae_sync::Prefer::Source,
            doc.author(),
            &label,
        )
        .unwrap()
    }

    /// A branch one person makes on a shared project reaches the other, who
    /// can work on it too; merging it into the main line reaches everyone,
    /// and Edit ▸ Undo right after takes the merge back.
    #[test]
    fn branches_reach_everyone_and_merge_with_one_undo() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("Shared.bae");
        let wake: Arc<dyn Fn() + Send + Sync> = Arc::new(|| {});
        let mut alice = Document::new(None);
        create(&mut alice, "/Comp1");
        alice.save_as(&path).unwrap();
        alice
            .share(ClientId::new("alice").unwrap(), wake.clone())
            .unwrap();
        let mut bob = Document::new(None);
        bob.open(&path).unwrap();
        bob.share(ClientId::new("bob").unwrap(), wake).unwrap();

        let line = alice.create_branch("Client A", "", None).unwrap();
        assert_eq!(alice.line(), line);
        assert!(alice.title().contains("Client A"));
        rename(&mut alice, "/Comp1", "Client cut");
        let on_branch = |d: &Document| {
            d.versions().lock().history.branches().len() == 1
                && d.lines.stage(&line).is_some_and(|s| {
                    bae_motion::query::display_name_of(s, &"/Comp1".parse().unwrap())
                        == "Client cut"
                })
        };
        sync_until(&mut alice, &mut bob, |_, b| on_branch(b));
        // Bob stays on the main line until he switches.
        assert_eq!(name_of(&bob, "/Comp1"), "Comp1");
        bob.switch_line(&line).unwrap();
        assert_eq!(name_of(&bob, "/Comp1"), "Client cut");
        create(&mut bob, "/FromBob");
        sync_until(&mut alice, &mut bob, |a, _| has(a, "/FromBob"));

        // Alice merges the branch into the main line, which she edits now.
        let prepared = prepare(&alice, &line, &Line::Main, "Client A");
        assert!(prepared.report.conflicts.is_empty());
        alice.merge(prepared, &Line::Main, "Client A").unwrap();
        assert_eq!(alice.line(), Line::Main);
        assert_eq!(name_of(&alice, "/Comp1"), "Client cut");
        assert!(has(&alice, "/FromBob"));
        assert_eq!(alice.undo_state().0.as_deref(), Some("Merge “Client A”"));

        bob.switch_line(&Line::Main).unwrap();
        // The main line and its merge history sync as separate documents.
        sync_until(&mut alice, &mut bob, |_, b| {
            has(b, "/FromBob") && !b.versions().lock().history.merges().is_empty()
        });
        assert_eq!(name_of(&bob, "/Comp1"), "Client cut");
        let history = bob.versions().lock().history.merges();
        assert_eq!(history.len(), 1);
        assert_eq!(history[0].source, line);
        assert_eq!(history[0].target, Line::Main);

        // Undo takes it back (here and, by sync, at Bob's); Redo brings it.
        assert!(matches!(
            alice.run(&Invocation::new(ids::UNDO)),
            Outcome::Changed
        ));
        assert_eq!(name_of(&alice, "/Comp1"), "Comp1");
        assert!(!has(&alice, "/FromBob"));
        sync_until(&mut alice, &mut bob, |_, b| !has(b, "/FromBob"));
        assert!(matches!(
            alice.run(&Invocation::new(ids::REDO)),
            Outcome::Changed
        ));
        assert!(has(&alice, "/FromBob"));
        for doc in [&mut alice, &mut bob] {
            let mut closing = doc.stop_sharing().unwrap();
            assert!(matches!(
                closing.wait(std::time::Duration::from_secs(10)),
                Some(Ok(()))
            ));
        }
    }

    /// One person shares a project to a hub, another joins it there in a
    /// new project: edits and versions go both ways; a wrong token fails.
    #[test]
    fn two_documents_share_a_project_through_a_hub() {
        let data = tempfile::tempdir().unwrap();
        let mut config = bae_hub::HubConfig::new(data.path());
        config.listen = std::net::SocketAddr::from(([127, 0, 0, 1], 0));
        config.tokens = vec![bae_hub::TokenConfig {
            name: "team".into(),
            token: "team-token-0123456789".into(),
            access: bae_hub::Access::Write,
            projects: None,
        }];
        let hub = bae_hub::start(config).unwrap();
        let address = hub.local_addr().to_string();
        let token = || Some("team-token-0123456789".to_owned());
        let wake: Arc<dyn Fn() + Send + Sync> = Arc::new(|| {});

        let mut alice = Document::new(None);
        create(&mut alice, "/Comp1");
        alice.create_version("v1", "").unwrap();
        alice.share_hub(
            &address,
            "film",
            token(),
            ClientId::new("alice").unwrap(),
            wake.clone(),
        );
        assert!(matches!(
            alice.sharing().unwrap().place,
            SharedPlace::Hub { .. }
        ));
        let mut bob = Document::new(None);
        bob.share_hub(
            &address,
            "film",
            token(),
            ClientId::new("bob").unwrap(),
            wake.clone(),
        );
        let named = |d: &Document| d.versions().lock().history.named_checkpoints(&Line::Main);
        sync_until(&mut alice, &mut bob, |_, b| {
            has(b, "/Comp1") && named(b).len() == 1
        });
        create(&mut bob, "/FromBob");
        sync_until(&mut alice, &mut bob, |a, _| has(a, "/FromBob"));

        let mut carol = Document::new(None);
        carol.share_hub(
            &address,
            "film",
            Some("wrong".into()),
            ClientId::new("carol").unwrap(),
            wake,
        );
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
        loop {
            carol.pump_sync();
            let state = carol
                .sharing()
                .unwrap()
                .connection()
                .unwrap()
                .status()
                .state;
            if let bae_sync::ConnectionState::Failed { failure, .. } = state {
                assert_eq!(failure, bae_sync::Failure::BadToken);
                break;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "no failure: {state:?}"
            );
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        for doc in [&mut alice, &mut bob] {
            let mut closing = doc.stop_sharing().unwrap();
            assert!(matches!(
                closing.wait(std::time::Duration::from_secs(10)),
                Some(Ok(()))
            ));
        }
        hub.shutdown();
    }

    /// #737 E and item 4 (spec 7.5): a project shared read-only with this
    /// user refuses commands, undo, redo, versions, branches, agents' edits
    /// and automatic snapshots, also while working offline; viewing a version
    /// and switching lines stay. `Unknown` is writable, and so is `Write`.
    #[test]
    fn a_read_only_share_refuses_edits_versions_and_snapshots() {
        let dir = tempfile::tempdir().unwrap();
        let mut doc = Document::new(None);
        create(&mut doc, "/Comp1");
        doc.create_version("v1", "").unwrap();
        let Line::Branch(branch) = doc.create_branch("B", "", None).unwrap() else {
            panic!("not a branch");
        };
        doc.switch_line(&Line::Main).unwrap();
        doc.versions().lock().auto.interval = std::time::Duration::ZERO;
        // What the snapshots cover so far; the change after it is due one.
        doc.tick_versions(std::time::Instant::now());
        create(&mut doc, "/Comp2");
        let autos = |d: &Document| {
            d.versions()
                .lock()
                .history
                .auto_snapshots(&Line::Main)
                .len()
        };
        let made = autos(&doc);
        // A folder that is not there: the link never comes up.
        let gone = dir.path().join("Gone.bae");
        doc.start_sharing(
            SharedPlace::Folder(gone.clone()),
            Target::Folder(gone),
            ClientId::new("bob").unwrap(),
            Arc::new(|| {}),
        );
        assert!(!doc.shared_read_only(), "Unknown is writable");
        doc.sharing.as_mut().unwrap().last_access = Access::Read;
        assert!(doc.shared_read_only());

        let history = |d: &Document| d.versions().lock().history.version();
        let before = history(&doc);
        let refused = |outcome: Outcome| matches!(outcome, Outcome::SharedReadOnly);
        let edit = Invocation::with_params(
            "prim.create",
            serde_json::json!({ "path": "/Comp3", "prim_type": "Comp" }),
        );
        assert!(refused(doc.run(&edit)));
        assert!(!has(&doc, "/Comp3"));
        assert!(refused(doc.run(&Invocation::new(ids::UNDO))));
        assert!(refused(doc.run(&Invocation::new(ids::REDO))));
        assert!(has(&doc, "/Comp2"));
        assert_eq!(doc.undo_state(), (None, None));

        let is_refusal =
            |r: anyhow::Result<()>| r.unwrap_err().is::<crate::collab::ReadOnlyShare>();
        let v1 = doc.versions().lock().history.named_checkpoints(&Line::Main)[0]
            .id
            .clone();
        assert!(is_refusal(doc.create_version("v2", "")));
        assert!(is_refusal(doc.rename_version(&v1, "v1b", "")));
        assert!(is_refusal(doc.delete_version(&v1)));
        assert!(is_refusal(doc.restore_version(&v1).map(drop)));
        assert!(is_refusal(doc.create_branch("C", "", None).map(drop)));
        assert!(is_refusal(doc.rename_branch(&branch, "B2", "")));
        assert!(is_refusal(doc.delete_branch(&branch)));
        let error = doc.create_version("v2", "").unwrap_err();
        assert_eq!(
            crate::collab::version_error(&error),
            tr(crate::collab::READ_ONLY_SHARE)
        );
        let agent_refused = doc
            .with_agent_workspace(&bae_agent::Selection::default, |ws| {
                ws.require_writable().is_err()
            })
            .0;
        assert!(agent_refused);
        assert_eq!(doc.tick_versions(std::time::Instant::now()), None);
        assert_eq!(autos(&doc), made);
        assert_eq!(history(&doc), before);

        // Looking around changes nothing synced.
        doc.view_version(&v1, "v1").unwrap();
        doc.return_to_current();
        doc.switch_line(&Line::Branch(branch.clone())).unwrap();
        doc.switch_line(&Line::Main).unwrap();

        // Working offline keeps it read-only; Stop Sharing lifts it.
        let closing = doc.work_offline();
        doc.keep_closing(closing, true);
        assert!(doc.shared_read_only() && refused(doc.run(&edit)));
        doc.work_online();
        assert!(doc.shared_read_only());
        doc.sharing.as_mut().unwrap().last_access = Access::Write;
        assert!(!doc.shared_read_only());
        assert!(matches!(doc.run(&edit), Outcome::Changed));
        doc.tick_versions(std::time::Instant::now());
        assert!(autos(&doc) > made);
        doc.sharing.as_mut().unwrap().last_access = Access::Read;
        let closing = doc.stop_sharing();
        doc.keep_closing(closing, true);
        assert!(!doc.shared_read_only());
        create(&mut doc, "/Comp4");
    }

    /// #737 E: on a read-only share scripts still run, so their windows,
    /// panels and requests keep answering, but they change nothing.
    #[test]
    fn a_read_only_share_runs_scripts_that_change_nothing() {
        let mut builder = bae_app::AppBuilder::new();
        builder.add_module(bae_ui_motion::MotionUiModule);
        let app = builder.build();
        let mut doc = Document::new(None);
        doc.add_module_commands(&app);
        let dir = tempfile::tempdir().unwrap();
        let gone = dir.path().join("Gone.bae");
        doc.start_sharing(
            SharedPlace::Folder(gone.clone()),
            Target::Folder(gone),
            ClientId::new("bob").unwrap(),
            Arc::new(|| {}),
        );
        doc.sharing.as_mut().unwrap().last_access = Access::Read;
        let script = |source: &str| {
            Invocation::with_params(
                bae_script::RUN_SCRIPT,
                serde_json::json!({ "source": source }),
            )
        };
        let (outcome, output) = doc.run_with_output(&script(r#"$.writeln("read");"#));
        assert!(matches!(outcome, Outcome::Unchanged), "{outcome:?}");
        let report: bae_script::ScriptReport = serde_json::from_value(output).unwrap();
        assert_eq!(report.log, ["read"]);
        let before = doc.stage().revision();
        let (outcome, _) = doc.run_with_output(&script(
            r#"app.project.items.addComp("A", 64, 64, 1, 1, 24);"#,
        ));
        assert!(!matches!(outcome, Outcome::Changed), "{outcome:?}");
        assert_eq!(doc.stage().revision(), before);
        assert_eq!(doc.undo_state(), (None, None));
    }

    /// #737 E (spec 7.5): with a read-only hub token the project comes in
    /// and the others' edits keep coming, but nothing changes it here.
    #[test]
    fn a_read_only_hub_token_reads_but_cannot_edit() {
        let data = tempfile::tempdir().unwrap();
        let mut config = bae_hub::HubConfig::new(data.path());
        config.listen = std::net::SocketAddr::from(([127, 0, 0, 1], 0));
        config.tokens = vec![
            bae_hub::TokenConfig {
                name: "team".into(),
                token: "team-token-0123456789".into(),
                access: bae_hub::Access::Write,
                projects: None,
            },
            bae_hub::TokenConfig {
                name: "viewers".into(),
                token: "view-token-0123456789".into(),
                access: bae_hub::Access::Read,
                projects: None,
            },
        ];
        let hub = bae_hub::start(config).unwrap();
        let address = hub.local_addr().to_string();
        let wake: Arc<dyn Fn() + Send + Sync> = Arc::new(|| {});

        let mut alice = Document::new(None);
        create(&mut alice, "/Comp1");
        alice.share_hub(
            &address,
            "film",
            Some("team-token-0123456789".into()),
            ClientId::new("alice").unwrap(),
            wake.clone(),
        );
        let mut idle = Document::new(None);
        sync_until(&mut alice, &mut idle, |a, _| {
            a.sharing()
                .and_then(Sharing::connection)
                .is_some_and(|c| c.is_online() && !c.status().unsynced)
        });
        let mut bob = Document::new(None);
        bob.share_hub(
            &address,
            "film",
            Some("view-token-0123456789".into()),
            ClientId::new("bob").unwrap(),
            wake,
        );
        sync_until(&mut alice, &mut bob, |_, b| {
            has(b, "/Comp1") && b.shared_read_only()
        });
        let edit = Invocation::with_params(
            "prim.create",
            serde_json::json!({ "path": "/FromBob", "prim_type": "Comp" }),
        );
        assert!(matches!(bob.run(&edit), Outcome::SharedReadOnly));
        assert!(matches!(
            bob.run(&Invocation::new(ids::UNDO)),
            Outcome::SharedReadOnly
        ));
        assert!(
            bob.create_version("v1", "")
                .unwrap_err()
                .is::<crate::collab::ReadOnlyShare>()
        );
        bob.versions().lock().auto.interval = std::time::Duration::ZERO;
        bob.tick_versions(std::time::Instant::now());
        create(&mut alice, "/Comp2");
        sync_until(&mut alice, &mut bob, |_, b| has(b, "/Comp2"));
        assert_eq!(bob.tick_versions(std::time::Instant::now()), None);
        assert!(
            bob.versions()
                .lock()
                .history
                .auto_snapshots(&Line::Main)
                .is_empty()
        );
        assert!(!has(&bob, "/FromBob"));
        // What the link said holds while working offline and while the next
        // link connects.
        let closing = bob.work_offline();
        bob.keep_closing(closing, true);
        assert!(bob.shared_read_only());
        bob.work_online();
        assert!(bob.shared_read_only());
        assert!(matches!(bob.run(&edit), Outcome::SharedReadOnly));
        sync_until(&mut alice, &mut bob, |_, b| {
            b.sharing()
                .and_then(Sharing::connection)
                .is_some_and(Connection::is_online)
        });
        for doc in [&mut alice, &mut bob] {
            let mut closing = doc.stop_sharing().unwrap();
            assert!(matches!(
                closing.wait(std::time::Duration::from_secs(10)),
                Some(Ok(()))
            ));
        }
        hub.shutdown();
    }

    /// Branches are saved with the project and come back when it opens;
    /// saving while on a branch writes the main line as the project.
    #[test]
    fn branches_are_saved_with_the_project() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("Film.bae");
        let mut doc = Document::new(None);
        create(&mut doc, "/Comp1");
        doc.save_as(&path).unwrap();
        let line = doc.create_branch("B", "", None).unwrap();
        create(&mut doc, "/OnBranch");
        assert!(doc.is_dirty());
        doc.save().unwrap();
        assert!(!doc.is_dirty());
        doc.switch_line(&Line::Main).unwrap();
        assert!(!doc.is_dirty());

        let mut reopened = Document::new(None);
        reopened.open(&path).unwrap();
        assert!(!has(&reopened, "/OnBranch"));
        assert!(!reopened.is_dirty());
        reopened.switch_line(&line).unwrap();
        assert!(has(&reopened, "/OnBranch"));
        assert!(!reopened.is_dirty());

        // Deleting it (while on it) goes back to the main line; the next
        // save removes its files.
        let Line::Branch(id) = &line else {
            unreachable!()
        };
        reopened.delete_branch(id).unwrap();
        assert_eq!(reopened.line(), Line::Main);
        reopened.save().unwrap();
        assert!(!path.join("branches").join(id.as_str()).exists());
    }

    /// Someone on another line shows where they are as that line, not as
    /// prims and times of this one.
    #[test]
    fn a_collaborator_on_another_branch_shows_only_the_branch() {
        let mut history = bae_sync::History::new();
        let stage = Stage::new();
        let b = history
            .create_branch(
                &AuthorId::system(),
                "Client A",
                "",
                &Line::Main,
                None,
                &bae_sync::ProjectVersion::current(&stage),
                stage.layer_stack(),
            )
            .unwrap();
        let state = bae_sync::PresenceState {
            name: "Alice".into(),
            selection: vec!["/Comp1".parse().unwrap()],
            line: Some(b.id.clone()),
            ..Default::default()
        };
        let peer = bae_sync::PeerPresence {
            client: ClientId::new("alice").unwrap(),
            state,
        };
        let there = crate::collab::collaborator(peer.clone(), &Line::Branch(b.id), &history);
        assert_eq!(there.selection.len(), 1);
        assert_eq!(there.elsewhere, None);
        let here = crate::collab::collaborator(peer, &Line::Main, &history);
        assert!(here.selection.is_empty());
        assert_eq!(here.elsewhere.as_deref(), Some("Client A"));
    }

    /// What one person on a shared project selects, has open and edits
    /// reaches the other as a collaborator; the property the local user
    /// changed last is what they edit.
    #[test]
    fn collaborators_see_where_each_other_works() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("Shared.bae");
        let wake: Arc<dyn Fn() + Send + Sync> = Arc::new(|| {});
        let mut alice = Document::new(None);
        create(&mut alice, "/Comp1");
        alice.save_as(&path).unwrap();
        alice
            .share(ClientId::new("alice").unwrap(), wake.clone())
            .unwrap();
        let mut bob = Document::new(None);
        bob.open(&path).unwrap();
        bob.share(ClientId::new("bob").unwrap(), wake).unwrap();

        let rename = Invocation::with_params(
            "attr.set",
            serde_json::json!({"path": "/Comp1", "attr": "name",
                "value": {"type": "string", "value": "Main"}}),
        );
        assert!(matches!(alice.run(&rename), Outcome::Changed));
        let comp: bae_model::PrimPath = "/Comp1".parse().unwrap();
        let edited = alice.edited(std::time::Duration::from_secs(10));
        assert_eq!(edited, Some((comp.clone(), "name".to_owned())));
        let state = crate::collab::local_presence(
            alice.author(),
            "Alice",
            egui::Color32::from_rgb(200, 60, 40),
            None,
            edited,
            Some("timeline".to_owned()),
            "motion",
        );
        alice
            .sharing_mut()
            .unwrap()
            .connection_mut()
            .unwrap()
            .set_presence(state);
        sync_until(&mut alice, &mut bob, |_, b| {
            !b.sharing()
                .unwrap()
                .connection()
                .unwrap()
                .presence()
                .is_empty()
        });
        let peer = bob
            .sharing()
            .unwrap()
            .connection()
            .unwrap()
            .presence()
            .remove(0);
        let c = crate::collab::collaborator(peer, &Line::Main, &bob.versions().lock().history);
        assert_eq!(c.name, "Alice");
        assert_eq!(c.color, egui::Color32::from_rgb(200, 60, 40));
        assert!(c.edits(&comp, "name"));
        assert_eq!(c.panel.as_deref(), Some("timeline"));
        for doc in [&mut alice, &mut bob] {
            let mut closing = doc.stop_sharing().unwrap();
            assert!(matches!(
                closing.wait(std::time::Duration::from_secs(10)),
                Some(Ok(()))
            ));
        }
    }

    /// Two BAEs that open the same shared `.bae` folder (File ▸ Collaborate)
    /// see each other's edits; once everything is in the folder neither has
    /// unsaved changes, and stopping sends what is left.
    #[test]
    fn two_documents_sharing_a_folder_see_each_others_edits() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("Shared.bae");
        let wake: Arc<dyn Fn() + Send + Sync> = Arc::new(|| {});
        let mut alice = Document::new(None);
        create(&mut alice, "/Comp1");
        alice.save_as(&path).unwrap();
        alice
            .share(ClientId::new("alice").unwrap(), wake.clone())
            .unwrap();
        let mut bob = Document::new(None);
        bob.open(&path).unwrap();
        bob.share(ClientId::new("bob").unwrap(), wake).unwrap();
        assert!(crate::collab::was_shared(&path));

        create(&mut alice, "/Comp2");
        sync_until(&mut alice, &mut bob, |_, b| has(b, "/Comp2"));
        create(&mut bob, "/Comp3");
        sync_until(&mut alice, &mut bob, |a, _| has(a, "/Comp3"));
        sync_until(&mut alice, &mut bob, |a, b| !a.is_dirty() && !b.is_dirty());
        for doc in [&alice, &bob] {
            assert!(has(doc, "/Comp1") && has(doc, "/Comp2") && has(doc, "/Comp3"));
        }

        // Bob's last edit goes out when he stops; Alice still gets it.
        create(&mut bob, "/Comp4");
        let mut closing = bob.stop_sharing().unwrap();
        assert!(matches!(
            closing.wait(std::time::Duration::from_secs(10)),
            Some(Ok(()))
        ));
        let mut idle = Document::new(None);
        sync_until(&mut alice, &mut idle, |a, _| has(a, "/Comp4"));
        let mut closing = alice.stop_sharing().unwrap();
        assert!(closing.unsynced().is_empty());
        assert!(matches!(
            closing.wait(std::time::Duration::from_secs(10)),
            Some(Ok(()))
        ));
    }

    fn online(doc: &Document) -> bool {
        doc.sharing()
            .and_then(Sharing::connection)
            .is_some_and(Connection::is_online)
    }

    /// Until no link is closing any more (a minute at most): the messages of
    /// those that failed.
    fn reap_all(doc: &mut Document) -> Vec<String> {
        let deadline = Instant::now() + std::time::Duration::from_secs(60);
        let mut failed = Vec::new();
        while doc.has_closings() {
            assert!(
                Instant::now() < deadline,
                "still closing: {:?}",
                doc.closing_names()
            );
            failed.extend(doc.reap_closings());
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        failed
    }

    /// A project saved in `dir/name`, changed and with a version since.
    fn changed_since_saved(dir: &Path, name: &str) -> Document {
        let mut doc = Document::new(None);
        create(&mut doc, "/Comp1");
        doc.save_as(&dir.join(name)).unwrap();
        create(&mut doc, "/Comp2");
        doc.create_version("v1", "").unwrap();
        assert!(doc.project_changed() && doc.versions.lock().unsaved());
        doc
    }

    /// #737 A, #892-1: what a closed link took counts as saved, the
    /// project's lines and its versions (`@history`) decided apart.
    #[test]
    fn a_closed_link_marks_the_lines_and_the_versions_apart() {
        let dir = tempfile::tempdir().unwrap();
        let mut doc = changed_since_saved(dir.path(), "A.bae");
        doc.mark_synced(&[DocKey::History]);
        assert!(!doc.project_changed() && doc.versions.lock().unsaved());

        let mut doc = changed_since_saved(dir.path(), "B.bae");
        doc.mark_synced(&[DocKey::sublayer(&SublayerId::root())]);
        assert!(doc.project_changed() && !doc.versions.lock().unsaved());

        let mut doc = changed_since_saved(dir.path(), "C.bae");
        doc.mark_synced(&[]);
        assert!(!doc.is_dirty());
    }

    /// #737 A: Stop Sharing before the folder took the edits (the link was
    /// still connecting) leaves them unsaved changes, which Save keeps.
    #[test]
    fn stopping_before_the_folder_took_the_edits_keeps_them_unsaved() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("Shared.bae");
        let mut doc = Document::new(None);
        create(&mut doc, "/Comp1");
        doc.save_as(&path).unwrap();
        doc.share(ClientId::new("alice").unwrap(), Arc::new(|| {}))
            .unwrap();
        // No pump: nothing was handed to the link.
        create(&mut doc, "/Comp2");
        let mut closing = doc.stop_sharing().unwrap();
        assert!(
            closing
                .unsynced()
                .iter()
                .any(|d| matches!(d, DocKey::Sublayer(_))),
            "{:?}",
            closing.unsynced()
        );
        assert!(doc.is_dirty());
        assert!(doc.title().ends_with(" *"), "{}", doc.title());
        assert!(matches!(
            closing.wait(std::time::Duration::from_secs(10)),
            Some(Ok(()))
        ));
        doc.save().unwrap();
        assert!(!doc.is_dirty());
        let mut reopened = Document::new(None);
        reopened.open(&path).unwrap();
        assert!(has(&reopened, "/Comp2"));
    }

    /// #892-1: a version the folder did not take stays unsaved after Stop
    /// Sharing (while the project itself is unchanged), and Save keeps it.
    #[test]
    fn a_version_the_folder_did_not_take_stays_unsaved() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("Shared.bae");
        let mut doc = Document::new(None);
        create(&mut doc, "/Comp1");
        doc.save_as(&path).unwrap();
        doc.share(ClientId::new("alice").unwrap(), Arc::new(|| {}))
            .unwrap();
        doc.create_version("Offline cut", "").unwrap();
        let mut closing = doc.stop_sharing().unwrap();
        assert!(closing.unsynced().contains(&DocKey::History));
        assert!(!doc.project_changed());
        assert!(doc.versions.lock().unsaved() && doc.is_dirty());
        closing.wait(std::time::Duration::from_secs(10));
        doc.save().unwrap();
        let mut reopened = Document::new(None);
        reopened.open(&path).unwrap();
        let named = reopened
            .versions
            .lock()
            .history
            .named_checkpoints(&Line::Main);
        assert_eq!(named.len(), 1);
    }

    /// #737 A: Work Offline when synced leaves nothing unsaved; edits and
    /// versions made offline stay unsaved when sharing stops (there is no
    /// link to take them).
    #[test]
    fn stopping_while_working_offline_keeps_the_offline_edits_unsaved() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("Shared.bae");
        let mut doc = Document::new(None);
        create(&mut doc, "/Comp1");
        doc.save_as(&path).unwrap();
        doc.share(ClientId::new("alice").unwrap(), Arc::new(|| {}))
            .unwrap();
        let mut idle = Document::new(None);
        sync_until(&mut doc, &mut idle, |d, _| online(d) && !d.is_dirty());
        let mut closing = doc.work_offline().unwrap();
        assert!(closing.unsynced().is_empty(), "{:?}", closing.unsynced());
        assert!(matches!(
            closing.wait(std::time::Duration::from_secs(10)),
            Some(Ok(()))
        ));
        assert!(!doc.is_dirty());

        create(&mut doc, "/Offline");
        doc.create_version("Offline cut", "").unwrap();
        assert!(doc.stop_sharing().is_none());
        assert!(doc.sharing().is_none());
        assert!(doc.project_changed() && doc.versions.lock().unsaved());
        assert!(doc.is_dirty());
    }

    /// #737 B, #892-2: Save As out of the shared folder (Increment and Save
    /// is one too) leaves it. A copy and a save in place do not. The edit
    /// made just before reaches the others; after it the project is an
    /// unshared one: its edits and versions are saved where it is now, and
    /// the others never get them.
    #[test]
    fn saving_elsewhere_leaves_the_shared_folder() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("Shared.bae");
        let wake: Arc<dyn Fn() + Send + Sync> = Arc::new(|| {});
        let mut alice = Document::new(None);
        create(&mut alice, "/Comp1");
        alice.save_as(&path).unwrap();
        alice
            .share(ClientId::new("alice").unwrap(), wake.clone())
            .unwrap();
        let mut bob = Document::new(None);
        bob.open(&path).unwrap();
        bob.share(ClientId::new("bob").unwrap(), wake).unwrap();
        sync_until(&mut alice, &mut bob, |a, b| online(a) && online(b));

        alice.save_a_copy(&dir.path().join("Copy.bae")).unwrap();
        alice.save().unwrap();
        assert!(alice.sharing().is_some());
        assert!(alice.take_left().is_empty() && !alice.has_closings());

        create(&mut alice, "/Comp2");
        let mine = dir.path().join("Mine.bae");
        alice.save_as(&mine).unwrap();
        assert!(alice.sharing().is_none());
        assert_eq!(alice.location(), Some(mine.as_path()));
        assert!(!alice.is_dirty());
        assert!(!crate::collab::was_shared(&mine));
        assert_eq!(
            alice.take_left(),
            [LeftFolder {
                folder: path.clone(),
                unsent: false,
                versions_dropped: false,
            }]
        );
        assert!(reap_all(&mut alice).is_empty());
        let mut idle = Document::new(None);
        sync_until(&mut bob, &mut idle, |b, _| has(b, "/Comp2"));

        create(&mut alice, "/Comp3");
        assert!(alice.is_dirty() && alice.pump_sync().is_none());
        let create_version = Invocation::with_params(
            bae_ui_collab::ids::CREATE,
            serde_json::json!({ "name": "Mine v1", "note": "" }),
        );
        assert_eq!(
            crate::collab::run_version(&mut alice, &create_version).unwrap(),
            crate::collab::VersionDone::Save
        );
        alice.save().unwrap();
        let mut reopened = Document::new(None);
        reopened.open(&mine).unwrap();
        assert!(has(&reopened, "/Comp3"));
        let named = reopened
            .versions
            .lock()
            .history
            .named_checkpoints(&Line::Main);
        assert!(named.iter().any(|c| c.name == "Mine v1"), "{named:?}");

        for _ in 0..20 {
            bob.pump_sync();
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(!has(&bob, "/Comp3"));
        bob.stop_sharing()
            .unwrap()
            .wait(std::time::Duration::from_secs(10));
    }

    /// #737 B: Save As over another project leaves the shared folder too,
    /// and so does a save while working offline, whose edits never reached
    /// the folder (no link to close).
    #[test]
    fn saving_over_another_project_or_offline_leaves_the_shared_folder() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("Shared.bae");
        let other = dir.path().join("Other.bae");
        Document::new(None).save_as(&other).unwrap();
        let mut doc = Document::new(None);
        create(&mut doc, "/Comp1");
        doc.save_as(&path).unwrap();
        doc.share(ClientId::new("alice").unwrap(), Arc::new(|| {}))
            .unwrap();
        let mut idle = Document::new(None);
        sync_until(&mut doc, &mut idle, |d, _| online(d) && !d.is_dirty());
        doc.save_as_replacing(&other).unwrap();
        assert!(doc.sharing().is_none());
        assert_eq!(doc.location(), Some(other.as_path()));
        assert_eq!(doc.take_left().len(), 1);
        assert!(reap_all(&mut doc).is_empty());

        doc.open(&path).unwrap();
        doc.share(ClientId::new("alice").unwrap(), Arc::new(|| {}))
            .unwrap();
        sync_until(&mut doc, &mut idle, |d, _| online(d) && !d.is_dirty());
        let closing = doc.work_offline();
        doc.keep_closing(closing, true);
        create(&mut doc, "/Offline");
        let mine = dir.path().join("Mine.bae");
        doc.save_as(&mine).unwrap();
        assert!(doc.sharing().is_none());
        assert_eq!(
            doc.take_left(),
            [LeftFolder {
                folder: path.clone(),
                unsent: true,
                versions_dropped: false,
            }]
        );
        assert!(reap_all(&mut doc).is_empty());
        assert!(!doc.is_dirty());
    }

    /// #737 B: the closing link of the folder left is named after it, and a
    /// version the folder did not get is told as not kept when the project
    /// went into a `.baez` (no place for versions), but not when it went
    /// into another project folder.
    #[test]
    fn a_version_the_folder_left_did_not_get_is_told() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("Shared.bae");
        let mut doc = Document::new(None);
        create(&mut doc, "/Comp1");
        doc.save_as(&path).unwrap();
        let share = |doc: &mut Document| {
            doc.share(ClientId::new("alice").unwrap(), Arc::new(|| {}))
                .unwrap();
        };
        share(&mut doc);
        doc.create_version("Offline cut", "").unwrap();
        doc.save_as(&dir.path().join("Film.baez")).unwrap();
        assert_eq!(
            doc.take_left(),
            [LeftFolder {
                folder: path.clone(),
                unsent: true,
                versions_dropped: true,
            }]
        );
        assert_eq!(doc.closing_names(), ["Shared.bae"]);
        reap_all(&mut doc);

        doc.open(&path).unwrap();
        share(&mut doc);
        doc.create_version("Offline cut", "").unwrap();
        doc.save_as(&dir.path().join("Mine.bae")).unwrap();
        assert_eq!(
            doc.take_left(),
            [LeftFolder {
                folder: path.clone(),
                unsent: true,
                versions_dropped: false,
            }]
        );
        reap_all(&mut doc);
    }

    /// #737 D: Save As never replaces a shared project's folder, whoever
    /// asks (`files::save_picked` says why first).
    #[test]
    fn a_shared_folder_is_never_replaced() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("Shared.bae");
        let mut owner = Document::new(None);
        create(&mut owner, "/Theirs");
        owner.save_as(&path).unwrap();
        owner
            .share(ClientId::new("alice").unwrap(), Arc::new(|| {}))
            .unwrap();
        owner
            .stop_sharing()
            .unwrap()
            .wait(std::time::Duration::from_secs(10));
        assert!(crate::collab::was_shared(&path));
        let mut doc = Document::new(None);
        create(&mut doc, "/Mine");
        assert!(doc.save_as_replacing(&path).is_err());
        assert!(doc.location().is_none());
        let mut reopened = Document::new(None);
        reopened.open(&path).unwrap();
        assert!(has(&reopened, "/Theirs") && !has(&reopened, "/Mine"));
        assert!(path.join("updates").is_dir());
    }

    /// #737 C: links closed by sharing again or by another project are
    /// kept until they are done (not dropped), and what they sent arrives.
    #[test]
    fn links_closed_by_sharing_again_or_another_project_are_kept() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("Shared.bae");
        let mut doc = Document::new(None);
        create(&mut doc, "/Comp1");
        doc.save_as(&path).unwrap();
        let share = |doc: &mut Document| {
            doc.share(ClientId::new("alice").unwrap(), Arc::new(|| {}))
                .unwrap();
        };
        share(&mut doc);
        let mut idle = Document::new(None);
        sync_until(&mut doc, &mut idle, |d, _| online(d));
        create(&mut doc, "/Comp2");
        share(&mut doc);
        assert_eq!(doc.closing_names(), ["Shared.bae"]);
        sync_until(&mut doc, &mut idle, |d, _| online(d));
        assert!(reap_all(&mut doc).is_empty());
        create(&mut doc, "/Comp3");
        doc.new_project();
        assert_eq!(doc.closing_names(), ["Shared.bae"]);
        assert!(reap_all(&mut doc).is_empty());
        assert!(!doc.is_dirty());

        let mut carol = Document::new(None);
        carol.open(&path).unwrap();
        carol
            .share(ClientId::new("carol").unwrap(), Arc::new(|| {}))
            .unwrap();
        sync_until(&mut carol, &mut idle, |c, _| {
            has(c, "/Comp2") && has(c, "/Comp3")
        });
        carol
            .stop_sharing()
            .unwrap()
            .wait(std::time::Duration::from_secs(10));
    }

    /// #737 C: a link whose close fails (the folder went away) is told, and
    /// the open project then has unsaved changes; once it is saved, a
    /// failure no longer marks it.
    #[cfg(unix)]
    #[test]
    fn a_link_that_fails_to_close_is_told_and_leaves_the_project_unsaved() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("Shared.bae");
        let away = dir.path().join("Away.bae");
        let mut doc = Document::new(None);
        create(&mut doc, "/Comp1");
        doc.save_as(&path).unwrap();
        doc.share(ClientId::new("alice").unwrap(), Arc::new(|| {}))
            .unwrap();
        let mut idle = Document::new(None);
        sync_until(&mut doc, &mut idle, |d, _| online(d) && !d.is_dirty());
        create(&mut doc, "/Comp2");
        std::fs::rename(&path, &away).unwrap();
        let closing = doc.stop_sharing();
        doc.keep_closing(closing, true);
        let failed = reap_all(&mut doc);
        assert_eq!(failed.len(), 1, "{failed:?}");
        assert!(failed[0].contains("Shared.bae"), "{}", failed[0]);
        assert!(doc.is_dirty());
        std::fs::rename(&away, &path).unwrap();
        doc.save().unwrap();
        assert!(!doc.is_dirty());
    }

    /// #737 J: a new link (sharing again, Work Online) starts with the bare
    /// presence of `connect`, so ours is given to it again.
    #[test]
    fn a_new_link_is_told_our_presence_again() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("Shared.bae");
        let mut doc = Document::new(None);
        doc.save_as(&path).unwrap();
        let share = |doc: &mut Document| {
            doc.share(ClientId::new("alice").unwrap(), Arc::new(|| {}))
                .unwrap();
        };
        share(&mut doc);
        let ours = bae_sync::PresenceState {
            name: "Alice".into(),
            color: [200, 10, 10],
            ..Default::default()
        };
        let on_link = |doc: &Document| {
            doc.sharing()
                .and_then(Sharing::connection)
                .and_then(Connection::local_presence)
                .cloned()
        };
        let mut sent = crate::collab::PresenceSent::default();
        let now = Instant::now();
        let give = |doc: &mut Document, sent: &mut crate::collab::PresenceSent| {
            let state = sent.next(ours.clone(), on_link(doc).as_ref(), now)?;
            doc.sharing_mut()
                .and_then(Sharing::connection_mut)
                .unwrap()
                .set_presence(state);
            Some(())
        };
        assert!(give(&mut doc, &mut sent).is_some());
        assert!(give(&mut doc, &mut sent).is_none());
        share(&mut doc);
        assert!(give(&mut doc, &mut sent).is_some());
        let closing = doc.work_offline();
        doc.keep_closing(closing, true);
        assert!(sent.next(ours.clone(), None, now).is_none());
        doc.work_online();
        assert!(give(&mut doc, &mut sent).is_some());
        let closing = doc.stop_sharing();
        doc.keep_closing(closing, true);
        reap_all(&mut doc);
    }

    #[test]
    fn commands_and_undo_go_through_the_model() {
        let log = Arc::new(HistoryLog::new());
        let mut doc = Document::new(Some(log.clone()));
        assert!(matches!(
            doc.run(&Invocation::new("no.such.command")),
            Outcome::Unknown
        ));
        assert!(matches!(
            doc.run(&Invocation::new(ids::UNDO)),
            Outcome::Unchanged
        ));
        create(&mut doc, "/Comp1");
        assert!(doc.is_dirty());
        let (undo, redo) = doc.undo_state();
        assert!(undo.is_some() && redo.is_none());
        assert!(matches!(
            doc.run(&Invocation::new(ids::UNDO)),
            Outcome::Changed
        ));
        let (undo, redo) = doc.undo_state();
        assert!(undo.is_none() && redo.is_some());
        let labels: Vec<_> = log.entries().into_iter().map(|e| e.label).collect();
        assert_eq!(labels, ["Create Prim", "Create Prim"]);
        assert_eq!(log.entries()[1].origin, bae_model::EventOrigin::Undo);
    }

    /// Edit ▸ Purge ▸ Undo: nothing left to undo or redo, the project stays.
    #[test]
    fn clear_undo_forgets_the_steps_and_the_history() {
        let log = Arc::new(HistoryLog::new());
        let mut doc = Document::new(Some(log.clone()));
        create(&mut doc, "/Comp1");
        create(&mut doc, "/Comp2");
        doc.run(&Invocation::new(ids::UNDO));
        doc.clear_undo();
        assert_eq!(doc.undo_state(), (None, None));
        assert!(log.entries().is_empty());
        assert!(has(&doc, "/Comp1") && !has(&doc, "/Comp2"));
    }

    #[test]
    fn dirty_follows_the_model_versions() {
        let dir = tempfile::tempdir().unwrap();
        let mut doc = Document::new(None);
        assert!(!doc.is_dirty(), "a new project has no changes");
        // Reading does not count as a change; a failed command neither.
        let _ = doc.stage().prim(&"/Nothing".parse().unwrap());
        assert!(matches!(
            doc.run(&Invocation::with_params(
                "prim.create",
                serde_json::json!({ "path": "bad path", "prim_type": "Comp" })
            )),
            Outcome::Failed(_)
        ));
        assert!(!doc.is_dirty());
        assert!(!doc.title().ends_with('*'));
        create(&mut doc, "/Comp1");
        assert!(doc.is_dirty());
        assert!(doc.title().ends_with(" *"), "{}", doc.title());
        doc.save_as(&dir.path().join("a.bae")).unwrap();
        assert!(!doc.is_dirty());
        assert_eq!(doc.display_name(), "a.bae");
        // Undo after a save is a change again (the saved file has the comp).
        doc.run(&Invocation::new(ids::UNDO));
        assert!(doc.is_dirty());
        doc.save().unwrap();
        assert!(!doc.is_dirty());
        // A layer stack change (no prim edit) is a change too.
        doc.run(&Invocation::with_params(
            "sublayer.create",
            serde_json::json!({ "id": "anim/shot010", "index": 0 }),
        ));
        assert!(doc.is_dirty());
    }

    #[test]
    fn bae_roundtrip_and_errors_keep_the_open_project() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("Film.bae");
        let mut doc = Document::new(None);
        assert!(doc.save().is_err(), "untitled: Save needs a location");
        create(&mut doc, "/Comp1");
        doc.save_as(&path).unwrap();
        assert_eq!(doc.location(), Some(path.as_path()));

        let mut other = Document::new(None);
        other.open(&path).unwrap();
        assert!(has(&other, "/Comp1"));
        assert!(!other.is_dirty());
        // The project.json inside the folder opens the folder.
        other.open(&path.join(MANIFEST)).unwrap();
        assert_eq!(other.location(), Some(path.as_path()));

        // Opening something that is not a project leaves the open one alone.
        create(&mut other, "/Comp2");
        let junk = dir.path().join("notes.txt");
        fs::write(&junk, "hello").unwrap();
        assert!(other.open(&junk).is_err());
        assert!(other.open(&dir.path().join("missing.bae")).is_err());
        assert!(has(&other, "/Comp2") && other.is_dirty());

        other.new_project();
        assert!(other.location().is_none() && !other.is_dirty());
        assert!(!has(&other, "/Comp1"));
    }

    #[test]
    fn saving_a_template_copy_keeps_its_external_media() {
        let dir = tempfile::tempdir().unwrap();
        let template = dir.path().join("Template.bae");
        let mut source = Project::new();
        let mut commands = CommandRegistry::with_builtins();
        commands
            .register(bae_package::commands::SetAssetFiles)
            .unwrap();
        for (id, params) in [
            (
                "prim.create",
                serde_json::json!({"path": "/Card", "prim_type": "Asset"}),
            ),
            (
                "asset.set_files",
                serde_json::json!({"assets": [{"path": "/Card", "file": {
                    "relative": "card.png", "original": "/old-location/card.png", "size": 4
                }}]}),
            ),
        ] {
            commands
                .execute(&mut source.stage, &AuthorId::system(), id, params)
                .unwrap();
        }
        source.save_as(&template).unwrap();
        let media = template.join("card.png");
        fs::write(&media, b"card").unwrap();
        let mut doc = Document::new(None);
        doc.replace(Document::load_template(&template).unwrap());
        let target = dir.path().join("Work.baez");
        doc.save_as(&target).unwrap();
        let reopened = Document::load(&target).unwrap();
        let prim = reopened
            .project
            .stage
            .prim(&"/Card".parse().unwrap())
            .unwrap();
        let file = bae_model::AssetFile::from_prim(&prim).unwrap();
        assert!(same_path(
            reopened.assets.locate(&file).path().unwrap(),
            &media
        ));
    }

    #[test]
    fn baez_open_save_and_save_as_keep_embedded_assets() {
        let dir = tempfile::tempdir().unwrap();
        // A package with one embedded file, written by the model.
        let media = dir.path().join("clip.mov");
        fs::write(&media, b"not really a movie").unwrap();
        let package = dir.path().join("Handoff.baez");
        let mut project = Project::new();
        CommandRegistry::with_builtins()
            .execute(
                &mut project.stage,
                &AuthorId::system(),
                "prim.create",
                serde_json::json!({ "path": "/Comp1", "prim_type": "Comp" }),
            )
            .unwrap();
        project
            .write_baez(
                &package,
                &[BaezAsset {
                    name: "assets/footage/clip.mov".into(),
                    source: media.clone(),
                }],
            )
            .unwrap();

        let mut doc = Document::new(None);
        doc.open(&package).unwrap();
        assert!(has(&doc, "/Comp1") && !doc.is_dirty());
        let entry = |doc: &Document| {
            doc.assets
                .package()
                .and_then(|p| p.read_entry("assets/footage/clip.mov").ok())
        };
        assert_eq!(entry(&doc).as_deref(), Some(&b"not really a movie"[..]));

        // Save in place: project data rewritten, embedded file kept.
        create(&mut doc, "/Comp2");
        doc.save().unwrap();
        assert!(!doc.is_dirty());
        assert_eq!(entry(&doc).as_deref(), Some(&b"not really a movie"[..]));
        let mut again = Document::new(None);
        again.open(&package).unwrap();
        assert!(has(&again, "/Comp2"));
        assert_eq!(entry(&again).as_deref(), Some(&b"not really a movie"[..]));
        // No staging folder is left behind.
        let leftovers: Vec<_> = fs::read_dir(dir.path())
            .unwrap()
            .flatten()
            .filter(|e| e.file_name().to_string_lossy().starts_with('.'))
            .collect();
        assert!(leftovers.is_empty(), "{leftovers:?}");

        // Auto-save copies the project files only; the footage stays in the
        // package.
        let auto = dir.path().join("Auto.bae");
        again.save_copy(&auto).unwrap();
        assert!(auto.join("project.json").is_file());
        assert!(
            !auto
                .join("assets")
                .join("footage")
                .join("clip.mov")
                .exists()
        );

        // Save As another package and as a folder.
        let copy = dir.path().join("Copy.baez");
        again.save_as(&copy).unwrap();
        assert_eq!(entry(&again).as_deref(), Some(&b"not really a movie"[..]));
        let folder = dir.path().join("Work.bae");
        again.save_as(&folder).unwrap();
        assert_eq!(
            fs::read(folder.join("assets").join("footage").join("clip.mov")).unwrap(),
            b"not really a movie"
        );
        let mut reopened = Document::new(None);
        reopened.open(&folder).unwrap();
        assert!(has(&reopened, "/Comp2"));
        reopened.open(&copy).unwrap();
        assert_eq!(
            entry(&reopened).as_deref(),
            Some(&b"not really a movie"[..])
        );
    }
}
