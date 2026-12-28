use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use bae_prefs::{Preferences, keys};
use bae_ui::Invocation;

use super::*;
use crate::document::{Document, fault};

fn edit(doc: &mut Document, path: &str) {
    let inv = Invocation::with_params(
        "prim.create",
        serde_json::json!({ "path": path, "prim_type": "Comp" }),
    );
    assert!(matches!(doc.run(&inv), crate::document::Outcome::Changed));
}

/// A saved `.bae` project at `dir/<name>` with unsaved changes.
fn dirty_project(dir: &Path, name: &str) -> (Document, PathBuf) {
    let project = dir.join(name);
    let mut doc = Document::new(None);
    doc.save_as(&project).unwrap();
    edit(&mut doc, "/Comp1");
    assert!(doc.is_dirty());
    (doc, project)
}

fn names(paths: &[PathBuf]) -> Vec<String> {
    paths
        .iter()
        .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
        .collect()
}

/// Copies are told apart by the time `project.json` was written.
fn later() {
    std::thread::sleep(Duration::from_millis(20));
}

#[test]
fn cycles_through_versions_next_to_the_project() {
    let dir = tempfile::tempdir().unwrap();
    let mut prefs = Preferences::default();
    prefs.set(keys::AUTO_SAVE_MAX_VERSIONS, 2);
    let (mut doc, project) = dirty_project(dir.path(), "Spot.bae");
    let slots = Slots::of(doc.location(), &doc.display_name(), &prefs, None).unwrap();
    let first = slots.save(&doc).unwrap();
    assert_eq!(first, dir.path().join(FOLDER).join("Spot auto-save 1.bae"));
    later();
    edit(&mut doc, "/Comp2");
    let second = slots.save(&doc).unwrap();
    assert!(second.ends_with("Spot auto-save 2.bae"));
    assert_eq!(
        names(&slots.copies()),
        ["Spot auto-save 1.bae", "Spot auto-save 2.bae"]
    );
    // Both kept versions there: the next copy goes to a free name and the
    // oldest goes once it is written.
    later();
    edit(&mut doc, "/Comp3");
    let third = slots.save(&doc).unwrap();
    assert!(third.ends_with("Spot auto-save 3.bae"));
    assert_eq!(
        names(&slots.copies()),
        ["Spot auto-save 2.bae", "Spot auto-save 3.bae"]
    );
    later();
    edit(&mut doc, "/Comp4");
    assert!(slots.save(&doc).unwrap().ends_with("Spot auto-save 1.bae"));
    assert_eq!(
        names(&slots.copies()),
        ["Spot auto-save 3.bae", "Spot auto-save 1.bae"]
    );
    // The project itself is untouched.
    assert_eq!(doc.location(), Some(project.as_path()));
    assert!(doc.is_dirty());
    // Untitled: the application's folder, or a custom one.
    assert!(Slots::of(None, "Untitled", &prefs, None).is_none());
    let app = dir.path().join("app");
    let untitled = Slots::of(None, "Untitled", &prefs, Some(&app)).unwrap();
    assert_eq!(
        untitled.next().unwrap(),
        app.join("Untitled auto-save 1.bae")
    );
    prefs.set(keys::AUTO_SAVE_LOCATION, keys::CUSTOM_LOCATION);
    prefs.set(
        keys::AUTO_SAVE_FOLDER,
        dir.path().to_string_lossy().as_ref(),
    );
    let custom = Slots::of(None, "Untitled", &prefs, Some(&app)).unwrap();
    assert_eq!(
        custom.next().unwrap(),
        dir.path().join("Untitled auto-save 1.bae")
    );
}

#[test]
fn tick_waits_for_the_interval_and_for_changes() {
    let prefs = Preferences::default();
    let doc = crate::document::Document::new(None);
    let mut auto = AutoSave::default();
    let start = auto.since;
    assert!(
        auto.tick(start, &prefs, &doc, None).is_none(),
        "not due yet"
    );
    let due = auto.deadline(&prefs).unwrap();
    assert_eq!(due - start, Duration::from_secs(5 * 60));
    // Due, but nothing changed: no copy, timer restarts.
    assert!(auto.tick(due, &prefs, &doc, None).is_none());
    assert!(auto.deadline(&prefs).unwrap() > due);
    let mut off = prefs.clone();
    off.set(keys::AUTO_SAVE, false);
    assert_eq!(auto.deadline(&off), None);
}

