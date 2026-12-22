//! Projects that are one file (spec 4.10): people who have it open edit it
//! together through a hidden folder next to it, which goes when the last of
//! them closes it, everything in the file.

mod common;

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use bae_model::project::{Project, WriteJob, team_folder};
use bae_model::{AuthorId, Op, PrimType, Specifier, Stage, SublayerId};
use bae_sync::{
    Backoff, ClientId, Connection, ConnectionConfig, DirConfig, FileNotes, Folded, History, Kept,
    Line, Lines, Target, discard, fold, read_logs,
};
use common::*;

fn config(id: &str) -> ConnectionConfig {
    let mut c = ConnectionConfig::new(ClientId::new(id).unwrap(), Arc::new(|| {}));
    c.folder = DirConfig {
        poll_interval: Duration::from_millis(20),
        watch: false,
        rejoin: true,
        ..DirConfig::default()
    };
    c.backoff = Backoff {
        first: Duration::from_millis(50),
        max: Duration::from_millis(200),
        jitter: 0.0,
        ..Backoff::default()
    };
    c
}

struct App {
    project: Project,
    conn: Option<Connection>,
    who: AuthorId,
    path: PathBuf,
}

impl App {
    fn open(path: &Path, id: &str) -> App {
        App {
            project: Project::open(path).unwrap(),
            conn: Some(Connection::start(
                Target::Folder(path.to_owned()),
                config(id),
            )),
            who: author(&format!("user:{id}")),
            path: path.to_owned(),
        }
    }

    fn stage(&mut self) -> &mut Stage {
        &mut self.project.stage
    }

    fn pump(&mut self) {
        let conn = self.conn.as_mut().expect("open");
        let out = conn.pump(&mut self.project.stage);
        assert!(out.errors.is_empty(), "{:?}", out.errors);
    }

    fn online(&self) -> bool {
        self.conn.as_ref().is_some_and(Connection::is_online)
    }

    fn create(&mut self, name: &str) {
        let who = self.who.clone();
        self.stage().set_edit_target(&SublayerId::root()).unwrap();
        self.stage()
            .transact(&who, "edit", |tx| {
                tx.apply(Op::CreatePrim {
                    path: p(&format!("{LAYERS}/{name}")),
                    specifier: Specifier::Def,
                    prim_type: Some(PrimType::new("Layer")),
                    index: None,
                })
            })
            .unwrap();
    }

    fn has(&self, name: &str) -> bool {
        has(&self.project, name)
    }

    fn notes(&self) -> &FileNotes {
        &self.conn.as_ref().expect("open").link_notes().file
    }

    /// Follows the file to its new name, as the app does.
    fn follow(&mut self) -> bool {
        let Some(now) = self.notes().moved_to.clone() else {
            return false;
        };
        self.project.moved_to(&now);
        self.path = now;
        true
    }

    /// Closes the project without saving.
    fn give_up(mut self, id: &str) -> Folded {
        let conn = self.conn.take().expect("open");
        let mut closing = conn.close(&mut self.project.stage);
        closing.wait(Duration::from_secs(10)).expect("closed");
        discard(&self.path, &ClientId::new(id).unwrap(), WriteJob::default()).unwrap()
    }

    /// Closes the project; what became of the team folder.
    fn close(mut self) -> Folded {
        let conn = self.conn.take().expect("open");
        let mut closing = conn.close(&mut self.project.stage);
        let result = closing.wait(Duration::from_secs(10)).expect("closed");
        assert!(result.is_ok(), "{result:?}");
        fold(&self.path).unwrap()
    }
}

fn has(project: &Project, name: &str) -> bool {
    project
        .stage
        .prim(&p(&format!("{LAYERS}/{name}")))
        .is_some()
}

fn wait(what: &str, mut done: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while !done() {
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(2));
    }
}

/// In the test binary `at_end` every save is written at the end of the file.
fn saves() {
    let binary = std::env::current_exe().unwrap();
    let name = binary.file_name().unwrap().to_string_lossy();
    if name.starts_with("at_end") {
        bae_model::project::write_at_end_from(0);
    }
}

