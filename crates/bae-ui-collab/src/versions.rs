//! The open project's history as the app keeps it: named versions and
//! automatic snapshots (`bae_sync::History`, `history.loro` in a `.bae`
//! folder), the automatic snapshot timer, and which version is shown read
//! only. The document owns the project and runs every change to the history;
//! the Version History panel reads it through the same [`SharedVersions`].

use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use bae_model::loro::VersionVector;
use bae_sync::{
    AutoSnapshots, CheckpointId, History, Line, MergeChoices, PreparedMerge, Retention,
};

/// Invocations of the version history. The panel and the menus send them;
/// the shell runs all but [`SAVE_VERSION`] on the document.
pub mod ids {
    /// File ▸ Save Version…: the dialog asking for a name and a note.
    pub const SAVE_VERSION: &str = "version.save_dialog";
    /// Name the current version: `{name, note}`.
    pub const CREATE: &str = "version.create";
    /// `{id, name, note}`; an automatic snapshot becomes a named version.
    pub const RENAME: &str = "version.rename";
    /// `{id}`.
    pub const DELETE: &str = "version.delete";
    /// Show a version read-only: `{id}`.
    pub const VIEW: &str = "version.view";
    /// Back from a read-only version to the project.
    pub const RETURN: &str = "version.return";
    /// Put the project back to a version, one undoable step: `{id}`.
    pub const RESTORE: &str = "version.restore";
    /// Put one layer back the way it was at a version, one undoable step:
    /// `{id, prim, name}` (`prim`: the layer's path now, or then if it was
    /// deleted since; `name`: what the layer is called, for Edit ▸ Undo).
    pub const RESTORE_LAYER: &str = "version.restore_layer";
    /// Window ▸ Activity Log: the project back the way it was before an
    /// entry, one undoable step: `{sublayer, peer, counter, what}` (the
    /// entry's first edit, the op `counter` of Loro peer `peer`, a decimal
    /// string; `what`: what it did, for its label).
    pub const GO_BACK: &str = "activity.go_back";
    /// Window ▸ Activity Log: one entry taken back alone, one undoable step:
    /// the same params as [`GO_BACK`].
    pub const UNDO_ONE: &str = "activity.undo_one";
    /// Stop preparing a rollback ([`super::Versions::preparing`]).
    pub const CANCEL_RESTORE: &str = "version.cancel_restore";
    /// File ▸ Branches ▸ New Branch…: the dialog asking for a name and a
    /// note (`{from}`: the version to branch from, else the line as it is).
    pub const NEW_BRANCH: &str = "branch.new_dialog";
    /// `{name, note, from?}`: branch off and edit the branch.
    pub const CREATE_BRANCH: &str = "branch.create";
    /// Edit another line: `{line}` (a branch ID, `""` the main line).
    pub const SWITCH: &str = "branch.switch";
    /// File ▸ Branches ▸ Rename Branch…: the branch being edited.
    pub const RENAME_BRANCH_DIALOG: &str = "branch.rename_dialog";
    /// `{id, name, note}`.
    pub const RENAME_BRANCH: &str = "branch.rename";
    /// File ▸ Branches ▸ Delete Branch…: asks about the branch being edited.
    pub const DELETE_BRANCH_DIALOG: &str = "branch.delete_dialog";
    /// `{id}`.
    pub const DELETE_BRANCH: &str = "branch.delete";
    /// File ▸ Branches ▸ Merge…: the merge dialog with its preview.
    pub const MERGE_DIALOG: &str = "branch.merge_dialog";
    /// Merge as the dialog's preview shows ([`Versions::merge`]).
    pub const MERGE: &str = "branch.merge";
    /// File ▸ Collaborate ▸ Share Project to Hub…: the dialog.
    pub const SHARE_HUB_DIALOG: &str = "collab.share_hub_dialog";
    /// File ▸ Collaborate ▸ Join Hub Project…: the dialog.
    pub const JOIN_HUB_DIALOG: &str = "collab.join_hub_dialog";
    /// Share the open project to `{address, project}` on a hub (the token is
    /// in [`crate::HubLogin`]).
    pub const SHARE_HUB: &str = "collab.share_hub";
    /// Join `{address, project}` on a hub in a new project.
    pub const JOIN_HUB: &str = "collab.join_hub";
}

/// Minutes between automatic snapshots unless Preferences say otherwise.
pub const DEFAULT_INTERVAL_MINUTES: u64 = 10;

