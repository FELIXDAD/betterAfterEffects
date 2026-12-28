//! The open project and the command path into it.
//!
//! Everything that changes project data arrives here as a command id: undo/redo
//! go to `Stage::undo/redo` for the local author, every other id is run through
//! the `bae-model` command registry as one undo step (ARCHITECTURE §2 rule 1).
//!
//! The document also owns the project's place on disk: new, open (one file,
//! `.bae` or `.baez`, read through `bae-package` so embedded assets are found in
//! place; or a `.bae` folder of an earlier version), save and save as
//! ([`saving`]). Saving only serializes the stage; it never changes project
//! data. "Unsaved changes" is not a flag kept next to the model: it compares the
//! version of every sublayer (Loro's version vector, advanced by every committed
//! change, undo, redo and remote import) and the layer stack with the ones recorded
//! when the project was last opened or saved.
//!
//! The project's history of versions (named versions and automatic snapshots,
//! `history.loro`) is loaded and saved with it; while a version is shown
//! read-only, [`Document::stage`] is that version and no command runs.
//!
//! A project is edited together with whoever else has it open: the document
//! keeps a `bae_sync::Connection` to its place, where edits go as they are
//! made (for a file, into its team folder next to it, which goes when the
//! last one closes the project: [`links`]). While others are there, "unsaved
//! changes" are only the local edits that are neither there nor in the
//! project itself; alone with it, whatever is not in its file
//! ([`Document::is_private`]).

mod aep;
mod blocks;
pub(crate) use aep::AeRefused;
mod links;
use bae_model::ColdSort as _;
use links::HowToLeave;
pub use links::{NotPutAway, PuttingAway};
#[cfg(test)]
mod package_tests;
pub mod put_away;
mod saving;
use saving::Kind;
pub use saving::SaveCanceled;
#[cfg(test)]
mod single_file_tests;
pub(crate) mod stored;
#[cfg(all(test, feature = "profile-sync"))]
mod sync_perf;
pub use aep::{AepSource, ForeignRead, save_ae};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Instant, SystemTime};
pub use stored::StorageNotice;

use anyhow::Context as _;
use bae_host::copies::Recovered;
pub use bae_host::files::project_path;
pub(crate) use bae_host::files::{is_baez, same_path};
use bae_model::asset::Place;
use bae_model::loro::VersionVector;
use bae_model::{AuthorId, CommandError, CommandRegistry, Project, Stage, SublayerId};
use bae_package::{AssetLocator, OpenedProject};
use bae_sync::{
    Access, ClientId, ConcurrentEdit, ConflictConfig, ConflictTracker, Connection,
    ConnectionConfig, ConnectionOutcome, ConnectionState, DetachedMerge, DocKey, Failure, Target,
};
use bae_sync::{BranchId, CheckpointId, Line, Lines, ProjectDocs, RevertScope, VersionView};
use bae_ui::Invocation;
use bae_ui::action::ids;
use bae_ui::history::HistoryLog;
use bae_ui_collab::SharedVersions;

use crate::i18n::tr;
use bae_model::UNDO_GROUP;

/// How long after a reconnect the merge summary and the conflict notices
/// wait for the link to catch up (#1056): a hub that cannot send a sublayer
/// in one message keeps it from ever catching up, and the notices would stay
/// off for good. Then they resume, without a summary for that reconnect.
const CATCH_UP_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(90);

/// How long the hub must have had more than the link got before the
/// toolbar says it waits for the hub's changes.
const PENDING_SHOWN_AFTER: std::time::Duration = std::time::Duration::from_secs(3);
/// [`Document::join_left_twins`].
const TWINS_LEFT_AFTER: std::time::Duration = std::time::Duration::from_secs(5);

/// The conflict tracker's settings for a shared project.
fn conflict_config(catch_up: std::time::Duration) -> ConflictConfig {
    ConflictConfig {
        catch_up_timeout: Some(catch_up),
        ..ConflictConfig::default()
    }
}

/// Why nothing changes a shared project this user may only read.
pub const READ_ONLY_SHARED: &str = bae_ui::read_only::READ_ONLY;

/// File name inside a `.bae` folder that identifies it (open dialogs that cannot
/// pick folders let the user choose this file instead).
#[cfg(test)]
const MANIFEST: &str = "project.json";

/// The open project (an untitled one until a file is opened or saved).
pub struct Document {
    project: Project,
    /// When the user last did something (input, playback): a shared
    /// folder's link waits for a quiet moment before it asks for a large
    /// snapshot that can wait (#1110, `bae_sync::Activity`).
    activity: bae_sync::Activity,
    /// The project is a `.bae` folder, as earlier versions saved it, not one
    /// file (looked at when it was read or saved, not on this thread).
    folder: bool,
    /// Counts the projects opened: a save that ends after another project was
    /// opened is not its.
    generation: u64,
    saves: saving::Saves,
    /// Where the project's asset files are: its base directory and the files
    /// embedded in it (`bae-package`).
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
    /// Steps of panels that are to be undone among the others.
    own_steps: bae_ui::own_steps::OwnSteps,
    /// Names of command variants ("New Solid" for `layer.create` with a solid), which
    /// label undo steps and History entries (#140).
    variants: Option<Arc<bae_app::Registry<bae_ui::CommandVariant>>>,
    /// Preferences > General > Levels of Undo, applied to every project opened.
    undo_limit: usize,
    /// The name the user goes by (Preferences; empty: none), written to a
    /// shared project's history ([`Document::publish_name`]).
    display_name: String,
    /// A shared folder's cleanup after collaborators who left (Preferences).
    cleanup: FolderCleanup,
    /// What agents connected over MCP may call (`agent_host`), built when first
    /// needed for this generation of the module commands.
    agent_commands: Option<(u64, Arc<CommandRegistry>)>,
    /// The project's named versions and automatic snapshots (an app
    /// resource too: the Version History panel reads it).
    versions: SharedVersions,
    /// The line and history version [`Document::prepare_versions`] last
    /// made the newest named versions ahead for.
    prepared_versions: Option<(Line, bae_model::loro::VersionVector)>,
    /// A rollback whose version is being made on another thread
    /// ([`Document::begin_restore`]).
    restoring: Option<PendingRestore>,
    /// Wakes the event loop when a rollback is ready (the shell's).
    restore_wake: Option<Arc<dyn Fn() + Send + Sync>>,
    /// Named versions or branches in the project's folder that could not be
    /// read: neither is written until they can ([`stored`]).
    unread: stored::Unread,
    /// The version shown read-only in place of the project.
    viewing: Option<Viewing>,
    /// The source and baseline used for the next AE project save.
    aep: Option<AepSource>,
    /// See [`Document::recovered`].
    recovered: Option<Recovered>,
    /// AE projects are saved without what they cannot have
    /// ([`Document::leaving_out`]).
    ae_without: bool,
    /// What to tell the user of the last saves
    /// ([`Document::take_save_notes`]).
    save_notes: Vec<String>,
    /// The connection to the project's shared folder.
    sharing: Option<Sharing>,
    /// The pixels of its photo documents ([`blocks`]).
    pixels: blocks::Pixels,
    /// The property the local user changed last, and when (what a shared
    /// project tells the others they are editing).
    edited: Arc<std::sync::Mutex<Option<(bae_model::PrimPath, String, std::time::Instant)>>>,
    /// While an agent's calls run ([`Document::with_agent_workspace`]):
    /// what they changed last, the prim and the attribute (`None`: the prim
    /// itself). Agents edit as the user, so the calls tell them apart.
    agent_change: Arc<std::sync::Mutex<Option<Changed>>>,
    agent_busy: Arc<std::sync::atomic::AtomicBool>,
    /// What an agent changed last, for its pointer
    /// ([`Document::take_agent_touch`]).
    agent_touch: Option<AgentTouch>,
    /// While shared: the local events since the last pump (the conflict
    /// tracker reads them in the same frame).
    local_events: Arc<std::sync::Mutex<Option<Vec<bae_model::StageEvent>>>>,
    /// Closing the project gives up its unsaved changes
    /// ([`Document::give_up_changes`]).
    give_up: bool,
    /// Edited together once the last time it was open is put away.
    share_later: Option<(ClientId, Arc<dyn Fn() + Send + Sync>)>,
    /// The named versions and branches in the file.
    named_saved: std::cell::RefCell<Named>,
    /// The name the project's file was given while it was open.
    renamed_to: Option<PathBuf>,
    /// Links to a shared folder or hub still closing in the background.
    closing: links::ClosingLinks,
    /// The open project's link failed to close after the project was last
    /// saved: its last edits may not have arrived, so they count as unsaved
    /// changes (spec 7.7).
    lost_on_close: bool,
    /// [`CATCH_UP_TIMEOUT`] (tests shorten it).
    catch_up: std::time::Duration,
    /// What to tell the user about sharing ([`Document::take_sharing_notices`]).
    notices: Vec<SharingNotice>,
    /// What the last command's step says to its author
    /// ([`Document::take_edit_notes`]).
    edit_notes: Vec<bae_model::EditNote>,
    /// [`Document::took_to_show`].
    showing: std::time::Duration,
    refresh: std::time::Duration,
}

/// A prim and one of its attributes (`None`: the prim itself).
type Changed = (bae_model::PrimPath, Option<String>);

/// What an agent changed last ([`Document::take_agent_touch`]).
#[derive(Clone, Debug, PartialEq)]
pub struct AgentTouch {
    pub agent: AuthorId,
    pub path: bae_model::PrimPath,
    /// `None`: the prim itself (created, moved, changed).
    pub attr: Option<String>,
}

/// Something about the project the shell tells the user (mostly about
/// sharing it).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SharingNotice {
    /// A link closing in the background failed: the last edits to the
    /// project shared at `place` may not have arrived.
    CloseFailed { place: String },
    /// Edits of a closed project did not get into its file `place`: they are
    /// in the hidden folder next to it.
    NotPutAway { place: String, why: NotPutAway },
    /// Edits that were not saved when BAE ended without closing the project
    /// are back.
    Recovered,
    /// The project's file has this name now.
    Renamed { to: String },
    /// Next to the project's file were edits of another project that was
    /// there before; they are in the folder `aside` now.
    SetAside { aside: String },
    /// The file with the project's footage was gone: this one is without it.
    FootageLeftBehind,
    /// The project's file was moved away: it was saved into a new one in its
    /// place.
    MadeAgain,
    /// The last save into the file was interrupted: this is the one before.
    Unfinished,
    /// A save put the project outside the folder `place` it was shared
    /// through: it is not shared any more, the others go on in `place`.
    /// `unsent`: some edits did not reach `place` (they are in the saved
    /// project).
    LeftFolder { place: String, unsent: bool },
    /// A collaborator's sublayer `layer` was not added: its ID differs from
    /// `existing`'s only in case or Unicode normalization form, so the two
    /// would share their files (spec sync 4.1). Its edits are not shown.
    SameFiles {
        layer: SublayerId,
        existing: SublayerId,
    },
    /// The project opened lists `layers` but they were not loaded: each has
    /// the files of a sublayer listed before it (an earlier version let IDs
    /// that differ only in case or Unicode form stand side by side;
    /// [`bae_model::Project::skipped_sublayers`]).
    NotLoaded { layers: Vec<SublayerId> },
    /// Pixels of photo documents are nowhere to be found, or damaged: `places` tiles in `layers`.
    /// `saved`: the project was just saved without them; else it was opened.
    MissingPixels {
        places: usize,
        layers: Vec<String>,
        saved: bool,
    },
    /// Files that documents were opened from are nowhere to be found: what only they have cannot
    /// be saved in their format again.
    MissingOriginals { count: usize },
    /// What is painted cannot be written on this computer: it is only in memory.
    PixelsNotWritten { why: String },
}

/// The named versions and branches of a history, to tell whether somebody
/// changed them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Named(Vec<[String; 3]>);

impl Named {
    fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    fn of(history: &bae_sync::History) -> Self {
        let branches = history.branches();
        let lines =
            std::iter::once(Line::Main).chain(branches.iter().map(|b| Line::Branch(b.id.clone())));
        let mut named: Vec<[String; 3]> = lines
            .flat_map(|line| history.named_checkpoints(&line))
            .map(|c| [c.id.0.clone(), c.name.clone(), c.note.clone()])
            .collect();
        named.extend(
            branches
                .iter()
                .map(|b| [b.id.to_string(), b.name.clone(), b.note.clone()]),
        );
        named.cold_sort();
        Named(named)
    }
}

/// Where a project is shared.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SharedPlace {
    /// Where it is, a file or a `.bae` folder (on a NAS or any disk).
    Folder(PathBuf),
    /// A project on a hub (`services/bae-hub`): `host:port` and the ID.
    Hub { address: String, project: String },
}

impl SharedPlace {
    /// How messages name it: the folder's name, the hub project's ID.
    pub fn name(&self) -> String {
        match self {
            SharedPlace::Folder(folder) => folder.file_name().map_or_else(
                || folder.display().to_string(),
                |n| n.to_string_lossy().into_owned(),
            ),
            SharedPlace::Hub { project, .. } => project.clone(),
        }
    }
}

/// The project's layout (its stack and path mappings, `History::layout`)
/// while it is shared: someone who joins through a hub has no
/// `project.json` and takes the published one, once; everyone on a hub
/// publishes a change of their own (spec 2.5). What arrives from others is never taken
/// as one's own change: each machine keeps its own stack (a sublayer a
/// collaborator made goes where `bae_sync::arriving_sublayer_index` puts
/// it).
#[derive(Default)]
struct LayoutSync {
    /// Joined through a hub into a new project: take the published layout.
    adopt: bool,
    /// The published order taken ([`LayoutSync::adopt`]): later arrivals go
    /// where it puts them.
    followed: Option<Vec<SublayerId>>,
    /// The layout as last published or taken here; ours changed when it
    /// differs.
    baseline: Option<bae_sync::Layout>,
}

/// Where sublayers made while the project is shared go (spec 2.5,
/// `History::placements`): ours get their place in our stack recorded,
/// others' go where theirs says (`bae_sync::add_arriving_sublayers`), so a
/// sublayer stacks the same everywhere and composes the same.
#[derive(Default)]
struct Placing {
    /// The main line's sublayers when sharing started or the line was
    /// switched to it, those made here since whose place is recorded, and
    /// others' that arrived: one in the stack and not among them was made
    /// here and needs its place recorded. `None` while a branch is edited
    /// (its stack is its own).
    known: Option<std::collections::BTreeSet<SublayerId>>,
    /// Others' sublayers that came before their place: placed by the usual
    /// rule until it is here.
    unplaced: std::collections::BTreeSet<SublayerId>,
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
    /// An online hub has had more of some document than the link gets for
    /// [`PENDING_SHOWN_AFTER`] (a hub can skip a document it cannot send
    /// while the others go on; a moment's gap between its `Hello` and the
    /// changes it names is not shown, #1056).
    pub pending_download: bool,
    /// Since when the hub has had more than the link got.
    behind_since: Option<Instant>,
    /// Sublayers whose edits do not fit in one message on an online hub
    /// link (they stay on this computer).
    pub upload_too_large: bool,
    /// The version history (`@history`) does not fit either.
    pub history_too_large: bool,
    /// The link was online at the last pump.
    online: bool,
    /// Since when nothing has come in, while something is there twice
    /// ([`Document::join_left_twins`]).
    twins_since: Option<Instant>,
    /// Since when the link has been online (`None` while it is not).
    online_since: Option<Instant>,
    /// The link was closed to learn what a project about to go away would
    /// lose ([`Document::pause_link`]); it comes back if the project stays.
    paused: bool,
    /// The last access the folder or hub gave (spec 7.5), kept while working
    /// offline and until a new link knows its own: [`Document::read_only`].
    access: Access,
    /// Collaborators' sublayers not added because they would share the files
    /// of one we have ([`SharingNotice::SameFiles`], told once each).
    same_files: std::collections::BTreeSet<SublayerId>,
    /// The project and its versions when nothing of ours was left to reach
    /// the folder or hub, as far as is known: when sharing started (a
    /// project with no unsaved changes), or the last time the remote showed
    /// it has every edit of ours (not only that the link took them). Until
    /// the remote's first `Hello` a link counts every document as unsynced,
    /// it does not know what the remote has; without an edit of ours since
    /// this point that is no unsaved change (#737 review I). `None`: the
    /// remote lacks some of ours. Kept while working offline: edits made
    /// then differ from it.
    clean: Option<ProjectState>,
    /// The project's layout in the history (spec 2.5, `History::layout`).
    layout: LayoutSync,
    /// Where new sublayers go (spec 2.5, `History::placements`).
    placing: Placing,
    /// The project was one file when sharing began, not a `.bae` folder.
    of_file: bool,
    /// Others had the project open at the last pump.
    others_here: bool,
    /// Others' edits wait to get into the project's file
    /// ([`bae_sync::FileNotes::others_unsaved`]).
    others_unsaved: bool,
    /// Not known yet whether an earlier run left edits that were not saved
    /// ([`SharingNotice::Recovered`]).
    recovering: bool,
    /// [`SharingNotice::SetAside`], once.
    set_aside: Option<PathBuf>,
    /// Our name as last checked against the history's names while online
    /// ([`Document::publish_name`]); `None` before.
    name_checked: Option<String>,
}

impl Sharing {
    /// The link to the folder, unless working offline.
    pub fn connection(&self) -> Option<&Connection> {
        self.connection.as_ref()
    }

    pub fn connection_mut(&mut self) -> Option<&mut Connection> {
        self.connection.as_mut()
    }
}

/// How a shared folder's link cleans up after collaborators who left (spec
/// sync 4.7, 4.8; Preferences ▸ Project ▸ Collaboration): their logs go once
/// they have been away `after` and another log holds everything in them.
#[derive(Clone, Copy, Debug)]
pub(crate) struct FolderCleanup {
    /// `DirConfig::inactive_after`; `None`: every log is kept.
    pub after: Option<std::time::Duration>,
    /// `DirConfig::cleanup_interval` when not the default (tests).
    pub every: Option<std::time::Duration>,
}

impl Default for FolderCleanup {
    fn default() -> Self {
        FolderCleanup {
            after: Some(bae_sync::DirConfig::RECOMMENDED_INACTIVE_AFTER),
            every: None,
        }
    }
}

/// How long a frame takes in others' edits. While the user plays or does
/// something: half of one at 240 a second. Nobody notices a late one otherwise,
/// and hundreds of pasted layers are there sooner. What was taken in before
/// took `showing` to show: both fit between two pictures of a screen that shows
/// one every `refresh`, with an eighth of the time to spare, as another program
/// may have the core for a while. A fast screen shows a picture more than once
/// if they do not, but 60 a second. When showing takes longer than that, more
/// steps are only more late frames.
fn import_budget(
    busy: bool,
    showing: std::time::Duration,
    refresh: std::time::Duration,
) -> std::time::Duration {
    let ms = std::time::Duration::from_millis;
    let (least, most) = (ms(2), ms(8));
    if busy {
        return least;
    }
    // (A little over a 60th of a second: 119.88 Hz are two pictures in it.)
    let times = (ms(17).as_nanos() / refresh.as_nanos().max(1)).clamp(1, 17) as u32;
    (1..=times)
        .map(|n| (refresh * n * 7 / 8).saturating_sub(showing).min(most))
        .find(|room| *room >= least)
        .unwrap_or(if showing + least > refresh * times {
            most
        } else {
            least
        })
}

/// The link to a shared folder or hub; others see `author` online.
fn connect(
    target: &Target,
    client: ClientId,
    wake: Arc<dyn Fn() + Send + Sync>,
    author: &AuthorId,
    activity: &bae_sync::Activity,
    cleanup: FolderCleanup,
    first: bool,
) -> Connection {
    let mut config = ConnectionConfig::new(client.clone(), wake);
    if matches!(target, Target::Folder(_)) {
        config.folder.live = true;
        let mut session = target.session_config(client);
        session.min_send_interval = std::time::Duration::from_millis(90);
        // Keep edits in the document while an append is still in flight.
        // The next update then includes them all, even after a NAS stall.
        session.max_backlog = Some(0);
        config.session = Some(session);
        // Looking whether the share is back costs a round trip on the link's
        // thread, and no server is overrun by it (as a hub may be).
        config.backoff.max = std::time::Duration::from_secs(3);
    }
    config.folder.inactive_after = cleanup.after;
    if let Some(every) = cleanup.every {
        config.folder.cleanup_interval = every;
    }
    // A large compaction or takeover snapshot (exported on this, the UI,
    // thread) waits for a quiet moment (#1110).
    config.folder.activity = Some(activity.clone());
    // A remount must not silently turn an offline folder into a new local
    // project: the first link makes updates/ in a project folder only, on its
    // own thread (a NAS that stopped answering does not hold up the UI, #1056).
    config.folder.rejoin = true;
    config.folder.first = first;
    // Who is here (names and colors come with the collaborator list).
    config.presence = Some(bae_sync::PresenceState {
        user: Some(author.clone()),
        name: author.as_str().trim_start_matches("user:").to_owned(),
        ..Default::default()
    });
    Connection::start(target.clone(), config)
}