fn project_file() -> (tempfile::TempDir, PathBuf) {
    saves();
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("Film.bae");
    Project::from_stage(client_stage(&base_snapshots()))
        .save_as(&path)
        .unwrap();
    (tmp, path)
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

/// Bytes in all logs of the project's team folder.
fn log_bytes(path: &Path) -> u64 {
    fn walk(dir: &Path) -> u64 {
        let entries = fs::read_dir(dir).into_iter().flatten().flatten();
        entries
            .map(|e| match e.file_type() {
                Ok(t) if t.is_dir() => walk(&e.path()),
                _ if e.path().extension().is_some_and(|x| x == "log") => {
                    e.metadata().map_or(0, |m| m.len())
                }
                _ => 0,
            })
            .sum()
    }
    walk(&team_folder(path).join("updates"))
}

#[test]
fn the_last_one_to_close_the_project_leaves_just_its_file() {
    let (tmp, path) = project_file();
    let mut alice = App::open(&path, "alice");
    let mut bob = App::open(&path, "bob");
    wait("both online", || {
        alice.pump();
        bob.pump();
        alice.online() && bob.online()
    });
    // The file is the base: nothing of it is written again.
    assert!(log_bytes(&path) == 0, "{} bytes", log_bytes(&path));
    assert_eq!(names(tmp.path()), [".Film.bae-team", "Film.bae"]);
    alice.create("a");
    bob.create("b");
    wait("each other's edits", || {
        alice.pump();
        bob.pump();
        alice.has("b") && bob.has("a")
    });
    // Reading it without joining has them too.
    let mut reader = Project::open(&path).unwrap();
    assert!(!has(&reader, "a"));
    read_logs(&path, &mut reader.stage, None, None).unwrap();
    assert!(has(&reader, "a") && has(&reader, "b"));

    assert_eq!(alice.close(), Folded::Open);
    bob.create("later");
    assert_eq!(bob.close(), Folded::Done { written: true });
    assert_eq!(names(tmp.path()), ["Film.bae"]);
    let saved = Project::open(&path).unwrap();
    assert!(has(&saved, "a") && has(&saved, "b") && has(&saved, "later"));

    // Opened and closed without an edit: the file is not written again.
    let before = fs::metadata(&path).unwrap().modified().unwrap();
    let mut carol = App::open(&path, "carol");
    wait("online", || {
        carol.pump();
        carol.online()
    });
    assert_eq!(carol.close(), Folded::Done { written: false });
    assert_eq!(fs::metadata(&path).unwrap().modified().unwrap(), before);
    assert_eq!(names(tmp.path()), ["Film.bae"]);
}

/// Carol loses the share with an edit not sent; meanwhile Alice closes the
/// project, so the folder with everyone's logs is gone. Back online, Carol
/// gets Alice's edits from the file, and hers are saved.
#[test]
fn someone_offline_while_the_others_close_the_project_loses_nothing() {
    let (tmp, path) = project_file();
    let mut alice = App::open(&path, "alice");
    let mut carol = App::open(&path, "carol");
    carol.create("before");
    wait("Carol's edit", || {
        alice.pump();
        carol.pump();
        alice.has("before")
    });
    // Carol's machine is off the network: her link is gone, without a word
    // (its lock and heartbeat go with it).
    drop(carol.conn.take());
    carol.create("offline");
    let team = team_folder(&path);
    wait("the lock is free", || {
        let _ = fs::remove_file(team.join("presence/carol.presence"));
        fs::File::open(team.join("updates/carol.lock")).is_ok_and(|f| f.try_lock_shared().is_ok())
    });
    alice.create("a");
    assert_eq!(alice.close(), Folded::Done { written: true });
    assert_eq!(names(tmp.path()), ["Film.bae"]);

    carol.conn = Some(Connection::start(
        Target::Folder(path.clone()),
        config("carol"),
    ));
    wait("Alice's edits", || {
        carol.pump();
        carol.online() && carol.has("a")
    });
    assert_eq!(carol.close(), Folded::Done { written: true });
    let saved = Project::open(&path).unwrap();
    for name in ["before", "a", "offline"] {
        assert!(has(&saved, name), "{name}");
    }
}

/// The team folder deleted underneath an open project (a cleanup tool, a
/// colleague who saw a strange folder): it comes back, nothing is lost.
#[test]
fn a_team_folder_that_is_deleted_comes_back() {
    let (_tmp, path) = project_file();
    let mut alice = App::open(&path, "alice");
    alice.create("a");
    wait("written", || {
        alice.pump();
        log_bytes(&path) > 0
    });
    fs::remove_dir_all(team_folder(&path)).unwrap();
    wait("written again", || {
        alice.pump();
        alice.online() && log_bytes(&path) > 0
    });
    alice.create("b");
    assert_eq!(alice.close(), Folded::Done { written: true });
    let saved = Project::open(&path).unwrap();
    assert!(has(&saved, "a") && has(&saved, "b"));
}

/// The team folder deleted, and at once made again by somebody else (whose
/// link came back first): Alice notices within a second or so although a
/// folder is there, and joins the new one. What she edits before she notices
/// and while she is offline is in her logs there: Bob gets it, and so does
/// somebody who only reads the folder.
#[test]
fn a_team_folder_that_somebody_made_again_gets_the_edits_since() {
    let (_tmp, path) = project_file();
    let open = |id: &str| {
        let mut c = config(id);
        // As the app has it (Windows does not let the live files go while
        // they are open). Making the folder again takes less than a look.
        c.folder.live = cfg!(unix);
        c.folder.poll_interval = Duration::from_millis(400);
        c.backoff.first = Duration::from_millis(300);
        App {
            conn: Some(Connection::start(Target::Folder(path.clone()), c)),
            project: Project::open(&path).unwrap(),
            who: author(&format!("user:{id}")),
            path: path.clone(),
        }
    };
    let (mut alice, mut bob) = (open("alice"), open("bob"));
    wait("each other's edits", || {
        alice.pump();
        bob.pump();
        if alice.online() && bob.online() && !alice.has("a") {
            alice.create("a");
            bob.create("b");
        }
        alice.has("b") && bob.has("a")
    });
    let team = team_folder(&path);
    // Links write into it meanwhile.
    wait("deleted", || fs::remove_dir_all(&team).is_ok());
    for dir in ["updates", "presence"] {
        wait(dir, || fs::create_dir_all(team.join(dir)).is_ok());
    }
    alice.create("AtOnce");
    wait("alice notices", || {
        alice.pump();
        !alice.online()
    });
    alice.create("offline");
    wait("bob has them", || {
        alice.pump();
        bob.pump();
        alice.online() && bob.online() && bob.has("AtOnce") && bob.has("offline")
    });
    wait("all written", || {
        alice.pump();
        !alice.conn.as_ref().unwrap().status().unsynced
    });
    let mut reader = Project::open(&path).unwrap();
    read_logs(&path, &mut reader.stage, None, None).unwrap();
    for name in ["a", "b", "AtOnce", "offline"] {
        assert!(has(&reader, name), "{name}");
    }
}

/// BAE ended without closing the project: its folder is still there, and the
/// next one to open the project gets the edits in it. Not if the file is
/// another project by then.
#[test]
fn edits_left_by_a_crash_come_back_only_to_their_project() {
    let (tmp, path) = project_file();
    let crash = |name: &str| {
        let mut alice = App::open(&path, "alice");
        alice.create(name);
        wait("written", || {
            alice.pump();
            log_bytes(&path) > 0
        });
        drop(alice.conn.take());
    };
    crash("left");
    let mut bob = App::open(&path, "bob");
    assert!(!bob.has("left"));
    wait("what was left", || {
        bob.pump();
        bob.has("left")
    });
    assert_eq!(bob.close(), Folded::Done { written: true });
    assert!(has(&Project::open(&path).unwrap(), "left"));

    crash("unsaved");
    let film = tmp.path().join("Film (mine).bae");
    fs::rename(&path, &film).unwrap();
    Project::from_stage(client_stage(&base_snapshots()))
        .save_as(&path)
        .unwrap();
    let mut other = App::open(&path, "bob");
    wait("online", || {
        other.pump();
        other.online()
    });
    assert!(!other.has("unsaved") && !other.has("left"));
    assert_eq!(other.close(), Folded::Done { written: false });
    // The first project back in its place: its edits are still there.
    fs::rename(&film, &path).unwrap();
    let mut back = App::open(&path, "bob");
    wait("the edits", || {
        back.pump();
        back.has("unsaved")
    });
    assert_eq!(back.close(), Folded::Done { written: true });
    assert_eq!(names(tmp.path()), ["Film.bae"]);
}

/// A copy of the file made earlier and put back is what opens.
#[test]
fn an_older_copy_put_back_is_what_opens() {
    let (tmp, path) = project_file();
    let copy = tmp.path().join("Copy.bae");
    fs::copy(&path, &copy).unwrap();
    let mut alice = App::open(&path, "alice");
    alice.create("a");
    wait("online", || {
        alice.pump();
        alice.online()
    });
    assert_eq!(alice.close(), Folded::Done { written: true });
    fs::rename(&copy, &path).unwrap();
    let mut alice = App::open(&path, "alice");
    wait("online", || {
        alice.pump();
        alice.online()
    });
    assert!(!alice.has("a"));
}

/// Carol has the `.bae` folder of an earlier version open and is away while
/// somebody makes it one file: her link goes on with the file, her edits
/// arrive.
#[test]
fn a_link_to_a_folder_goes_on_with_the_file_it_became() {
    let (tmp, path) = project_file();
    fs::remove_file(&path).unwrap();
    Project::from_stage(client_stage(&base_snapshots()))
        .save_as_folder(&path)
        .unwrap();
    fs::create_dir(path.join("updates")).unwrap();
    let mut carol = App::open(&path, "carol");
    carol.create("sent");
    wait("online", || {
        carol.pump();
        carol.online()
    });
    let bob = Project::open(&path).unwrap();
    let mut saved = bob.contents().upgrade_folder(WriteJob::default()).unwrap();
    if cfg!(windows) {
        // A folder with open files is not renamed: it stays as it is, whole.
        assert!(saved.is_none() && path.is_dir());
        assert_eq!(names(tmp.path()), ["Film.bae"]);
        // Carol's machine goes to sleep.
        let mut closing = carol.conn.take().unwrap().close(&mut carol.project.stage);
        closing.wait(Duration::from_secs(10)).expect("closed");
        saved = bob.contents().upgrade_folder(WriteJob::default()).unwrap();
        carol.conn = Some(Connection::start(
            Target::Folder(path.clone()),
            config("carol"),
        ));
    }
    assert!(saved.is_some() && path.is_file());
    carol.create("after");
    wait("online again", || {
        carol.pump();
        let mut now = Project::open(&path).unwrap();
        read_logs(&path, &mut now.stage, None, None).unwrap();
        carol.online() && has(&now, "sent") && has(&now, "after")
    });
    assert_eq!(carol.close(), Folded::Done { written: true });
    assert_eq!(names(tmp.path()), ["Film.bae"]);
}

#[cfg(windows)]
#[test]
fn an_upgraded_folder_with_read_only_footage_leaves_just_the_file() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("Film.bae");
    Project::from_stage(client_stage(&base_snapshots()))
        .save_as_folder(&path)
        .unwrap();
    let clip = path.join("assets/footage/clip.mov");
    fs::create_dir_all(clip.parent().unwrap()).unwrap();
    fs::write(&clip, b"embedded footage").unwrap();
    let mut permissions = fs::metadata(&clip).unwrap().permissions();
    permissions.set_readonly(true);
    fs::set_permissions(&clip, permissions).unwrap();

    let project = Project::open(&path).unwrap();
    project
        .contents()
        .upgrade_folder(WriteJob::default())
        .unwrap()
        .expect("converted to a file");
    assert!(path.is_file());
    assert!(matches!(fold(&path).unwrap(), Folded::Done { .. }));
    assert_eq!(names(dir.path()), ["Film.bae"]);
    Project::open(&path).unwrap();
}