/// A project left as it is gets one copy, not one per interval rotating the
/// older ones out.
#[test]
fn the_same_state_is_copied_once() {
    let dir = tempfile::tempdir().unwrap();
    let prefs = Preferences::default();
    let (mut doc, _) = dirty_project(dir.path(), "Spot.bae");
    let mut auto = AutoSave::default();
    let due = |auto: &AutoSave| auto.deadline(&prefs).unwrap();
    let copied = auto.tick(due(&auto), &prefs, &doc, None).unwrap().unwrap();
    assert!(copied.ends_with("Spot auto-save 1.bae"));
    later();
    assert!(auto.tick(due(&auto), &prefs, &doc, None).is_none());
    assert!(auto.tick(due(&auto), &prefs, &doc, None).is_none());
    // A named version is a change too.
    doc.create_version("v1", "").unwrap();
    let next = auto.tick(due(&auto), &prefs, &doc, None).unwrap().unwrap();
    assert!(next.ends_with("Spot auto-save 2.bae"));
    later();
    edit(&mut doc, "/Comp2");
    let next = auto.tick(due(&auto), &prefs, &doc, None).unwrap().unwrap();
    assert!(next.ends_with("Spot auto-save 3.bae"));
}

/// A lower maximum: the next copy leaves only that many, the copies under
/// names a higher maximum used included; what is not a copy stays.
#[test]
fn a_lower_maximum_removes_every_older_copy() {
    let dir = tempfile::tempdir().unwrap();
    let mut prefs = Preferences::default();
    prefs.set(keys::AUTO_SAVE_MAX_VERSIONS, 4);
    let (mut doc, _) = dirty_project(dir.path(), "Spot.bae");
    let slots = Slots::of(doc.location(), "", &prefs, None).unwrap();
    for round in 0..5 {
        later();
        edit(&mut doc, &format!("/Round{round}"));
        slots.save(&doc).unwrap();
    }
    assert_eq!(slots.copies().len(), 4);
    let folder = dir.path().join(FOLDER);
    let not_a_copy = folder.join("Spot auto-save 9.bae");
    fs::create_dir_all(&not_a_copy).unwrap();
    let other_project = folder.join("Spot.baez auto-save 1.bae");
    fs::create_dir_all(&other_project).unwrap();
    fs::write(other_project.join("project.json"), b"{}").unwrap();
    prefs.set(keys::AUTO_SAVE_MAX_VERSIONS, 1);
    let slots = Slots::of(doc.location(), "", &prefs, None).unwrap();
    later();
    edit(&mut doc, "/Last");
    let newest = slots.save(&doc).unwrap();
    assert_eq!(slots.copies(), std::slice::from_ref(&newest));
    // What is in the folder, looked at directly.
    let mut left: Vec<String> = fs::read_dir(&folder)
        .unwrap()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    left.sort();
    let newest = newest.file_name().unwrap().to_string_lossy().into_owned();
    let mut expected = vec![
        newest,
        "Spot auto-save 9.bae".to_owned(),
        "Spot.baez auto-save 1.bae".to_owned(),
    ];
    expected.sort();
    assert_eq!(left, expected);
    assert!(not_a_copy.is_dir() && other_project.is_dir());
}

/// Every name taken by something that is not a copy: a translated error.
#[test]
fn names_taken_by_other_things_are_an_error() {
    let dir = tempfile::tempdir().unwrap();
    let mut prefs = Preferences::default();
    prefs.set(keys::AUTO_SAVE_MAX_VERSIONS, 1);
    let (doc, _) = dirty_project(dir.path(), "Spot.bae");
    let slots = Slots::of(doc.location(), "", &prefs, None).unwrap();
    for k in 1..=2 {
        fs::create_dir_all(
            dir.path()
                .join(FOLDER)
                .join(format!("Spot auto-save {k}.bae")),
        )
        .unwrap();
    }
    let error = slots.save(&doc).unwrap_err().to_string();
    assert!(
        error.starts_with("Auto-save destination already in use: "),
        "{error}"
    );
    assert!(error.contains("Spot auto-save 1.bae"), "{error}");
}

