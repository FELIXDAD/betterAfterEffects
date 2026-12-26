//! A project is one file: saved on another thread while editing goes on, put
//! away when it is closed, and a `.bae` folder of an earlier version becomes
//! one with its first save.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use bae_sync::{ClientId, Line};
use bae_ui::Invocation;

use super::{Document, Outcome};

fn create(doc: &mut Document, path: &str) {
    let inv = Invocation::with_params(
        "prim.create",
        serde_json::json!({ "path": path, "prim_type": "Comp" }),
    );
    assert!(matches!(doc.run(&inv), Outcome::Changed), "{path}");
}

fn has(doc: &Document, path: &str) -> bool {
    doc.stage().prim(&path.parse().unwrap()).is_some()
}

fn opened(path: &Path) -> Document {
    let mut doc = Document::new(None);
    doc.open(path).unwrap();
    doc
}

fn link(doc: &mut Document, who: &str) {
    doc.share(ClientId::new(who).unwrap(), Arc::new(|| {}))
        .unwrap();
}

fn until(what: &str, mut done: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while !done() {
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn online(doc: &Document) -> bool {
    let connection = doc.sharing().and_then(super::Sharing::connection);
    connection.is_some_and(bae_sync::Connection::is_online)
}

fn go_online(doc: &mut Document) {
    until("online", || {
        doc.pump_sync();
        online(doc)
    });
}

/// The project is closed: its edits go into the file.
fn close(mut doc: Document) {
    doc.new_project();
    until("closed", || {
        doc.poll_closing_links();
        !doc.has_closing_links() && !doc.is_putting_away()
    });
}

fn names(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(dir)
        .unwrap()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

/// A `.bae` folder as an earlier version saved it.
fn old_folder(path: &Path, comp: &str) {
    let mut project = bae_model::Project::new();
    bae_model::CommandRegistry::with_builtins()
        .execute(
            &mut project.stage,
            &bae_model::AuthorId::system(),
            "prim.create",
            serde_json::json!({ "path": comp, "prim_type": "Comp" }),
        )
        .unwrap();
    project.save_as_folder(path).unwrap();
}

/// Save on another thread: editing goes on, what was edited meanwhile is
/// still unsaved, and Save pressed again is written after it.
#[test]
fn editing_goes_on_while_the_project_is_saved() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("Film.bae");
    let mut doc = Document::new(None);
    let (tx, woken) = std::sync::mpsc::channel();
    doc.save_on_worker(Arc::new(move || {
        let _ = tx.send(());
    }));
    create(&mut doc, "/A");
    doc.save_as(&path).unwrap();
    assert!(doc.is_saving());
    assert!(doc.location().is_none(), "there only once it is written");
    woken.recv_timeout(Duration::from_secs(20)).unwrap();
    create(&mut doc, "/Meanwhile");
    let done = doc.poll_save().expect("done");
    assert!(done.result.is_ok() && !done.copy, "{done:?}");
    assert_eq!(done.target, path);
    assert_eq!(doc.location(), Some(path.as_path()));
    assert!(doc.is_dirty(), "what was made meanwhile is not saved");
    let saved = opened(&path);
    assert!(has(&saved, "/A") && !has(&saved, "/Meanwhile"));

    // Twice, and a copy: each written, in order.
    doc.save().unwrap();
    doc.save().unwrap();
    let copy = dir.path().join("Copy.bae");
    doc.save_a_copy(&copy).unwrap();
    let mut done = Vec::new();
    until("all saved", || {
        done.extend(
            doc.poll_save()
                .map(|d| (d.target, d.copy, d.result.is_ok())),
        );
        !doc.is_saving()
    });
    assert_eq!(
        done,
        [
            (path.clone(), false, true),
            (path.clone(), false, true),
            (copy.clone(), true, true)
        ]
    );
    assert!(!doc.is_dirty());
    assert!(has(&opened(&path), "/Meanwhile") && has(&opened(&copy), "/Meanwhile"));

    // A save that fails says so, and the project stays unsaved.
    create(&mut doc, "/Later");
    let missing: PathBuf = path.join("inside a file").join("x.bae");
    doc.save_as(&missing).unwrap();
    let failed = doc.wait_save().expect("done");
    assert!(failed.result.is_err());
    assert!(doc.is_dirty() && doc.location() == Some(path.as_path()));
    assert_eq!(names(dir.path()), ["Copy.bae", "Film.bae"]);
}

/// Named versions are written on the save thread, after a save that is being
/// written; one that cannot be written is said and stays unsaved.
#[test]
fn versions_are_written_on_the_save_thread() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("Film.bae");
    let named = |doc: &Document| -> Vec<String> {
        let versions = doc.versions().lock();
        let all = versions.history.named_checkpoints(&Line::Main);
        all.into_iter().map(|c| c.name).collect()
    };
    let unsaved = |doc: &Document| doc.versions().lock().unsaved();
    let mut doc = Document::new(None);
    doc.save_on_worker(Arc::new(|| {}));
    create(&mut doc, "/A");
    doc.save_as(&path).unwrap();
    doc.create_version("During the save", "").unwrap();
    doc.save_versions(true).unwrap();
    assert!(doc.wait_save().expect("saved").result.is_ok());
    let done = doc.wait_save().expect("versions");
    assert!(done.copy && done.result.is_ok(), "{done:?}");
    assert!(!doc.is_saving() && !unsaved(&doc) && !doc.is_dirty());
    assert_eq!(named(&opened(&path)), ["During the save"]);

    doc.create_version("Alone", "").unwrap();
    doc.save_versions(true).unwrap();
    assert!(doc.is_saving() && unsaved(&doc));
    create(&mut doc, "/Meanwhile");
    assert!(doc.wait_save().expect("versions").result.is_ok());
    assert!(
        !unsaved(&doc) && doc.is_dirty(),
        "the edit is not saved by it"
    );
    let there = opened(&path);
    assert_eq!(named(&there).len(), 2);
    assert!(!has(&there, "/Meanwhile"));
    doc.save().unwrap();
    assert!(doc.wait_save().expect("saved").result.is_ok());

    // (Something else took the file's place.)
    fs::write(&path, b"not a project").unwrap();
    doc.create_version("Refused", "").unwrap();
    doc.save_versions(false).unwrap();
    assert!(
        doc.wait_save().expect("versions").result.is_ok(),
        "only logged"
    );
    assert!(unsaved(&doc));
    doc.save_versions(true).unwrap();
    assert!(doc.wait_save().expect("versions").result.is_err());
    assert!(unsaved(&doc));
    assert_eq!(fs::read(&path).unwrap(), b"not a project");
}

/// Another project opened while the old one is still being saved: the save
/// ends in the old one's file and says nothing about the new one.
#[test]
fn a_save_of_a_project_closed_meanwhile_is_not_the_new_ones() {
    let dir = tempfile::tempdir().unwrap();
    let (old, new) = (dir.path().join("Old.bae"), dir.path().join("New.bae"));
    let mut doc = Document::new(None);
    create(&mut doc, "/New");
    doc.save_as(&new).unwrap();
    let mut doc = Document::new(None);
    doc.save_on_worker(Arc::new(|| {}));
    create(&mut doc, "/Old");
    doc.save_as(&old).unwrap();
    doc.open(&new).unwrap();
    create(&mut doc, "/Edited");
    assert!(doc.wait_save().expect("done").result.is_ok());
    assert_eq!(doc.location(), Some(new.as_path()));
    assert!(doc.is_dirty());
    assert!(has(&opened(&old), "/Old") && !has(&opened(&old), "/New"));
}

/// Save pressed twice, and another project opened before the first is through:
/// the second does not write the new project into the old one's file.
#[test]
fn a_save_waiting_for_another_goes_with_its_project() {
    let dir = tempfile::tempdir().unwrap();
    let (old, new) = (dir.path().join("Old.bae"), dir.path().join("New.bae"));
    let mut doc = Document::new(None);
    create(&mut doc, "/New");
    doc.save_as(&new).unwrap();
    let mut doc = Document::new(None);
    doc.save_on_worker(Arc::new(|| {}));
    create(&mut doc, "/Old");
    doc.save_as(&old).unwrap();
    create(&mut doc, "/Later");
    doc.save_as(&old).unwrap();
    let copy = dir.path().join("Copy.bae");
    doc.save_a_copy(&copy).unwrap();
    doc.open(&new).unwrap();
    while let Some(done) = doc.wait_save() {
        assert!(done.result.is_ok(), "{done:?}");
    }
    assert_eq!(doc.location(), Some(new.as_path()));
    for path in [&old, &copy] {
        let there = opened(path);
        assert!(has(&there, "/Old") && has(&there, "/Later") && !has(&there, "/New"));
    }
    assert!(!has(&opened(&new), "/Old") && !doc.is_dirty());
    assert_eq!(names(dir.path()), ["Copy.bae", "New.bae", "Old.bae"]);
}

/// Closed after somebody else edited it too and left: nothing is asked,
/// everyone's edits, the versions and the branches are in the file.
#[test]
fn a_project_edited_together_is_all_in_its_file_when_it_is_closed() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("Film.bae");
    let mut doc = Document::new(None);
    create(&mut doc, "/A");
    doc.save_as(&path).unwrap();
    link(&mut doc, "alice");
    create(&mut doc, "/B");
    let mut bob = opened(&path);
    link(&mut bob, "bob");
    create(&mut bob, "/Bob");
    until("each other's edits", || {
        doc.pump_sync();
        bob.pump_sync();
        has(&doc, "/Bob") && has(&bob, "/B")
    });
    close(bob);
    doc.create_version("v1", "").unwrap();
    let line = doc.create_branch("Take 2", "", None).unwrap();
    create(&mut doc, "/OnBranch");
    until("everything sent", || {
        doc.pump_sync();
        online(&doc) && !doc.is_dirty()
    });
    assert!(!doc.is_private(), "Bob's edits wait to get into the file");
    assert!(names(dir.path()).contains(&".Film.bae-team".to_owned()));
    let answer = crate::files::discard(&mut doc, &mut crate::files::NoDialogs);
    assert_eq!(answer, crate::files::Discard::Go, "nothing to ask");
    close(doc);
    assert_eq!(names(dir.path()), ["Film.bae"]);
    let mut again = opened(&path);
    assert!(has(&again, "/A") && has(&again, "/B") && !has(&again, "/OnBranch"));
    assert!(has(&again, "/Bob"));
    let versions = again
        .versions()
        .lock()
        .history
        .named_checkpoints(&Line::Main);
    assert_eq!(versions.len(), 1);
    again.switch_line(&line).unwrap();
    assert!(has(&again, "/OnBranch"));

    // Saved as usual: they stay.
    create(&mut again, "/C");
    again.save().unwrap();
    let mut again = opened(&path);
    again.switch_line(&line).unwrap();
    assert!(has(&again, "/OnBranch") && has(&again, "/C"));
}