/// Named versions and branches made while the project is open are in the file
/// once it is closed.
#[test]
fn versions_made_meanwhile_are_in_the_file() {
    let (_tmp, path) = project_file();
    let mut project = Project::open(&path).unwrap();
    let mut history = History::load(&path).unwrap();
    let who = author("user:alice");
    history
        .create_checkpoint(&Line::Main, &project.stage, &who, "v1", "")
        .unwrap();
    let mut lines = Lines::load(&path, &history, &mut project.stage).unwrap();
    let mut conn = Connection::start(Target::Folder(path.clone()), config("alice"));
    let line = Line::Main;
    wait("online", || {
        let mut docs =
            bae_sync::ProjectDocs::with_lines(&mut project.stage, &mut history, &line, &mut lines);
        conn.pump(&mut docs);
        conn.is_online()
    });
    let mut docs =
        bae_sync::ProjectDocs::with_lines(&mut project.stage, &mut history, &line, &mut lines);
    let mut closing = conn.close(&mut docs);
    assert!(closing.wait(Duration::from_secs(10)).unwrap().is_ok());
    assert_eq!(fold(&path).unwrap(), Folded::Done { written: true });
    let history = History::load(&path).unwrap();
    assert_eq!(history.named_checkpoints(&Line::Main).len(), 1);
}

