//! Acceptance tests: stopping sharing, Save As and quitting never lose a
//! shared project's edits nor mark what did not reach the shared folder or
//! hub as saved (#737 A–D, #892 1–2).
//!
//! Each test goes through the app's own entry points (the document, the file
//! commands, the question before quitting) and only checks what the user
//! sees: the unsaved-changes mark, what is on disk, and whether quitting
//! asks.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use bae_sync::{ClientId, Line};
use bae_ui::Invocation;
use bae_ui::action::ids;

use crate::document::{Document, Outcome, SharedPlace};
use crate::files::{self, FileDialogs, FileOutcome, UnsavedChoice};

/// How long the tests wait for a link to get somewhere.
const LONG: Duration = Duration::from_secs(60);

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

fn online(doc: &Document) -> bool {
    doc.sharing()
        .and_then(|s| s.connection())
        .is_some_and(|c| c.is_online())
}

/// Pump the shared documents until `done` (a minute at most).
fn pump_until(docs: &mut [&mut Document], done: impl Fn(&[&mut Document]) -> bool) {
    let deadline = Instant::now() + LONG;
    while !done(docs) {
        assert!(
            Instant::now() < deadline,
            "the shared documents never got there"
        );
        for doc in docs.iter_mut() {
            doc.pump_sync();
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn share(doc: &mut Document, client: &str) {
    doc.share(ClientId::new(client).unwrap(), Arc::new(|| {}))
        .unwrap();
}

/// A project saved as `path` with one comp, shared, its link online and
/// everything in the folder.
fn shared_and_synced(path: &Path, client: &str) -> Document {
    let mut doc = Document::new(None);
    create(&mut doc, "/Comp1");
    doc.save_as(path).unwrap();
    share(&mut doc, client);
    pump_until(&mut [&mut doc], |d| online(d[0]) && !d[0].is_dirty());
    doc
}

/// Stop sharing and let the link finish (the test's own clean-up).
fn stop(doc: &mut Document) {
    if let Some(mut closing) = doc.stop_sharing() {
        closing.wait(Duration::from_secs(10));
    }
}

fn reopened(path: &Path) -> Document {
    let mut doc = Document::new(None);
    doc.open(path).unwrap();
    doc
}

/// The files under `dir` and their bytes.
fn tree(dir: &Path) -> Vec<(PathBuf, Vec<u8>)> {
    let mut out = Vec::new();
    let mut todo = vec![dir.to_owned()];
    while let Some(d) = todo.pop() {
        for entry in std::fs::read_dir(&d).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                todo.push(path);
            } else {
                let bytes = std::fs::read(&path).unwrap();
                out.push((path, bytes));
            }
        }
    }
    out.sort();
    out
}

/// Dialogs that answer like a user who always goes ahead: Save As picks
/// the queued paths, "replace?" is answered Replace, "save changes?" Save;
/// everything asked and every error is recorded.
#[derive(Default)]
struct GoAhead {
    save: Vec<PathBuf>,
    asked: Vec<String>,
    errors: Vec<String>,
}

impl FileDialogs for GoAhead {
    fn pick_project(&mut self) -> Option<PathBuf> {
        None
    }
    fn pick_save_path(&mut self, _name: &str, _dir: Option<&Path>) -> Option<PathBuf> {
        (!self.save.is_empty()).then(|| self.save.remove(0))
    }
    fn ask_unsaved(&mut self, name: &str) -> UnsavedChoice {
        self.asked.push(format!("unsaved {name}"));
        UnsavedChoice::Save
    }
    fn confirm_replace(&mut self, name: &str) -> bool {
        self.asked.push(format!("replace {name}"));
        true
    }
    fn error(&mut self, message: &str) {
        self.errors.push(message.to_owned());
    }
}

/// Offline edits (Work Offline, a shared folder that went away, a link
/// still connecting) are not in the shared folder: after Stop Sharing the
/// project still has unsaved changes, and Save keeps them.
#[test]
fn offline_edits_stay_unsaved_after_stop_sharing() {
    let dir = tempfile::tempdir().unwrap();

    // File ▸ Collaborate ▸ Work Offline, then edits.
    let path = dir.path().join("Offline.bae");
    let mut doc = shared_and_synced(&path, "alice");
    let mut closing = doc.work_offline().unwrap();
    closing.wait(Duration::from_secs(10));
    create(&mut doc, "/Offline");
    stop(&mut doc);
    assert!(doc.sharing().is_none());
    assert!(doc.is_dirty(), "edits made offline are not in the folder");
    assert!(doc.title().ends_with(" *"), "{}", doc.title());
    doc.save().unwrap();
    assert!(!doc.is_dirty());
    assert!(has(&reopened(&path), "/Offline"));

    // A link that never got online (the NAS is slow to answer).
    let path = dir.path().join("Connecting.bae");
    let mut doc = Document::new(None);
    create(&mut doc, "/Comp1");
    doc.save_as(&path).unwrap();
    share(&mut doc, "alice");
    create(&mut doc, "/Connecting");
    stop(&mut doc);
    assert!(doc.is_dirty(), "nothing reached the folder");
    doc.save().unwrap();
    assert!(has(&reopened(&path), "/Connecting"));
}

/// The NAS goes away while shared (the folder is moved: Unix only, an open
/// lock file keeps it in place on Windows): edits made then never reach it.
#[cfg(unix)]
#[test]
fn edits_after_the_folder_went_away_stay_unsaved_after_stop_sharing() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("Shared.bae");
    let mut doc = shared_and_synced(&path, "alice");
    std::fs::rename(&path, dir.path().join("Unmounted.bae")).unwrap();
    create(&mut doc, "/Lost");
    pump_until(&mut [&mut doc], |d| !online(d[0]));
    stop(&mut doc);
    assert!(doc.is_dirty(), "the folder never got the edit");
    assert!(has(&doc, "/Lost"));
}