/// Opened and closed again right away, before the link is there: nothing is
/// left next to the file.
#[test]
fn a_project_closed_right_after_it_was_opened_leaves_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("Film.bae");
    let mut doc = Document::new(None);
    create(&mut doc, "/A");
    doc.save_as(&path).unwrap();
    for i in 0..20 {
        let mut doc = opened(&path);
        link(&mut doc, "alice");
        std::thread::sleep(Duration::from_micros(300 * i));
        close(doc);
        assert_eq!(names(dir.path()), ["Film.bae"], "{i}");
    }
}

/// The first save of a `.bae` folder makes it one file, with nobody else in
/// it; the link goes on, and edits made during the save arrive.
#[test]
fn an_old_folder_becomes_a_file_when_it_is_saved() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("Film.bae");
    old_folder(&path, "/A");
    let mut doc = opened(&path);
    doc.save_on_worker(Arc::new(|| {}));
    link(&mut doc, "alice");
    go_online(&mut doc);
    create(&mut doc, "/B");
    doc.save().unwrap();
    create(&mut doc, "/During");
    assert!(doc.wait_save().expect("done").result.is_ok());
    assert!(path.is_file());
    assert_eq!(doc.location(), Some(path.as_path()));
    let mut bob = opened(&path);
    link(&mut bob, "bob");
    until("both see each other's", || {
        doc.pump_sync();
        bob.pump_sync();
        has(&bob, "/B") && has(&bob, "/During")
    });
    close(bob);
    close(doc);
    assert_eq!(names(dir.path()), ["Film.bae"]);
    let saved = opened(&path);
    assert!(has(&saved, "/A") && has(&saved, "/B") && has(&saved, "/During"));
}