/// Alice renames the file in the Finder while she and Bob have it open: both
/// go on with it under its new name, and all of it is in it in the end.
#[test]
fn a_file_renamed_while_it_is_open_is_followed() {
    let (tmp, path) = project_file();
    let mut alice = App::open(&path, "alice");
    let mut bob = App::open(&path, "bob");
    alice.create("before");
    wait("Alice's edit", || {
        alice.pump();
        bob.pump();
        bob.has("before")
    });
    let film = tmp.path().join("Film 2.bae");
    fs::rename(&path, &film).unwrap();
    // A copy made earlier is the same project, too: not taken for it.
    wait("both follow", || {
        alice.pump();
        bob.pump();
        alice.notes().moved_to.is_some() && bob.notes().moved_to.is_some()
    });
    assert!(alice.follow() && bob.follow());
    assert_eq!((&alice.path, &bob.path), (&film, &film));
    assert!(alice.online() && bob.online(), "nothing was interrupted");
    alice.create("after");
    bob.create("too");
    alice.project.save().unwrap();
    wait("each other's edits", || {
        alice.pump();
        bob.pump();
        alice.has("too") && bob.has("after")
    });
    // Someone opening it by its new name works with them.
    let mut carol = App::open(&film, "carol");
    wait("everything", || {
        alice.pump();
        bob.pump();
        carol.pump();
        carol.online() && carol.has("too") && carol.has("after")
    });
    carol.create("carol");
    assert_eq!(carol.close(), Folded::Open);
    wait("Carol's edit", || {
        alice.pump();
        bob.pump();
        alice.has("carol") && bob.has("carol")
    });
    assert_eq!(alice.close(), Folded::Open);
    assert_eq!(bob.close(), Folded::Done { written: true });
    let saved = Project::open(&film).unwrap();
    for name in ["before", "after", "too", "carol"] {
        assert!(has(&saved, name), "{name}");
    }
    assert_eq!(names(tmp.path()), ["Film 2.bae"]);
}

