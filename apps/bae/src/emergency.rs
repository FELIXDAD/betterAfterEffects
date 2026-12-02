//! The emergency save of a crash: the panic hook (`bae_platform::crash`)
//! writes a recovery copy of the open project before the process ends
//! (release builds abort on a panic). The copy goes to the project's auto-save
//! folder as `<name> crash recovery.bae` (untitled projects: the application's
//! "Crash Recovery" folder); the crash report names it.
//!
//! After every change of the project the UI thread leaves a snapshot reader in
//! a slot (document handles and versions, no export). The hook takes it with
//! `try_lock` and writes the copy on a thread of its own, waiting at most
//! [`WAIT`]: the crashed thread may hold a lock the copy needs, and then the
//! process ends without it rather than hanging.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, mpsc};
use std::time::Duration;

use bae_platform::crash;
use bae_prefs::Preferences;

use crate::document::{CrashSnapshot, Document};

/// How long the panic hook waits for the recovery copy.
const WAIT: Duration = Duration::from_secs(10);

/// The last session crashed: the next launch shows AE's Crash Repair Options,
/// offering the recovery copy the crash wrote when it is still on disk. An App
/// resource from startup to the shell.
pub struct PreviousCrash {
    pub copy: Option<PathBuf>,
}

/// The recovery copy a crash report names, when it still exists.
pub fn recovery_copy(report: &Path) -> Option<PathBuf> {
    let text = std::fs::read_to_string(report).ok()?;
    crash::report_outcomes(&text)
        .into_iter()
        .find(|outcome| outcome.name == SAVE_NAME)
        .and_then(|outcome| outcome.result.ok())
        .map(PathBuf::from)
        .filter(|copy| copy.exists())
}

/// The emergency save's name in crash reports.
const SAVE_NAME: &str = "project";

/// `BAE_DEBUG_PANIC=ui|thread`: panic on the UI thread, or on another
/// thread, once a project is tracked, to check crash handling in a release
/// build (`bae --headless` with it saves and crashes without a GPU).
pub const DEBUG_PANIC: &str = "BAE_DEBUG_PANIC";

struct Pending {
    snapshot: CrashSnapshot,
    target: PathBuf,
}

/// The open project's emergency save (one per process).
pub struct Emergency {
    slot: Arc<Mutex<Option<Pending>>>,
    seen: Option<(u64, Option<PathBuf>)>,
    untitled_dir: PathBuf,
    _guard: crash::EmergencySaveGuard,
}

impl Emergency {
    /// Registers the emergency save; untitled projects are saved to
    /// `untitled_dir`.
    pub fn install(untitled_dir: PathBuf) -> Self {
        let slot: Arc<Mutex<Option<Pending>>> = Arc::default();
        let hook = slot.clone();
        let guard = crash::register_emergency_save(SAVE_NAME, move || {
            let pending = hook
                .try_lock()
                .ok()
                .and_then(|mut slot| slot.take())
                .ok_or("no project snapshot")?;
            save_off_thread(pending)
        });
        Self {
            slot,
            seen: None,
            untitled_dir,
            _guard: guard,
        }
    }

    /// Keeps what the hook would save up to date (call once per frame; it
    /// does work only when the project changed).
    pub fn track(&mut self, doc: &Document, prefs: &Preferences) {
        let key = (doc.stage().revision(), doc.location().map(Path::to_owned));
        if self.seen.as_ref() == Some(&key) {
            return;
        }
        let target = target(
            doc.location(),
            &doc.display_name(),
            prefs,
            &self.untitled_dir,
        );
        let pending = Pending {
            snapshot: doc.crash_snapshot(),
            target,
        };
        if let Ok(mut slot) = self.slot.lock() {
            *slot = Some(pending);
        }
        if self.seen.replace(key).is_none() {
            debug_panic();
        }
    }
}

/// Where the recovery copy of the project at `location` goes.
fn target(location: Option<&Path>, name: &str, prefs: &Preferences, untitled: &Path) -> PathBuf {
    let dir = crate::autosave::folder(location, prefs).unwrap_or_else(|| untitled.to_owned());
    let stem = location
        .and_then(Path::file_stem)
        .map_or_else(|| name.to_owned(), |s| s.to_string_lossy().into_owned());
    dir.join(format!("{stem} crash recovery.bae"))
}