/// While somebody else has the folder open (they may run an earlier version,
/// which needs the folder), it is saved as the folder it is.
#[test]
fn an_old_folder_someone_else_has_open_stays_one() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("Film.bae");
    old_folder(&path, "/A");
    let (mut alice, mut bob) = (opened(&path), opened(&path));
    link(&mut alice, "alice");
    link(&mut bob, "bob");
    until("Alice sees Bob", || {
        alice.pump_sync();
        bob.pump_sync();
        let connection = alice.sharing().and_then(super::Sharing::connection);
        online(&bob) && connection.is_some_and(|c| !c.presence().is_empty())
    });
    create(&mut alice, "/B");
    alice.save().unwrap();
    assert!(path.is_dir());
    until("Bob has it", || {
        alice.pump_sync();
        bob.pump_sync();
        has(&bob, "/B") && !alice.is_dirty()
    });
    // Also when only the folder tells: Alice's link is not up yet.
    let mut carol = opened(&path);
    create(&mut carol, "/C");
    carol.save().unwrap();
    assert!(path.is_dir());
    close(bob);
    close(alice);
    let mut last = opened(&path);
    last.save().unwrap();
    assert!(path.is_file(), "nobody else has it open");
}

/// Edits the link never took (it is not up) are asked about like any unsaved
/// change, and Save puts them into the file.
#[test]
fn edits_the_link_did_not_take_are_saved_into_the_file() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("Film.bae");
    let mut doc = Document::new(None);
    create(&mut doc, "/A");
    doc.save_as(&path).unwrap();
    link(&mut doc, "alice");
    create(&mut doc, "/B");
    doc.work_offline();
    create(&mut doc, "/C");
    assert!(doc.is_dirty());
    doc.save().unwrap();
    assert!(!doc.is_dirty());
    let saved = opened(&path);
    assert!(has(&saved, "/B") && has(&saved, "/C"));
}

