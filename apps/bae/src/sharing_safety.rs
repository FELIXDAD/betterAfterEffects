//! Stopping sharing, Save As and quitting never lose a shared project's
//! edits nor mark what did not reach the shared folder or hub as saved
//! (#737 A–D, F, G, J, #892 1–2).
//!
//! The acceptance tests come first: each goes through the app's own entry
//! points (the document, the file commands, the questions before quitting)
//! and only checks what the user sees: the unsaved-changes mark, what is on
//! disk, and whether quitting asks. The tests after them pin the parts of
//! the fix they rely on.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use bae_sync::{ClientId, Line};
use bae_ui::Invocation;
use bae_ui::action::ids;

use crate::document::{Document, Outcome, SharedPlace, SharingNotice};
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
    doc.stop_sharing();
    let deadline = Instant::now() + Duration::from_secs(10);
    doc.wait_own_link(deadline);
    doc.wait_other_links(deadline);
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
    doc.work_offline();
    doc.wait_own_link(Instant::now() + Duration::from_secs(10));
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
    // Refused outright, not left to the generic "replace?".
    assert!(dialogs.asked.is_empty(), "{:?}", dialogs.asked);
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
    doc.work_offline();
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

// ---- around the acceptance tests ----

/// A hub on this machine anyone may write to.
fn open_hub(data: &Path) -> bae_hub::RunningHub {
    let mut config = bae_hub::HubConfig::new(data);
    config.listen = std::net::SocketAddr::from(([127, 0, 0, 1], 0));
    config.anonymous = bae_hub::Anonymous::Write;
    bae_hub::start(config).unwrap()
}

fn share_on(doc: &mut Document, hub: &bae_hub::RunningHub, client: &str) {
    doc.share_hub(
        &hub.local_addr().to_string(),
        "film",
        None,
        ClientId::new(client).unwrap(),
        Arc::new(|| {}),
    );
}

/// A link that fails to close (the hub went away under it) is told, and the
/// project keeps unsaved changes until it is saved: its last edit may not
/// have arrived.
#[test]
fn a_link_that_fails_to_close_is_told_and_leaves_the_project_unsaved() {
    let data = tempfile::tempdir().unwrap();
    let dir = tempfile::tempdir().unwrap();
    let hub = open_hub(data.path());
    let mut doc = Document::new(None);
    create(&mut doc, "/Comp1");
    doc.save_as(&dir.path().join("Film.bae")).unwrap();
    share_on(&mut doc, &hub, "alice");
    pump_until(&mut [&mut doc], |d| online(d[0]) && !d[0].is_dirty());
    create(&mut doc, "/Late");
    doc.pump_sync();
    hub.shutdown();
    doc.stop_sharing();
    let deadline = Instant::now() + LONG;
    doc.wait_own_link(deadline);
    assert!(!doc.has_closing_links());
    assert_eq!(
        doc.take_sharing_notices(),
        [SharingNotice::CloseFailed {
            place: "film".into()
        }]
    );
    assert!(doc.is_dirty());
    doc.save().unwrap();
    assert!(!doc.is_dirty());
}