/// The file goes to another folder: the link is down, so the edits count as
/// not sent, and is back when the file is.
#[test]
fn a_file_moved_away_takes_the_link_down() {
    let (tmp, path) = project_file();
    let mut alice = App::open(&path, "alice");
    wait("online", || {
        alice.pump();
        alice.online()
    });
    let elsewhere = tmp.path().join("elsewhere");
    fs::create_dir(&elsewhere).unwrap();
    fs::rename(&path, elsewhere.join("Film.bae")).unwrap();
    wait("offline", || {
        alice.pump();
        !alice.online()
    });
    alice.create("meanwhile");
    alice.pump();
    assert!(alice.conn.as_ref().unwrap().status().unsynced);
    fs::rename(elsewhere.join("Film.bae"), &path).unwrap();
    wait("online again", || {
        alice.pump();
        alice.online()
    });
    assert_eq!(alice.close(), Folded::Done { written: true });
    assert!(has(&Project::open(&path).unwrap(), "meanwhile"));
}

/// A save after moving the file recreates it at the old path. The link
/// went offline, so there is no final pump to announce that we left.
#[test]
fn closing_a_saved_file_after_a_move_leaves_no_team_folder() {
    let (tmp, path) = project_file();
    let mut alice = App::open(&path, "alice");
    alice
        .conn
        .as_mut()
        .unwrap()
        .set_presence(Default::default());
    let heartbeat = team_folder(&path).join("presence/alice.presence");
    wait("heartbeat", || {
        alice.pump();
        alice.online() && heartbeat.is_file()
    });
    let elsewhere = tempfile::tempdir().unwrap();
    fs::rename(&path, elsewhere.path().join("Film.bae")).unwrap();
    wait("offline", || {
        alice.pump();
        !alice.online()
    });
    alice.create("after");
    alice.project.save().unwrap();
    assert!(matches!(alice.give_up("alice"), Folded::Done { .. }));
    assert_eq!(names(tmp.path()), ["Film.bae"]);
    assert!(has(&Project::open(&path).unwrap(), "after"));
}