/// Named versions that cannot be read from the file: the user is told, and
/// saving leaves them in it as they are.
#[test]
fn unreadable_versions_stay_in_the_file() {
    use std::io::Read as _;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("Film.bae");
    let mut doc = Document::new(None);
    create(&mut doc, "/A");
    doc.save_as(&path).unwrap();
    let name = bae_sync::history::HISTORY_FILE;
    let file = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(&path)
        .unwrap();
    let mut zip = zip::ZipWriter::new_append(file).unwrap();
    zip.hide_file(name).unwrap();
    let plain = zip::write::SimpleFileOptions::default();
    zip.start_file(name, plain).unwrap();
    std::io::Write::write_all(&mut zip, b"not a loro document").unwrap();
    zip.finish().unwrap();

    let mut doc = opened(&path);
    let Some(super::StorageNotice::Unreadable(text)) = doc.take_storage_notice() else {
        panic!("the user is told");
    };
    assert!(text.contains("Film.bae"), "{text}");
    create(&mut doc, "/B");
    doc.create_version("new", "").unwrap();
    doc.save().unwrap();
    assert!(matches!(
        doc.take_storage_notice(),
        Some(super::StorageNotice::NotSaved(_))
    ));
    assert!(has(&opened(&path), "/B"));
    let mut zip = zip::ZipArchive::new(fs::File::open(&path).unwrap()).unwrap();
    let mut bytes = Vec::new();
    zip.by_name(name).unwrap().read_to_end(&mut bytes).unwrap();
    assert_eq!(bytes, b"not a loro document");
}

// ---- alone with a project: as in After Effects ----

/// Answers the unsaved-changes question, and says how often it was asked.
struct Answer(crate::files::UnsavedChoice, u32);

impl crate::files::FileDialogs for Answer {
    fn pick_project(&mut self) -> Option<PathBuf> {
        None
    }
    fn pick_save_path(&mut self, _: &str, _: Option<&Path>) -> Option<PathBuf> {
        None
    }
    fn ask_unsaved(&mut self, _: &str) -> crate::files::UnsavedChoice {
        self.1 += 1;
        self.0
    }
    fn confirm_replace(&mut self, _: &str) -> bool {
        false
    }
    fn confirm_revert(&mut self) -> bool {
        true
    }
    fn error(&mut self, message: &str) {
        panic!("{message}");
    }
}

/// A saved project (`/A`), linked, with an edit (`/B`) that is in the hidden
/// folder and not in the file.
fn unsaved(path: &Path) -> Document {
    let mut doc = Document::new(None);
    create(&mut doc, "/A");
    doc.save_as(path).unwrap();
    link(&mut doc, "alice");
    go_online(&mut doc);
    assert!(doc.is_private() && !doc.is_dirty(), "as it was saved");
    create(&mut doc, "/B");
    let log = bae_model::project::team_folder(path).join("updates/root/alice.log");
    until("sent", || {
        doc.pump_sync();
        fs::metadata(&log).is_ok_and(|m| m.len() > 0) && !doc.edits_to_pump()
    });
    doc
}

/// Closing asks about unsaved changes; Don't Save drops them, Save keeps
/// them, Cancel keeps the project open.
#[test]
fn closing_a_project_of_ones_own_asks_and_dont_save_drops_the_changes() {
    use crate::files::{Discard, UnsavedChoice, discard};
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("Film.bae");
    let mut doc = unsaved(&path);
    assert!(doc.is_dirty(), "in the hidden folder is not saved");
    let mut cancel = Answer(UnsavedChoice::Cancel, 0);
    assert_eq!(discard(&mut doc, &mut cancel), Discard::Stay);
    let mut no = Answer(UnsavedChoice::DontSave, 0);
    assert_eq!(discard(&mut doc, &mut no), Discard::Go);
    assert_eq!((cancel.1, no.1), (1, 1));
    close(doc);
    assert_eq!(names(dir.path()), ["Film.bae"]);
    assert!(has(&opened(&path), "/A") && !has(&opened(&path), "/B"));

    fs::remove_file(&path).unwrap();
    let mut doc = unsaved(&path);
    let mut yes = Answer(UnsavedChoice::Save, 0);
    assert_eq!(discard(&mut doc, &mut yes), Discard::Go);
    // Saved: closing does not write the file again.
    let written = fs::metadata(&path).unwrap().modified().unwrap();
    close(doc);
    assert_eq!(names(dir.path()), ["Film.bae"]);
    assert_eq!(fs::metadata(&path).unwrap().modified().unwrap(), written);
    assert!(has(&opened(&path), "/B"));

    // Opened and only looked at: nothing to ask, nothing written.
    let mut doc = opened(&path);
    link(&mut doc, "alice");
    go_online(&mut doc);
    until("settled", || {
        doc.pump_sync();
        true
    });
    assert!(
        !doc.is_dirty(),
        "names and the like are not the user's changes"
    );
    close(doc);
    assert_eq!(fs::metadata(&path).unwrap().modified().unwrap(), written);
    assert_eq!(names(dir.path()), ["Film.bae"]);
}