/// Opening another project while some edits have not reached the shared
/// folder asks first (the link is paused to know): Cancel keeps the
/// project and its link comes back; Don't Save opens the other one.
#[test]
fn opening_another_project_asks_about_unsent_edits() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("Shared.bae");
    let other = dir.path().join("Other.bae");
    Document::new(None).save_as(&other).unwrap();
    let mut doc = shared_and_synced(&path, "alice");
    doc.work_offline();
    doc.work_online();
    // Edited while the new link is still connecting: nothing went out.
    create(&mut doc, "/Unsent");
    let open = Invocation::with_params(
        ids::OPEN_PROJECT,
        serde_json::json!({ "path": other.display().to_string() }),
    );

    let mut pickers = GoAhead::default();
    let mut asking = files::Asking::new(&mut pickers, &open);
    assert_eq!(
        files::run(&mut doc, &mut asking, &open, None),
        Some(FileOutcome::Cancelled)
    );
    let alerts = asking.alerts(&open);
    assert_eq!(alerts.len(), 1);
    assert!(
        alerts[0]
            .alert
            .message
            .contains("may not have reached the shared project"),
        "{}",
        alerts[0].alert.message
    );
    let labels: Vec<_> = alerts[0]
        .alert
        .buttons
        .iter()
        .map(|b| b.label.clone())
        .collect();
    assert_eq!(labels, ["Save As...", "Don't Save", "Cancel"]);
    assert!(doc.is_paused() && doc.is_dirty());
    // Cancel: nothing runs again; the shell brings the link back.
    assert!(alerts[0].then[2].is_none());
    doc.resume_link();
    assert!(!doc.is_paused() && doc.sharing().unwrap().connection().is_some());

    // Asked again; Don't Save.
    doc.work_offline();
    let mut asking = files::Asking::new(&mut pickers, &open);
    files::run(&mut doc, &mut asking, &open, None);
    let again = asking.alerts(&open)[0].then[1].clone().unwrap();
    let mut asking = files::Asking::new(&mut pickers, &again);
    assert_eq!(
        files::run(&mut doc, &mut asking, &again, None),
        Some(FileOutcome::Read(other.clone()))
    );
    assert!(asking.alerts(&again).is_empty());
    stop(&mut doc);
}

/// Save As from that question keeps the edits in a project of their own:
/// it is not shared, and the others in the folder do not get them.
#[test]
fn save_as_from_the_question_keeps_the_unsent_edits() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("Shared.bae");
    let mine = dir.path().join("Mine.bae");
    let mut doc = shared_and_synced(&path, "alice");
    doc.work_offline();
    create(&mut doc, "/Offline");
    let close = Invocation::new(ids::CLOSE_PROJECT);
    let mut pickers = GoAhead {
        save: vec![mine.clone()],
        ..Default::default()
    };
    let mut asking = files::Asking::new(&mut pickers, &close);
    files::run(&mut doc, &mut asking, &close, None);
    let again = asking.alerts(&close)[0].then[0].clone().unwrap();
    let mut asking = files::Asking::new(&mut pickers, &again);
    assert_eq!(
        files::run(&mut doc, &mut asking, &again, None),
        Some(FileOutcome::Replaced)
    );
    assert!(doc.location().is_none() && doc.sharing().is_none());
    assert_eq!(
        doc.take_sharing_notices(),
        [SharingNotice::LeftFolder {
            place: "Shared.bae".into(),
            unsent: true
        }]
    );
    assert!(has(&reopened(&mine), "/Offline"));
    assert!(!crate::collab::was_shared(&mine));
    assert!(!has(&reopened(&path), "/Offline"));
}

/// A save in the shared folder itself, Save a Copy, and Save As of a
/// project on a hub go on sharing; Save As into a folder tells that the
/// project left the shared one.
#[test]
fn only_a_save_elsewhere_leaves_a_shared_folder() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("Shared.bae");
    let mut doc = shared_and_synced(&path, "alice");
    create(&mut doc, "/Comp2");
    doc.save().unwrap();
    doc.save_a_copy(&dir.path().join("Copy.bae")).unwrap();
    assert_eq!(
        doc.sharing().map(|s| s.place.clone()),
        Some(SharedPlace::Folder(path.clone()))
    );
    assert!(doc.take_sharing_notices().is_empty() && !doc.has_closing_links());
    pump_until(&mut [&mut doc], |d| !d[0].is_dirty());
    doc.save_as(&dir.path().join("Mine.bae")).unwrap();
    assert!(doc.sharing().is_none());
    assert_eq!(
        doc.take_sharing_notices(),
        [SharingNotice::LeftFolder {
            place: "Shared.bae".into(),
            unsent: false
        }]
    );
    stop(&mut doc);

    let data = tempfile::tempdir().unwrap();
    let hub = open_hub(data.path());
    let mut doc = Document::new(None);
    create(&mut doc, "/Comp1");
    share_on(&mut doc, &hub, "alice");
    doc.save_as(&dir.path().join("Hub.bae")).unwrap();
    assert!(doc.sharing().is_some_and(|s| s.connection().is_some()));
    assert!(doc.take_sharing_notices().is_empty());
    stop(&mut doc);
}