/// BAE ended without closing the project, and the file was renamed before it
/// was opened again: the edits in the folder of the old name are its. A copy
/// of the file next to it does not take them.
#[test]
fn edits_left_under_the_old_name_are_found() {
    let (tmp, path) = project_file();
    let mut alice = App::open(&path, "alice");
    alice.create("left");
    wait("written", || {
        alice.pump();
        log_bytes(&path) > 0
    });
    drop(alice.conn.take());
    let copy = tmp.path().join("Copy.bae");
    fs::copy(&path, &copy).unwrap();
    let mut other = App::open(&copy, "bob");
    wait("online", || {
        other.pump();
        other.online()
    });
    assert!(!other.has("left"));
    assert_eq!(other.close(), Folded::Done { written: false });
    fs::remove_file(&copy).unwrap();

    let film = tmp.path().join("Film 2.bae");
    fs::rename(&path, &film).unwrap();
    let mut alice = App::open(&film, "alice");
    wait("what was left", || {
        alice.pump();
        alice.has("left")
    });
    assert_eq!(names(tmp.path()), [".Film 2.bae-team", "Film 2.bae"]);
    assert_eq!(alice.close(), Folded::Done { written: true });
    assert!(has(&Project::open(&film).unwrap(), "left"));
    assert_eq!(names(tmp.path()), ["Film 2.bae"]);
}

/// A name as long as they get works like any other. And what is left of a
/// folder that could not be removed as a whole (Windows: it was read-only) goes
/// when the project is opened next.
#[test]
fn a_long_name_and_an_empty_folder_left_over() {
    let (tmp, path) = project_file();
    let long = tmp.path().join(format!("{}.bae", "长".repeat(80)));
    fs::rename(&path, &long).unwrap();
    let left = |end: &str| {
        let mut name = team_folder(&long).file_name().unwrap().to_owned();
        name.push(end);
        tmp.path().join(name)
    };
    fs::create_dir_all(left(".done-01234567").join("updates/root")).unwrap();
    let mut alice = App::open(&long, "alice");
    let mut bob = App::open(&long, "bob");
    wait("online", || {
        alice.pump();
        bob.pump();
        alice.online() && bob.online()
    });
    assert_eq!(
        names(tmp.path()),
        [&*team_folder(&long), &*long].map(|p| p.file_name().unwrap().to_string_lossy())
    );
    alice.create("hers");
    wait("Alice's edit", || {
        alice.pump();
        bob.pump();
        bob.has("hers")
    });
    assert_eq!(bob.close(), Folded::Open);
    assert_eq!(alice.close(), Folded::Done { written: true });
    assert_eq!(
        names(tmp.path()),
        [long.file_name().unwrap().to_string_lossy()]
    );
    assert!(has(&Project::open(&long).unwrap(), "hers"));
}