/// A copy that cannot be written is an error the shell shows, tried again
/// after a minute instead of the whole interval; once it works, normal.
#[test]
fn a_failed_copy_is_retried_soon() {
    let dir = tempfile::tempdir().unwrap();
    let mut prefs = Preferences::default();
    prefs.set(keys::AUTO_SAVE_INTERVAL, 20);
    let (doc, _) = dirty_project(dir.path(), "Spot.bae");
    // The custom folder is a file: nothing can be written there.
    let blocked = dir.path().join("blocked");
    fs::write(&blocked, b"").unwrap();
    prefs.set(keys::AUTO_SAVE_LOCATION, keys::CUSTOM_LOCATION);
    prefs.set(keys::AUTO_SAVE_FOLDER, blocked.to_string_lossy().as_ref());
    let mut auto = AutoSave::default();
    let due = auto.deadline(&prefs).unwrap();
    let failed = auto.tick(due, &prefs, &doc, None).unwrap();
    assert!(failed.is_err());
    assert_eq!(auto.failures(), 1);
    // The user sees it: an alert first, naming the folder.
    let Some(Told::Alert(text)) = tell(&failed, false, 1) else {
        panic!("an alert");
    };
    assert!(
        text.contains("blocked") && text.contains("tries again"),
        "{text}"
    );
    assert_eq!(auto.deadline(&prefs).unwrap() - due, RETRY);
    let again = auto.tick(due + RETRY, &prefs, &doc, None).unwrap();
    assert!(again.is_err());
    assert_eq!(auto.failures(), 2);
    assert!(matches!(tell(&again, true, 2), Some(Told::Status(_))));
    // The folder can be written again.
    fs::remove_file(&blocked).unwrap();
    let at = auto.deadline(&prefs).unwrap();
    let worked = auto.tick(at, &prefs, &doc, None).unwrap();
    assert!(worked.is_ok());
    assert_eq!(auto.failures(), 0);
    assert_eq!(
        tell(&worked, true, 0),
        Some(Told::Status("Auto-save works again.".into()))
    );
    assert_eq!(tell(&worked, false, 0), None);
    assert_eq!(
        auto.deadline(&prefs).unwrap() - at,
        Duration::from_secs(20 * 60)
    );
}

/// Two projects named alike, one custom folder: each keeps its own copies.
#[test]
fn projects_with_the_same_name_keep_their_own_copies() {
    let dir = tempfile::tempdir().unwrap();
    let mut prefs = Preferences::default();
    prefs.set(keys::AUTO_SAVE_MAX_VERSIONS, 1);
    let custom = dir.path().join("Backups");
    prefs.set(keys::AUTO_SAVE_LOCATION, keys::CUSTOM_LOCATION);
    prefs.set(keys::AUTO_SAVE_FOLDER, custom.to_string_lossy().as_ref());
    fs::create_dir_all(dir.path().join("a")).unwrap();
    fs::create_dir_all(dir.path().join("b")).unwrap();
    let (a, _) = dirty_project(&dir.path().join("a"), "Spot.bae");
    let (b, _) = dirty_project(&dir.path().join("b"), "Spot.bae");
    let slots = |doc: &Document| Slots::of(doc.location(), "", &prefs, None).unwrap();
    let from_a = slots(&a).save(&a).unwrap();
    later();
    let from_b = slots(&b).save(&b).unwrap();
    assert_ne!(from_a, from_b);
    assert!(
        from_a.exists() && from_b.exists(),
        "neither replaced the other"
    );
    for path in [&from_a, &from_b] {
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        assert!(
            name.starts_with("Spot ") && name.ends_with(" auto-save 1.bae"),
            "{name}"
        );
    }
    // Next to the project, the file name tells a package from a folder.
    let next_to = Preferences::default();
    let named = |file: &str| copy_name(Some(&dir.path().join(file)), "", &next_to).clone();
    assert_eq!(named("Spot.bae"), "Spot");
    assert_eq!(named("Spot.baez"), "Spot.baez");
    assert_eq!(named("Spot.aep"), "Spot.aep");
}

