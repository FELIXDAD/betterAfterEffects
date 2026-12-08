//! The open project's history as the app keeps it: named versions and
//! automatic snapshots (`bae_sync::History`, `history.loro` in a `.bae`
//! folder), the automatic snapshot timer, and which version is shown read
//! only. The document owns the project and runs every change to the history;
//! the Version History panel reads it through the same [`SharedVersions`].

use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use bae_model::loro::VersionVector;
use bae_sync::{AutoSnapshots, CheckpointId, History, Retention};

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
        };
    }

    /// The history changed since it was last read or written.
    pub fn unsaved(&self) -> bool {
        self.history.version() != self.saved
    }

    /// The history as it is now is on disk.
    pub fn mark_saved(&mut self) {
        self.saved = self.history.version();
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
        self.0.lock().unwrap_or_else(|e| e.into_inner())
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