/// Save As while shared: the project goes on in the new folder (the edits
/// after the save are there), and the link to the old folder is closed
/// (the others in it do not get them).
#[test]
fn save_as_while_shared_moves_the_project_off_the_old_link() {
    let dir = tempfile::tempdir().unwrap();
    let old = dir.path().join("Shared.bae");
    let new = dir.path().join("Mine.bae");
    let mut alice = shared_and_synced(&old, "alice");
    let mut bob = reopened(&old);
    share(&mut bob, "bob");
    pump_until(&mut [&mut alice, &mut bob], |d| {
        online(d[0]) && online(d[1])
    });

    create(&mut alice, "/Before");
    alice.save_as(&new).unwrap();
    assert_eq!(alice.location(), Some(new.as_path()));
    let place = alice.sharing().map(|s| s.place.clone());
    assert_ne!(
        place,
        Some(SharedPlace::Folder(old.clone())),
        "still linked to the old folder"
    );

    create(&mut alice, "/After");
    if alice.is_dirty() {
        alice.save().unwrap();
    }
    for _ in 0..50 {
        alice.pump_sync();
        bob.pump_sync();
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(
        !has(&bob, "/After"),
        "the old folder got an edit made after"
    );
    let mut mine = reopened(&new);
    if crate::collab::was_shared(&new) {
        share(&mut mine, "carol");
        pump_until(&mut [&mut mine], |d| has(d[0], "/After"));
        stop(&mut mine);
    }
    assert!(has(&mine, "/Before") && has(&mine, "/After"));
    stop(&mut alice);
    stop(&mut bob);
}

/// Save As onto a folder that is (or was) shared would replace the others'
/// logs and versions in `updates/`: it is refused, also when the save panel
/// or a script already said "replace", and the folder stays as it was.
#[test]
fn save_as_onto_a_shared_folder_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let shared = dir.path().join("Shared.bae");
    let mut owner = shared_and_synced(&shared, "bob");
    owner.create_version("Bob's cut", "").unwrap();
    pump_until(&mut [&mut owner], |d| !d[0].is_dirty());
    stop(&mut owner);
    let before = tree(&shared);
    assert!(
        before
            .iter()
            .any(|(p, _)| p.starts_with(shared.join("updates")))
    );

    // From an unshared project: the file command, then the save panel's
    // (or a script's) own "replace".
    let mut doc = Document::new(None);
    create(&mut doc, "/Mine");
    let mut dialogs = GoAhead {
        save: vec![shared.clone()],
        ..Default::default()
    };
    let saved = files::run(&mut doc, &mut dialogs, &Invocation::new(ids::SAVE_AS), None);
    assert_ne!(saved, Some(FileOutcome::Saved));
    assert_eq!(
        files::save_picked(&mut doc, &mut dialogs, shared.clone(), true),
        FileOutcome::Failed
    );
    assert_eq!(dialogs.errors.len(), 2, "{:?}", dialogs.errors);
    assert!(doc.location().is_none() && doc.is_dirty());

    // From another shared project.
    let mut other = shared_and_synced(&dir.path().join("Other.bae"), "alice");
    let mut dialogs = GoAhead::default();
    assert_eq!(
        files::save_picked(&mut other, &mut dialogs, shared.clone(), false),
        FileOutcome::Failed
    );
    assert_eq!(dialogs.errors.len(), 1);
    stop(&mut other);

    assert_eq!(tree(&shared), before, "the shared folder changed");
    let mut theirs = reopened(&shared);
    share(&mut theirs, "carol");
    pump_until(&mut [&mut theirs], |d| {
        d[0].versions()
            .lock()
            .history
            .named_checkpoints(&Line::Main)
            .len()
            == 1
    });
    assert!(!has(&theirs, "/Mine"));
    stop(&mut theirs);
}