/// The open project's history (see the module docs).
pub struct Versions {
    pub history: History,
    pub auto: AutoSnapshots,
    /// The history's version when it was last read or written.
    saved: VersionVector,
    /// The version the document shows read-only.
    pub viewing: Option<CheckpointId>,
    /// The line being edited (the main line or a branch).
    pub line: Line,
    /// The merge the merge dialog previews.
    pub merge: Option<MergePreview>,
    /// A rollback being prepared on another thread (the version as it was
    /// is being made): what it goes back to, as the panel shows it
    /// (“Preparing … ”, with Cancel). The panels that start one (Version
    /// History, the activity log) set it through the document.
    pub preparing: Option<String>,
}

/// A merge the dialog asks about and, once the document worked it out on
/// another thread, what it would do.
pub struct MergePreview {
    pub source: Line,
    pub target: Line,
    /// Which side each conflict keeps.
    pub choices: MergeChoices,
    /// The source's name (labels, the version made before merging).
    pub source_name: String,
    pub result: Option<Result<PreparedMerge, String>>,
}

impl MergePreview {
    /// Asks for the same merge.
    pub fn is(&self, source: &Line, target: &Line, choices: &MergeChoices) -> bool {
        self.source == *source && self.target == *target && self.choices == *choices
    }
}

/// A line's name as people see it.
pub fn line_name(history: &History, line: &Line) -> String {
    match line.branch() {
        None => bae_ui::tr("Main Line").to_owned(),
        Some(b) => history.branch(b).map_or_else(|| b.to_string(), |b| b.name),
    }
}

impl Default for Versions {
    fn default() -> Self {
        let history = History::new();
        let mut auto = AutoSnapshots::new(Duration::from_secs(DEFAULT_INTERVAL_MINUTES * 60));
        auto.utc_offset_minutes = utc_offset_minutes();
        Versions {
            saved: history.version(),
            history,
            auto,
            viewing: None,
            line: Line::Main,
            merge: None,
            preparing: None,
        }
    }
}

impl Versions {
    /// Another project's history: the automatic snapshot timer starts over
    /// with the same settings.
    pub fn reset(&mut self, history: History) {
        let mut auto = AutoSnapshots::new(self.auto.interval);
        auto.enabled = self.auto.enabled;
        auto.retention = self.auto.retention.clone();
        auto.utc_offset_minutes = utc_offset_minutes();
        *self = Versions {
            saved: history.version(),
            history,
            auto,
            viewing: None,
            line: Line::Main,
            merge: None,
            preparing: None,
        };
    }

    /// The document edits `line` now: its own automatic snapshots, with
    /// the same settings.
    pub fn switch_line(&mut self, line: Line) {
        let mut auto = AutoSnapshots::new(self.auto.interval);
        auto.enabled = self.auto.enabled;
        auto.retention = self.auto.retention.clone();
        auto.utc_offset_minutes = self.auto.utc_offset_minutes;
        auto.line = line.clone();
        self.auto = auto;
        self.viewing = None;
        self.line = line;
    }

    /// The history changed since it was last read or written.
    pub fn unsaved(&self) -> bool {
        self.history.version() != self.saved
    }

    /// The history as it is now is on disk.
    pub fn mark_saved(&mut self) {
        self.saved = self.history.version();
    }

    /// The history at `version` is on disk (a save that ran while it may
    /// have gone on).
    pub fn mark_saved_at(&mut self, version: VersionVector) {
        self.saved = version;
    }

    /// Preferences ▸ Project ▸ Version History.
    pub fn apply_prefs(&mut self, enabled: bool, interval_minutes: u64, keep_all: bool) {
        self.auto.enabled = enabled;
        self.auto.interval = Duration::from_secs(interval_minutes.max(1) * 60);
        self.auto.retention = if keep_all {
            Retention::keep_all()
        } else {
            Retention::default()
        };
    }
}

/// The open project's [`Versions`], shared by the document (an app resource).
#[derive(Clone, Default)]
pub struct SharedVersions(Arc<Mutex<Versions>>);

impl SharedVersions {
    pub fn lock(&self) -> MutexGuard<'_, Versions> {
        self.0.lock().unwrap()
    }
}

/// This machine's offset from UTC now, in minutes east.
fn utc_offset_minutes() -> i32 {
    chrono::Local::now().offset().local_minus_utc() / 60
}

/// `2026-12-07 14:30`: a checkpoint's creation time on this machine's clock.
pub fn local_time(created_ms: i64) -> String {
    use chrono::TimeZone as _;
    chrono::Local
        .timestamp_millis_opt(created_ms)
        .single()
        .map_or_else(String::new, |t| t.format("%Y-%m-%d %H:%M").to_string())
}