/// Save As over another (never shared) project leaves the shared folder
/// too, and the document refuses to replace a shared folder whoever asks.
#[test]
fn replacing_another_project_leaves_the_shared_folder() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("Shared.bae");
    let other = dir.path().join("Other.bae");
    Document::new(None).save_as(&other).unwrap();
    let mut doc = shared_and_synced(&path, "alice");
    let mut second = shared_and_synced(&dir.path().join("Second.bae"), "bob");
    assert!(second.save_as_replacing(&path).is_err());
    assert_eq!(
        second.location(),
        Some(dir.path().join("Second.bae").as_path())
    );
    stop(&mut second);

    doc.save_as_replacing(&other).unwrap();
    assert!(doc.sharing().is_none());
    assert_eq!(doc.location(), Some(other.as_path()));
    assert_eq!(doc.take_sharing_notices().len(), 1);
    stop(&mut doc);
}

/// #737 G: a playhead held back that comes back where it was sent leaves
/// nothing due; one that only moved is held back a step, anything else
/// goes at once (also to a new link: nothing sent to it yet).
#[test]
fn a_playhead_back_where_it_was_sent_leaves_nothing_due() {
    use crate::collab::{PresenceStep, presence_step};
    let at = |time: i64| bae_sync::PresenceState {
        name: "Alice".into(),
        playhead: Some(bae_sync::Playhead {
            comp: "/Comp1".parse().unwrap(),
            time: bae_model::Time(time),
        }),
        ..Default::default()
    };
    let step = Duration::from_millis(250);
    let t = Instant::now();
    let sent = (at(0), t);
    assert_eq!(presence_step(None, &at(0), t, step), PresenceStep::Send);
    assert_eq!(
        presence_step(Some(&sent), &at(5), t + Duration::from_millis(10), step),
        PresenceStep::Hold(t + step)
    );
    assert_eq!(
        presence_step(Some(&sent), &at(0), t + Duration::from_millis(20), step),
        PresenceStep::Keep
    );
    assert_eq!(
        presence_step(Some(&sent), &at(5), t + step, step),
        PresenceStep::Send
    );
    let renamed = bae_sync::PresenceState {
        name: "Al".into(),
        ..at(0)
    };
    assert_eq!(
        presence_step(Some(&sent), &renamed, t + Duration::from_millis(1), step),
        PresenceStep::Send
    );
}

/// #892-1: what the link took of the project and of its versions is judged
/// apart. An untouched project (nothing to send of it) with a version the
/// link did not take: the project counts as saved, the versions do not.
#[test]
fn the_versions_are_judged_apart_from_the_project() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("Shared.bae");
    let mut doc = Document::new(None);
    doc.save_as(&path).unwrap();
    share(&mut doc, "alice");
    doc.create_version("Cut", "").unwrap();
    stop(&mut doc);
    assert!(doc.versions().lock().unsaved());
    assert!(doc.is_dirty());
}

/// #737 C: the link of a project another one replaced is kept until it is
/// done (not dropped): quitting waits for it, and what it had arrives.
#[test]
fn a_replaced_projects_link_is_waited_for_before_quitting() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("Shared.bae");
    let mut alice = shared_and_synced(&path, "alice");
    let mut bob = reopened(&path);
    share(&mut bob, "bob");
    pump_until(&mut [&mut alice, &mut bob], |d| {
        online(d[0]) && online(d[1])
    });
    create(&mut alice, "/Last");
    alice.pump_sync();
    alice.new_project();
    assert!(alice.has_closing_links() && !alice.own_link_closing());
    assert!(!alice.is_dirty());
    let (go, alerts) = quit(&mut alice);
    assert!(go && alerts.is_empty(), "{alerts:?}");
    assert!(!alice.has_closing_links(), "quit did not wait for it");
    pump_until(&mut [&mut bob], |d| has(d[0], "/Last"));
    stop(&mut bob);
}