fn save_off_thread(pending: Pending) -> Result<String, String> {
    let (tx, rx) = mpsc::channel();
    std::thread::Builder::new()
        .name("bae-emergency-save".into())
        .spawn(move || {
            let Pending { snapshot, target } = pending;
            let result = snapshot
                .save(&target)
                .map(|()| target)
                .map_err(|e| format!("{e:#}"));
            let _ = tx.send(result);
        })
        .map_err(|e| e.to_string())?;
    match rx.recv_timeout(WAIT) {
        Ok(Ok(path)) => Ok(path.display().to_string()),
        Ok(Err(error)) => Err(error),
        Err(_) => Err(format!("no copy after {} s", WAIT.as_secs())),
    }
}

/// [`DEBUG_PANIC`]: a deliberate panic.
fn debug_panic() {
    match std::env::var(DEBUG_PANIC).as_deref() {
        Ok("ui") => panic!("{DEBUG_PANIC}=ui: a deliberate panic on the UI thread"),
        Ok("thread") => {
            let _ = std::thread::Builder::new()
                .name("bae-debug-panic".into())
                .spawn(|| panic!("{DEBUG_PANIC}=thread: a deliberate panic on a worker thread"))
                .map(std::thread::JoinHandle::join);
        }
        _ => {}
    }
}

/// `bae --headless` with [`DEBUG_PANIC`]: opens `project` (else a new one
/// with a comp named "Crash Check"), tracks it and panics, so CI checks the
/// crash report and the recovery copy of a release build without a GPU.
pub fn debug_crash(project: Option<&Path>, untitled_dir: PathBuf) -> std::process::ExitCode {
    let mut doc = Document::new(None);
    match project {
        Some(path) => {
            if let Err(error) = doc.open(path) {
                eprintln!("{}: {error:#}", bae_platform::BINARY_NAME);
                return std::process::ExitCode::FAILURE;
            }
        }
        None => {
            for (path, kind) in [("/comps", "Folder"), ("/comps/Crash_Check", "Comp")] {
                doc.run(&bae_ui::Invocation::with_params(
                    "prim.create",
                    serde_json::json!({"path": path, "prim_type": kind}),
                ));
            }
        }
    }
    let mut emergency = Emergency::install(untitled_dir);
    emergency.track(&doc, &Preferences::default());
    // Not reached when the variable asks for a panic.
    std::process::ExitCode::SUCCESS
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The copy the hook writes opens again with the project's prims.
    #[test]
    fn the_recovery_copy_holds_the_project() {
        let dir = tempfile::tempdir().unwrap();
        let mut doc = Document::new(None);
        for (path, kind) in [("/comps", "Folder"), ("/comps/Kept", "Comp")] {
            doc.run(&bae_ui::Invocation::with_params(
                "prim.create",
                serde_json::json!({"path": path, "prim_type": kind}),
            ));
        }
        let mut emergency = Emergency::install(dir.path().to_owned());
        emergency.track(&doc, &Preferences::default());
        let saved = crash::run_emergency_saves();
        let path = saved
            .iter()
            .find(|o| o.name == "project")
            .and_then(|o| o.result.clone().ok())
            .expect("saved");
        assert!(path.ends_with("crash recovery.bae"), "{path}");
        let mut copy = Document::new(None);
        copy.open(Path::new(&path)).unwrap();
        let kept = bae_model::PrimPath::new("/comps/Kept").unwrap();
        assert!(copy.stage().has_prim(&kept));

        // The next launch finds the copy through the crash report.
        let report = dir.path().join("crash.txt");
        std::fs::write(
            &report,
            format!("message:\nboom\n\nemergency saves:\n  ok    project: {path}\n\nbacktrace:\n"),
        )
        .unwrap();
        assert_eq!(recovery_copy(&report), Some(PathBuf::from(&path)));
        std::fs::remove_dir_all(&path).unwrap();
        assert_eq!(recovery_copy(&report), None);
    }
}