/// At every step of a copy and of removing the oldest, every copy under a
/// copy's name is complete and at least `max` of them are there: a process
/// ended at any of those moments leaves them so.
#[test]
fn at_every_step_of_a_rotation_the_copies_are_complete() {
    let dir = tempfile::tempdir().unwrap();
    let mut prefs = Preferences::default();
    prefs.set(keys::AUTO_SAVE_MAX_VERSIONS, 2);
    let (mut doc, _) = dirty_project(dir.path(), "Spot.bae");
    let slots = Slots::of(doc.location(), "", &prefs, None).unwrap();
    for comp in ["/Comp2", "/Comp3"] {
        later();
        edit(&mut doc, comp);
        slots.save(&doc).unwrap();
    }
    for round in 0..3 {
        later();
        edit(&mut doc, &format!("/Round{round}"));
        let folder = slots.dir.clone();
        let check_slots = Slots::of(doc.location(), "", &prefs, None).unwrap();
        fault::check_each_step(move |step| {
            let named: Vec<PathBuf> = (1..=3)
                .map(|k| check_slots.path(k))
                .filter(|p| p.exists())
                .collect();
            for copy in &named {
                if let Err(error) = bae_model::Project::open(copy) {
                    panic!("step {step}: {} is not complete: {error}", copy.display());
                }
            }
            assert!(
                named.len() >= 2,
                "step {step}: {named:?} in {}",
                folder.display()
            );
        });
        slots.save(&doc).unwrap();
        assert!(fault::stop_checking() >= 3, "the steps were looked at");
        assert_eq!(slots.copies().len(), 2);
    }
    // The newest copy holds the last edit.
    let newest = slots.copies().pop().unwrap();
    let mut copy = Document::new(None);
    copy.open(&newest).unwrap();
    assert!(copy.stage().prim(&"/Round2".parse().unwrap()).is_some());
}

/// The interval restarts after a manual save (After Effects 26).
#[test]
fn reset_restarts_the_interval() {
    let prefs = Preferences::default();
    let mut auto = AutoSave::default();
    let before = auto.deadline(&prefs).unwrap();
    std::thread::sleep(Duration::from_millis(5));
    auto.reset();
    assert!(auto.deadline(&prefs).unwrap() > before);
}

/// Nothing can be written where the copies of the projects in `share` go, as
/// when a share is away: a file is in the folder's place until this is dropped.
struct Away(PathBuf);

impl Away {
    fn new(share: &Path) -> Self {
        let folder = share.join(FOLDER);
        if folder.exists() {
            fs::rename(&folder, share.join("aside")).unwrap();
        }
        fs::write(&folder, b"").unwrap();
        Away(share.to_owned())
    }
}

impl Drop for Away {
    fn drop(&mut self) {
        let folder = self.0.join(FOLDER);
        fs::remove_file(&folder).unwrap();
        if self.0.join("aside").exists() {
            fs::rename(self.0.join("aside"), folder).unwrap();
        }
    }
}

fn holds(copy: &Path, prim: &str) -> bool {
    let project = bae_model::Project::open(copy).unwrap();
    let prim = bae_model::PrimPath::new(prim).unwrap();
    project.stage.has_prim(&prim)
}

/// While the project's folder is away the copies are on this computer. If the
/// session ends then, opening the project finds the newest; once the project
/// has the changes, it does not, and the copies stay.
#[test]
fn copies_go_to_this_computer_while_the_projects_folder_is_away() {
    let dir = tempfile::tempdir().unwrap();
    let (share, app) = (dir.path().join("share"), dir.path().join("app"));
    fs::create_dir(&share).unwrap();
    let prefs = Preferences::default();
    let (mut doc, project) = dirty_project(&share, "Spot.baez");
    let mut auto = AutoSave::new(Some(app.clone()));
    let next = |auto: &mut AutoSave, doc: &Document| {
        later();
        let due = auto.deadline(&prefs).unwrap();
        auto.tick(due, &prefs, doc, None).unwrap().unwrap()
    };
    // The folder is there: everything as ever, nothing on this computer.
    assert!(next(&mut auto, &doc).starts_with(share.join(FOLDER)));
    assert!(auto.why_away().is_none() && !app.exists());
    assert_eq!(auto.left_copy(&project, true), None);

    let away = Away::new(&share);
    edit(&mut doc, "/Offline1");
    let first = next(&mut auto, &doc);
    assert!(first.starts_with(&app) && auto.failures() == 0);
    let why = auto.why_away().unwrap();
    assert!(!why.is_empty() && !why.contains("os error"), "{why}");
    assert!(holds(&first, "/Offline1"));
    assert_eq!(auto.deadline(&prefs).unwrap() - auto.since, RETRY);
    edit(&mut doc, "/Offline2");
    let second = next(&mut auto, &doc);
    auto.settle(&doc);
    // As the next session sees it if this one ends here.
    let later_session = AutoSave::new(Some(app.clone()));
    assert_eq!(
        later_session.left_copy(&project, true),
        Some(Offer::Away(second.clone()))
    );
    assert!(holds(&second, "/Offline1") && holds(&second, "/Offline2"));
    assert_eq!(
        later_session.left_copy(&share.join("Other.baez"), true),
        None
    );

    // The share is back: the next copy goes there, and the project is offered
    // the one here until it has the changes.
    drop(away);
    edit(&mut doc, "/Back");
    assert!(next(&mut auto, &doc).starts_with(share.join(FOLDER)));
    assert!(auto.why_away().is_none());
    auto.settle(&doc);
    assert_eq!(
        auto.left_copy(&project, true),
        Some(Offer::Away(second.clone()))
    );
    doc.save().unwrap();
    auto.settle(&doc);
    assert_eq!(auto.left_copy(&project, true), None);
    assert!(first.exists() && second.exists());
    assert!(!holds(&second, "/Back"));
}