/// Save As leaves the file it came from as it was saved last, and Revert
/// goes back to that.
#[test]
fn save_as_and_revert_leave_the_file_as_it_was_saved() {
    let dir = tempfile::tempdir().unwrap();
    let (a, b) = (dir.path().join("A.bae"), dir.path().join("B.bae"));
    let mut doc = unsaved(&a);
    doc.save_as(&b).unwrap();
    assert!(doc.take_sharing_notices().is_empty(), "nobody stays in A");
    link(&mut doc, "alice");
    until("A put away", || {
        doc.poll_closing_links();
        !doc.has_closing_links() && !doc.is_putting_away()
    });
    assert!(!has(&opened(&a), "/B") && has(&opened(&b), "/B"));

    go_online(&mut doc);
    create(&mut doc, "/C");
    doc.pump_sync();
    let mut dialogs = Answer(crate::files::UnsavedChoice::Cancel, 0);
    let reverted = crate::files::revert(&mut doc, &mut dialogs);
    assert_eq!(reverted, crate::files::FileOutcome::Replaced);
    // Edited together again as soon as the last time is put away.
    link(&mut doc, "alice");
    until("online", || {
        doc.poll_closing_links();
        doc.pump_sync();
        online(&doc)
    });
    for _ in 0..20 {
        doc.pump_sync();
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(has(&doc, "/B") && !has(&doc, "/C") && !doc.is_dirty());
    close(doc);
    assert_eq!(names(dir.path()), ["A.bae", "B.bae"]);
}

/// BAE ended without closing the project: what was not saved is back when it
/// is opened, unsaved as it was, and the user is told. The file has it only
/// once it is saved.
#[test]
fn unsaved_changes_are_back_after_a_crash() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("Film.bae");
    // (Also a system that shuts down without asking.)
    let doc = unsaved(&path);
    drop(doc);
    assert!(!has(&opened(&path), "/B"));
    let mut doc = opened(&path);
    link(&mut doc, "alice");
    let mut told = Vec::new();
    until("recovered", || {
        doc.pump_sync();
        told.extend(doc.take_sharing_notices());
        has(&doc, "/B") && !told.is_empty()
    });
    assert_eq!(told, [super::SharingNotice::Recovered]);
    assert!(doc.is_dirty());
    doc.save().unwrap();
    close(doc);
    assert!(has(&opened(&path), "/B"));
    assert_eq!(names(dir.path()), ["Film.bae"]);

    let mut doc = opened(&path);
    link(&mut doc, "alice");
    go_online(&mut doc);
    assert!(doc.take_sharing_notices().is_empty(), "nothing was left");
}

/// With somebody else there edits are shared as they are made: closing asks
/// nothing and takes nothing back.
#[test]
fn with_others_there_nothing_is_asked_and_nothing_taken_back() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("Film.bae");
    let mut alice = unsaved(&path);
    let mut bob = opened(&path);
    link(&mut bob, "bob");
    until("Bob is there", || {
        alice.pump_sync();
        bob.pump_sync();
        !alice.is_private() && has(&bob, "/B")
    });
    assert!(!alice.is_dirty());
    let mut dialogs = crate::files::NoDialogs;
    let answer = crate::files::discard(&mut alice, &mut dialogs);
    assert_eq!(answer, crate::files::Discard::Go);
    close(alice);
    until("Alice left", || {
        bob.pump_sync();
        !bob.is_dirty() || !bob.sharing().unwrap().others_here
    });
    assert!(has(&bob, "/B"));
    close(bob);
    assert!(has(&opened(&path), "/B"));
}

/// The file renamed in the Finder while it is open: the project goes on with
/// it, title and saves included.
#[test]
fn a_renamed_file_is_followed() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("Film.bae");
    let mut doc = unsaved(&path);
    let film = dir.path().join("Film 2.bae");
    fs::rename(&path, &film).unwrap();
    until("followed", || {
        doc.pump_sync();
        doc.location() == Some(film.as_path())
    });
    assert!(doc.title().contains("Film 2.bae *"), "{}", doc.title());
    let to = "Film 2.bae".to_owned();
    assert_eq!(
        doc.take_sharing_notices(),
        [super::SharingNotice::Renamed { to }]
    );
    create(&mut doc, "/C");
    doc.save().unwrap();
    close(doc);
    assert_eq!(names(dir.path()), ["Film 2.bae"]);
    assert!(has(&opened(&film), "/B") && has(&opened(&film), "/C"));
}