/// Closed without saving by the only one who edited it, the project is as it
/// was saved last. Edits of others are not given up with ours.
#[test]
fn edits_given_up_are_gone_unless_they_are_others_too() {
    let (tmp, path) = project_file();
    let mut alice = App::open(&path, "alice");
    alice.create("saved");
    wait("written", || {
        alice.pump();
        alice.online() && log_bytes(&path) > 0
    });
    alice.project.save().unwrap();
    alice.create("dropped");
    alice.pump();
    assert!(!alice.notes().others_unsaved);
    assert_eq!(alice.give_up("alice"), Folded::Done { written: false });
    assert_eq!(names(tmp.path()), ["Film.bae"]);
    let saved = Project::open(&path).unwrap();
    assert!(has(&saved, "saved") && !has(&saved, "dropped"));

    let mut alice = App::open(&path, "alice");
    let mut bob = App::open(&path, "bob");
    bob.create("bobs");
    wait("Bob's edit", || {
        alice.pump();
        bob.pump();
        alice.has("bobs")
    });
    assert!(alice.notes().others_unsaved && !bob.notes().others_unsaved);
    // While Bob has it open they are his to keep.
    assert_eq!(bob.give_up("bob"), Folded::Open);
    alice.create("mine");
    alice.pump();
    assert_eq!(alice.give_up("alice"), Folded::Done { written: true });
    let saved = Project::open(&path).unwrap();
    assert!(has(&saved, "bobs") && has(&saved, "mine"));

    // Saved by anybody, they wait for nothing.
    let mut alice = App::open(&path, "alice");
    let mut bob = App::open(&path, "bob");
    bob.create("bob2");
    wait("Bob's edit", || {
        alice.pump();
        bob.pump();
        alice.has("bob2") && alice.notes().others_unsaved
    });
    alice.project.save().unwrap();
    wait("saved", || {
        alice.pump();
        !alice.notes().others_unsaved
    });
    assert_eq!(bob.close(), Folded::Open);
    alice.create("dropped");
    alice.pump();
    assert_eq!(alice.give_up("alice"), Folded::Done { written: false });
    let saved = Project::open(&path).unwrap();
    assert!(has(&saved, "bob2") && !has(&saved, "dropped"));
}