/// While an earlier copy still waits for a folder that does not answer, the
/// next goes to this computer at once.
#[test]
fn a_folder_that_does_not_answer_is_not_asked_again() {
    let dir = tempfile::tempdir().unwrap();
    let app = dir.path().join("app");
    let prefs = Preferences::default();
    let (doc, project) = dirty_project(dir.path(), "Spot.bae");
    let mut auto = AutoSave::new(Some(app.clone()));
    let waits = auto.writing.clone();
    let due = auto.deadline(&prefs).unwrap();
    let copy = auto.tick(due, &prefs, &doc, None).unwrap().unwrap();
    assert!(copy.starts_with(&app) && !dir.path().join(FOLDER).exists());
    assert_eq!(auto.left_copy(&project, true), Some(Offer::Away(copy)));
    drop(waits);
}

/// What sessions that ended while the folder was away left is not removed for
/// newer copies, until it was opened.
#[test]
fn a_copy_nobody_opened_is_not_removed() {
    let dir = tempfile::tempdir().unwrap();
    let (share, app) = (dir.path().join("share"), dir.path().join("app"));
    fs::create_dir(&share).unwrap();
    let mut prefs = Preferences::default();
    prefs.set(keys::AUTO_SAVE_MAX_VERSIONS, 1);
    let (mut doc, project) = dirty_project(&share, "Spot.bae");
    let _away = Away::new(&share);
    let mut left = Vec::new();
    for session in 0..4 {
        later();
        edit(&mut doc, &format!("/Session{session}"));
        let mut auto = AutoSave::new(Some(app.clone()));
        let due = auto.deadline(&prefs).unwrap();
        left.push(auto.tick(due, &prefs, &doc, None).unwrap().unwrap());
    }
    assert!(left.iter().all(|copy| copy.exists()));
    let mut auto = AutoSave::new(Some(app));
    for copy in left.iter().rev() {
        assert_eq!(
            auto.left_copy(&project, true),
            Some(Offer::Away(copy.clone()))
        );
        doc.open(copy).unwrap();
        auto.opened(copy, &doc);
        assert!(copy.exists());
    }
    assert_eq!(auto.left_copy(&project, true), None);
}

/// Changes given up when the project was closed are not offered again.
#[test]
fn changes_given_up_are_not_offered() {
    let dir = tempfile::tempdir().unwrap();
    let (share, app) = (dir.path().join("share"), dir.path().join("app"));
    fs::create_dir(&share).unwrap();
    let prefs = Preferences::default();
    let (mut doc, project) = dirty_project(&share, "Spot.bae");
    let _away = Away::new(&share);
    let mut auto = AutoSave::new(Some(app));
    let due = auto.deadline(&prefs).unwrap();
    let copy = auto.tick(due, &prefs, &doc, None).unwrap().unwrap();
    assert_eq!(auto.left_copy(&project, true), Some(Offer::Away(copy)));
    doc.give_up_changes(true);
    auto.settle(&doc);
    assert_eq!(auto.left_copy(&project, true), None);
}