/// Renamed, and saved before the link noticed: into the renamed file.
#[test]
fn a_save_right_after_the_file_was_renamed_goes_into_it() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("Film.bae");
    let mut doc = unsaved(&path);
    let film = dir.path().join("Film 2.bae");
    fs::rename(&path, &film).unwrap();
    doc.save().unwrap();
    assert_eq!(doc.location(), Some(film.as_path()));
    let to = "Film 2.bae".to_owned();
    assert_eq!(
        doc.take_sharing_notices(),
        [super::SharingNotice::Renamed { to }]
    );
    create(&mut doc, "/C");
    // Once the link sees it too, it is not told again.
    for _ in 0..20 {
        doc.pump_sync();
        std::thread::sleep(Duration::from_millis(20));
    }
    doc.save().unwrap();
    assert_eq!(doc.take_sharing_notices(), []);
    close(doc);
    assert_eq!(names(dir.path()), ["Film 2.bae"]);
    assert!(has(&opened(&film), "/B") && has(&opened(&film), "/C"));
}

/// The file moved to another folder: its changes are unsaved, and closing
/// asks about them.
#[test]
fn changes_to_a_file_that_was_moved_away_are_asked_about() {
    use crate::files::{Discard, UnsavedChoice, discard};
    let dir = tempfile::tempdir().unwrap();
    let elsewhere = tempfile::tempdir().unwrap();
    let path = dir.path().join("Film.bae");
    let mut doc = unsaved(&path);
    fs::rename(&path, elsewhere.path().join("Film.bae")).unwrap();
    until("the link is down", || {
        doc.pump_sync();
        !online(&doc)
    });
    create(&mut doc, "/C");
    assert!(doc.is_dirty());
    let mut yes = Answer(UnsavedChoice::Save, 0);
    assert_eq!(discard(&mut doc, &mut yes), Discard::Go);
    assert_eq!(yes.1, 1);
    assert!(has(&opened(&path), "/B") && has(&opened(&path), "/C"));
    let again = super::SharingNotice::MadeAgain;
    assert!(doc.take_sharing_notices().contains(&again));
}

/// The last edits could not be put into the file (here: its folder cannot be
/// written): the user is told, and the next launch does it.
#[cfg(unix)]
#[test]
fn edits_that_did_not_get_into_the_file_are_told_and_tried_again() {
    use std::os::unix::fs::PermissionsExt as _;
    let dir = tempfile::tempdir().unwrap();
    let state = tempfile::tempdir().unwrap();
    let note = state.path().join(super::put_away::FILE_NAME);
    let pending = || super::put_away::Pending::in_file(note.clone());
    let path = dir.path().join("Film.bae");
    let mut alice = unsaved(&path);
    alice.put_away_with(pending(), Arc::new(|| {}));
    let mut bob = opened(&path);
    link(&mut bob, "bob");
    create(&mut bob, "/Bob");
    until("Bob's edit", || {
        alice.pump_sync();
        bob.pump_sync();
        has(&alice, "/Bob")
    });
    close(bob);
    let set = |mode| fs::set_permissions(dir.path(), fs::Permissions::from_mode(mode)).unwrap();
    set(0o555);
    if fs::write(dir.path().join("probe"), b"").is_ok() {
        // Root writes there all the same.
        set(0o755);
        return;
    }
    alice.new_project();
    let mut told = Vec::new();
    until("told", || {
        alice.poll_closing_links();
        told.extend(alice.take_sharing_notices());
        !told.is_empty()
    });
    set(0o755);
    let place = "Film.bae".to_owned();
    let why = super::NotPutAway::Failed;
    assert_eq!(told, [super::SharingNotice::NotPutAway { place, why }]);
    assert!(note.is_file());
    drop(alice);
    assert!(!has(&opened(&path), "/Bob"));

    let mut next = Document::new(None);
    next.put_away_with(pending(), Arc::new(|| {}));
    until("put away", || {
        next.poll_closing_links();
        !next.is_putting_away()
    });
    assert!(has(&opened(&path), "/B") && has(&opened(&path), "/Bob"));
    assert_eq!(names(dir.path()), ["Film.bae"]);
    assert!(!note.exists());
}