/// Before the folder goes everything in it was read: a log damaged in the
/// middle, one of a newer version, footage the file lacks keep it, while
/// what can be read gets into the file.
#[test]
fn a_folder_with_something_unread_stays() {
    let left_by_alice = |name: &str| {
        let (tmp, path) = project_file();
        let mut alice = App::open(&path, "alice");
        alice.create(name);
        wait("written", || {
            alice.pump();
            log_bytes(&path) > 0
        });
        alice.create("second");
        let bytes = log_bytes(&path);
        wait("written", || {
            alice.pump();
            log_bytes(&path) > bytes
        });
        let mut closing = alice.conn.take().unwrap().close(&mut alice.project.stage);
        assert!(closing.wait(Duration::from_secs(10)).unwrap().is_ok());
        (tmp, path)
    };
    let log = |path: &Path| team_folder(path).join("updates/root/alice.log");
    let append = |path: &Path, bytes: &[u8]| {
        use std::io::Write as _;
        let file = fs::OpenOptions::new().append(true).open(log(path));
        file.unwrap().write_all(bytes).unwrap();
    };

    // The last record was being written when the power went: there is no
    // more of it anywhere.
    let (tmp, path) = left_by_alice("a");
    append(&path, &[200, 0, 0, 0, 1, 2, 3]);
    assert_eq!(fold(&path).unwrap(), Folded::Done { written: true });
    assert_eq!(names(tmp.path()), ["Film.bae"]);

    // Damaged in the middle: what follows is not read.
    let (tmp, path) = left_by_alice("a");
    append(
        &path,
        &[4, 0, 0, 0, 9, 9, 9, 9, 9, 9, 9, 9, 1, 2, 3, 4, 5, 6, 7],
    );
    assert_eq!(fold(&path).unwrap(), Folded::Kept(Kept::Unreadable));
    assert!(
        has(&Project::open(&path).unwrap(), "a"),
        "the rest is in it"
    );
    assert_eq!(fold(&path).unwrap(), Folded::Kept(Kept::Unreadable));
    assert_eq!(names(tmp.path()), [".Film.bae-team", "Film.bae"]);

    // Somebody's log that is no log to this version.
    let (tmp, path) = left_by_alice("a");
    fs::write(log(&path).with_file_name("zoe.log"), b"from the future").unwrap();
    assert_eq!(fold(&path).unwrap(), Folded::Kept(Kept::Unreadable));
    assert!(has(&Project::open(&path).unwrap(), "a"));
    assert_eq!(names(tmp.path()), [".Film.bae-team", "Film.bae"]);

    // Footage somebody put into the folder it was before.
    let (tmp, path) = left_by_alice("a");
    let assets = team_folder(&path).join("assets");
    fs::create_dir(&assets).unwrap();
    fs::write(assets.join("plate.mov"), b"only here").unwrap();
    assert_eq!(fold(&path).unwrap(), Folded::Kept(Kept::Footage));
    assert!(has(&Project::open(&path).unwrap(), "a"));
    assert_eq!(names(tmp.path()), [".Film.bae-team", "Film.bae"]);
    assert_eq!(
        discard(&path, &ClientId::new("alice").unwrap(), WriteJob::default()).unwrap(),
        Folded::Kept(Kept::Footage)
    );
    fs::remove_dir_all(&assets).unwrap();
    assert_eq!(fold(&path).unwrap(), Folded::Done { written: false });

    // The file is not there: nothing is thrown away.
    let (tmp, path) = left_by_alice("a");
    let elsewhere = tempfile::tempdir().unwrap();
    fs::rename(&path, elsewhere.path().join("Film.bae")).unwrap();
    assert_eq!(fold(&path).unwrap(), Folded::Kept(Kept::NoFile));
    assert_eq!(names(tmp.path()), [".Film.bae-team"]);
}

/// The desktop's link follows logs and publishes the pointer on threads of
/// their own, in the hidden folder like in a shared one: they have ended when
/// the link is closed, and nothing of the folder comes back after it went.
#[test]
fn the_low_latency_threads_end_before_the_folder_goes() {
    let (tmp, path) = project_file();
    let open = |id: &str| {
        let mut config = config(id);
        config.folder.live = true;
        // Only the low-latency path is this fast.
        config.folder.poll_interval = Duration::from_secs(4);
        App {
            project: Project::open(&path).unwrap(),
            conn: Some(Connection::start(Target::Folder(path.clone()), config)),
            who: author(&format!("user:{id}")),
            path: path.clone(),
        }
    };
    let (mut alice, mut bob) = (open("alice"), open("bob"));
    alice.create("first");
    wait("Alice's first edit", || {
        alice.pump();
        bob.pump();
        bob.has("first")
    });
    for i in 0..5 {
        let name = format!("a{i}");
        alice.create(&name);
        let since = Instant::now();
        wait("Alice's edit", || {
            alice.pump();
            bob.pump();
            bob.has(&name)
        });
        assert!(since.elapsed() < Duration::from_secs(3), "{i}");
    }
    let presence = |app: &mut App, i: i64| {
        let state = bae_sync::PresenceState {
            name: format!("at {i}"),
            ..Default::default()
        };
        app.conn.as_mut().unwrap().set_presence(state);
        app.pump();
    };
    for i in 0..20 {
        presence(&mut alice, i);
        presence(&mut bob, i);
    }
    assert_eq!(alice.close(), Folded::Open);
    for i in 20..40 {
        presence(&mut bob, i);
    }
    assert_eq!(bob.close(), Folded::Done { written: true });
    std::thread::sleep(Duration::from_millis(700));
    assert_eq!(names(tmp.path()), ["Film.bae"]);
}