/// `Film.aep` in `dir`: the sample `name`.
fn ae_film(dir: &Path, name: &str) -> PathBuf {
    let film = dir.join("Film.aep");
    let samples = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../crates/bae-interop-ae/tests/aep"
    );
    let packed = fs::File::open(format!("{samples}/{name}.aep.gz")).unwrap();
    let mut bytes = Vec::new();
    std::io::Read::read_to_end(&mut flate2::read::GzDecoder::new(packed), &mut bytes).unwrap();
    fs::write(&film, bytes).unwrap();
    film
}

/// A project of an older After Effects has no file of its own yet: its copies are by the
/// old one, called after it, as they were before; so is what a crash leaves.
#[test]
fn a_converted_project_is_copied_beside_the_file_it_is_from() {
    let dir = tempfile::tempdir().unwrap();
    let film = ae_film(dir.path(), "ae18");
    let mut doc = Document::new(None);
    doc.open(&film).unwrap();
    assert!(doc.converted().is_some() && doc.location().is_none());
    let away = tempfile::tempdir().unwrap();
    let mut auto = AutoSave::new(Some(away.path().to_owned()));
    let prefs = Preferences::default();
    let due = auto.deadline(&prefs).unwrap();
    let copy = auto.tick(due, &prefs, &doc, None).unwrap().unwrap();
    let folder = dir.path().join(FOLDER);
    assert_eq!(copy, folder.join("Film.aep auto-save 1.bae"));
    assert_eq!(fs::read_dir(away.path()).unwrap().count(), 0);
    let mut again = Document::new(None);
    again.open(&copy).unwrap();
    let comps = |doc: &Document| bae_motion::query::comps(doc.stage()).len();
    assert_eq!(comps(&again), comps(&doc));

    let mut emergency = crate::emergency::Emergency::install(away.path().to_owned());
    emergency.track(&doc, &prefs);
    let left = bae_platform::crash::run_emergency_saves();
    let left = left.iter().find(|o| o.name == "project").unwrap();
    let left = left.result.clone().unwrap();
    assert!(left.ends_with("Film.aep crash recovery.bae"), "{left}");
    assert!(Path::new(&left).starts_with(&folder), "{left}");
}

/// An application's folders, and sessions in it that end as if they were killed: what they
/// noted is all the next one has.
struct Desk {
    dir: tempfile::TempDir,
    prefs: Preferences,
}

impl Desk {
    fn new() -> Self {
        Desk {
            dir: tempfile::tempdir().unwrap(),
            prefs: Preferences::default(),
        }
    }

    fn app(&self) -> PathBuf {
        self.dir.path().join("app")
    }

    /// The next session.
    fn session(&self) -> AutoSave {
        self.session_after(None, None)
    }