/// An agent has the project open with `bae mcp`, which saves after every
/// edit and is no part of the link: what the user saves in the app meanwhile
/// stays, however often each of them saves, and the app gets the agent's.
#[test]
fn an_agent_and_the_app_save_into_the_same_file() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("Film.bae");
    let mut doc = Document::new(None);
    create(&mut doc, "/A");
    doc.save_as(&path).unwrap();
    link(&mut doc, "alice");
    go_online(&mut doc);
    let mut agent = bae_model::Project::open(&path).unwrap();
    let agent_edit = |agent: &mut bae_model::Project, comp: &str| {
        bae_model::CommandRegistry::with_builtins()
            .execute(
                &mut agent.stage,
                &bae_model::AuthorId::system(),
                "prim.create",
                serde_json::json!({ "path": comp, "prim_type": "Comp" }),
            )
            .unwrap();
        agent.save().unwrap();
    };
    for i in 0..3 {
        create(&mut doc, &format!("/User{i}"));
        doc.save().unwrap();
        doc.save().unwrap();
        agent_edit(&mut agent, &format!("/Agent{i}"));
        agent_edit(&mut agent, &format!("/Agent{i}b"));
    }
    until("the agent's edits", || {
        doc.pump_sync();
        has(&doc, "/Agent2b")
    });
    doc.save().unwrap();
    close(doc);
    // The hidden folder is gone; the agent goes on.
    agent_edit(&mut agent, "/Later");
    agent_edit(&mut agent, "/Later2");
    let saved = opened(&path);
    for i in 0..3 {
        for comp in [
            format!("/User{i}"),
            format!("/Agent{i}"),
            format!("/Agent{i}b"),
        ] {
            assert!(has(&saved, &comp), "{comp}");
        }
    }
    assert!(has(&saved, "/Later") && has(&saved, "/Later2"));
}

// ---- projects that carry their footage (`.baez`) ----

/// Imports `file` as a footage item.
fn footage(doc: &mut Document, path: &str, file: &Path) {
    let run = |doc: &mut Document, id: &str, params: serde_json::Value| {
        let outcome = doc.run(&Invocation::with_params(id, params));
        assert!(matches!(outcome, Outcome::Changed), "{id} {path}");
    };
    run(
        doc,
        "prim.create",
        serde_json::json!({ "path": path, "prim_type": "Asset" }),
    );
    let file = bae_model::AssetFile::from_path(file, None, false).unwrap();
    run(
        doc,
        "asset.set_file",
        serde_json::json!({ "path": path, "file": file }),
    );
}

/// What is embedded in the package at `path`.
fn embedded(path: &Path) -> Vec<String> {
    bae_package::PackageReader::open(path)
        .unwrap()
        .entries()
        .map(|e| e.name.clone())
        .collect()
}

/// Saved as `.baez` the project takes its footage along and says what is
/// missing, once; footage added later goes in with a save before the project
/// is closed, also when nobody presses Save.
#[test]
fn a_baez_takes_its_footage_along() {
    let dir = tempfile::tempdir().unwrap();
    let file = |name: &str, bytes: &[u8]| {
        let path = dir.path().join(name);
        fs::write(&path, bytes).unwrap();
        path
    };
    let (plate, gone) = (file("plate.mov", b"plate"), file("gone.mov", b"gone"));
    let mut doc = Document::new(None);
    footage(&mut doc, "/plate", &plate);
    footage(&mut doc, "/gone", &gone);
    fs::remove_file(&gone).unwrap();
    let path = dir.path().join("Film.baez");
    doc.save_as(&path).unwrap();
    assert_eq!(embedded(&path), ["assets/plate.mov"]);
    let left_out = doc.take_left_out().expect("one is missing");
    assert_eq!(left_out.missing.len(), 1);
    assert_eq!(left_out.missing[0].0, "gone.mov");
    let text = crate::files::left_out_text(&path, &left_out);
    assert!(
        text.contains("Film.baez") && text.contains("gone.mov"),
        "{text}"
    );
    assert!(!doc.has_new_footage() && !doc.is_dirty());

    // Edited together: edits reach the file without a save, footage does not.
    link(&mut doc, "a");
    go_online(&mut doc);
    let mut other = opened(&path);
    link(&mut other, "b");
    until("together", || {
        doc.pump_sync();
        other.pump_sync();
        !doc.is_private()
    });
    let title = file("title.png", b"title");
    footage(&mut doc, "/title", &title);
    assert!(doc.has_new_footage());
    // By itself, so that the others see it.
    doc.save_new_footage();
    assert_eq!(embedded(&path), ["assets/plate.mov", "assets/title.png"]);
    let last = file("last.png", b"last");
    footage(&mut doc, "/last", &last);
    let mut dialogs = crate::files::NoDialogs;
    let answer = crate::files::discard(&mut doc, &mut dialogs);
    assert_eq!(answer, crate::files::Discard::Go);
    assert_eq!(
        embedded(&path),
        ["assets/last.png", "assets/plate.mov", "assets/title.png"]
    );
    assert_eq!(doc.take_left_out(), None, "said before");
    assert!(!doc.has_new_footage());
    until("theirs too", || {
        doc.pump_sync();
        other.pump_sync();
        let title = other.main_stage().prim(&"/last".parse().unwrap());
        title
            .and_then(|t| bae_model::AssetFile::from_prim(&t))
            .is_some_and(|f| f.is_embedded())
    });
    assert!(!other.has_new_footage(), "it is in the file");
    close(other);
    close(doc);

    // On a computer without the originals.
    for original in [&plate, &title, &last] {
        fs::remove_file(original).unwrap();
    }
    let there = opened(&path);
    let missing = bae_package::open_project(&path).unwrap().missing();
    assert_eq!(missing, ["/gone".parse().unwrap()]);
    assert!(!there.has_new_footage());
}