/// A version made while the link had not taken it (still connecting) is
/// not in the folder: after Stop Sharing the versions are unsaved, and Save
/// keeps them.
#[test]
fn versions_not_synced_at_stop_sharing_stay_unsaved() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("Shared.bae");
    let mut doc = Document::new(None);
    create(&mut doc, "/Comp1");
    doc.save_as(&path).unwrap();
    share(&mut doc, "alice");
    doc.create_version("Offline cut", "").unwrap();
    stop(&mut doc);
    assert!(doc.versions().lock().unsaved());
    assert!(doc.is_dirty());
    doc.save().unwrap();
    let named = reopened(&path)
        .versions()
        .lock()
        .history
        .named_checkpoints(&Line::Main);
    assert_eq!(named.len(), 1, "{named:?}");
}

/// What Quit asks: `true` = it quits, and the alerts it shows.
fn quit(doc: &mut Document) -> (bool, Vec<String>) {
    let mut builder = bae_app::AppBuilder::new();
    builder.add_module(bae_ui_motion::MotionUiModule);
    let mut app = builder.build();
    doc.add_module_commands(&app);
    let workspace = crate::ui::Workspace::new(&mut app, bae_ui::WorkbenchState::default());
    let inv = Invocation::new(ids::QUIT);
    let mut pickers = GoAhead::default();
    let mut asking = files::Asking::new(&mut pickers, &inv);
    let go = crate::view_state::confirm_quit(&app, doc, &workspace, &mut asking);
    let alerts = asking
        .alerts(&inv)
        .into_iter()
        .map(|a| a.alert.message)
        .collect();
    (go, alerts)
}

/// Quit after Stop Sharing with edits the folder never got: Quit asks
/// first instead of dropping them.
#[test]
fn quitting_after_stop_sharing_with_unsent_edits_asks() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("Shared.bae");
    let mut doc = shared_and_synced(&path, "alice");
    let closing = doc.work_offline();
    drop(closing);
    create(&mut doc, "/Offline");
    stop(&mut doc);
    let (go, alerts) = quit(&mut doc);
    assert!(!go, "quit without asking");
    assert_eq!(alerts.len(), 1, "{alerts:?}");
    assert!(has(&doc, "/Offline"));
}

/// Quit right after an edit went to the hub, which went away before it
/// said it has it (a crash, a dropped connection): the edit may not have
/// arrived, so Quit asks first (spec 7.7).
#[test]
fn quitting_with_edits_the_hub_did_not_confirm_asks() {
    let data = tempfile::tempdir().unwrap();
    let mut config = bae_hub::HubConfig::new(data.path());
    config.listen = std::net::SocketAddr::from(([127, 0, 0, 1], 0));
    config.anonymous = bae_hub::Anonymous::Write;
    let hub = bae_hub::start(config).unwrap();
    let woken = Arc::new(AtomicUsize::new(0));
    let w = woken.clone();
    let mut doc = Document::new(None);
    create(&mut doc, "/Comp1");
    doc.share_hub(
        &hub.local_addr().to_string(),
        "film",
        None,
        ClientId::new("alice").unwrap(),
        Arc::new(move || {
            w.fetch_add(1, Ordering::SeqCst);
        }),
    );
    pump_until(&mut [&mut doc], |d| online(d[0]) && !d[0].is_dirty());

    create(&mut doc, "/Late");
    doc.pump_sync();
    assert!(!doc.is_dirty(), "handed to the link");
    let before = woken.load(Ordering::SeqCst);
    hub.shutdown();
    // The link saw the hub go; no pump has yet.
    let deadline = Instant::now() + LONG;
    while woken.load(Ordering::SeqCst) == before {
        assert!(Instant::now() < deadline, "the link never noticed");
        std::thread::sleep(Duration::from_millis(10));
    }
    let (go, alerts) = quit(&mut doc);
    assert!(!go, "quit without asking");
    assert!(!alerts.is_empty());
    assert!(has(&doc, "/Late"));
    stop(&mut doc);
}