    fn session_after(&self, crash: Option<PathBuf>, began: Option<SystemTime>) -> AutoSave {
        let note = self.dir.path().join(left::FILE_NAME);
        let mut auto = AutoSave::new(Some(self.app())).noted_in(note, crash, began);
        for _ in 0..500 {
            if auto.looked_at_left() || auto.newest_left().is_none() {
                break;
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        auto
    }

    /// The copy the next turn of the timer makes.
    fn copy(&self, auto: &mut AutoSave, doc: &Document) -> PathBuf {
        later();
        auto.settle(doc);
        let due = auto.deadline(&self.prefs).unwrap();
        let copy = auto.tick(due, &self.prefs, doc, None).unwrap().unwrap();
        auto.settle(doc);
        copy
    }
}

/// As with 0.2.6: a project that was never saved, BAE ended by force; the copy is opened and
/// saved with Save, which wrote into the copy; the next day three copies of the next new
/// project, and the user's file was gone.
#[test]
fn what_a_user_saved_from_a_copy_is_never_removed() {
    let desk = Desk::new();
    let mut auto = desk.session();
    let mut lost = Document::new(None);
    edit(&mut lost, "/Lost");
    let copy = desk.copy(&mut auto, &lost);
    drop((auto, lost));

    // The copy is no project to save into: Save has no place to go to, and asks for one.
    let mut auto = desk.session();
    assert_eq!(auto.newest_left(), Some(Offer::Copy(copy.clone())));
    let mut doc = Document::new(None);
    doc.open(&copy).unwrap();
    auto.opened(&copy, &doc);
    assert!(doc.location().is_none() && doc.is_dirty() && doc.save().is_err());
    assert_eq!(doc.display_name(), "Untitled Project (recovered)");
    edit(&mut doc, "/Work");
    let before = fs::read(&copy).unwrap();
    let film = desk.dir.path().join("Film.bae");
    doc.save_as(&film).unwrap();
    assert_eq!(doc.location(), Some(film.as_path()));
    assert!(doc.recovered().is_none() && !doc.is_dirty());
    assert!(holds(&film, "/Lost") && holds(&film, "/Work"));
    assert_eq!(fs::read(&copy).unwrap(), before);
    auto.settle(&doc);
    assert_eq!(desk.session().newest_left(), None);

    // One that an earlier version saved into is the user's, whatever it is called.
    let mut auto = desk.session();
    let mut next = Document::new(None);
    edit(&mut next, "/Next");
    let theirs = desk.copy(&mut auto, &next);
    let mut earlier = bae_model::Project::open(&theirs).unwrap();
    bae_model::CommandRegistry::with_builtins()
        .execute(
            &mut earlier.stage,
            &bae_model::AuthorId::system(),
            "prim.create",
            serde_json::json!({ "path": "/Work", "prim_type": "Comp" }),
        )
        .unwrap();
    earlier.save().unwrap();
    for k in 0..6 {
        edit(&mut next, &format!("/Next{k}"));
        desk.copy(&mut auto, &next);
    }
    assert!(holds(&theirs, "/Work"));
}

/// As with 0.2.6: a project that was never saved, BAE ended by force. The next start said
/// nothing, and three copies of the next new project took the place of all of its.
#[test]
fn a_lost_untitled_project_is_offered_and_its_copy_stays() {
    let desk = Desk::new();
    let mut auto = desk.session();
    let mut lost = Document::new(None);
    edit(&mut lost, "/Lost");
    desk.copy(&mut auto, &lost);
    edit(&mut lost, "/Lost2");
    let newest = desk.copy(&mut auto, &lost);
    drop((auto, lost));

    // Offered at every start until the user answers; meanwhile other projects come and go.
    for day in 0..2 {
        let mut auto = desk.session();
        assert_eq!(auto.newest_left(), Some(Offer::Copy(newest.clone())));
        let mut next = Document::new(None);
        for k in 0..5 {
            edit(&mut next, &format!("/Day{day}x{k}"));
            let copy = desk.copy(&mut auto, &next);
            assert!(!holds(&copy, "/Lost"));
        }
        assert!(holds(&newest, "/Lost2"));
        next.give_up_changes(true);
        auto.settle(&next);
    }
    // "Not Needed".
    let mut auto = desk.session();
    auto.forget(&newest);
    assert_eq!(auto.newest_left(), None);
    assert_eq!(desk.session().newest_left(), None);
    assert!(newest.exists());
}

/// A project opened from an `.aep` has no folder of its own for changes: the copy beside it is
/// offered, when it is opened as at the start, and stays however many come after it.
#[test]
fn the_copy_of_an_ae_project_is_offered_when_it_is_opened() {
    let desk = Desk::new();
    let film = ae_film(desk.dir.path(), "t1");
    let mut doc = Document::new(None);
    doc.open(&film).unwrap();
    assert_eq!(doc.location(), Some(film.as_path()));
    let mut auto = desk.session();
    edit(&mut doc, "/Lost");
    let copy = desk.copy(&mut auto, &doc);
    assert!(copy.ends_with("BAE Auto-Save/Film.aep auto-save 1.bae"));
    drop((auto, doc));

    let mut auto = desk.session();
    assert_eq!(auto.newest_left(), Some(Offer::Copy(copy.clone())));
    let mut doc = Document::new(None);
    doc.open(&film).unwrap();
    auto.opened(&film, &doc);
    assert_eq!(auto.left_copy(&film, true), Some(Offer::Copy(copy.clone())));
    for k in 0..5 {
        edit(&mut doc, &format!("/Again{k}"));
        desk.copy(&mut auto, &doc);
    }
    assert!(holds(&copy, "/Lost"));
    doc.give_up_changes(true);
    auto.settle(&doc);

    // The copy opened: Save starts beside the project, under a name of its own.
    doc.open(&copy).unwrap();
    let of = auto.opened(&copy, &doc);
    assert_eq!(of.as_ref(), Some(&film));
    doc.recovered_of(&film);
    assert_eq!(
        doc.save_name(),
        ("Film (recovered).bae".to_owned(), Some(desk.dir.path()))
    );
    // Ended by force again before the next copy: it is still the one.
    assert_eq!(desk.session().newest_left(), Some(Offer::Copy(copy)));
    // Closed without saving: given up.
    auto.settle(&doc);
    doc.give_up_changes(true);
    auto.settle(&doc);
    assert_eq!(desk.session().newest_left(), None);
}

/// A `.bae` has the changes in the folder beside it, up to the last second: the start offers
/// the project itself, and nothing once it is open.
#[test]
fn a_bae_project_is_offered_itself() {
    let desk = Desk::new();
    let (doc, project) = dirty_project(desk.dir.path(), "Spot.bae");
    let mut auto = desk.session();
    desk.copy(&mut auto, &doc);
    drop(auto);
    let mut auto = desk.session();
    assert_eq!(auto.newest_left(), Some(Offer::Project(project.clone())));
    assert_eq!(auto.left_copy(&project, true), None);
    // It could not be opened: the copy is what there is.
    assert!(matches!(
        auto.left_copy(&project, false),
        Some(Offer::Copy(_))
    ));
    auto.opened(&project, &doc);
    assert_eq!(desk.session().newest_left(), None);
}

/// Saved, given up, or another project opened: nothing is left to ask about.
#[test]
fn a_session_that_ends_normally_leaves_nothing() {
    let desk = Desk::new();
    let mut auto = desk.session();
    let mut doc = Document::new(None);
    edit(&mut doc, "/A");
    desk.copy(&mut auto, &doc);
    assert!(desk.session().newest_left().is_some());
    doc.save_as(&desk.dir.path().join("A.bae")).unwrap();
    auto.settle(&doc);
    assert_eq!(desk.session().newest_left(), None);

    edit(&mut doc, "/B");
    desk.copy(&mut auto, &doc);
    assert!(desk.session().newest_left().is_some());
    // File > New Project, Don't Save.
    doc.new_project();
    auto.settle(&doc);
    assert_eq!(desk.session().newest_left(), None);
}

/// Copies of a version that noted nothing: the one its last session made, if it did not end
/// normally, is offered, and none is ever removed.
#[test]
fn copies_of_an_earlier_version_are_offered_and_stay() {
    let desk = Desk::new();
    let began = SystemTime::now() - Duration::from_secs(60);
    let mut doc = Document::new(None);
    let old = |k: usize| {
        let name = format!("Untitled Project auto-save {k}.bae");
        desk.app().join(name)
    };
    fs::create_dir_all(desk.app()).unwrap();
    for k in 1..=3 {
        later();
        edit(&mut doc, &format!("/Old{k}"));
        doc.save_copy(&old(k)).unwrap();
    }
    let mut auto = desk.session_after(None, Some(began));
    assert_eq!(auto.newest_left(), Some(Offer::Copy(old(3))));
    auto.forget(&old(3));
    let mut next = Document::new(None);
    for k in 0..5 {
        edit(&mut next, &format!("/Next{k}"));
        desk.copy(&mut auto, &next);
    }
    assert!((1..=3).all(|k| holds(&old(k), "/Old1")));
    next.give_up_changes(true);
    auto.settle(&next);
    assert_eq!(desk.session().newest_left(), None);
}

/// What a crash left is newer than the copy of the same project: it is the one to offer, also
/// if the user goes on without it first.
#[test]
fn the_copy_of_a_crash_takes_the_place_of_the_last_auto_save() {
    let desk = Desk::new();
    let (mut doc, _) = dirty_project(desk.dir.path(), "Spot.bae");
    let mut auto = desk.session();
    desk.copy(&mut auto, &doc);
    edit(&mut doc, "/Last");
    let crash = desk.dir.path().join(FOLDER).join("Spot crash recovery.bae");
    doc.save_copy(&crash).unwrap();
    drop(auto);
    let auto = desk.session_after(Some(crash.clone()), None);
    assert_eq!(auto.left.kept(), [crash]);
}