/// The remote showed it has every op of `docs` (`remote`:
/// [`bae_sync::SyncSession::remote_versions`], what it confirmed, not what
/// the link took). A branch a hub too old for branches never gets is never
/// confirmed, so it never counts as all there.
fn has_all_of(
    remote: Option<&std::collections::BTreeMap<DocKey, VersionVector>>,
    docs: &dyn bae_sync::DocSet,
) -> bool {
    let Some(remote) = remote else {
        return false;
    };
    docs.doc_keys().iter().all(|key| {
        docs.version(key).is_none_or(|ours| {
            ours.is_empty()
                || remote
                    .get(key)
                    .is_some_and(|theirs| theirs.includes_vv(&ours))
        })
    })
}

/// The project's layout as it is here (`bae_sync::Layout`).
fn current_layout(project: &Project) -> bae_sync::Layout {
    bae_sync::Layout {
        layer_stack: project.stage.layer_stack().to_vec(),
        path_mappings: project.manifest.path_mappings.clone(),
    }
}

/// The port `bae-hub` listens on unless told otherwise (its
/// `config::DEFAULT_PORT`; `deploy/README.md`).
pub const HUB_PORT: u16 = 7341;

/// A hub's address as typed in the dialog, as `host:port`: without a port
/// the hub's own ([`HUB_PORT`]; ws:// would mean 80). Spaces, a `ws://` in
/// front and a `/` after are dropped; a bare IPv6 address gets brackets.
pub fn hub_address(typed: &str) -> String {
    let a = typed.trim();
    let a = a.strip_prefix("ws://").unwrap_or(a).trim_end_matches('/');
    if let Some(rest) = a.strip_prefix('[') {
        // [v6] or [v6]:port
        return match rest.split_once(']') {
            Some((_, port)) if port.starts_with(':') => a.to_owned(),
            _ => format!("{a}:{HUB_PORT}"),
        };
    }
    match a.matches(':').count() {
        0 => format!("{a}:{HUB_PORT}"),
        1 => a.to_owned(),
        // A bare IPv6 address (no brackets, so no port).
        _ => format!("[{a}]:{HUB_PORT}"),
    }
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

/// A project with everything of it on its disk that [`Document::replace`]
/// needs. Open Project makes it on its worker: the UI thread does not wait for
/// the file server the project is on.
pub struct ReadProject {
    opened: OpenedProject,
    /// It is a `.bae` folder.
    folder: bool,
    /// The fonts packed with it.
    fonts: Vec<Vec<u8>>,
    history: Result<bae_sync::History, bae_agent::HistoryError>,
    lines: Result<Lines, bae_sync::SyncError>,
    /// What paths of footage in it start at.
    place: Option<Place>,
}

impl ReadProject {
    pub fn location(&self) -> Option<&Path> {
        self.opened.project.location()
    }
}

impl From<OpenedProject> for ReadProject {
    /// Reads what is missing.
    fn from(mut opened: OpenedProject) -> Self {
        let dir = opened.project.location().map(Path::to_owned);
        let history = bae_agent::load_named_versions(&opened.project);
        let lines = match (&dir, &history) {
            (Some(dir), Ok(history)) => Lines::load(dir, history, &mut opened.project.stage),
            _ => Ok(Lines::new()),
        };
        ReadProject {
            place: dir.as_deref().map(Place::of),
            folder: dir.is_some_and(|d| d.is_dir()),
            fonts: opened.font_data(),
            history,
            lines,
            opened,
        }
    }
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
}

/// The layer stack with every sublayer's version vector, strongest first.
#[derive(Debug, PartialEq)]
struct SavePoint(Vec<(SublayerId, VersionVector)>);

/// [`Document::state`]: every line's sublayer versions and the versions'.
#[derive(Debug, PartialEq)]
pub struct ProjectState(Vec<(Line, SavePoint)>, VersionVector);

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
            activity: bae_sync::Activity::new(),
            saved: vec![(Line::Main, SavePoint::of(&project.stage))],
            project,
            lines: Lines::new(),
            watching: Vec::new(),
            folder: false,
            generation: 0,
            saves: saving::Saves::default(),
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
            own_steps: Default::default(),
            variants: None,
            undo_limit: bae_model::DEFAULT_UNDO_LIMIT,
            display_name: String::new(),
            cleanup: FolderCleanup::default(),
            agent_commands: None,
            versions: SharedVersions::default(),
            prepared_versions: None,
            restoring: None,
            restore_wake: None,
            unread: stored::Unread::default(),
            viewing: None,
            aep: None,
            recovered: None,
            ae_without: false,
            save_notes: Vec::new(),
            sharing: None,
            pixels: blocks::Pixels::default(),
            edited: Arc::default(),
            agent_change: Arc::default(),
            agent_busy: Arc::default(),
            agent_touch: None,
            local_events: Arc::default(),
            closing: links::ClosingLinks::default(),
            give_up: false,
            share_later: None,
            named_saved: Default::default(),
            renamed_to: None,
            lost_on_close: false,
            catch_up: CATCH_UP_TIMEOUT,
            notices: Vec::new(),
            edit_notes: Vec::new(),
            showing: std::time::Duration::ZERO,
            refresh: std::time::Duration::from_secs(1) / 60,
        };
        doc.watch_history();
        doc
    }

    /// Add the commands app modules published in `Registry<dyn DynCommand>` (domain
    /// command crates such as `bae-motion`). Built-in ids are kept.
    pub fn add_module_commands(&mut self, app: &bae_app::App) {
        self.variants = app.get_registry::<bae_ui::CommandVariant>();
        self.module_commands = app.get_registry::<dyn bae_model::DynCommand>();
        if let Some(open) = app.resource::<bae_blocks::OpenBlocks>() {
            self.blocks_go_to(open.clone());
        }
        if let Some(steps) = app.resource::<bae_ui::own_steps::OwnSteps>() {
            self.own_steps = steps.clone();
        }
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

    /// What an agent changed since the last call (where its pointer goes).
    pub fn take_agent_touch(&mut self) -> Option<AgentTouch> {
        self.agent_touch.take()
    }

    /// Active file or project folder. Untitled projects have no location, nor
    /// has one of an older After Effects ([`Document::converted`]) or one opened
    /// from a copy ([`Document::recovered`]) until it is saved.
    pub fn location(&self) -> Option<&Path> {
        if self.converted().is_some() || self.recovered.is_some() {
            return None;
        }
        self.origin().or_else(|| self.project.location())
    }

    /// The project was opened from an auto-saved copy or from what a crash left, and
    /// was not saved since. As in After Effects 27 it has no file of its own yet:
    /// Save asks for one. Saved into the copy, it would go when newer copies come.
    pub fn recovered(&self) -> Option<&Recovered> {
        self.recovered.as_ref()
    }

    /// The copy the project was opened from ([`Document::recovered`]) is one of `project`:
    /// Save starts in its folder.
    pub fn recovered_of(&mut self, project: &Path) {
        if let Some(recovered) = &mut self.recovered {
            recovered.dir = project.parent().map(Path::to_owned);
        }
    }

    /// The project's file, or the one it was opened from while it has none of its own
    /// ([`Document::converted`]): its auto-saved copies are there, by that name.
    pub fn kept_at(&self) -> Option<&Path> {
        self.origin().or(self.location())
    }

    /// Tells the panels and scripts where the project is and what it is called.
    pub fn tell(&self, file: &bae_ui::files::ProjectFile) {
        file.set(self.location().map(Path::to_owned));
        let unsaved = self.converted().is_some() || self.recovered.is_some();
        let name = unsaved.then(|| self.save_name().0);
        file.set_name(name.map(PathBuf::from));
    }

    /// The older After Effects the open project's file is of ("18.4"). As in
    /// After Effects 26, the project is one of 26 from then on: it counts as
    /// changed, and is saved to another file (Save asks for one).
    pub fn converted(&self) -> Option<&str> {
        self.aep.as_ref()?.converted()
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
    /// flagged as unsynced, if there are edits of ours the remote has not
    /// shown it has ([`Sharing::clean`]): a link that has not heard from
    /// the remote yet (a slow NAS) does not make a project opened and not
    /// edited unsaved. The link may still be writing accepted edits.
    /// Otherwise it compares with the last open or save, or with what a
    /// closed link delivered; a link that failed to close since counts.
    ///
    /// Nobody else is there ([`Document::is_private`]): what is not in the
    /// project's file, as in any other program.
    pub fn is_dirty(&self) -> bool {
        let unsaved = || {
            self.lost_on_close
                || self.converted().is_some()
                || self.recovered.is_some()
                || self.project_changed()
                || self.versions_changed()
        };
        if self.is_private() {
            return unsaved();
        }
        match &self.sharing {
            Some(Sharing {
                connection: Some(c),
                ..
            }) => {
                let unsent =
                    (c.status().unsynced && self.unconfirmed_edits()) || self.edits_to_pump();
                // A project that is one file has what was saved into it,
                // also while its link has no connection.
                unsent && (self.folder || self.in_hub() || unsaved())
            }
            _ => unsaved(),
        }
    }

    /// The project is one file that nobody else has open, and none of the
    /// others' edits wait to get into it: it is edited as one's own. Unsaved
    /// changes are asked about, and can be given up; Save As leaves the file
    /// as it was saved last. (With others there, edits are shared as they are
    /// made: there is nothing to ask and nothing to take back.)
    pub fn is_private(&self) -> bool {
        self.is_file()
            && self
                .sharing
                .as_ref()
                .is_none_or(|s| !s.others_here && !s.others_unsaved && !self.in_hub())
    }

    /// The user closes the project without saving (`true`): what is not in its
    /// file goes with it (if nobody else is there by then).
    pub fn give_up_changes(&mut self, yes: bool) {
        self.give_up = yes;
    }

    /// See [`Document::give_up_changes`].
    pub fn gives_up_changes(&self) -> bool {
        self.give_up
    }

    /// Named versions or branches were made, changed or deleted since the last
    /// save. The history also keeps what BAE notes by itself (names of people,
    /// automatic snapshots): not worth asking about.
    fn versions_changed(&self) -> bool {
        let versions = self.versions.lock();
        if !versions.unsaved() {
            return false;
        }
        !self.is_file() || Named::of(&versions.history) != *self.named_saved.borrow()
    }

    /// The history as it is now is in the project's place.
    fn mark_versions_saved(&self) {
        let mut versions = self.versions.lock();
        versions.mark_saved();
        self.named_saved.replace(Named::of(&versions.history));
    }

    /// Shared through a hub, not through where it is.
    fn in_hub(&self) -> bool {
        self.sharing
            .as_ref()
            .is_some_and(|s| matches!(s.place, SharedPlace::Hub { .. }))
    }

    /// Local edits since the last [`Document::pump_sync`] (while shared).
    fn edits_to_pump(&self) -> bool {
        self.local_events
            .lock()
            .unwrap()
            .as_ref()
            .is_some_and(|events| !events.is_empty())
    }

    /// While shared: the project or its versions changed since
    /// [`Sharing::clean`], or it is `None`. Only our edits change them
    /// between pumps, and a pump keeps the point up to date with what it
    /// imports ([`Document::pump_sync`]).
    fn unconfirmed_edits(&self) -> bool {
        self.edits_to_pump()
            || self
                .sharing
                .as_ref()
                .and_then(|s| s.clean.as_ref())
                .is_none_or(|point| self.changed_since(point))
    }

    fn project_changed(&self) -> bool {
        self.lines_changed_since(&self.saved)
    }

    /// Some line is not at its version in `points` (in any order).
    fn lines_changed_since(&self, points: &[(Line, SavePoint)]) -> bool {
        let line = self.line();
        let lines = self
            .lines
            .lines()
            .filter_map(|l| Some((l, self.lines.stage(l)?)));
        std::iter::once((&line, &self.project.stage))
            .chain(lines)
            .any(|(l, stage)| {
                !points
                    .iter()
                    .any(|(s, at)| s == l && *at == SavePoint::of(stage))
            })
    }

    /// The project or its versions are not as in `point`. Lines in any
    /// order: switching lines reorders [`Document::state`].
    fn changed_since(&self, point: &ProjectState) -> bool {
        self.lines_changed_since(&point.0) || self.versions.lock().history.version() != point.1
    }

    /// Every line is as it is on disk (opened, saved as an AE project): what
    /// links still closing deliver or not no longer matters to it.
    fn mark_saved(&mut self) {
        self.saved = self.save_points();
        self.lost_on_close = false;
        self.closing.disown();
    }

    /// A link closed: what it took is the shared folder's or hub's now, so
    /// the project and its versions are as they are there, except what it
    /// could not take (`unsent`, [`bae_sync::Closing::unsynced`]: edits made offline,
    /// while connecting or read-only, too large, not written). The
    /// project's lines and its versions (`@history`) are judged apart: what
    /// is unsent of one keeps only that one unsaved.
    fn settle_after_close(&mut self, unsent: &[DocKey]) {
        if self.is_private() {
            // In the hidden folder next to the file is not saved.
            return;
        }
        let project_sent = unsent.iter().all(|doc| *doc == DocKey::History);
        let versions_sent = !unsent.contains(&DocKey::History);
        if project_sent {
            self.saved = self.save_points();
        }
        if versions_sent {
            self.mark_versions_saved();
        }
        if project_sent && versions_sent {
            self.lost_on_close = false;
        }
    }

    /// Each line's sublayer versions now.
    fn save_points(&self) -> Vec<(Line, SavePoint)> {
        let lines = self
            .lines
            .lines()
            .filter_map(|l| Some((l.clone(), SavePoint::of(self.lines.stage(l)?))));
        std::iter::once((self.line(), SavePoint::of(&self.project.stage)))
            .chain(lines)
            .collect()
    }

    /// The project and its versions as they are now, to tell later whether
    /// anything changed (auto-save does not copy the same state twice).
    pub fn state(&self) -> ProjectState {
        ProjectState(self.save_points(), self.versions.lock().history.version())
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
    /// saved), or "Untitled Project". One of an older After Effects says that it
    /// is converted, as there.
    pub fn display_name(&self) -> String {
        if let Some(source) = self.aep.as_ref().filter(|s| s.converted().is_some()) {
            return source.converted_name();
        }
        if let Some(from) = &self.recovered {
            return tr("{name} (recovered)").replace("{name}", &from.name);
        }
        self.location()
            .and_then(|p| p.file_name())
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| tr("Untitled Project").to_owned())
    }

    /// The name and the folder Save As starts with.
    pub fn save_name(&self) -> (String, Option<&Path>) {
        let mut name = self.display_name();
        if self.location().is_none() {
            let own = self.converted().map_or("bae", |_| "aep");
            name = format!("{name}.{own}");
        }
        let recovered = self.recovered.as_ref().and_then(|r| r.dir.as_deref());
        (
            name,
            recovered.or_else(|| self.kept_at().and_then(Path::parent)),
        )
    }

    /// The active AE project, if any.
    pub fn origin(&self) -> Option<&Path> {
        self.aep.as_ref().map(AepSource::path)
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
            crate::ui::program_name(),
            self.display_name()
        )
    }

    /// Labels for the Edit menu: `(can_undo, undo label, can_redo, redo label)`.
    /// Neither while the user may only read the project (they are refused).
    pub fn undo_state(&self) -> (Option<String>, Option<String>) {
        if self.read_only() {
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
    /// A shared project this user may only read ([`Document::read_only`])
    /// runs commands with every write refused: what only reads (a script
    /// that looks, a query) runs, what writes is [`Outcome::ReadOnly`], and
    /// so are undo and redo.
    pub fn run_with_output(&mut self, inv: &Invocation) -> (Outcome, serde_json::Value) {
        if self.viewing.is_some() && (self.command(&inv.id).is_some() || is_undo(&inv.id)) {
            return (Outcome::ReadOnly, serde_json::Value::Null);
        }
        let read_only = self.read_only();
        if read_only && is_undo(&inv.id) {
            return (Outcome::ReadOnly, serde_json::Value::Null);
        }
        let command = self.command(&inv.id);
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
                let own = &mut |step: &_| bae_ui::own_steps::swap(step, true);
                stage.undo_with(&self.author, own).is_some()
            }
            ids::REDO => {
                label(stage.redo_label(&self.author));
                let own = &mut |step: &_| bae_ui::own_steps::swap(step, false);
                stage.redo_with(&self.author, own).is_some()
            }
            ids::TAKE_BACK => {
                let group = bae_model::take_undo_group(&mut inv.params.clone());
                group.is_some_and(|group| stage.take_back(&self.author, group).is_some())
            }
            ids::OWN_STEP => {
                if let Some((label, step)) = self.own_steps.take(&inv.params) {
                    stage.push_own_step(&self.author, &label, step);
                }
                false
            }
            ids::REVERT_PREVIEW => stage.end_preview().is_some(),
            id => {
                let Some(cmd) = command else {
                    return (Outcome::Unknown, output);
                };
                let mut params = if inv.params.is_null() {
                    serde_json::json!({})
                } else {
                    inv.params.clone()
                };
                let allow: &dyn Fn(&SublayerId) -> bool = &|_| !read_only;
                // A dialog's live preview: shown here only, no step.
                if bae_model::take_preview(&mut params) {
                    let shown = stage.preview(&self.author, allow, |tx| cmd.run_json(tx, params));
                    return match shown {
                        Ok(_) => (Outcome::Changed, output),
                        Err(CommandError::Model(bae_model::ModelError::WriteDenied(_)))
                            if read_only =>
                        {
                            (Outcome::ReadOnly, output)
                        }
                        Err(error) => (Outcome::Failed(error), output),
                    };
                }
                // What BAE does by itself: the system's step, nobody's change.
                if bae_model::take_by_itself(&mut params) {
                    let saved = !self.project_changed();
                    let title = &cmd.info().title;
                    let author = AuthorId::system();
                    let stage = &mut self.project.stage;
                    let done = stage
                        .transact_guarded(&author, title, allow, |tx| cmd.run_json(tx, params));
                    return match done {
                        Ok((output, event)) => {
                            if saved {
                                self.saved = self.save_points();
                            }
                            let outcome = if event.changes.is_empty() {
                                Outcome::Unchanged
                            } else {
                                Outcome::Changed
                            };
                            (outcome, output)
                        }
                        Err(CommandError::Model(bae_model::ModelError::WriteDenied(_)))
                            if read_only =>
                        {
                            (Outcome::ReadOnly, output)
                        }
                        Err(error) => (Outcome::Failed(error), output),
                    };
                }
                // The commands of a dialog's OK: one step (and one History entry).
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
                label(Some(&text));
                if let (Some(log), Some(id), Some(_)) = (&self.history, group_id, group) {
                    log.group_next(id);
                }
                // `CommandRegistry::execute` with our label (same transaction, same
                // lock and write checks inside `Stage::transact`).
                match stage.transact_guarded(&self.author, &text, allow, |tx| {
                    if let Some(group) = group {
                        tx.join_undo_group(group);
                    }
                    cmd.run_json(tx, params)
                }) {
                    Ok((value, event)) => {
                        output = value;
                        self.edit_notes = event.notes;
                        !event.changes.is_empty()
                    }
                    Err(CommandError::Model(bae_model::ModelError::WriteDenied(_)))
                        if read_only =>
                    {
                        return (Outcome::ReadOnly, output);
                    }
                    Err(error) => return (Outcome::Failed(error), output),
                }
            }
        };
        let outcome = if changed {
            self.say_blocks();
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

    /// Named versions and branches are the shared project's too: refused
    /// while this user may only read it ([`Document::read_only`]).
    fn ensure_writable(&self) -> anyhow::Result<()> {
        anyhow::ensure!(!self.read_only(), "{}", tr(READ_ONLY_SHARED));
        Ok(())
    }

    /// Name the project as it is now (File ▸ Save Version…).
    pub fn create_version(&self, name: &str, note: &str) -> anyhow::Result<()> {
        self.ensure_writable()?;
        let mut versions = self.versions.lock();
        let line = versions.line.clone();
        versions
            .history
            .create_checkpoint(&line, &self.project.stage, &self.author, name, note)?;
        self.pin_blocks();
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
        self.save_versions(true)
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
        self.save_versions(true)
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
    /// undoable step. Blocks while the version is made on another thread
    /// (nothing is replayed on this one): the app's UI uses
    /// [`Document::begin_restore`] instead.
    #[cfg(test)]
    pub fn restore_version(&mut self, id: &CheckpointId) -> anyhow::Result<bool> {
        self.begin_restore(RestoreRequest::Version(id.clone()))?;
        self.finish_restore()
    }

    /// Put one layer back the way it was at a version (`RevertScope::Prim`):
    /// one undoable step (Edit ▸ Undo: Restore Layer “`name`”). `layer` is
    /// its path now, followed to wherever it was then; a layer deleted since
    /// (no prim at `layer` now) comes back from where it was then. Shared,
    /// the others get it like any edit. Blocks like
    /// [`Document::restore_version`].
    #[cfg(test)]
    pub fn restore_layer(
        &mut self,
        id: &CheckpointId,
        layer: &bae_model::PrimPath,
        name: &str,
    ) -> anyhow::Result<bool> {
        self.begin_restore(RestoreRequest::Layer {
            id: id.clone(),
            layer: layer.clone(),
            name: name.to_owned(),
        })?;
        self.finish_restore()
    }

    /// Waits for the rollback begun and applies it (tests, scripts: not
    /// on the app's UI thread).
    #[cfg(test)]
    pub(crate) fn finish_restore(&mut self) -> anyhow::Result<bool> {
        if let Some(r) = &self.restoring {
            r.pending.wait(std::time::Duration::from_secs(600));
        }
        self.poll_restore().unwrap_or(Ok(false))
    }

    /// Wakes the event loop when a rollback begun is ready
    /// ([`Document::poll_restore`] applies it then).
    pub fn set_restore_wake(&mut self, wake: Arc<dyn Fn() + Send + Sync>) {
        self.restore_wake = Some(wake);
    }

    /// Starts a rollback without replaying the project's history on this
    /// thread (#1248): the version it goes back to is made on another
    /// thread (`bae_sync::history::prepare_revert`), the Version History
    /// panel shows “Preparing …” with Cancel meanwhile, and
    /// [`Document::poll_restore`] applies it once it is ready, to the
    /// project as it is then (edits made meanwhile stay, as with any
    /// rollback). A rollback still being prepared is cancelled. The
    /// activity log's “back to before this step” is a
    /// [`RestoreRequest::Revert`].
    pub fn begin_restore(&mut self, request: RestoreRequest) -> anyhow::Result<()> {
        self.ensure_writable()?;
        self.cancel_restore();
        let (to, shown) = match &request {
            RestoreRequest::Version(id) | RestoreRequest::Layer { id, .. } => {
                self.return_to_current();
                let versions = self.versions.lock();
                let cp = versions
                    .history
                    .checkpoint(id)
                    .ok_or_else(|| bae_sync::SyncError::UnknownCheckpoint(id.0.clone()))?;
                let shown = match &request {
                    RestoreRequest::Layer { name, .. } => name.clone(),
                    _ => bae_ui_collab::shown_name(&cp),
                };
                (cp.version, shown)
            }
            RestoreRequest::TakeBack {
                sublayer,
                first,
                what,
                only,
            } => {
                self.return_to_current();
                let mut log = bae_sync::activity::Activity::new();
                log.update(&self.project.stage);
                let entry = log
                    .find(sublayer, *first)
                    .context("that edit is no longer in the activity")?;
                let to =
                    bae_sync::activity::rollback_version(&self.project.stage, &log, &entry, *only)?;
                (to, what.clone())
            }
        };
        let pending = bae_sync::history::prepare_revert(&self.project.stage, &to);
        if let Some(wake) = self.restore_wake.clone() {
            pending.on_ready(move || wake());
        }
        self.versions.lock().preparing = Some(shown);
        self.restoring = Some(PendingRestore { request, pending });
        Ok(())
    }

    /// A rollback is being prepared ([`Document::begin_restore`]).
    #[cfg(test)]
    pub fn restoring(&self) -> bool {
        self.restoring.is_some()
    }

    /// Stops preparing the rollback begun (Cancel in the panel).
    pub fn cancel_restore(&mut self) {
        if self.restoring.take().is_some() {
            self.versions.lock().preparing = None;
        }
    }

    /// The rollback begun, applied once its version is made: `None` while it
    /// is not (or none was begun); else whether the project changed. Call
    /// it every turn of the event loop; it compares and applies on this
    /// thread, and replays nothing.
    pub fn poll_restore(&mut self) -> Option<anyhow::Result<bool>> {
        if !self.restoring.as_ref()?.pending.is_ready() {
            return None;
        }
        let PendingRestore { request, pending } = self.restoring.take()?;
        self.versions.lock().preparing = None;
        let applied = self.apply_restore(&request, pending.version());
        // Held until applied: it holds what was made.
        drop(pending);
        Some(applied)
    }

    fn apply_restore(
        &mut self,
        request: &RestoreRequest,
        to: &bae_sync::ProjectVersion,
    ) -> anyhow::Result<bool> {
        self.ensure_writable()?;
        let event = match request {
            RestoreRequest::Version(id) => {
                if let Some(log) = &self.history {
                    log.label_next(tr("Restore Version"));
                }
                self.versions.lock().history.revert_to(
                    &mut self.project.stage,
                    &self.author,
                    id,
                    &RevertScope::Project,
                )?
            }
            RestoreRequest::Layer { layer, name, .. } => {
                if let Some(log) = &self.history {
                    log.label_next(tr("Restore Layer"));
                }
                bae_sync::history::revert(
                    &mut self.project.stage,
                    &self.author,
                    &format!("{RESTORE_LAYER_LABEL}“{name}”"),
                    to,
                    &RevertScope::Prim(layer.clone()),
                )?
            }
            RestoreRequest::TakeBack {
                sublayer,
                first,
                what,
                only,
            } => {
                use bae_sync::activity;
                if let Some(history) = &self.history {
                    history.label_next(tr(if *only {
                        "Undo One Edit"
                    } else {
                        "Go Back to Before an Edit"
                    }));
                }
                if *only {
                    let mut log = activity::Activity::new();
                    log.update(&self.project.stage);
                    let entry = log
                        .find(sublayer, *first)
                        .context("that edit is no longer in the activity")?;
                    let label = format!("{}{what}", activity::UNDO_ONE_LABEL);
                    activity::undo_one(&mut self.project.stage, &self.author, &label, &entry)?
                } else {
                    // The version made (`activity::go_back` would work it out
                    // again from the activity as it is now).
                    let label = format!("{}{what}", activity::GO_BACK_LABEL);
                    bae_sync::history::revert(
                        &mut self.project.stage,
                        &self.author,
                        &label,
                        to,
                        &RevertScope::Project,
                    )?
                }
            }
        };
        Ok(!event.is_empty())
    }

    /// Window ▸ Activity Log: the project back the way it was before the
    /// entry whose first edit is op `first` of `sublayer`
    /// (`bae_sync::activity::go_back`), or, `only`, that entry alone taken
    /// back (`undo_one`). One undoable step (Edit ▸ Undo: Go Back to Before
    /// “`what`”), listed in the activity; shared, the others get it like any
    /// edit.
    #[cfg(test)]
    pub fn take_back(
        &mut self,
        sublayer: &bae_model::SublayerId,
        first: bae_model::loro::ID,
        what: &str,
        only: bool,
    ) -> anyhow::Result<bool> {
        self.begin_restore(RestoreRequest::TakeBack {
            sublayer: sublayer.clone(),
            first,
            what: what.to_owned(),
            only,
        })?;
        self.finish_restore()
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
        self.pin_blocks();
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
        // The same for what reached the folder or hub (a line not built
        // until now is not in the point).
        if let Some(ProjectState(points, _)) = self.sharing.as_mut().and_then(|s| s.clean.as_mut())
            && !points.iter().any(|(l, _)| l == to)
        {
            points.push((to.clone(), SavePoint::of(&self.project.stage)));
        }
        if let Some(log) = &self.history {
            log.clear();
        }
        let known = self.main_stack();
        if let Some(sharing) = &mut self.sharing {
            sharing.conflicts =
                ConflictTracker::new(&self.project.stage, conflict_config(self.catch_up));
            sharing.placing.known = known;
        }
        Ok(())
    }

    pub fn rename_branch(&mut self, id: &BranchId, name: &str, note: &str) -> anyhow::Result<()> {
        self.ensure_writable()?;
        self.versions
            .lock()
            .history
            .rename_branch(id, &self.author, name, Some(note))?;
        self.save_versions(true)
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
        self.save_versions(true)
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
    /// None while this user may only read the shared project: it could not
    /// be sent, and the project would stay unsaved for good (#892 4).
    pub fn tick_versions(&mut self, now: Instant) -> Option<Instant> {
        if self.read_only() {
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
                self.pin_blocks();
                if let Err(error) = self.save_versions(false) {
                    tracing::warn!("automatic snapshot not saved: {error:#}");
                }
            }
            Ok(None) => {}
            Err(error) => tracing::warn!("automatic snapshot failed: {error}"),
        }
        self.versions.lock().auto.due_at().filter(|at| *at > now)
    }

    /// Has the project as it was at its newest named versions made on
    /// another thread, once each time the versions change, so restoring
    /// one (Restore Version, Restore Layer, an agent's `version_revert`)
    /// does not replay the project's history while the app waits: on a
    /// project shared for a while that took seconds (#1248). Cheap when
    /// nothing changed: call it every turn of the event loop.
    pub fn prepare_versions(&mut self) {
        let (key, versions) = {
            let v = self.versions.lock();
            let key = (v.line.clone(), v.history.version());
            if self.prepared_versions.as_ref() == Some(&key) {
                return;
            }
            let named = v.history.named_checkpoints(&v.line);
            let newest: Vec<_> = named
                .into_iter()
                .rev()
                .take(PREPARED_VERSIONS)
                .map(|c| c.version)
                .collect();
            (key, newest)
        };
        self.prepared_versions = Some(key);
        bae_sync::history::prepare_past_layers(&self.project.stage, &versions);
    }

    /// Write the versions now when the project on disk is the one they name
    /// (no unsaved changes); otherwise they are written with the next save.
    /// Those of a project that is one file go to its team folder like any
    /// edit while it is linked, and into the file when it is saved or closed.
    /// On the save thread, like a save. `asked`: the user hears if they are
    /// not written; if not, they go along with the next save.
    pub fn save_versions(&mut self, asked: bool) -> anyhow::Result<()> {
        match self.goes_to() {
            Some(location) => self.begin_save(&location, Kind::Versions { asked }),
            None => Ok(()),
        }
    }

    /// What to tell the user about them, once.
    pub fn take_storage_notice(&mut self) -> Option<StorageNotice> {
        self.unread.notice.take()
    }

    /// Read the named versions and branches that could not be read again
    /// (before a save). Once they can, they are merged into the ones in
    /// memory: a CRDT import, so the ones made in the meantime are kept, and
    /// the save writes them all.
    fn reread_stored(&mut self) {
        if self.unread.first().is_none() {
            return;
        }
        let Some(dir) = self
            .project
            .location()
            .filter(|p| p.exists())
            .map(Path::to_owned)
        else {
            return;
        };
        let shared = self.versions.clone();
        let mut guard = shared.lock();
        let versions = &mut *guard;
        if self.unread.history.is_some()
            && let Err(error) =
                bae_agent::reload_named_versions(&self.project, &mut versions.history)
        {
            tracing::warn!("{error}");
            self.unread.history_unreadable(&dir, &error);
            return;
        }
        // The branches the history lists, read with it. Nothing is written
        // until they are too (saving the branches removes the folders of
        // the ones not loaded).
        let main = if versions.line == Line::Main {
            &mut self.project.stage
        } else if let Some(main) = self.lines.stage_mut(&Line::Main) {
            main
        } else {
            return;
        };
        let merged = Lines::load(&dir, &versions.history, main)
            .map_err(anyhow::Error::new)
            .and_then(|read| {
                stored::absorb(
                    &mut self.project.stage,
                    &mut self.lines,
                    &versions.line,
                    &read,
                    &versions.history,
                )
            });
        match merged {
            Ok(()) => {
                self.unread.history = None;
                self.unread.branches = None;
                self.unread.notice =
                    Some(StorageNotice::Recovered(tr(stored::RECOVERED).to_owned()));
            }
            Err(error) => {
                tracing::warn!("branches of {}: {error:#}", dir.display());
                self.unread.history = None;
                self.unread.branches_unreadable(&dir, format!("{error:#}"));
            }
        }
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
        let registry = self.agent_registry();
        let read_only = self.read_only();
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
        self.agent_change.lock().unwrap().take();
        self.agent_busy
            .store(true, std::sync::atomic::Ordering::Relaxed);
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
                saves: None,
                read_only,
            }),
        });
        self.agent_busy
            .store(false, std::sync::atomic::Ordering::Relaxed);
        // Who changed what: the agent the last call's label names.
        let agent = written
            .borrow()
            .last()
            .and_then(|l| l.split_once(": "))
            .and_then(|(agent, _)| AuthorId::new(&format!("agent:{agent}")).ok());
        if let (Some(agent), Some((path, attr))) = (agent, self.agent_change.lock().unwrap().take())
        {
            self.agent_touch = Some(AgentTouch { agent, path, attr });
        }
        let changed = versions.history.version() != before;
        drop(versions);
        for job in queued.into_inner() {
            job(self);
        }
        if changed && let Err(error) = self.save_versions(false) {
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
    /// before anything is asked or discarded). `path` is its file, a `.bae`
    /// folder, or the `project.json` inside one.
    /// A package to try has a copy of another program's project ([`bae_host::files::leaves_alone`]).
    pub fn load(path: &Path) -> anyhow::Result<OpenedProject> {
        let opened = bae_host::files::load(path)?;
        if bae_host::files::leaves_alone(path) {
            return Self::copy_of(opened);
        }
        let path = project_path(path);
        if path.is_dir() {
            crate::file_association::mark_project_folder(&path);
        }
        Ok(opened)
    }

    /// [`Document::load`] with the edits of everyone sharing a project
    /// folder since its last save ([`crate::collab::read_shared`]), for
    /// reading it without joining the sharing: `bae pack`, `bae --headless`.
    /// Opening a project to edit it joins the sharing instead, which reads
    /// those edits as it goes.
    pub fn load_with_logs(path: &Path) -> anyhow::Result<OpenedProject> {
        let mut opened = Self::load(path)?;
        crate::collab::read_shared(path, &mut opened.project.stage, None)?;
        Ok(opened)
    }

    /// Adopt the exact bytes and model loaded by the Open Project worker.
    pub fn replace_from_ae(&mut self, opened: impl Into<ReadProject>, source: AepSource) {
        self.replace(opened);
        self.aep = Some(source);
        // Every layer is a new operation to encode: do it before the user saves.
        self.project.encode_ahead();
    }

    /// The project that was read: an After Effects one with its source.
    pub fn replace_read(&mut self, opened: impl Into<ReadProject>, source: Option<AepSource>) {
        match source {
            Some(source) => self.replace_from_ae(opened, source),
            None => self.replace(opened),
        }
    }

    /// Which project is open, counted: another one after Open or New Project.
    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// Replace the open project with a loaded one (unsaved changes are dropped:
    /// ask first). A shared project stops being shared. Given a [`ReadProject`],
    /// it reads nothing from the project's disk.
    pub fn replace(&mut self, opened: impl Into<ReadProject>) {
        let ReadProject {
            opened,
            folder,
            fonts,
            history,
            lines,
            place,
        } = opened.into();
        self.leave_saves();
        let unsaved = self.is_dirty() && !self.give_up;
        self.stop_sharing();
        // A package's own fonts win over installed ones (workstream 21).
        bae_text::add_project_fonts(fonts);
        self.aep = None;
        self.generation += 1;
        self.renamed_to = None;
        self.project = opened.project;
        self.recovered = self
            .project
            .location()
            .and_then(bae_host::copies::recovered);
        let skipped = self.project.skipped_sublayers();
        if !skipped.is_empty() {
            tracing::warn!(
                "sublayers {skipped:?} were not loaded: each has the files of one listed before \
                 it (their names differ only in case or Unicode form)"
            );
            self.notices.push(SharingNotice::NotLoaded {
                layers: skipped.to_vec(),
            });
        }
        if self.project.had_unfinished_save() {
            self.notices.push(SharingNotice::Unfinished);
        }
        self.project.stage.set_undo_limit(self.undo_limit);
        self.assets = opened.assets;
        self.viewing = None;
        self.watching.clear();
        let dir = self.project.location().map(Path::to_owned);
        self.folder = folder;
        // Versions or branches that cannot be read are not written over
        // while the project is open ([`stored`]).
        self.unread = stored::Unread::default();
        let history = history.unwrap_or_else(|error| {
            tracing::warn!("{error}");
            if let Some(dir) = &dir {
                self.unread.history_unreadable(dir, &error);
            }
            bae_sync::History::new()
        });
        let mut versions = self.versions.lock();
        versions.reset(history);
        self.named_saved.replace(Named::of(&versions.history));
        self.lines = lines.unwrap_or_else(|error| {
            if let Some(dir) = &dir {
                tracing::warn!("branches of {}: {error}", dir.display());
                self.unread.branches_unreadable(dir, &error);
            }
            Lines::new()
        });
        drop(versions);
        self.unread.tell();
        self.mark_saved();
        if let Some(log) = &self.history {
            log.clear();
        }
        self.renew_blocks(unsaved);
        self.watch_history();
        self.note_footage(true, place);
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
    /// The name the user goes by, from the preferences (empty: none; the
    /// others show the account name). A shared project's history gets it
    /// with the next pump ([`Document::publish_name`]).
    pub fn set_display_name(&mut self, name: &str) {
        self.display_name = name.trim().to_owned();
    }

    /// Delete a shared folder's logs of collaborators away for `after`, once
    /// another log holds everything in them (`None`: keep every log;
    /// Preferences ▸ Project ▸ Collaboration). For links made from now on.
    pub fn set_departed_after(&mut self, after: Option<std::time::Duration>) {
        self.cleanup.after = after;
    }

    pub fn set_undo_limit(&mut self, limit: usize) {
        self.undo_limit = limit;
        self.project.stage.set_undo_limit(limit);
    }

    /// Open a project in place of the current one ([`Document::load`] +
    /// [`Document::replace`]).
    pub fn open(&mut self, path: &Path) -> anyhow::Result<()> {
        if crate::files::opens_as_premiere(path) {
            let lookup = bae_effects::registries::ae_effect_lookup(&Default::default());
            let (opened, _) = Self::load_premiere(path, &lookup)?;
            self.replace(opened);
            return Ok(());
        }
        if crate::files::opens_as_ae(path) {
            // Headless: effects BAE has are matched by the registries the
            // effect crates published.
            let (opened, (source, _)) = Self::load_ae(
                path,
                &bae_effects::registries::ae_effect_lookup(&Default::default()),
            )?;
            self.replace_from_ae(opened, source);
            return Ok(());
        }
        let opened = Self::load(path)?;
        self.replace(opened);
        Ok(())
    }

    /// [`Document::open`], with a shared folder's edits since its last save
    /// ([`Document::load_with_logs`]): `bae --headless <project>`.
    pub fn open_with_logs(&mut self, path: &Path) -> anyhow::Result<()> {
        if crate::files::opens_as_ae(path) || crate::files::opens_as_premiere(path) {
            return self.open(path);
        }
        let opened = Self::load_with_logs(path)?;
        self.replace(opened);
        Ok(())
    }

    /// Keep the template's stage, manifest and asset locator in an untitled document.
    pub fn load_template(path: &Path) -> anyhow::Result<OpenedProject> {
        Self::copy_of(Self::load(path)?)
    }

    /// `opened` in no place of its own: the first save asks where.
    fn copy_of(opened: OpenedProject) -> anyhow::Result<OpenedProject> {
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
                let media = bae_model::asset::join_relative(base, rel);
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

    /// Save a Copy: write the project to `path` without changing its location
    /// or unsaved state. Files embedded in the project go with it.
    pub fn save_a_copy(&mut self, path: &Path) -> anyhow::Result<()> {
        if crate::files::is_ae_project(path) {
            anyhow::ensure!(
                !path.exists(),
                "{}",
                tr("“{file}” already exists. Choose another name.")
                    .replace("{file}", &path.display().to_string())
            );
            let (_, notes) = self.write_aep(path)?;
            self.save_notes.extend(notes);
            return Ok(());
        }
        self.leave_ae()?;
        self.begin_save(path, Kind::Copy)
    }

    /// Save a Copy As 25.x, 24.x, 23.x: an AE project the older After Effects `to`
    /// opens; the open project stays what it is.
    pub fn save_older_copy(
        &mut self,
        path: &Path,
        to: bae_interop_ae::aep::Older,
    ) -> anyhow::Result<()> {
        anyhow::ensure!(
            !path.exists(),
            "{}",
            tr("“{file}” already exists. Choose another name.")
                .replace("{file}", &path.display().to_string())
        );
        let notes = self.write_older_copy(path, to)?;
        self.save_notes.extend(notes);
        Ok(())
    }

    /// Save As over another existing `.bae` project folder (issue #126): the
    /// project is written next to it first, as one file, then swapped in; if
    /// anything fails, the existing project is left as it was. Never over a
    /// folder that is or was shared: its `updates/` holds the others' edits
    /// and versions since its last save (#737 D).
    pub fn save_as_replacing(&mut self, target: &Path) -> anyhow::Result<()> {
        anyhow::ensure!(
            !crate::collab::was_shared(target),
            "{}",
            tr(crate::files::SHARED_TARGET).replace("{file}", &target.display().to_string())
        );
        self.leave_ae()?;
        self.begin_save(target, Kind::Project)
    }

    /// What the panic hook needs to write a recovery copy of the project
    /// ([`crate::emergency`]): no export now, only the document handles and
    /// versions, so it can be taken after every change.
    pub fn crash_snapshot(&self) -> CrashSnapshot {
        let mut manifest = self.project.manifest.clone();
        self.note_copy_of(&mut manifest);
        CrashSnapshot {
            read: self.main_stage().crash_reader(),
            manifest,
        }
    }

    /// Auto-save: a copy of the project's own data, taken now, to be written
    /// on any thread. Files embedded in the project stay in it (AE's auto-save
    /// never copies footage): copying them into every version multiplied the
    /// disk use.
    pub fn copy_job(&self) -> CopyJob {
        let mut contents = self.contents().with_files_of(None);
        let blocks = self.blocks_for_copy(&mut contents);
        CopyJob(contents, blocks)
    }

    /// [`Document::copy_job`], written here.
    #[cfg(test)]
    pub fn save_copy(&self, target: &Path) -> anyhow::Result<()> {
        self.copy_job().write(target)
    }

    /// Save as a `.bae` folder, as earlier versions did: for tests of
    /// projects that are one.
    #[cfg(test)]
    pub fn save_as_folder(&mut self, dir: &Path) -> anyhow::Result<()> {
        let saved = self.contents().write_folder(dir)?;
        self.with_main(|p| p.saved(&saved));
        self.folder = true;
        self.mark_saved();
        self.mark_versions_saved();
        self.assets = AssetLocator::for_project(&self.project)?;
        Ok(())
    }

    /// Write the project to `target` and adopt its place. Files embedded in
    /// it stay reachable under the same `assets/…` names. A save that puts a
    /// project edited together somewhere else leaves the old place
    /// ([`Document::leave_if_moved`]).
    fn write(&mut self, target: &Path) -> anyhow::Result<()> {
        if !crate::files::is_ae_project(target) {
            self.leave_ae()?;
            return self.begin_save(target, Kind::Project);
        }
        let unsent_offline = self.unsent_offline();
        let (saved, notes) = self.write_aep(target)?;
        self.aep = Some(saved);
        self.recovered = None;
        self.save_notes.extend(notes);
        self.mark_saved();
        self.mark_versions_saved();
        self.leave_if_moved(unsent_offline);
        Ok(())
    }

    // ---- sharing ----

    /// Edit the project together with everyone who has it open: edits go out
    /// to its team folder (its own folder, for a `.bae` folder) and come in
    /// from it as they happen. `wake` is called on a background thread
    /// whenever [`Document::pump_sync`] should run soon.
    pub fn share(
        &mut self,
        client: ClientId,
        wake: Arc<dyn Fn() + Send + Sync>,
    ) -> anyhow::Result<()> {
        let location = self
            .location()
            .filter(|l| crate::collab::is_team_project(l))
            .map(Path::to_owned)
            .context(tr(
                "Only a BAE project can be edited together. Save the project as a .bae file first.",
            ))?;
        self.stop_sharing();
        if self.closing.is_leaving(&location) {
            // Closed a moment ago and still being put away (reverted, opened
            // again): its edits would come back.
            self.share_later = Some((client, wake));
            return Ok(());
        }
        let target = Target::Folder(location.clone());
        self.start_sharing(SharedPlace::Folder(location), target, client, wake);
        Ok(())
    }

    /// Share the project as `project` on the hub at `address` (`host:port`,
    /// over ws://; without a port the hub's own, [`HUB_PORT`]): the hub gets
    /// what it does not have, and everyone on that project gets the edits as
    /// they happen. In a new project this joins it. `token`: the hub's, if
    /// it asks for one.
    pub fn share_hub(
        &mut self,
        address: &str,
        project: &str,
        token: Option<String>,
        client: ClientId,
        wake: Arc<dyn Fn() + Send + Sync>,
    ) {
        self.stop_sharing();
        let address = &hub_address(address);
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

    /// Join the hub's project `project` at `address` from a new project
    /// (File ▸ Collaborate ▸ Join Hub Project…): [`Document::share_hub`],
    /// and the project takes the stack and path mappings someone sharing it
    /// published, once they arrive (`bae_sync::Layout`, spec 2.5): a hub has
    /// no `project.json`.
    pub fn join_hub(
        &mut self,
        address: &str,
        project: &str,
        token: Option<String>,
        client: ClientId,
        wake: Arc<dyn Fn() + Send + Sync>,
    ) {
        self.share_hub(address, project, token, client, wake);
        if let Some(sharing) = self.sharing.as_mut() {
            sharing.layout.adopt = true;
        }
    }

    fn start_sharing(
        &mut self,
        place: SharedPlace,
        target: Target,
        client: ClientId,
        wake: Arc<dyn Fn() + Send + Sync>,
    ) {
        let connection = connect(
            &target,
            client.clone(),
            wake.clone(),
            &self.author,
            &self.activity,
            self.cleanup,
            true,
        );
        // Not shared at the moment (`share` stops sharing first): a project
        // as it was opened or saved has nothing of ours the others lack, as
        // far as is known before the remote says what it has.
        let clean = (!self.is_dirty()).then(|| self.state());
        let placing = Placing {
            known: self.main_stack(),
            ..Placing::default()
        };
        self.sharing = Some(Sharing {
            place,
            target,
            connection: Some(connection),
            client,
            wake,
            conflicts: ConflictTracker::new(&self.project.stage, conflict_config(self.catch_up)),
            online: false,
            online_since: None,
            twins_since: None,
            pending_download: false,
            behind_since: None,
            upload_too_large: false,
            history_too_large: false,
            paused: false,
            access: Access::Unknown,
            same_files: std::collections::BTreeSet::new(),
            clean,
            layout: LayoutSync::default(),
            placing,
            of_file: self.is_file(),
            others_here: false,
            others_unsaved: false,
            recovering: self.is_file(),
            set_aside: None,
            name_checked: None,
        });
        *self.local_events.lock().unwrap() = Some(Vec::new());
    }

    /// The user is busy now (input, playback): a shared folder's large
    /// snapshots that can wait, wait (`bae_sync::Activity`, #1110).
    pub fn note_activity(&self) {
        self.activity.touch();
    }

    /// The shared folder's link, while the project is shared.
    pub fn sharing(&self) -> Option<&Sharing> {
        self.sharing.as_ref()
    }

    pub fn sharing_mut(&mut self) -> Option<&mut Sharing> {
        self.sharing.as_mut()
    }

    /// File ▸ Collaborate ▸ Work Offline: the link closes (what is left
    /// goes out in the background, [`Document::poll_closing_links`] tells
    /// if it fails); edits stay here until [`Document::work_online`], which
    /// reconnects and summarizes what merged meanwhile. What the link did
    /// not take stays an unsaved change, and so does every edit made
    /// offline.
    pub fn work_offline(&mut self) {
        let Some(unsent) = self.close_link(true) else {
            return;
        };
        self.settle_after_close(&unsent);
        if let Some(sharing) = self.sharing.as_mut() {
            sharing.conflicts.connection_lost(&self.project.stage);
            sharing.online = false;
            sharing.online_since = None;
            sharing.pending_download = false;
            sharing.behind_since = None;
            sharing.upload_too_large = false;
            sharing.history_too_large = false;
        }
    }

    /// Back from working offline: the link reconnects.
    pub fn work_online(&mut self) {
        let author = self.author.clone();
        let activity = self.activity.clone();
        let cleanup = self.cleanup;
        if let Some(sharing) = self.sharing.as_mut()
            && sharing.connection.is_none()
        {
            sharing.paused = false;
            sharing.connection = Some(connect(
                &sharing.target,
                sharing.client.clone(),
                sharing.wake.clone(),
                &author,
                &activity,
                cleanup,
                // Never linked before it went offline.
                sharing.access == Access::Unknown,
            ));
        }
    }

    /// How long a reconnect waits to catch up before the conflict notices
    /// resume without a summary ([`CATCH_UP_TIMEOUT`]); for tests.
    #[cfg(test)]
    pub(crate) fn set_catch_up_timeout(&mut self, timeout: std::time::Duration) {
        self.catch_up = timeout;
    }

    /// Shared, and this user may only read it (spec 7.5: a hub's read-only
    /// token, a shared folder they cannot write). The last access a link
    /// gave counts while working offline and until a new link knows its
    /// own; [`Access::Unknown`] (never told) counts as writable.
    pub fn read_only(&self) -> bool {
        let Some(sharing) = &self.sharing else {
            return false;
        };
        let live = sharing
            .connection
            .as_ref()
            .map(Connection::access)
            .filter(|a| *a != Access::Unknown);
        live.unwrap_or(sharing.access) == Access::Read
    }

    /// Its link is still writing the last edits: they may not get there, so
    /// they count as unsaved (the save puts them into the file).
    pub fn count_unsent_as_unsaved(&mut self) {
        self.lost_on_close = true;
    }

    /// The project is one file (not a `.bae` folder of an earlier version,
    /// not an After Effects project, not untitled).
    pub fn is_file(&self) -> bool {
        self.origin().is_none() && self.project.location().is_some() && !self.folder
    }

    /// The folder or hub showed it has every edit of ours, or none was made
    /// since the project was opened as it is there ([`Sharing::clean`]);
    /// for tests.
    #[cfg(test)]
    pub(crate) fn nothing_unconfirmed(&self) -> bool {
        self.sharing.is_some() && !self.unconfirmed_edits()
    }

    /// A reconnect still waits to catch up before the conflict notices
    /// resume and its merge is summarized ([`CATCH_UP_TIMEOUT`]); for tests.
    #[cfg(test)]
    pub(crate) fn catching_up(&self) -> bool {
        self.sharing
            .as_ref()
            .is_some_and(|s| s.conflicts.offline_since().is_some())
    }

    /// Shared, and working offline.
    pub fn is_offline(&self) -> bool {
        self.sharing
            .as_ref()
            .is_some_and(|s| s.connection.is_none())
    }

    /// Before the project goes away (quit, close, open, new): its link
    /// closes now, while the user can still keep the project, so that what
    /// did not reach the shared folder or hub is known (unsaved changes,
    /// [`Document::own_link_closing`]). [`Document::resume_link`] brings it
    /// back if the project stays. Nothing to do working offline.
    pub fn pause_link(&mut self) {
        let Some(unsent) = self.close_link(true) else {
            return;
        };
        self.settle_after_close(&unsent);
        if let Some(sharing) = self.sharing.as_mut() {
            // A pause, not working offline: the others' edits after it are
            // not summarized as an offline merge.
            sharing.paused = true;
            sharing.online = false;
            sharing.online_since = None;
            sharing.pending_download = false;
            sharing.behind_since = None;
            sharing.upload_too_large = false;
            sharing.history_too_large = false;
        }
    }

    /// The link [`Document::pause_link`] closed, while the project stayed.
    pub fn is_paused(&self) -> bool {
        self.sharing.as_ref().is_some_and(|s| s.paused)
    }

    /// The project stayed: the link [`Document::pause_link`] closed
    /// connects again.
    pub fn resume_link(&mut self) {
        if self.is_paused() {
            self.work_online();
        }
    }

    /// Stop sharing: what is still to send goes out in the background
    /// ([`Document::poll_closing_links`] tells if it fails). What did not
    /// reach the shared folder or hub ([`bae_sync::Closing::unsynced`], every edit made
    /// while working offline) stays an unsaved change.
    pub fn stop_sharing(&mut self) {
        if let Some(unsent) = self.close_link(true) {
            self.settle_after_close(&unsent);
        }
        // Working offline there was no link: what was saved when it closed
        // stays, the edits since are unsaved.
        self.leave_place();
        *self.local_events.lock().unwrap() = None;
    }

    /// Not edited together any more. The last one to leave a project that is
    /// one file puts everyone's edits into the file (in the background, once
    /// our link let go; [`links`]).
    fn leave_place(&mut self) {
        self.share_later = None;
        let give_up = std::mem::take(&mut self.give_up);
        self.blocks_given_up(give_up);
        let (private, dirty) = (self.is_private(), self.is_dirty());
        let blocks = self.blocks_to_leave();
        if let Some(sharing) = self.sharing.take()
            && let SharedPlace::Folder(place) = sharing.place
        {
            let how = if !private {
                HowToLeave::Keep
            } else if dirty && !give_up {
                // Nobody was asked (the system shuts down): the file stays as
                // it was saved, the changes are back when it is opened again
                // ([`SharingNotice::Recovered`]).
                return;
            } else {
                // Saved, or given up: nothing in the folder is missing in the
                // file, which may be gigabytes to write again.
                HowToLeave::GiveUp(sharing.client)
            };
            let blocks = blocks.filter(|_| how == HowToLeave::Keep);
            self.closing.put_away(place, how, blocks);
        }
    }

    /// Close the link for a save that moves the project's folder: its edits
    /// go out first. The link comes back with [`Document::work_online`].
    fn close_link_to_move(&mut self) -> Option<bae_sync::Closing> {
        let sharing = self.sharing.as_mut()?;
        let connection = sharing.connection.take()?;
        sharing.online = false;
        sharing.online_since = None;
        let mut guard = self.versions.lock();
        let versions = &mut *guard;
        Some(connection.close(&mut ProjectDocs::with_lines(
            &mut self.project.stage,
            &mut versions.history,
            &versions.line,
            &mut self.lines,
        )))
    }

    /// Close the shared project's link, if it has one (not working
    /// offline): what it still has goes out in the background, kept in
    /// [`Document::closing`] until done. `own`: the result decides whether
    /// the open project has unsaved changes. Returns what the link could
    /// not take ([`bae_sync::Closing::unsynced`]). A link with nothing of
    /// ours in it ([`Sharing::clean`]) leaves nothing unsaved and is kept
    /// only to be waited for: a NAS or hub that does not answer its close
    /// makes no question, and its failure is not told (#737 review I).
    fn close_link(&mut self, own: bool) -> Option<Vec<DocKey>> {
        // Every edit of ours reached the folder or hub (or none was made
        // since the project was opened as it is there): what the link still
        // counts as unsynced only means it has not heard from the remote
        // since it connected.
        let ours = self.unconfirmed_edits();
        let sharing = self.sharing.as_mut()?;
        let connection = sharing.connection.take()?;
        let place = sharing.place.name();
        let mut guard = self.versions.lock();
        let versions = &mut *guard;
        let closing = connection.close(&mut ProjectDocs::with_lines(
            &mut self.project.stage,
            &mut versions.history,
            &versions.line,
            &mut self.lines,
        ));
        drop(guard);
        if !ours {
            self.closing.add_idle(closing, place);
            return Some(Vec::new());
        }
        let unsent = closing.unsynced().to_vec();
        self.closing.add(closing, place, own);
        Some(unsent)
    }

    /// Edits and versions the shared folder never got because the project
    /// works offline, before a save marks them saved.
    fn unsent_offline(&self) -> bool {
        self.is_offline() && self.is_dirty()
    }

    /// After a save: a project shared through a folder that is now
    /// somewhere else (Save As, Increment and Save, Save As over another
    /// project, an After Effects project) is not shared any more. Its link
    /// closes, so the edits from now on are this project's own and the
    /// others in the folder do not get them; the shell tells the user
    /// ([`SharingNotice::LeftFolder`]). A save in the folder itself and a
    /// project on a hub go on sharing. `unsent_offline`: what working
    /// offline kept from the folder ([`Document::unsent_offline`]).
    fn leave_if_moved(&mut self, unsent_offline: bool) {
        let Some(SharedPlace::Folder(folder)) = self.sharing.as_ref().map(|s| &s.place) else {
            return;
        };
        if self.location().is_some_and(|l| same_path(l, folder)) {
            return;
        }
        let folder = folder.clone();
        let place = SharedPlace::Folder(folder.clone()).name();
        // Saved where it is now: what the old folder does not get is not
        // lost, so the link is not the project's own any more.
        let unsent = self.close_link(false);
        // Nobody else was there: the old file stays as it was saved last.
        let alone = (self.sharing.as_ref())
            .is_some_and(|s| s.of_file && !s.others_here && !s.others_unsaved);
        if alone && let Some(sharing) = self.sharing.take() {
            self.share_later = None;
            self.closing
                .put_away(folder, HowToLeave::GiveUp(sharing.client), None);
        }
        self.leave_place();
        *self.local_events.lock().unwrap() = None;
        if alone {
            return;
        }
        self.notices.push(SharingNotice::LeftFolder {
            place,
            unsent: unsent_offline || unsent.is_some_and(|u| !u.is_empty()),
        });
    }

    /// Links still closing in the background.
    pub fn has_closing_links(&self) -> bool {
        !self.closing.is_empty()
    }

    /// The edits of projects that were closed are still being put into their
    /// files.
    pub fn is_putting_away(&self) -> bool {
        self.closing.putting_away()
    }

    /// The projects closed whose edits are still being put into their files,
    /// to wait for before the process ends. What is not done by then stays
    /// in the team folder, for the next one to open the project.
    pub fn take_put_away(&mut self) -> PuttingAway {
        let blocks = self.blocks_to_close();
        self.closing.take_put_away(blocks)
    }

    /// [`Document::take_put_away`], waited for.
    #[cfg(test)]
    pub fn wait_put_away(&mut self) {
        self.take_put_away().wait();
    }

    /// Projects closed are noted in `pending` until their edits are in their
    /// files; those an earlier run left are put away now. `wake` is called
    /// when one is done ([`Document::poll_closing_links`]).
    pub fn put_away_with(&mut self, pending: put_away::Pending, wake: Arc<dyn Fn() + Send + Sync>) {
        self.closing.pending = pending;
        self.closing.wake = Some(wake);
        self.closing.put_away_pending();
    }

    /// The open project's own link is still closing, and the project was
    /// not saved since: its last edits may not have arrived yet (they are
    /// still here).
    pub fn own_link_closing(&self) -> bool {
        self.closing.own_writing()
    }

    /// The shared places other projects' links are still writing to.
    pub fn others_closing(&self) -> Vec<String> {
        self.closing.others_writing()
    }

    /// Look at the links closing in the background (does not block; call
    /// when woken and after commands that close one). A failed one is told
    /// ([`SharingNotice::CloseFailed`]); if it was the open project's own,
    /// the project has unsaved changes until it is saved.
    pub fn poll_closing_links(&mut self) {
        let failed = self.closing.poll();
        for done in self.closing.take_put_away_results() {
            if let Some(why) = done.failed {
                let place = SharedPlace::Folder(done.place).name();
                self.notices.push(SharingNotice::NotPutAway { place, why });
            }
        }
        if let Some((client, wake)) = self.share_later.take()
            && let Err(error) = self.share(client, wake)
        {
            tracing::warn!("editing together: {error:#}");
        }
        self.lost_on_close |= failed.own;
        self.notices.extend(
            failed
                .places
                .into_iter()
                .map(|place| SharingNotice::CloseFailed { place }),
        );
    }

    /// Wait for the open project's own closing link until `deadline` (not
    /// again if waited for before), then [`Document::poll_closing_links`].
    pub fn wait_own_link(&mut self, deadline: Instant) {
        self.closing.wait(deadline, |own| own);
        self.poll_closing_links();
    }

    /// [`Document::wait_own_link`] for the other links still closing (of
    /// projects open before, or of this one before it was saved).
    pub fn wait_other_links(&mut self, deadline: Instant) {
        self.closing.wait(deadline, |own| !own);
        self.poll_closing_links();
    }

    /// Runs `save` with what an AE project cannot have left out of it, for a
    /// user who was told ([`AeRefused`]) and saves it all the same.
    pub fn leaving_out<T>(&mut self, save: impl FnOnce(&mut Self) -> T) -> T {
        self.ae_without = true;
        let done = save(self);
        self.ae_without = false;
        done
    }

    /// What to tell the user of the saves since the last call: an AE project
    /// written anew, keyframes that are not in it.
    pub fn take_save_notes(&mut self) -> Vec<String> {
        std::mem::take(&mut self.save_notes)
    }

    /// Has `note` told with them.
    pub fn add_save_note(&mut self, note: String) {
        self.save_notes.push(note);
    }

    /// What [`Self::take_save_notes`] will give.
    pub fn save_notes(&self) -> &[String] {
        &self.save_notes
    }

    /// What to tell the user about sharing since the last call.
    pub fn take_sharing_notices(&mut self) -> Vec<SharingNotice> {
        std::mem::take(&mut self.notices)
    }

    /// What the last command's step says to the user: the agent proposals
    /// they took over by editing, edits a stronger sublayer hides.
    pub fn take_edit_notes(&mut self) -> Vec<bae_model::EditNote> {
        std::mem::take(&mut self.edit_notes)
    }

    /// Everything after the pump that last took in others' edits, up to the
    /// frame that shows them, took this thread `time` (without waiting for the
    /// screen or the GPU): the next pump leaves room for it. The screen shows a
    /// new picture every `refresh`.
    pub fn took_to_show(&mut self, time: std::time::Duration, refresh: std::time::Duration) {
        self.showing = time;
        self.refresh = refresh;
    }

    /// Exchange edits with the shared folder (call when woken, and about
    /// once a second). A sublayer a collaborator created joins the stack
    /// where they have it (stacks are not shared, the place of a new
    /// sublayer is, spec 2.5).
    ///
    /// Our edits since the last pump go to the conflict tracker first; after
    /// the pump it says which of them someone else's met. Leaving `Online`
    /// marks the project offline; once back online and caught up, the merge
    /// of what happened meanwhile comes out to be summarized.
    pub fn pump_sync(&mut self) -> Option<SyncPump> {
        // What we make now must not meet a prim of the same name: others are
        // here, or may be while there is no link.
        let sharing = self.sharing.as_ref();
        let apart = sharing.is_some_and(|s| s.others_here || !s.online);
        self.project.stage.set_names_apart(apart);
        // Our layout, name and new sublayers' places before the pump, so
        // they go out with it and count as ours until the remote has them.
        self.publish_layout();
        self.publish_name();
        self.record_placements();
        // Nothing of ours unconfirmed before the pump: what it imports
        // keeps it so (its changes are the others').
        let was_clean = self.sharing.as_ref()?.connection.is_some() && !self.unconfirmed_edits();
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
        // Whatever is not in the file from now on may be ours.
        sharing.recovering &= events.is_empty();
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
        // Hundreds of layers somebody pasted come in over several frames.
        let busy = bae_gpu::warm_up::user_is_busy();
        let budget = import_budget(busy, self.showing, self.refresh);
        connection.set_import_budget(Some(budget));
        let began = Instant::now();
        let mut outcome = connection.pump(&mut docs);
        if !outcome.events.is_empty() {
            let ms = |d: std::time::Duration| d.as_secs_f32() * 1000.0;
            // `BAE_LOG=bae_frame=debug`: each step, next to the time of the
            // frame that shows it (the shell's).
            tracing::debug!(
                target: "bae_frame",
                took = ms(began.elapsed()),
                budget = ms(budget),
                showing = ms(self.showing),
                refresh = ms(self.refresh),
                busy,
                "took in"
            );
        }
        if connection.access() != Access::Unknown {
            sharing.access = connection.access();
        }
        let online = connection.is_online();
        let unshared = match (!online).then(|| connection.status().state) {
            Some(ConnectionState::Failed {
                failure: Failure::NotShared,
                reason,
            }) => Some(reason),
            _ => None,
        };
        let confirmed = online && has_all_of(connection.session().remote_versions(), &docs);
        let hub = online && matches!(sharing.place, SharedPlace::Hub { .. });
        let file = connection.link_notes().file.clone();
        let alone = !sharing.others_here;
        if online {
            sharing.others_here = !connection.presence().is_empty();
        }
        let first_came = alone && sharing.others_here;
        sharing.others_unsaved = file.others_unsaved;
        // The folder's edits are all here: is there something nobody saved?
        let recovered = sharing.recovering && online && connection.behind(&docs).is_empty();
        sharing.recovering &= !recovered;
        let now = Instant::now();
        let behind = hub && !connection.behind(&docs).is_empty();
        sharing.behind_since = behind.then(|| sharing.behind_since.unwrap_or(now));
        let pending = sharing
            .behind_since
            .is_some_and(|t| now.duration_since(t) >= PENDING_SHOWN_AFTER);
        let too_large = if online {
            connection.session().too_large(&docs)
        } else {
            Vec::new()
        };
        let history_too_large = too_large.contains(&DocKey::History);
        let too_large = too_large.iter().any(|d| *d != DocKey::History);
        outcome.status_changed |= pending != sharing.pending_download
            || too_large != sharing.upload_too_large
            || history_too_large != sharing.history_too_large;
        sharing.pending_download = pending;
        sharing.upload_too_large = too_large;
        sharing.history_too_large = history_too_large;
        if sharing.online && !online {
            sharing.conflicts.connection_lost(&self.project.stage);
        }
        sharing.online = online;
        sharing.online_since = online.then(|| sharing.online_since.unwrap_or(now));
        let caught_up = online
            && sharing.conflicts.offline_since().is_some()
            && connection.session().is_caught_up(&ProjectDocs::with_lines(
                &mut self.project.stage,
                &mut versions.history,
                &versions.line,
                &mut self.lines,
            ));
        if first_came {
            self.project.merge_ahead();
        }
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
            // Online that long and still not caught up, nothing of the
            // others having arrived (the tracker's own timeout counts from
            // their first ops): give up waiting, notices resume (#1056).
            if !caught_up
                && sharing.conflicts.offline_since().is_some()
                && sharing
                    .online_since
                    .is_some_and(|t| now.duration_since(t) >= self.catch_up)
            {
                sharing.conflicts.cancel_offline();
            }
            notices.extend(sharing.conflicts.check(&self.project.stage));
        }
        let arrived = self.add_arriving_sublayers(&outcome.unknown_docs);
        self.follow_shared_layout(arrived);
        if branch_gone && let Err(error) = self.switch_line(&Line::Main) {
            tracing::warn!("back to the main line: {error:#}");
        }
        self.join_left_twins(now, !outcome.events.is_empty());
        self.update_clean_point(was_clean, online, confirmed);
        if recovered && self.is_private() && self.project_changed() {
            self.notices.push(SharingNotice::Recovered);
        }
        self.follow_file(file);
        if let Some(why) = unshared {
            self.leave_unshared(&why);
        }
        Some(SyncPump {
            outcome,
            notices,
            merge,
            branch_gone,
        })
    }

    /// Nobody shares the project's folder yet and this user may not write in it
    /// ([`Failure::NotShared`]): the project is edited alone, as it was opened.
    /// Nothing of it was sent, so the edits made since are unsaved changes.
    fn leave_unshared(&mut self, why: &str) {
        tracing::warn!("editing together: {why}");
        self.sharing = None;
        *self.local_events.lock().unwrap() = None;
    }

    /// What there is twice since two people made it at once
    /// ([`Stage::join_left_twins`]) becomes one, if whoever does that at once
    /// has not in a while: they closed the project before they saw the other's.
    fn join_left_twins(&mut self, now: Instant, came: bool) {
        let left = !self.read_only() && self.project.stage.has_twins();
        let Some(sharing) = self.sharing.as_mut() else {
            return;
        };
        if !left {
            sharing.twins_since = None;
        } else if came || sharing.twins_since.is_none() {
            sharing.twins_since = Some(now);
        } else if sharing
            .twins_since
            .is_some_and(|t| now - t >= TWINS_LEFT_AFTER)
        {
            sharing.twins_since = None;
            self.project.stage.join_left_twins();
        }
    }

    /// The project's file was renamed (in the Finder, by somebody else): the
    /// project goes on with it.
    fn follow_file(&mut self, file: bae_sync::FileNotes) {
        let Some(sharing) = self.sharing.as_mut() else {
            return;
        };
        if let Some(aside) = file.set_aside
            && sharing.set_aside.as_ref() != Some(&aside)
        {
            sharing.set_aside = Some(aside.clone());
            let aside = SharedPlace::Folder(aside).name();
            self.notices.push(SharingNotice::SetAside { aside });
        }
        if let Some(now) = file.moved_to {
            self.follow_to(now);
        }
    }

    fn follow_to(&mut self, now: PathBuf) {
        bae_model::asset::project_is_at(Some(Place::of(&now)));
        if let Some(sharing) = self.sharing.as_mut()
            && let SharedPlace::Folder(place) = &mut sharing.place
        {
            place.clone_from(&now);
            sharing.target = Target::Folder(now.clone());
        }
        self.project.moved_to(&now);
        self.assets.moved_to(&now);
        if self.renamed_to.replace(now.clone()).as_ref() != Some(&now) {
            let to = SharedPlace::Folder(now).name();
            self.notices.push(SharingNotice::Renamed { to });
        }
    }

    /// After a pump ([`Sharing::clean`]): the remote showed it has every
    /// edit of ours (`confirmed`), or nothing of ours was unconfirmed before
    /// (`was_clean`) and the link has not heard from the remote: the
    /// project as it is now (what the pump imported is the others'). Clean
    /// before, and the remote said what it has and lacks some of ours (a
    /// hub that lost data): unsaved until it has them. Otherwise our edits
    /// since the point are on their way.
    fn update_clean_point(&mut self, was_clean: bool, online: bool, confirmed: bool) {
        let point = if confirmed || (was_clean && !online) {
            Some(self.state())
        } else if was_clean {
            None
        } else {
            return;
        };
        if let Some(sharing) = self.sharing.as_mut() {
            sharing.clean = point;
        }
    }

    /// After a pump: a collaborator's new sublayer goes where they recorded
    /// putting it (spec 2.5, [`Placing`]), where the layout taken puts it
    /// after joining through a hub; one with no place recorded (an older
    /// build made it) at the weakest end of the stack, an agent's proposal
    /// layer at the strongest (#1125). One that came before its place moves
    /// there once the place is here. One whose files would be another's is
    /// not added (spec 4.1). Returns whether the stack changed.
    fn add_arriving_sublayers(&mut self, unknown: &[DocKey]) -> bool {
        let Some(sharing) = self.sharing.as_mut() else {
            return false;
        };
        let mut arrived: Vec<SublayerId> = Vec::new();
        for doc in unknown {
            let DocKey::Sublayer(id) = doc else {
                continue;
            };
            if self.project.stage.sublayer(id).is_some() || arrived.contains(id) {
                continue;
            }
            // Named like one we have (or one arriving with it) but for case
            // or Unicode form: the two would share their files (spec sync
            // 4.1). Not added; the user is told once.
            let existing = self
                .project
                .stage
                .sublayer_sharing_files(id)
                .or_else(|| arrived.iter().find(|a| a.same_file_as(id)));
            if let Some(existing) = existing {
                if sharing.same_files.insert(id.clone()) {
                    tracing::warn!(
                        "collaborator's sublayer {id} not added: its files would be {existing}'s"
                    );
                    self.notices.push(SharingNotice::SameFiles {
                        layer: id.clone(),
                        existing: existing.clone(),
                    });
                }
                continue;
            }
            arrived.push(id.clone());
        }
        let placing = &mut sharing.placing;
        if arrived.is_empty() && placing.unplaced.is_empty() {
            return false;
        }
        // On a branch by the usual rule, as before: its stack is its own.
        let main = self.versions.lock().line == Line::Main;
        let placements = if main {
            self.versions.lock().history.placements()
        } else {
            bae_sync::Placements::new()
        };
        let mut on_branch = std::collections::BTreeSet::new();
        let out = bae_sync::add_arriving_sublayers(
            &mut self.project.stage,
            &arrived,
            if main {
                &mut placing.unplaced
            } else {
                &mut on_branch
            },
            &placements,
            sharing.layout.followed.as_deref(),
        );
        for (id, error) in &out.refused {
            tracing::warn!("collaborator's sublayer {id}: {error}");
        }
        if let Some(known) = &mut placing.known {
            known.extend(out.added);
        }
        out.changed
    }

    /// The main line's sublayers when it is the one edited ([`Placing`]).
    fn main_stack(&self) -> Option<std::collections::BTreeSet<SublayerId>> {
        (self.versions.lock().line == Line::Main)
            .then(|| self.project.stage.layer_stack().iter().cloned().collect())
    }

    /// Before a pump ([`Placing`]): record where the sublayers made here
    /// since the last one are in our stack (`History::place`), so the
    /// others put them there too. On the main line only (a branch's stack
    /// is its own), online, on a link that may write (a read-only member's
    /// sublayers go nowhere, and a record never sent would leave the
    /// project unsaved, spec 7.5). One made offline is recorded once back
    /// online, where it is then: numbered after the places that came
    /// meanwhile, it still stacks the same everywhere.
    fn record_placements(&mut self) {
        let Some(sharing) = self.sharing.as_mut() else {
            return;
        };
        let mut versions = self.versions.lock();
        let placing = &mut sharing.placing;
        if versions.line != Line::Main {
            placing.known = None;
            return;
        }
        let stack = self.project.stage.layer_stack();
        // Not set when sharing started or the line was switched (it was
        // not the main line then): from now on.
        let Some(known) = &mut placing.known else {
            placing.known = Some(stack.iter().cloned().collect());
            return;
        };
        if !sharing.online || sharing.access == Access::Read {
            return;
        }
        for (id, above, below) in bae_sync::places_to_record(stack, |id| !known.contains(id)) {
            match versions
                .history
                .place(&self.author, &id, above.as_ref(), below.as_ref())
            {
                Ok(_) => {
                    known.insert(id);
                }
                Err(error) => tracing::warn!("recording where {id} goes: {error}"),
            }
        }
    }

    /// After a pump ([`LayoutSync`]): if we joined through a hub, take the
    /// published layout once it is here; sublayers that arrived from others
    /// (`arrived`) are not ours to publish. Writes nothing to the history.
    fn follow_shared_layout(&mut self, arrived: bool) {
        let Some(sharing) = self.sharing.as_mut() else {
            return;
        };
        let versions = self.versions.lock();
        if versions.line != Line::Main {
            return;
        }
        let layout = &mut sharing.layout;
        if layout.adopt && layout.followed.is_none() {
            // Nothing published yet (or not here yet): wait; publish
            // nothing of ours meanwhile (`baseline` follows what we have).
            let Some(published) = versions.history.layout() else {
                layout.baseline = Some(current_layout(&self.project));
                return;
            };
            if let Err(error) =
                bae_sync::follow_layout(&mut self.project.stage, &published.layer_stack)
            {
                tracing::warn!("the shared layout: {error}");
            }
            if self.project.manifest.path_mappings.is_empty() {
                self.project.manifest.path_mappings = published.path_mappings.clone();
            }
            layout.followed = Some(published.layer_stack);
            layout.baseline = Some(current_layout(&self.project));
            return;
        }
        if arrived && let Some(baseline) = &mut layout.baseline {
            baseline.layer_stack = self.project.stage.layer_stack().to_vec();
        }
    }

    /// Before a pump ([`LayoutSync`]): publish our layout if it changed by
    /// our own hand since we last published or took one. Not on a link that
    /// may not write (or an older hub, which says nothing: writable, spec
    /// 7.5), offline, before a hub's published layout was taken after
    /// joining, nor on a branch (a branch's stack is its own).
    ///
    /// Only on a hub link: someone joining a shared folder opens its
    /// `project.json` and needs no published layout. A folder link would
    /// also leave the published layout unconfirmed (an edit of ours,
    /// [`Sharing::clean`]) until the folder next answers a `Hello`, after a
    /// reconnect, and the project would show as unsaved until then; a hub
    /// answers every few seconds.
    fn publish_layout(&mut self) {
        let Some(sharing) = self.sharing.as_mut() else {
            return;
        };
        let layout = &mut sharing.layout;
        if !matches!(sharing.place, SharedPlace::Hub { .. })
            || !sharing.online
            || sharing.access == Access::Read
            || (layout.adopt && layout.followed.is_none())
        {
            return;
        }
        let mut versions = self.versions.lock();
        if versions.line != Line::Main {
            return;
        }
        let now = current_layout(&self.project);
        if layout.baseline.as_ref() == Some(&now) {
            return;
        }
        match versions.history.set_layout(&self.author, &now) {
            Ok(_) => layout.baseline = Some(now),
            Err(error) => tracing::warn!("publishing the layout: {error}"),
        }
    }

    /// Before a pump: write the name we go by to the history's names
    /// (`History::set_name`; an empty one removes ours) where they say
    /// otherwise, so the others see it while we are offline too. Once per
    /// link and change of name: the same person on two computers with two
    /// names does not write back and forth, the last one written stays. On
    /// a folder as on a hub (an edit of ours like any other, once), on any
    /// line (the history is the project's); not offline, nor on a link that
    /// may not write (spec 7.5).
    fn publish_name(&mut self) {
        let Some(sharing) = self.sharing.as_mut() else {
            return;
        };
        if !sharing.online
            || sharing.access == Access::Read
            || sharing.name_checked.as_deref() == Some(self.display_name.as_str())
        {
            return;
        }
        let name = Some(self.display_name.as_str()).filter(|n| !n.is_empty());
        if let Err(error) = self.versions.lock().history.set_name(&self.author, name) {
            tracing::warn!("publishing the name: {error}");
        }
        sharing.name_checked = Some(self.display_name.clone());
    }

    /// Subscribe the History panel, the conflict tracker's queue and the
    /// last edited property to the stage being edited.
    fn watch_history(&mut self) {
        self.watch_blocks();
        let stage = &mut self.project.stage;
        if let Some(log) = self.history.clone() {
            self.watching
                .push(stage.subscribe(move |event| log.record(event)));
        }
        // Local edits, undo and redo for the conflict tracker (while shared).
        let queue = self.local_events.clone();
        self.watching.push(stage.subscribe(move |event| {
            if !matches!(
                event.origin,
                bae_model::EventOrigin::Remote
                    | bae_model::EventOrigin::Stack
                    | bae_model::EventOrigin::Preview
            ) && let Some(events) = queue.lock().unwrap().as_mut()
            {
                events.push(event.clone());
            }
        }));
        let touched = self.agent_change.clone();
        let busy = self.agent_busy.clone();
        self.watching.push(stage.subscribe(move |event| {
            if !busy.load(std::sync::atomic::Ordering::Relaxed)
                || event.origin == bae_model::EventOrigin::Remote
            {
                return;
            }
            let last = event.changes.iter().rev().find_map(|c| match c {
                bae_model::Change::AttrChanged { path, attr, .. } => {
                    Some((path.clone(), Some(attr.clone())))
                }
                bae_model::Change::PrimCreated { path }
                | bae_model::Change::PrimChanged { path }
                | bae_model::Change::PrimMoved { to: path, .. } => Some((path.clone(), None)),
                _ => None,
            });
            if last.is_some() {
                *touched.lock().unwrap() = last;
            }
        }));
        let edited = self.edited.clone();
        let me = self.author.clone();
        self.watching.push(stage.subscribe(move |event| {
            // A dialog's preview is not told to the others.
            if matches!(
                event.origin,
                bae_model::EventOrigin::Remote | bae_model::EventOrigin::Preview
            ) || event.author.as_ref() != Some(&me)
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
    if let Some(name) = label.strip_prefix(RESTORE_LAYER_LABEL) {
        return tr("Restore Layer “{name}”").replace("{name}", name.trim_matches(['“', '”']));
    }
    if let Some(what) = label.strip_prefix(bae_sync::activity::GO_BACK_LABEL) {
        return tr("Go Back to Before {what}").replace("{what}", what);
    }
    if let Some(what) = label.strip_prefix(bae_sync::activity::UNDO_ONE_LABEL) {
        return tr("Revert {what}").replace("{what}", what);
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

/// Start of a restored layer's undo label (`restore layer “<name>”`;
/// localized like [`MERGE_LABEL`]).
pub const RESTORE_LAYER_LABEL: &str = "restore layer ";

/// What a rollback goes back to ([`Document::begin_restore`]).
pub enum RestoreRequest {
    /// Restore Version: the whole project as it was at a named version or
    /// automatic snapshot.
    Version(CheckpointId),
    /// Restore Layer: one layer (`layer`: its path now; `name` for the
    /// panel and Edit ▸ Undo) as it was at a version.
    Layer {
        id: CheckpointId,
        layer: bae_model::PrimPath,
        name: String,
    },
    /// Window ▸ Activity Log: the project back the way it was before an
    /// entry (`only`: that entry alone taken back), the entry whose first
    /// edit is the op `first` of `sublayer`; `what` it did (labels).
    TakeBack {
        sublayer: bae_model::SublayerId,
        first: bae_model::loro::ID,
        what: String,
        only: bool,
    },
}

/// A rollback begun, waiting for its version.
struct PendingRestore {
    request: RestoreRequest,
    pending: bae_sync::history::PreparedRevert,
}

/// Named versions [`Document::prepare_versions`] makes ahead (the newest):
/// each holds the whole project as it was.
const PREPARED_VERSIONS: usize = 3;

/// A pinned copy of a line, built on the thread that calls it.
pub type LineReader = Box<dyn FnOnce() -> Result<Stage, bae_sync::SyncError> + Send>;

fn is_undo(id: &str) -> bool {
    [ids::UNDO, ids::REDO, ids::TAKE_BACK].contains(&id)
}

/// A copy of the project's data ([`Document::copy_job`]), to be written on
/// any thread.
pub struct CopyJob(bae_model::ProjectContents, blocks::ForCopy);

impl CopyJob {
    /// The same copy, for a place that has nothing to do with the project's:
    /// writing it does not wait for that one.
    pub fn in_memory(&self) -> CopyJob {
        CopyJob(self.0.clone().in_memory(), self.1.clone())
    }

    /// Writes the copy to `target`, replacing a copy already there.
    pub fn write(&self, target: &Path) -> anyhow::Result<()> {
        let (contents, _files) = self.1.take_in(self.0.clone())?;
        saving::write_whole(&contents, target, bae_model::WriteJob::default())
            .map(drop)
            .with_context(|| target.display().to_string())
    }
}

/// The project as of a [`Document::crash_snapshot`], to be written on any
/// thread.
pub struct CrashSnapshot {
    read: Box<dyn FnOnce() -> bae_model::Result<Stage> + Send>,
    manifest: bae_model::ProjectManifest,
}

impl CrashSnapshot {
    /// Reads the project, to be written to any place.
    pub fn job(self) -> anyhow::Result<CopyJob> {
        let mut project = Project::from_stage((self.read)()?);
        project.manifest = self.manifest;
        Ok(CopyJob(project.contents(), blocks::ForCopy::default()))
    }

    /// Writes the project to `target`; the copy already there is replaced
    /// once the new one is complete.
    #[cfg(test)]
    pub fn save(self, target: &Path) -> anyhow::Result<()> {
        self.job()?.write(target)
    }
}

/// Puts the complete file `tmp` at `target`, in one rename. A folder there
/// (an earlier version's project or copy) is moved aside first
/// (`.<name>.replaced-<pid>`) and removed last, so at any moment one of the
/// two is a complete copy.
pub(crate) fn put_in_place(tmp: &Path, target: &Path) -> std::io::Result<()> {
    let backup = sibling(target, "replaced");
    // Left over from an earlier attempt whose cleanup failed.
    let _ = fs::remove_dir_all(&backup);
    let folder = target.is_dir();
    if folder && let Err(error) = fs::rename(target, &backup) {
        let _ = fs::remove_file(tmp);
        return Err(error);
    }
    fault::point();
    if let Err(error) = fs::rename(tmp, target) {
        let _ = fs::remove_file(tmp);
        if folder {
            fs::rename(&backup, target)?;
        }
        return Err(error);
    }
    fault::point();
    // The new copy is in place: a backup that will not go away is only
    // worth a log line, not a failed save.
    if folder && let Err(error) = fs::remove_dir_all(&backup) {
        tracing::warn!("could not remove {}: {error}", backup.display());
    }
    fault::point();
    Ok(())
}

/// Steps of a copy's save where a test looks at the disk, as it would be if
/// the process ended there (`fault::check_each_step`); nothing outside
/// tests.
#[cfg(not(test))]
pub(crate) mod fault {
    #[inline(always)]
    pub fn point() {}
}

#[cfg(test)]
pub(crate) mod fault {
    use std::cell::RefCell;

    type Check = Box<dyn FnMut(usize)>;

    thread_local! {
        static CHECK: RefCell<Option<(usize, Check)>> = const { RefCell::new(None) };
    }

    /// Run `check` with the step number at each step of the saves on this
    /// thread until [`stop_checking`].
    pub fn check_each_step(check: impl FnMut(usize) + 'static) {
        CHECK.with(|c| *c.borrow_mut() = Some((0, Box::new(check))));
    }

    /// Steps seen since [`check_each_step`].
    pub fn stop_checking() -> usize {
        CHECK.with(|c| c.borrow_mut().take().map_or(0, |(n, _)| n))
    }

    pub fn point() {
        let taken = CHECK.with(|c| c.borrow_mut().take());
        if let Some((step, mut check)) = taken {
            check(step);
            CHECK.with(|c| *c.borrow_mut() = Some((step + 1, check)));
        }
    }
}

/// A hidden sibling of `target` for temporary work (`.<name>.<what>-<pid>`).
fn sibling(target: &Path, what: &str) -> PathBuf {
    use std::hash::{Hash as _, Hasher as _};
    // Not its name, which may be as long as names get.
    let mut name = std::collections::hash_map::DefaultHasher::new();
    target.file_name().hash(&mut name);
    let (name, process) = (name.finish(), std::process::id());
    target.with_file_name(format!(".bae.{what}-{process}-{name:x}"))
}

/// A `/`-separated entry name as a relative native path.
#[cfg(test)]
fn native(name: &str) -> PathBuf {
    name.split('/').collect()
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

    /// The links still closing finish (10 s at most): `true` when every one
    /// of them delivered what it took.
    fn links_closed(doc: &mut Document) -> bool {
        let deadline = Instant::now() + std::time::Duration::from_secs(10);
        doc.wait_own_link(deadline);
        doc.wait_other_links(deadline);
        let closed = !doc.has_closing_links();
        doc.wait_put_away();
        closed
            && !doc.is_putting_away()
            && !doc
                .take_sharing_notices()
                .iter()
                .any(|n| matches!(n, SharingNotice::CloseFailed { .. }))
    }

    /// Stop sharing a project whose link is open and let the link close:
    /// `true` when it delivered what it took.
    fn stop(doc: &mut Document) -> bool {
        assert!(
            doc.sharing().and_then(Sharing::connection).is_some(),
            "no open link"
        );
        doc.stop_sharing();
        links_closed(doc)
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

    /// What somebody pasted comes in in steps that leave room in a frame of the
    /// screen for showing them; when showing takes a whole one there are fewer.
    #[test]
    fn a_step_of_others_edits_leaves_room_to_show_it() {
        let ms = |ms: f64| std::time::Duration::from_secs_f64(ms / 1000.0);
        for (hz, showing, step) in [
            (60.0, 0.0, 8.0),
            (60.0, 6.0, 8.0),
            (60.0, 9.0, 5.6),
            (59.94, 9.0, 5.6),
            (60.0, 13.0, 2.0),
            (60.0, 40.0, 8.0),
            // Every picture of the screen, or every second one.
            (120.0, 3.0, 4.3),
            (120.0, 7.0, 7.6),
            (119.88, 7.0, 7.6),
            (120.0, 13.0, 2.0),
            (144.0, 3.0, 3.1),
            (144.0, 6.0, 6.2),
            (240.0, 1.0, 2.6),
            (240.0, 7.0, 3.9),
            (30.0, 20.0, 8.0),
        ] {
            let of = |busy| import_budget(busy, ms(showing), ms(1000.0 / hz)).as_secs_f64() * 1e3;
            assert!(
                (of(false) - step).abs() < 0.1,
                "{hz} Hz {showing}: {}",
                of(false)
            );
            assert_eq!(of(true), 2.0, "{hz} Hz {showing}");
        }
        // (A screen that says nothing sensible.)
        for refresh in [0.0, 1e-6, 1e4] {
            assert!(import_budget(false, ms(6.0), ms(refresh)) >= ms(2.0));
        }
    }

    /// Every rollback the app's UI asks for (one layer, a whole version,
    /// the activity log's step) has its version made on another thread:
    /// nothing is replayed on this thread (the UI's), edits made while it
    /// is prepared stay, and Cancel leaves the project alone (#1248).
    #[test]
    fn restores_replay_nothing_on_the_ui_thread() {
        let mut doc = Document::new(None);
        create(&mut doc, "/Comp1");
        create(&mut doc, "/Comp2");
        doc.create_version("Cut 1", "").unwrap();
        let (one, two) = (name_of(&doc, "/Comp1"), name_of(&doc, "/Comp2"));
        rename(&mut doc, "/Comp1", "One v2");
        doc.create_version("Cut 2", "").unwrap();
        rename(&mut doc, "/Comp2", "Two v2");
        rename(&mut doc, "/Comp1", "One v3");
        let named = doc.versions().lock().history.named_checkpoints(&Line::Main);
        let (cut1, cut2) = (named[0].clone(), named[1].clone());
        let replays = bae_sync::history::replays_on_this_thread;
        let before = replays();
        let applied = |doc: &mut Document| {
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
            loop {
                if let Some(applied) = doc.poll_restore() {
                    return applied.unwrap();
                }
                assert!(std::time::Instant::now() < deadline, "never ready");
                std::thread::sleep(std::time::Duration::from_millis(1));
            }
        };

        // One layer, to the older version; edited elsewhere meanwhile.
        doc.begin_restore(RestoreRequest::Layer {
            id: cut1.id.clone(),
            layer: "/Comp1".parse().unwrap(),
            name: "One v3".into(),
        })
        .unwrap();
        assert_eq!(doc.versions().lock().preparing.as_deref(), Some("One v3"));
        rename(&mut doc, "/Comp2", "Two v3");
        assert!(applied(&mut doc));
        assert_eq!(name_of(&doc, "/Comp1"), one);
        assert_eq!(name_of(&doc, "/Comp2"), "Two v3");
        assert!(doc.versions().lock().preparing.is_none());

        // The whole project, to the newer version.
        doc.begin_restore(RestoreRequest::Version(cut2.id.clone()))
            .unwrap();
        assert!(applied(&mut doc));
        assert_eq!(name_of(&doc, "/Comp1"), "One v2");
        assert_eq!(name_of(&doc, "/Comp2"), two);
        assert_eq!(doc.undo_state().0.as_deref(), Some("Restore “Cut 2”"));

        // Window ▸ Activity Log: back to before the newest entry (that
        // restore).
        let newest = {
            let mut log = bae_sync::activity::Activity::new();
            log.update(doc.stage());
            log.entries().remove(0)
        };
        doc.begin_restore(RestoreRequest::TakeBack {
            sublayer: newest.sublayer.clone(),
            first: newest.first.0,
            what: "the restore".into(),
            only: false,
        })
        .unwrap();
        assert_eq!(
            doc.versions().lock().preparing.as_deref(),
            Some("the restore")
        );
        assert!(applied(&mut doc));
        assert_eq!(name_of(&doc, "/Comp1"), one);
        assert_eq!(name_of(&doc, "/Comp2"), "Two v3");
        assert_eq!(
            doc.undo_state().0.as_deref(),
            Some("Go Back to Before the restore")
        );
        assert_eq!(replays(), before, "replayed on the UI thread");

        // Cancel: nothing changes.
        rename(&mut doc, "/Comp1", "One v4");
        doc.begin_restore(RestoreRequest::Version(cut1.id.clone()))
            .unwrap();
        doc.cancel_restore();
        assert!(doc.poll_restore().is_none());
        assert!(doc.versions().lock().preparing.is_none());
        assert_eq!(name_of(&doc, "/Comp1"), "One v4");
    }

    /// One prim (what the Version History panel offers for a layer) back to
    /// a version: the other prims keep their changes, it is one undo step,
    /// and the others get it.
    #[test]
    fn one_restored_layer_reaches_everyone_in_one_step() {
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
        bob.share(ClientId::new("bob").unwrap(), wake).unwrap();
        let (one, two) = (name_of(&alice, "/Comp1"), name_of(&alice, "/Comp2"));
        alice.create_version("Cut 1", "").unwrap();
        rename(&mut alice, "/Comp1", "One v2");
        rename(&mut alice, "/Comp2", "Two v2");
        let named = |d: &Document| d.versions().lock().history.named_checkpoints(&Line::Main);
        sync_until(&mut alice, &mut bob, |_, b| {
            named(b).len() == 1 && name_of(b, "/Comp2") == "Two v2"
        });

        let cut = named(&alice).remove(0);
        let comp1: bae_model::PrimPath = "/Comp1".parse().unwrap();
        assert!(alice.restore_layer(&cut.id, &comp1, "One v2").unwrap());
        assert_eq!(name_of(&alice, "/Comp1"), one);
        assert_eq!(name_of(&alice, "/Comp2"), "Two v2");
        assert_eq!(
            alice.undo_state().0.as_deref(),
            Some("Restore Layer “One v2”")
        );
        sync_until(&mut alice, &mut bob, |_, b| name_of(b, "/Comp1") == one);
        assert_eq!(name_of(&bob, "/Comp2"), "Two v2");

        assert!(matches!(
            alice.run(&Invocation::new(ids::UNDO)),
            Outcome::Changed
        ));
        assert_eq!(name_of(&alice, "/Comp1"), "One v2");
        sync_until(&mut alice, &mut bob, |_, b| {
            name_of(b, "/Comp1") == "One v2"
        });
        assert_ne!(two, "Two v2");
        for doc in [&mut alice, &mut bob] {
            stop(doc);
        }
    }

    /// What a dialog previews is not sent to the others and changes nothing
    /// of theirs, not even when it is cancelled after they edited the same
    /// value; it is no unsaved change, no History entry and no undo step.
    #[test]
    fn a_dialogs_preview_stays_with_its_user() {
        let dir = tempfile::tempdir().unwrap();
        let (mut alice, mut bob) = shared_pair(dir.path());
        let log = Arc::new(HistoryLog::new());
        alice.unwatch();
        alice.history = Some(log.clone());
        alice.watch_history();
        let preview = |doc: &mut Document, name: &str| {
            let mut params = serde_json::json!({
                "path": "/Comp1", "attr": "name", "value": {"type": "string", "value": name},
            });
            params[bae_model::PREVIEW] = true.into();
            let outcome = doc.run(&Invocation::with_params("attr.set", params));
            assert!(matches!(outcome, Outcome::Changed), "{outcome:?}");
        };
        let undo = alice.undo_state();
        let theirs = name_of(&bob, "/Comp1");
        preview(&mut alice, "Draft");
        assert_eq!(name_of(&alice, "/Comp1"), "Draft");
        assert_eq!(alice.undo_state(), undo);
        assert!(alice.edited(std::time::Duration::from_secs(60)).is_none());
        assert!(log.is_empty(), "{:?}", log.entries());
        // Another edit of Bob's arrives and Alice's preview is gone from view
        // (the dialog shows it again); her edits still reach him.
        rename(&mut bob, "/Comp2", "Two by Bob");
        sync_until(&mut alice, &mut bob, |a, b| {
            assert_eq!(name_of(b, "/Comp1"), theirs, "the preview was sent");
            name_of(a, "/Comp2") == "Two by Bob"
        });
        preview(&mut alice, "Draft 2");
        rename(&mut bob, "/Comp1", "One by Bob");
        sync_until(&mut alice, &mut bob, |a, _| {
            name_of(a, "/Comp1") == "One by Bob"
        });
        preview(&mut alice, "Draft 3");
        let cancel = Invocation::new(ids::REVERT_PREVIEW);
        assert!(matches!(alice.run(&cancel), Outcome::Changed));
        assert_eq!(name_of(&alice, "/Comp1"), "One by Bob");
        assert_eq!(alice.undo_state(), undo);
        rename(&mut alice, "/Comp2", "Two by Alice");
        sync_until(&mut alice, &mut bob, |_, b| {
            assert_eq!(name_of(b, "/Comp1"), "One by Bob");
            name_of(b, "/Comp2") == "Two by Alice"
        });
        for doc in [&mut alice, &mut bob] {
            stop(doc);
        }
    }

    /// Alice and Bob sharing a folder, both online, with `/Comp1` and
    /// `/Comp2`.
    fn shared_pair(dir: &std::path::Path) -> (Document, Document) {
        let path = dir.join("Shared.bae");
        let wake: Arc<dyn Fn() + Send + Sync> = Arc::new(|| {});
        let mut alice = Document::new(None);
        alice.author = AuthorId::new("user:alice").unwrap();
        create(&mut alice, "/Comp1");
        create(&mut alice, "/Comp2");
        alice.save_as(&path).unwrap();
        alice
            .share(ClientId::new("alice").unwrap(), wake.clone())
            .unwrap();
        let mut bob = Document::new(None);
        bob.author = AuthorId::new("user:bob").unwrap();
        bob.open(&path).unwrap();
        bob.share(ClientId::new("bob").unwrap(), wake).unwrap();
        sync_until(&mut alice, &mut bob, |a, b| {
            a.sharing().unwrap().connection().unwrap().is_online()
                && b.sharing().unwrap().connection().unwrap().is_online()
        });
        (alice, bob)
    }

    /// The newest entry of `doc`'s activity by `author` that changed
    /// `attr` (by any author: `None`).
    fn entry_by(doc: &Document, author: &str, attr: &str) -> bae_sync::activity::Entry {
        let mut activity = bae_sync::activity::Activity::new();
        activity.update(doc.stage());
        activity
            .entries()
            .into_iter()
            .find(|e| {
                e.author.as_ref().map(AuthorId::as_str) == Some(author)
                    && match &e.what {
                        bae_sync::activity::What::Changed { attr: a, .. } => a == attr,
                        bae_sync::activity::What::Deleted { .. } => attr.is_empty(),
                        _ => false,
                    }
            })
            .unwrap_or_else(|| panic!("no entry by {author} of {attr:?}"))
    }

    /// Window ▸ Activity Log, Go Back to Before This: Alice goes back to
    /// before Bob's rename. His rename and her later one are taken back,
    /// her first stays; Bob gets it, and what he does meanwhile (Comp2)
    /// stays at both. It is one step, listed in the activity; undo brings
    /// the renames back everywhere.
    #[test]
    fn going_back_from_the_activity_reaches_everyone() {
        let dir = tempfile::tempdir().unwrap();
        let (mut alice, mut bob) = shared_pair(dir.path());
        rename(&mut alice, "/Comp1", "Alice 1");
        sync_until(&mut alice, &mut bob, |_, b| {
            name_of(b, "/Comp1") == "Alice 1"
        });
        rename(&mut bob, "/Comp1", "Bob 1");
        sync_until(&mut alice, &mut bob, |a, _| name_of(a, "/Comp1") == "Bob 1");
        rename(&mut alice, "/Comp1", "Alice 2");
        sync_until(&mut alice, &mut bob, |_, b| {
            name_of(b, "/Comp1") == "Alice 2"
        });

        let bobs = entry_by(&alice, "user:bob", "name");
        assert!(
            alice
                .take_back(&bobs.sublayer, bobs.first.0, "“Bob 1”", false)
                .unwrap()
        );
        assert_eq!(name_of(&alice, "/Comp1"), "Alice 1");
        assert_eq!(
            alice.undo_state().0.as_deref(),
            Some("Go Back to Before “Bob 1”")
        );
        // Bob is editing meanwhile; it is not lost.
        rename(&mut bob, "/Comp2", "Bob's two");
        sync_until(&mut alice, &mut bob, |a, b| {
            name_of(b, "/Comp1") == "Alice 1" && name_of(a, "/Comp2") == "Bob's two"
        });
        assert_eq!(name_of(&bob, "/Comp2"), "Bob's two");
        let mut activity = bae_sync::activity::Activity::new();
        activity.update(bob.stage());
        let newest = activity.entries();
        assert!(
            newest
                .iter()
                .any(|e| e.author.as_ref() == Some(alice.author())
                    && bae_sync::activity::is_going_back(e.label.as_deref()))
        );

        assert!(matches!(
            alice.run(&Invocation::new(ids::UNDO)),
            Outcome::Changed
        ));
        assert_eq!(name_of(&alice, "/Comp1"), "Alice 2");
        sync_until(&mut alice, &mut bob, |_, b| {
            name_of(b, "/Comp1") == "Alice 2"
        });
        assert_eq!(name_of(&bob, "/Comp2"), "Bob's two");
        for doc in [&mut alice, &mut bob] {
            stop(doc);
        }
    }

    /// Window ▸ Activity Log, Undo Only This: Bob takes back Alice's first
    /// rename of Comp1 alone; Comp2's rename stays, and undo brings Comp1's
    /// name back, at both. Alice takes back Bob's deletion of Comp2: it
    /// comes back, at both.
    #[test]
    fn one_edit_taken_back_alone_reaches_everyone() {
        let dir = tempfile::tempdir().unwrap();
        let (mut alice, mut bob) = shared_pair(dir.path());
        let one = name_of(&alice, "/Comp1");
        rename(&mut alice, "/Comp1", "Alice 1");
        rename(&mut alice, "/Comp2", "Alice 2");
        sync_until(&mut alice, &mut bob, |_, b| {
            name_of(b, "/Comp2") == "Alice 2"
        });

        let first = entry_by(&bob, "user:alice", "name");
        // The newest is Comp2's rename; take back Comp1's.
        let mut activity = bae_sync::activity::Activity::new();
        activity.update(bob.stage());
        let comp1 = activity
            .entries()
            .into_iter()
            .filter(|e| e.author.as_ref() == Some(alice.author()))
            .nth(1)
            .unwrap();
        assert_ne!(comp1.first, first.first);
        assert!(
            bob.take_back(&comp1.sublayer, comp1.first.0, "“Alice 1”", true)
                .unwrap()
        );
        assert_eq!(name_of(&bob, "/Comp1"), one);
        assert_eq!(name_of(&bob, "/Comp2"), "Alice 2");
        assert_eq!(bob.undo_state().0.as_deref(), Some("Revert “Alice 1”"));
        sync_until(&mut alice, &mut bob, |a, _| name_of(a, "/Comp1") == one);
        assert_eq!(name_of(&alice, "/Comp2"), "Alice 2");
        assert!(matches!(
            bob.run(&Invocation::new(ids::UNDO)),
            Outcome::Changed
        ));
        assert_eq!(name_of(&bob, "/Comp1"), "Alice 1");
        sync_until(&mut alice, &mut bob, |a, _| {
            name_of(a, "/Comp1") == "Alice 1"
        });

        let delete =
            Invocation::with_params("prim.delete", serde_json::json!({ "path": "/Comp2" }));
        assert!(matches!(bob.run(&delete), Outcome::Changed));
        sync_until(&mut alice, &mut bob, |a, _| !has(a, "/Comp2"));
        let deleted = entry_by(&alice, "user:bob", "");
        assert!(
            alice
                .take_back(&deleted.sublayer, deleted.first.0, "“Comp2”", true)
                .unwrap()
        );
        assert_eq!(name_of(&alice, "/Comp2"), "Alice 2");
        sync_until(&mut alice, &mut bob, |_, b| has(b, "/Comp2"));
        assert_eq!(name_of(&bob, "/Comp2"), "Alice 2");
        for doc in [&mut alice, &mut bob] {
            stop(doc);
        }
    }

    /// A hub's address typed without a port goes to the hub's own port
    /// (7341, where `bae-hub` listens), not ws://'s 80.
    #[test]
    fn a_hub_address_without_a_port_uses_the_hubs() {
        assert_eq!(HUB_PORT, bae_hub::config::DEFAULT_PORT);
        for (typed, used) in [
            ("192.168.1.20", "192.168.1.20:7341"),
            (" nas.local ", "nas.local:7341"),
            ("192.168.1.20:8000", "192.168.1.20:8000"),
            ("ws://nas.local/", "nas.local:7341"),
            ("[::1]", "[::1]:7341"),
            ("[::1]:9000", "[::1]:9000"),
            ("fe80::1", "[fe80::1]:7341"),
        ] {
            assert_eq!(hub_address(typed), used, "{typed}");
        }
        let mut doc = Document::new(None);
        doc.share_hub(
            "127.0.0.1",
            "film",
            None,
            ClientId::new("alice").unwrap(),
            Arc::new(|| {}),
        );
        assert!(matches!(
            &doc.sharing().unwrap().place,
            SharedPlace::Hub { address, .. } if address == "127.0.0.1:7341"
        ));
        doc.stop_sharing();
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
                    let text = bae_ui_collab::notice_text(
                        doc.stage(),
                        edit,
                        doc.author(),
                        &Default::default(),
                    );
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
            stop(doc);
        }
    }

    /// The names people go by and their account names (#1158).
    fn names_of(doc: &Document) -> std::collections::BTreeMap<AuthorId, String> {
        crate::collab::author_names(&doc.versions().lock().history, &[])
    }

    fn display_names(doc: &Document) -> bae_ui::history::AuthorNames {
        let names = bae_ui::history::AuthorNames::default();
        names.set(names_of(doc));
        names
    }

    /// The names people go by reach the others' history (#1158): notices
    /// name them by it, and once one of them left, the offline summary and
    /// their version still do; a new name follows. Writing it leaves no
    /// unsaved change behind, on a shared folder too.
    #[test]
    fn the_names_people_go_by_reach_the_others() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("Shared.bae");
        let wake: Arc<dyn Fn() + Send + Sync> = Arc::new(|| {});
        let mut alice = Document::new(None);
        alice.author = AuthorId::new("user:alice").unwrap();
        alice.set_display_name(" 小林 ");
        create(&mut alice, "/Comp1");
        create(&mut alice, "/Comp2");
        alice.save_as(&path).unwrap();
        alice
            .share(ClientId::new("alice").unwrap(), wake.clone())
            .unwrap();
        let mut bob = Document::new(None);
        bob.author = AuthorId::new("user:bob").unwrap();
        bob.set_display_name("Alex");
        bob.open(&path).unwrap();
        bob.share(ClientId::new("bob").unwrap(), wake.clone())
            .unwrap();
        let alice_id = alice.author().clone();
        let bob_id = bob.author().clone();
        sync_until(&mut alice, &mut bob, |a, b| {
            names_of(a).len() == 2 && names_of(b).len() == 2
        });
        assert_eq!(names_of(&bob)[&alice_id], "小林");
        assert_eq!(names_of(&alice)[&bob_id], "Alex");
        sync_until(&mut alice, &mut bob, |a, b| !a.is_dirty() && !b.is_dirty());

        // Both change the same property: each notice names the other.
        rename(&mut alice, "/Comp1", "Alice's");
        rename(&mut bob, "/Comp1", "Bob's");
        let mut told = Vec::new();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
        while told.len() < 2 || name_of(&alice, "/Comp1") != name_of(&bob, "/Comp1") {
            assert!(std::time::Instant::now() < deadline, "no notices: {told:?}");
            for doc in [&mut alice, &mut bob] {
                let pumped = doc.pump_sync().unwrap();
                for edit in &pumped.notices {
                    let names = display_names(doc);
                    let text = bae_ui_collab::notice_text(doc.stage(), edit, doc.author(), &names);
                    told.push((doc.author().clone(), text));
                }
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        for (to, text) in &told {
            let (named, account) = if *to == alice_id {
                ("Alex", "bob")
            } else {
                ("小林", "alice")
            };
            assert!(text.contains(named), "{text}");
            assert!(!text.contains(account), "{text}");
        }

        // A version of Alice's; then she goes by another name.
        alice.create_version("Cut 1", "").unwrap();
        alice.set_display_name("林");
        let named = |d: &Document| d.versions().lock().history.named_checkpoints(&Line::Main);
        sync_until(&mut alice, &mut bob, |_, b| {
            named(b).len() == 1 && names_of(b).get(&alice_id).map(String::as_str) == Some("林")
        });

        // Bob works offline; Alice changes something and leaves.
        bob.work_offline();
        assert!(links_closed(&mut bob));
        rename(&mut alice, "/Comp2", "Alice's last");
        assert!(stop(&mut alice));
        rename(&mut bob, "/Comp1", "Bob offline");
        bob.work_online();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
        let merge = loop {
            assert!(
                std::time::Instant::now() < deadline,
                "no merge after Work Online"
            );
            if let Some(merge) = bob.pump_sync().unwrap().merge {
                break merge;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        };
        let summary = merge.summarize().unwrap();
        let by = summary
            .merged
            .iter()
            .find(|d| d.path.as_str() == "/Comp2")
            .map(|d| d.authors.clone())
            .unwrap_or_default();
        assert_eq!(by, std::slice::from_ref(&alice_id), "{summary:?}");
        let names = display_names(&bob);
        let label =
            |a: &AuthorId| bae_ui::history::author_label_named(Some(a), &bob_id, Some(&names)).0;
        assert_eq!(label(&by[0]), "林");
        assert_eq!(label(&named(&bob)[0].author), "林");
        assert_eq!(
            label(&bob_id),
            bae_ui::history::author_label(Some(&bob_id), &bob_id).0
        );
        stop(&mut bob);
    }

    #[test]
    fn working_online_does_not_join_an_empty_mount_point() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("Shared.bae");
        let mut doc = Document::new(None);
        doc.save_as(&path).unwrap();
        doc.share(ClientId::new("alice").unwrap(), Arc::new(|| {}))
            .unwrap();
        let mut other = Document::new(None);
        let online = |d: &Document| d.sharing().unwrap().connection().unwrap().is_online();
        sync_until(&mut doc, &mut other, |d, _| online(d));
        assert!(doc.sharing().and_then(Sharing::connection).is_some());
        doc.work_offline();
        assert!(links_closed(&mut doc));
        std::fs::rename(&path, dir.path().join("Unmounted.bae")).unwrap();
        std::fs::create_dir(&path).unwrap();
        doc.work_online();
        sync_until(&mut doc, &mut other, |d, _| {
            let state = d.sharing().unwrap().connection().unwrap().status().state;
            assert!(!online(d));
            matches!(state, bae_sync::ConnectionState::Offline { .. })
        });
        assert!(std::fs::read_dir(&path).unwrap().next().is_none());
        stop(&mut doc);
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

        assert!(alice.sharing().and_then(Sharing::connection).is_some());
        alice.work_offline();
        assert!(links_closed(&mut alice));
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
            stop(doc);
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
            assert!(stop(doc));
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
            assert!(stop(doc));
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
            assert!(stop(doc));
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

    /// What the Open Project worker read is all it takes: the share the project
    /// is on may stop answering before the UI thread opens it.
    #[test]
    fn a_read_project_opens_without_its_disk() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("Film.bae");
        let mut doc = Document::new(None);
        create(&mut doc, "/Comp1");
        doc.create_version("Before notes", "").unwrap();
        let line = doc.create_branch("B", "", None).unwrap();
        create(&mut doc, "/OnBranch");
        doc.save_as_folder(&path).unwrap();

        let read = ReadProject::from(Document::load(&path).unwrap());
        fs::rename(&path, dir.path().join("Away.bae")).unwrap();
        let mut opened = Document::new(None);
        opened.replace(read);
        assert!(opened.location().unwrap().ends_with("Film.bae"));
        assert!(opened.folder);
        assert_eq!(opened.unread.message(), None);
        let named = {
            let versions = opened.versions().lock();
            versions.history.named_checkpoints(&Line::Main)
        };
        assert_eq!(named.len(), 1);
        assert!(has(&opened, "/Comp1") && !has(&opened, "/OnBranch"));
        opened.switch_line(&line).unwrap();
        assert!(has(&opened, "/OnBranch"));
    }

    /// A new project saved straight to a share without `F_FULLFSYNC` (macOS's
    /// SMB client answers `ENOTSUP`, #1188): the project, its named version
    /// and a branch are saved through the plain sync and reopen, and so is an
    /// auto-save copy. A disk error from the sync still fails the save and
    /// leaves the project unsaved.
    #[test]
    fn a_project_saves_straight_to_a_share_without_a_full_sync() {
        use bae_model::durable::fallbacks;
        use bae_model::durable::fault::{SyncFault, set_full_sync};
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("Film.bae");
        let autosave = dir.path().join("BAE Auto-Save");
        fs::create_dir_all(&autosave).unwrap();
        let copy = autosave.join("Film auto-save 1.bae");
        let mut doc = Document::new(None);
        create(&mut doc, "/Comp1");
        doc.create_version("v1", "").unwrap();
        let before = fallbacks();
        set_full_sync(Some(SyncFault::Unsupported));
        let saved = doc.save_as(&path);
        let line = doc.create_branch("B", "", None);
        create(&mut doc, "/OnBranch");
        let saved_branch = doc.save();
        let copied = doc.save_copy(&copy);
        set_full_sync(None);
        saved.unwrap();
        let line = line.unwrap();
        saved_branch.unwrap();
        copied.unwrap();
        assert!(fallbacks() > before, "the plain sync was not used");
        assert!(!doc.is_dirty());

        let mut reopened = Document::new(None);
        reopened.open(&path).unwrap();
        assert!(has(&reopened, "/Comp1"));
        let named = |d: &Document| d.versions().lock().history.named_checkpoints(&Line::Main);
        assert_eq!(named(&reopened).len(), 1);
        reopened.switch_line(&line).unwrap();
        assert!(has(&reopened, "/OnBranch"));
        let mut auto = Document::new(None);
        auto.open(&copy).unwrap();
        assert!(has(&auto, "/Comp1"));
        assert_eq!(named(&auto).len(), 1);

        create(&mut doc, "/Later");
        set_full_sync(Some(SyncFault::DiskError));
        let failed = doc.save();
        set_full_sync(None);
        assert!(failed.is_err(), "a disk error did not fail the save");
        assert!(doc.is_dirty());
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
    /// One person's pointer over a comp reaches the other's, through a
    /// shared folder and through a hub, as comp pixels: where it shows in
    /// their viewer does not depend on either's zoom or pan.
    #[test]
    fn a_pointer_reaches_the_others_through_a_folder_and_a_hub() {
        let comp: bae_model::PrimPath = "/Comp1".parse().unwrap();
        let session = bae_ui_motion::SharedSession::default();
        session.lock().my_pointer = Some((
            bae_ui::PanelId::new("composition"),
            bae_ui::pointers::PointerAt::Viewer {
                comp: comp.clone(),
                pos: [320.5, 180.25],
            },
        ));
        let pointer = crate::collab::pointer_of(Some(&*session.craft()));
        assert_eq!(pointer.as_ref().and_then(|p| p.at), Some([320.5, 180.25]));
        let check = |alice: &mut Document, bob: &mut Document| {
            let state = bae_sync::PresenceState {
                name: "Alice".into(),
                color: [200, 60, 40],
                pointer: pointer.clone(),
                ..Default::default()
            };
            alice
                .sharing_mut()
                .unwrap()
                .connection_mut()
                .unwrap()
                .set_presence(state);
            sync_until(alice, bob, |_, b| {
                !crate::collab::pointers_of(
                    &b.sharing().unwrap().connection().unwrap().presence(),
                    &Line::Main,
                )
                .is_empty()
            });
            let peers = bob.sharing().unwrap().connection().unwrap().presence();
            let shown = crate::collab::pointers_of(&peers, &Line::Main);
            assert_eq!(shown.len(), 1);
            assert_eq!(shown[0].name, "Alice");
            assert_eq!(shown[0].color, egui::Color32::from_rgb(200, 60, 40));
            assert_eq!(
                shown[0].at,
                bae_ui::pointers::PointerAt::Viewer {
                    comp: comp.clone(),
                    pos: [320.5, 180.25]
                }
            );
            // Another line's comps are not these.
            let other = Line::Branch(bae_sync::BranchId::parse("b1").unwrap());
            assert!(crate::collab::pointers_of(&peers, &other).is_empty());
        };
        let wake: Arc<dyn Fn() + Send + Sync> = Arc::new(|| {});

        // A shared folder.
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("Shared.bae");
        let mut alice = Document::new(None);
        create(&mut alice, "/Comp1");
        alice.save_as(&path).unwrap();
        alice
            .share(ClientId::new("alice").unwrap(), wake.clone())
            .unwrap();
        let mut bob = Document::new(None);
        bob.open(&path).unwrap();
        bob.share(ClientId::new("bob").unwrap(), wake.clone())
            .unwrap();
        check(&mut alice, &mut bob);
        for doc in [&mut alice, &mut bob] {
            assert!(stop(doc));
        }

        // A hub.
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
        let mut alice = Document::new(None);
        create(&mut alice, "/Comp1");
        alice.share_hub(
            &address,
            "film",
            token(),
            ClientId::new("alice").unwrap(),
            wake.clone(),
        );
        let mut bob = Document::new(None);
        bob.share_hub(
            &address,
            "film",
            token(),
            ClientId::new("bob").unwrap(),
            wake,
        );
        check(&mut alice, &mut bob);
        for doc in [&mut alice, &mut bob] {
            assert!(stop(doc));
        }
    }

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
            None,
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
            assert!(stop(doc));
        }
    }

    /// What one person on a shared project is changing right now (here a
    /// layer's Position being dragged) reaches the other: the layer and the
    /// property; a few seconds after they stop, it is gone.
    #[test]
    fn others_see_what_someone_is_changing_until_they_stop() {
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

        let layer: bae_model::PrimPath = "/Comp1/layers/Title".parse().unwrap();
        let position = "transform:position";
        let session = bae_ui_motion::SharedSession::default();
        session
            .lock()
            .note_editing([(layer.clone(), position.to_owned())]);
        let presence = |session: &bae_ui_motion::SharedSession, alice: &Document| {
            crate::collab::local_presence(
                alice.author(),
                "小林",
                egui::Color32::from_rgb(200, 60, 40),
                Some(&*session.craft()),
                None,
                None,
                Some("composition".to_owned()),
                "motion",
            )
        };
        let state = presence(&session, &alice);
        assert!(state.editing.contains(&layer));
        alice
            .sharing_mut()
            .unwrap()
            .connection_mut()
            .unwrap()
            .set_presence(state);
        let changing = |bob: &Document| {
            bob.sharing()
                .unwrap()
                .connection()
                .unwrap()
                .presence()
                .into_iter()
                .next()
                .map(|peer| {
                    crate::collab::collaborator(peer, &Line::Main, &bob.versions().lock().history)
                })
                .is_some_and(|c| c.changing(&layer, position) && c.changing_in(&layer))
        };
        sync_until(&mut alice, &mut bob, |_, b| changing(b));

        // Stopped longer ago than what counts as now: gone for the others.
        session.lock().note_editing_at(
            [(layer.clone(), position.to_owned())],
            std::time::Instant::now() - crate::collab::EDITING_NOW * 2,
        );
        let state = presence(&session, &alice);
        assert!(state.editing_props.is_empty());
        assert!(!state.editing.contains(&layer));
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
                && !changing(b)
        });
        for doc in [&mut alice, &mut bob] {
            assert!(stop(doc));
        }
    }

    /// A collaborator away longer than Preferences ▸ Project ▸ Collaboration
    /// allows: once another log holds everything in theirs, their logs are
    /// deleted (spec sync 4.7, 4.8; the app does this since the NAS tests,
    /// by default after three days). When they come back their edits are all
    /// there, and they carry on.
    #[test]
    fn a_collaborator_away_long_has_their_logs_cleaned_and_comes_back() {
        // A project folder, and a `.baez` (through the folder next to it).
        for name in ["Shared.bae", "Shared.baez"] {
            away_long_cleaned_and_back(name);
        }
    }

    fn away_long_cleaned_and_back(name: &str) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(name);
        let wake: Arc<dyn Fn() + Send + Sync> = Arc::new(|| {});
        assert_eq!(
            FolderCleanup::default().after,
            Some(bae_sync::DirConfig::RECOMMENDED_INACTIVE_AFTER),
            "on by default"
        );
        let mut alice = Document::new(None);
        create(&mut alice, "/Comp1");
        alice.save_as(&path).unwrap();
        alice.cleanup = FolderCleanup {
            after: Some(std::time::Duration::from_secs(3600)),
            every: Some(std::time::Duration::ZERO),
        };
        alice
            .share(ClientId::new("alice").unwrap(), wake.clone())
            .unwrap();
        let mut bob = Document::new(None);
        bob.open(&path).unwrap();
        bob.share(ClientId::new("bob").unwrap(), wake.clone())
            .unwrap();
        create(&mut bob, "/FromBob");
        sync_until(&mut alice, &mut bob, |a, b| {
            has(a, "/FromBob") && !b.is_dirty()
        });
        assert!(stop(&mut bob), "Bob leaves");
        let team = if path.is_dir() {
            path.clone()
        } else {
            bae_model::project::team_folder(&path)
        };

        // Bob's files look two hours old.
        fn bobs(dir: &Path, out: &mut Vec<PathBuf>) {
            for e in fs::read_dir(dir).unwrap().flatten() {
                let p = e.path();
                if p.is_dir() {
                    bobs(&p, out);
                } else if p
                    .file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| n.starts_with("bob."))
                {
                    out.push(p);
                }
            }
        }
        let logs = |root: &Path| {
            let mut out = Vec::new();
            bobs(&root.join("updates"), &mut out);
            out.retain(|p| p.extension().is_some_and(|e| e == "log"));
            out
        };
        assert!(!logs(&team).is_empty(), "{name}");
        let mut files = Vec::new();
        bobs(&team.join("updates"), &mut files);
        bobs(&team.join("presence"), &mut files);
        let then = SystemTime::now() - std::time::Duration::from_secs(2 * 3600);
        for f in &files {
            fs::File::options()
                .write(true)
                .open(f)
                .unwrap()
                .set_modified(then)
                .unwrap();
        }
        let mut idle = Document::new(None);
        sync_until(&mut alice, &mut idle, |_, _| logs(&team).is_empty());
        assert!(has(&alice, "/FromBob"));

        // Bob comes back: his edit is there, and his next one reaches Alice.
        let mut bob = Document::new(None);
        bob.open(&path).unwrap();
        bob.share(ClientId::new("bob").unwrap(), wake).unwrap();
        sync_until(&mut alice, &mut bob, |_, b| has(b, "/FromBob"));
        create(&mut bob, "/Again");
        sync_until(&mut alice, &mut bob, |a, _| has(a, "/Again"));
        for doc in [&mut alice, &mut bob] {
            assert!(stop(doc));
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
        alice.save_as_folder(&path).unwrap();
        alice
            .share(ClientId::new("alice").unwrap(), wake.clone())
            .unwrap();
        let mut bob = Document::new(None);
        bob.open(&path).unwrap();
        bob.share(ClientId::new("bob").unwrap(), wake).unwrap();

        create(&mut alice, "/Comp2");
        sync_until(&mut alice, &mut bob, |_, b| has(b, "/Comp2"));
        // (The links make the folder, in their own time.)
        assert!(crate::collab::was_shared(&path));
        create(&mut bob, "/Comp3");
        sync_until(&mut alice, &mut bob, |a, _| has(a, "/Comp3"));
        sync_until(&mut alice, &mut bob, |a, b| !a.is_dirty() && !b.is_dirty());
        for doc in [&alice, &bob] {
            assert!(has(doc, "/Comp1") && has(doc, "/Comp2") && has(doc, "/Comp3"));
        }

        // Bob's last edit goes out when he stops; Alice still gets it.
        create(&mut bob, "/Comp4");
        assert!(stop(&mut bob));
        let mut idle = Document::new(None);
        sync_until(&mut alice, &mut idle, |a, _| has(a, "/Comp4"));
        assert!(alice.sharing().and_then(Sharing::connection).is_some());
        alice.stop_sharing();
        // The link took everything: nothing is left unsaved.
        assert!(!alice.is_dirty());
        assert!(links_closed(&mut alice));
    }

    /// Someone who joins through a hub has no `project.json`: the project
    /// takes the stack and path mappings the sharer published (spec 2.5),
    /// so the comp composes as it does for the sharer (three sublayers, one
    /// a proposal, reordered). Once joined, each machine keeps its own stack:
    /// the sharer's later change of order reaches the next one to join, not
    /// Bob. It used to stack the sublayers in the order they arrived (and
    /// had no path mappings), so the comp could look different.
    #[test]
    fn joining_through_a_hub_takes_the_sharers_stack_and_path_mappings() {
        use bae_model::{AuthorId, Op, PathMapping, PrimPath, Specifier, SublayerId, Value};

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
        let id = |s: &str| SublayerId::new(s).unwrap();
        let comp: PrimPath = "/Comp1".parse().unwrap();
        let note = |v: &str| Op::SetValue {
            path: comp.clone(),
            attr: "note".into(),
            value: Some(Value::String(v.into())),
        };

        let mut alice = Document::new(None);
        create(&mut alice, "/Comp1");
        let who = AuthorId::new("user:alice").unwrap();
        let stage = &mut alice.project.stage;
        stage
            .transact(&who, "root", |tx| tx.apply(note("root")))
            .unwrap();
        for (layer, at) in [("notes", usize::MAX), ("agent/claude", 0)] {
            stage.create_sublayer(id(layer), at).unwrap();
            stage.set_edit_target(&id(layer)).unwrap();
            stage
                .transact(&who, layer, |tx| {
                    tx.apply(Op::CreatePrim {
                        path: comp.clone(),
                        specifier: Specifier::Over,
                        prim_type: None,
                        index: None,
                    })?;
                    tx.apply(note(layer))
                })
                .unwrap();
        }
        stage.set_edit_target(&SublayerId::root()).unwrap();
        stage.move_sublayer(&id("notes"), 0).unwrap();
        let shared = vec![id("notes"), id("agent/claude"), SublayerId::root()];
        assert_eq!(alice.stage().layer_stack(), shared);
        alice.project.manifest.path_mappings = vec![PathMapping {
            from: "Z:/".into(),
            to: "/Volumes/NAS/".into(),
        }];
        alice.share_hub(
            &address,
            "film",
            token(),
            ClientId::new("alice").unwrap(),
            wake.clone(),
        );
        let noted = |doc: &Document| -> Option<Value> {
            doc.stage().prim(&comp)?.attr("note")?.value.clone()
        };
        let all_here = |doc: &Document| {
            ["root", "notes", "agent/claude"].iter().all(|layer| {
                doc.stage()
                    .sublayer(&id(layer))
                    .and_then(|l| l.attr(&comp, "note"))
                    .is_some()
            })
        };

        let mut bob = Document::new(None);
        bob.join_hub(
            &address,
            "film",
            token(),
            ClientId::new("bob").unwrap(),
            wake.clone(),
        );
        sync_until(&mut alice, &mut bob, |_, b| {
            all_here(b) && b.stage().layer_stack() == shared
        });
        assert_eq!(noted(&bob), Some(Value::String("notes".into())));
        assert_eq!(noted(&bob), noted(&alice));
        assert_eq!(
            bob.project.manifest.path_mappings,
            alice.project.manifest.path_mappings
        );

        // Alice puts root on top: Dave, joining now, gets that order; Bob
        // keeps his.
        alice
            .project
            .stage
            .move_sublayer(&SublayerId::root(), 0)
            .unwrap();
        let moved = alice.stage().layer_stack().to_vec();
        let mut dave = Document::new(None);
        dave.join_hub(
            &address,
            "film",
            token(),
            ClientId::new("dave").unwrap(),
            wake,
        );
        sync_until(&mut alice, &mut dave, |_, d| {
            all_here(d) && d.stage().layer_stack() == moved
        });
        assert_eq!(noted(&dave), Some(Value::String("root".into())));
        for _ in 0..20 {
            bob.pump_sync();
        }
        assert_eq!(bob.stage().layer_stack(), shared, "Bob keeps his stack");
    }

    /// An agent's proposal layer (`agent/…`) made on one machine shows on the
    /// others that share the project (#1125): it arrives at the strongest end
    /// of the stack, where the agent's own machine put it, so its value wins
    /// over root's there too. It used to arrive at the weakest end, under
    /// root, like any sublayer a collaborator made: the proposal showed only
    /// where it was made.
    #[test]
    fn a_collaborators_proposal_layer_arrives_on_top() {
        use bae_model::{AuthorId, Op, PrimPath, Specifier, SublayerId, Value};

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

        let comp: PrimPath = "/Comp1".parse().unwrap();
        let note = |v: &str| Op::SetValue {
            path: comp.clone(),
            attr: "note".into(),
            value: Some(Value::String(v.into())),
        };
        let who = AuthorId::new("user:alice").unwrap();
        let stage = &mut alice.project.stage;
        stage
            .transact(&who, "root", |tx| tx.apply(note("root")))
            .unwrap();
        // Alice's agent proposes another note, in its own layer, on top.
        let proposal = SublayerId::new("agent/claude").unwrap();
        stage.create_sublayer(proposal.clone(), 0).unwrap();
        stage.set_edit_target(&proposal).unwrap();
        stage
            .transact(&who, "propose", |tx| {
                tx.apply(Op::CreatePrim {
                    path: comp.clone(),
                    specifier: Specifier::Over,
                    prim_type: None,
                    index: None,
                })?;
                tx.apply(note("proposal"))
            })
            .unwrap();
        stage.set_edit_target(&SublayerId::root()).unwrap();
        let noted = |doc: &Document| -> Option<Value> {
            doc.stage().prim(&comp)?.attr("note")?.value.clone()
        };
        assert_eq!(noted(&alice), Some(Value::String("proposal".into())));

        sync_until(&mut alice, &mut bob, |_, b| {
            b.stage()
                .sublayer(&proposal)
                .and_then(|l| l.attr(&comp, "note"))
                .is_some()
                && b.stage()
                    .sublayer(&SublayerId::root())
                    .and_then(|l| l.attr(&comp, "note"))
                    .is_some()
        });
        assert_eq!(
            bob.stage().layer_stack(),
            [proposal.clone(), SublayerId::root()],
            "the proposal layer on top"
        );
        assert_eq!(noted(&bob), Some(Value::String("proposal".into())));
    }

    /// A project an earlier version saved with `fx/ä` and `fx/Ä` (one file
    /// in a `.bae` folder on macOS and Windows, so both layers showed what
    /// was saved last) opens with that file loaded once, and says so.
    #[test]
    fn a_project_listing_a_layer_under_two_spellings_opens_and_says_so() {
        use bae_model::SublayerId;

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("Old.bae");
        let (lower, upper) = (
            SublayerId::new("fx/ä").unwrap(),
            SublayerId::new("fx/Ä").unwrap(),
        );
        let mut old = Document::new(None);
        old.project.stage.create_sublayer(lower.clone(), 0).unwrap();
        old.save_as_folder(&path).unwrap();
        let manifest = path.join("project.json");
        let mut json: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&manifest).unwrap()).unwrap();
        json["layer_stack"] = serde_json::json!(["fx/ä", "fx/Ä", "root"]);
        std::fs::write(&manifest, serde_json::to_vec(&json).unwrap()).unwrap();
        let other = path.join("sublayers/fx/Ä.loro");
        if !other.exists() {
            std::fs::copy(path.join("sublayers/fx/ä.loro"), &other).unwrap();
        }

        let mut doc = Document::new(None);
        doc.open(&path).unwrap();
        assert_eq!(doc.stage().layer_stack(), [lower, SublayerId::root()]);
        assert_eq!(
            doc.take_sharing_notices(),
            [SharingNotice::NotLoaded {
                layers: vec![upper]
            }]
        );
    }

    /// Two machines each made a sublayer whose names differ only in case
    /// (`agent/Claude`, `agent/claude`; spec sync 4.1): on macOS and Windows
    /// they would be the same files. Each keeps its own and is told once that
    /// the other's is not shown (it used to be a line in the log only). The
    /// shared folder keeps both logs: neither is set aside as damaged.
    #[test]
    fn a_collaborators_sublayer_named_like_ours_but_for_case_is_not_shown_and_said_once() {
        use bae_model::{AuthorId, Op, PrimPath, Specifier, SublayerId};

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("Shared.bae");
        let wake: Arc<dyn Fn() + Send + Sync> = Arc::new(|| {});
        let mut alice = Document::new(None);
        create(&mut alice, "/Comp1");
        alice.save_as_folder(&path).unwrap();
        alice
            .share(ClientId::new("alice").unwrap(), wake.clone())
            .unwrap();
        let mut bob = Document::new(None);
        bob.open(&path).unwrap();
        bob.share(ClientId::new("bob").unwrap(), wake).unwrap();
        let (upper, lower) = (
            SublayerId::new("agent/Claude").unwrap(),
            SublayerId::new("agent/claude").unwrap(),
        );
        let propose = |doc: &mut Document, layer: &SublayerId, prim: &str| {
            let who = AuthorId::new("user:x").unwrap();
            let stage = &mut doc.project.stage;
            stage.create_sublayer(layer.clone(), 0).unwrap();
            stage.set_edit_target(layer).unwrap();
            stage
                .transact(&who, "propose", |tx| {
                    tx.apply(Op::CreatePrim {
                        path: prim.parse::<PrimPath>().unwrap(),
                        specifier: Specifier::Def,
                        prim_type: None,
                        index: None,
                    })
                })
                .unwrap();
        };
        propose(&mut alice, &upper, "/FromAlice");
        propose(&mut bob, &lower, "/FromBob");
        let told = |doc: &Document| {
            doc.notices
                .iter()
                .filter(|n| matches!(n, SharingNotice::SameFiles { .. }))
                .count()
        };
        sync_until(&mut alice, &mut bob, |a, b| told(a) > 0 && told(b) > 0);
        for _ in 0..20 {
            alice.pump_sync();
            bob.pump_sync();
        }
        assert_eq!(
            alice.take_sharing_notices(),
            [SharingNotice::SameFiles {
                layer: lower.clone(),
                existing: upper.clone(),
            }]
        );
        assert_eq!(
            bob.take_sharing_notices(),
            [SharingNotice::SameFiles {
                layer: upper.clone(),
                existing: lower.clone(),
            }]
        );
        assert_eq!(alice.stage().layer_stack(), [upper, SublayerId::root()]);
        assert_eq!(bob.stage().layer_stack(), [lower, SublayerId::root()]);
        let mut files = Vec::new();
        let mut todo = vec![path.join("updates")];
        while let Some(d) = todo.pop() {
            for e in std::fs::read_dir(&d).unwrap().flatten() {
                if e.path().is_dir() {
                    todo.push(e.path());
                } else {
                    let name = e.file_name().to_string_lossy().into_owned();
                    let history = d.file_name().is_some_and(|n| n == "@history");
                    files.push(if history {
                        format!("@history/{name}")
                    } else {
                        name
                    });
                }
            }
        }
        assert!(!files.iter().any(|f| f.contains("corrupt")), "{files:?}");
        // Each one's log of their sublayer, and of the history: where they
        // put it (spec 2.5); and of the root, started when they opened the
        // project and empty: nothing else was edited.
        files.sort();
        assert_eq!(
            files,
            [
                "@history/alice.log",
                "@history/bob.log",
                "alice.lock",
                "alice.log",
                "alice.log",
                "bob.lock",
                "bob.log",
                "bob.log"
            ]
        );
    }

    /// `value` as `layer`'s note on /Comp1 (an `over` there unless it has
    /// the comp).
    fn note_in(doc: &mut Document, layer: &str, value: &str) {
        use bae_model::{AuthorId, Op, PrimPath, Specifier, Value};
        let comp: PrimPath = "/Comp1".parse().unwrap();
        let id = SublayerId::new(layer).unwrap();
        let stage = &mut doc.project.stage;
        let target = stage.edit_target().clone();
        stage.set_edit_target(&id).unwrap();
        let has_comp = stage.sublayer(&id).unwrap().has_spec(&comp);
        stage
            .transact(&AuthorId::new("user:test").unwrap(), "note", |tx| {
                if !has_comp {
                    tx.apply(Op::CreatePrim {
                        path: comp.clone(),
                        specifier: Specifier::Over,
                        prim_type: None,
                        index: None,
                    })?;
                }
                tx.apply(Op::SetValue {
                    path: comp.clone(),
                    attr: "note".into(),
                    value: Some(Value::String(value.into())),
                })
            })
            .unwrap();
        stage.set_edit_target(&target).unwrap();
    }

    /// Sublayer `layer` made at `index` of the stack the way the user makes
    /// one (the `sublayer.create` command), with its name as its note.
    fn make_layer(doc: &mut Document, layer: &str, index: usize) {
        let made = doc.run(&Invocation::with_params(
            "sublayer.create",
            serde_json::json!({ "id": layer, "index": index }),
        ));
        assert!(
            matches!(made, Outcome::Changed | Outcome::Unchanged),
            "{layer}"
        );
        let id = SublayerId::new(layer).unwrap();
        assert_eq!(doc.stage().layer_stack().get(index), Some(&id));
        note_in(doc, layer, layer);
    }

    fn stack_of(doc: &Document) -> Vec<&str> {
        doc.stage()
            .layer_stack()
            .iter()
            .map(SublayerId::as_str)
            .collect()
    }

    /// The note /Comp1 composes to.
    fn noted(doc: &Document) -> Option<String> {
        let comp: bae_model::PrimPath = "/Comp1".parse().unwrap();
        match doc.stage().prim(&comp)?.attr("note")?.value.clone()? {
            bae_model::Value::String(note) => Some(note),
            _ => None,
        }
    }

    /// Both have every sublayer of `layers` with its note, stacked alike.
    fn stacked_alike(a: &Document, b: &Document, layers: &[&str]) -> bool {
        let comp: bae_model::PrimPath = "/Comp1".parse().unwrap();
        [a, b].iter().all(|doc| {
            layers.iter().all(|layer| {
                doc.stage()
                    .sublayer(&SublayerId::new(layer).unwrap())
                    .and_then(|l| l.attr(&comp, "note"))
                    .is_some()
            })
        }) && stack_of(a) == stack_of(b)
    }

    /// Sublayers made while sharing (spec 2.5): `alice` makes one on top
    /// and one between two others, then each makes one on top at the same
    /// time. Each time both end with the same stack, so the comp composes
    /// the same for both.
    fn make_sublayers_while_sharing(alice: &mut Document, bob: &mut Document) {
        assert_eq!(stack_of(bob), ["notes", "root"]);
        make_layer(alice, "anim/top", 0);
        make_layer(alice, "anim/mid", 2);
        assert_eq!(stack_of(alice), ["anim/top", "notes", "anim/mid", "root"]);
        sync_until(alice, bob, |a, b| {
            stacked_alike(a, b, &["anim/top", "anim/mid"])
        });
        assert_eq!(noted(bob).as_deref(), Some("anim/top"));

        make_layer(alice, "anim/a", 0);
        make_layer(bob, "anim/b", 0);
        sync_until(alice, bob, |a, b| {
            stacked_alike(a, b, &["anim/a", "anim/b"])
        });
        assert_eq!(
            stack_of(bob),
            ["anim/b", "anim/a", "anim/top", "notes", "anim/mid", "root"]
        );
        assert_eq!(noted(alice).as_deref(), Some("anim/b"));
        assert_eq!(noted(bob), noted(alice));
    }

    /// Sublayers someone makes while a folder is shared stack the same for
    /// the others as for them (spec 2.5, `History::placements`): one on
    /// top, one between two others, and two made at the same time on two
    /// machines; the command line reading the folder stacks them so too.
    /// They used to go to the bottom of the others' stacks, under what was
    /// there, so the comp could look different there.
    #[test]
    fn sublayers_made_while_sharing_a_folder_stack_the_same_for_both() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("Shared.bae");
        let wake: Arc<dyn Fn() + Send + Sync> = Arc::new(|| {});
        let mut alice = Document::new(None);
        create(&mut alice, "/Comp1");
        note_in(&mut alice, "root", "root");
        make_layer(&mut alice, "notes", 0);
        alice.save_as(&path).unwrap();
        alice
            .share(ClientId::new("alice").unwrap(), wake.clone())
            .unwrap();
        let mut bob = Document::new(None);
        bob.open(&path).unwrap();
        bob.share(ClientId::new("bob").unwrap(), wake).unwrap();

        make_sublayers_while_sharing(&mut alice, &mut bob);

        sync_until(&mut alice, &mut bob, |a, b| !a.is_dirty() && !b.is_dirty());
        let read = Document::load_with_logs(&path).unwrap();
        let read: Vec<&str> = read
            .project
            .stage
            .layer_stack()
            .iter()
            .map(SublayerId::as_str)
            .collect();
        assert_eq!(read, stack_of(&alice), "the command line's stack");
        for doc in [&mut alice, &mut bob] {
            assert!(stop(doc));
        }
    }

    /// The same through a hub, for someone who joined it from a new project
    /// (they take the sharer's stack when joining, #1151; sublayers made
    /// after that go where their makers have them).
    #[test]
    fn sublayers_made_while_sharing_through_a_hub_stack_the_same_for_both() {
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
        note_in(&mut alice, "root", "root");
        make_layer(&mut alice, "notes", 0);
        alice.share_hub(
            &address,
            "film",
            token(),
            ClientId::new("alice").unwrap(),
            wake.clone(),
        );
        let mut bob = Document::new(None);
        bob.join_hub(
            &address,
            "film",
            token(),
            ClientId::new("bob").unwrap(),
            wake,
        );
        sync_until(&mut alice, &mut bob, |a, b| {
            stacked_alike(a, b, &["notes", "root"])
        });

        make_sublayers_while_sharing(&mut alice, &mut bob);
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

    /// What BAE does by itself ([`bae_model::BY_ITSELF`]) is no step of the
    /// user's and leaves a saved project saved; unsaved changes stay unsaved.
    #[test]
    fn what_bae_does_by_itself_is_no_change_of_the_users() {
        let mut doc = Document::new(None);
        let make = |doc: &mut Document, path: &str| {
            let params = serde_json::json!({
                "path": path, "prim_type": "Comp", bae_model::BY_ITSELF: true,
            });
            let outcome = doc.run(&Invocation::with_params("prim.create", params));
            assert!(matches!(outcome, Outcome::Changed));
        };
        make(&mut doc, "/Comp1");
        assert!(has(&doc, "/Comp1") && !doc.is_dirty());
        assert!(!doc.stage().can_undo(doc.author()));
        create(&mut doc, "/Comp2");
        make(&mut doc, "/Comp3");
        assert!(doc.is_dirty());
        // Undo takes back the user's step alone.
        doc.run(&Invocation::new(ids::UNDO));
        assert!(!has(&doc, "/Comp2") && has(&doc, "/Comp1") && has(&doc, "/Comp3"));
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
        // The project.json inside a folder of an earlier version opens the
        // folder.
        let folder = dir.path().join("Old.bae");
        Project::new().save_as_folder(&folder).unwrap();
        other.open(&folder.join(MANIFEST)).unwrap();
        assert_eq!(other.location(), Some(folder.as_path()));
        other.open(&path).unwrap();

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
        source.save_as_folder(&template).unwrap();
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
                &[bae_model::BaezAsset {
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
        assert!(auto.is_file());
        let embedded = bae_package::PackageReader::open(&auto).unwrap();
        assert_eq!(embedded.entries().count(), 0);

        // Save As another package and as a `.bae`: the footage goes along.
        let copy = dir.path().join("Copy.baez");
        again.save_as(&copy).unwrap();
        assert_eq!(entry(&again).as_deref(), Some(&b"not really a movie"[..]));
        let work = dir.path().join("Work.bae");
        again.save_as(&work).unwrap();
        let mut reopened = Document::new(None);
        reopened.open(&work).unwrap();
        assert!(has(&reopened, "/Comp2"));
        assert_eq!(
            entry(&reopened).as_deref(),
            Some(&b"not really a movie"[..])
        );
        reopened.open(&copy).unwrap();
        assert_eq!(
            entry(&reopened).as_deref(),
            Some(&b"not really a movie"[..])
        );
    }
}