/// A save copying footage can be stopped: the file stays as it was.
#[test]
fn a_save_that_copies_footage_can_be_canceled() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("Film.baez");
    let mut doc = Document::new(None);
    create(&mut doc, "/A");
    doc.save_as(&path).unwrap();
    // Sparse: as large as a movie, and not written to the disk.
    let movie = dir.path().join("long.mov");
    fs::File::create(&movie).unwrap().set_len(2 << 30).unwrap();
    footage(&mut doc, "/long", &movie);
    doc.save_on_worker(Arc::new(|| {}));
    doc.save().unwrap();
    until("copying", || {
        // (Once the project says where the footage will be.)
        assert!(doc.poll_save().is_none());
        doc.save_progress().is_some_and(|(copied, _)| copied > 0)
    });
    assert_eq!(doc.save_progress().map(|(_, total)| total), Some(2 << 30));
    doc.cancel_save();
    let done = doc.wait_save().expect("ended");
    let error = done.result.unwrap_err();
    assert!(error.is::<super::SaveCanceled>(), "{error:#}");
    assert!(doc.is_dirty());
    // It is not in the file, and the project does not say so.
    let prim = doc.main_stage().prim(&"/long".parse().unwrap()).unwrap();
    let file = bae_model::AssetFile::from_prim(&prim).unwrap();
    assert!(!file.is_embedded() && std::path::Path::new(&file.original).is_file());
    assert_eq!(embedded(&path), [""; 0]);
    assert_eq!(names(dir.path()), ["Film.baez", "long.mov"]);
}

/// Save a Copy as `.baez`, and a first save with the app's save thread: the
/// footage is in the file, edits go on meanwhile, and the open project of a
/// copy stays as it is.
#[test]
fn copies_and_saves_in_the_background_take_footage_along() {
    let dir = tempfile::tempdir().unwrap();
    let plate = dir.path().join("plate.mov");
    fs::write(&plate, b"plate").unwrap();
    let mut doc = Document::new(None);
    doc.save_on_worker(Arc::new(|| {}));
    footage(&mut doc, "/plate", &plate);
    let bae = dir.path().join("Film.bae");
    doc.save_as(&bae).unwrap();
    assert!(doc.wait_save().expect("saved").result.is_ok());

    let copy = dir.path().join("Copy.baez");
    doc.save_a_copy(&copy).unwrap();
    let done = doc.wait_save().expect("copied");
    assert!(done.copy && done.result.is_ok(), "{done:?}");
    assert_eq!(embedded(&copy), ["assets/plate.mov"]);
    let file = |doc: &Document| {
        let prim = doc.main_stage().prim(&"/plate".parse().unwrap()).unwrap();
        bae_model::AssetFile::from_prim(&prim).unwrap()
    };
    assert!(!file(&doc).is_embedded() && !doc.is_dirty());
    assert!(file(&opened(&copy)).is_embedded());

    // The project itself, edited while its footage is looked for.
    let path = dir.path().join("Film.baez");
    doc.save_as(&path).unwrap();
    create(&mut doc, "/Meanwhile");
    assert!(doc.wait_save().expect("saved").result.is_ok());
    assert_eq!(doc.location(), Some(path.as_path()));
    assert!(file(&doc).is_embedded() && !doc.has_new_footage());
    assert_eq!(embedded(&path), ["assets/plate.mov"]);
    doc.save().unwrap();
    assert!(doc.wait_save().expect("saved").result.is_ok());
    assert!(!doc.is_dirty() && has(&opened(&path), "/Meanwhile"));

    // Another project is opened before the save is through.
    let last = dir.path().join("Last.baez");
    let mut doc = opened(&bae);
    doc.save_on_worker(Arc::new(|| {}));
    doc.save_as(&last).unwrap();
    doc.open(&path).unwrap();
    assert!(doc.wait_save().expect("saved").result.is_ok());
    assert_eq!(embedded(&last), ["assets/plate.mov"]);
    assert_eq!(doc.location(), Some(path.as_path()));
}
