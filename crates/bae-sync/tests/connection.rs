//! The connection manager (`Connection`, spec §7) with shared-folder targets,
//! and hub targets that never answer, go silent or hang up (a fake hub).
//! Hub targets against the real hub are tested in
//! `services/bae-hub/tests/connection.rs`.

mod common;

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use bae_model::project::Project;
use bae_model::{AuthorId, Op, PrimType, Specifier, Stage, SublayerId, Value};
use bae_sync::{
    Access, Backoff, ClientId, Connection, ConnectionConfig, ConnectionOutcome, ConnectionState,
    DirConfig, DocKey, Failure, NotWritten, PresenceState, Target,
};
use common::*;

/// A project directory with the base project saved in it.
fn project_dir() -> (tempfile::TempDir, PathBuf) {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("Film.bae");
    Project::from_stage(client_stage(&base_snapshots()))
        .save_as_folder(&dir)
        .unwrap();
    (tmp, dir)
}

fn config(id: &str) -> ConnectionConfig {
    let mut c = ConnectionConfig::new(ClientId::new(id).unwrap(), Arc::new(|| {}));
    c.folder = DirConfig {
        poll_interval: Duration::from_millis(20),
        watch: false,
        ..DirConfig::default()
    };
    c.backoff = Backoff {
        first: Duration::from_millis(100),
        max: Duration::from_secs(2),
        jitter: 0.0,
        ..Backoff::default()
    };
    c
}

fn state(name: &str) -> PresenceState {
    PresenceState {
        name: name.to_owned(),
        ..PresenceState::default()
    }
}

/// An app instance: a stage and its connection.
struct App {
    stage: Stage,
    conn: Connection,
    who: AuthorId,
}

impl App {
    fn join(dir: &Path, config: ConnectionConfig) -> App {
        let who = author(&format!("user:{}", config.client));
        App {
            stage: Project::open(dir).unwrap().stage,
            conn: Connection::start(Target::Folder(dir.to_owned()), config),
            who,
        }
    }

    fn pump(&mut self) -> ConnectionOutcome {
        let out = self.conn.pump(&mut self.stage);
        assert!(out.errors.is_empty(), "{:?}", out.errors);
        out
    }

    fn set_opacity(&mut self, value: f64) {
        self.stage.set_edit_target(&SublayerId::root()).unwrap();
        self.stage
            .transact(&self.who, "edit", |tx| {
                tx.apply(Op::SetValue {
                    path: p("/comps/main/layers/title"),
                    attr: "opacity".into(),
                    value: Some(Value::Float(value)),
                })
            })
            .unwrap();
    }

    fn opacity(&self) -> Option<Value> {
        self.stage
            .prim(&p("/comps/main/layers/title"))
            .and_then(|m| m.value("opacity").cloned())
    }

    fn create_layer(&mut self, name: &str) {
        self.stage.set_edit_target(&sl("anim/a")).unwrap();
        self.stage
            .transact(&self.who, "edit", |tx| {
                tx.apply(Op::CreatePrim {
                    path: p(&format!("{LAYERS}/{name}")),
                    specifier: Specifier::Def,
                    prim_type: Some(PrimType::new("Layer")),
                    index: None,
                })
            })
            .unwrap();
    }

    fn has_layer(&self, name: &str) -> bool {
        self.stage.prim(&p(&format!("{LAYERS}/{name}"))).is_some()
    }
}

fn wait(what: &str, timeout: Duration, mut done: impl FnMut() -> bool) {
    let deadline = Instant::now() + timeout;
    while !done() {
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(2));
    }
}

const LONG: Duration = Duration::from_secs(30);

#[test]
fn two_apps_converge_through_a_shared_folder() {
    let (_tmp, dir) = project_dir();
    let mut a = App::join(&dir, config("alice"));
    let mut b = App::join(&dir, config("bob"));
    a.conn.set_presence(state("alice"));
    b.conn.set_presence(state("bob"));
    let mut events = 0;
    wait("both online", LONG, || {
        a.pump();
        b.pump();
        a.conn.is_online() && b.conn.is_online()
    });
    for app in [&a, &b] {
        assert_eq!(app.conn.access(), Access::Write);
        assert!(matches!(
            app.conn.status().state,
            ConnectionState::Online { .. }
        ));
    }

    a.set_opacity(7.0);
    b.create_layer("from_bob");
    wait("convergence", LONG, || {
        a.pump();
        events += b.pump().events.len();
        let (sa, sb) = (a.conn.status(), b.conn.status());
        fingerprint(&a.stage) == fingerprint(&b.stage)
            && !sa.unsynced
            && !sb.unsynced
            && sa.peers == 1
            && sb.peers == 1
    });
    assert_eq!(b.opacity(), Some(Value::Float(7.0)));
    assert!(a.has_layer("from_bob"));
    assert!(events > 0, "remote imports are reported");
    assert_eq!(a.conn.presence()[0].state.name, "bob");

    // Nothing changes: the status generation stays put (no redraws).
    let (ga, gb) = (a.conn.generation(), b.conn.generation());
    for _ in 0..20 {
        assert!(!a.pump().status_changed);
        assert!(!b.pump().status_changed);
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!((a.conn.generation(), b.conn.generation()), (ga, gb));
}

/// A shared folder that goes away (a NAS share unmounted, a drive pulled
/// out) takes the link offline instead of reading as empty; edits stay
/// local and unsynced. Once the folder is back the link reconnects by
/// itself and the edits made meanwhile reach the others. (Unix: Windows
/// does not let a folder with an open lock file be moved away.)
#[cfg(unix)]
#[test]
fn a_folder_that_goes_away_is_offline_until_it_is_back() {
    let (tmp, dir) = project_dir();
    let mut a = App::join(&dir, config("alice"));
    let mut b = App::join(&dir, config("bob"));
    wait("both online", LONG, || {
        a.pump();
        b.pump();
        a.conn.is_online() && b.conn.is_online()
    });

    let away = tmp.path().join("Away.bae");
    std::fs::rename(&dir, &away).unwrap();
    wait("offline", LONG, || {
        a.conn.pump(&mut a.stage);
        !a.conn.is_online()
    });
    assert!(matches!(
        a.conn.status().state,
        ConnectionState::Offline { .. } | ConnectionState::Unresponsive { .. }
    ));
    a.set_opacity(3.0);
    a.conn.pump(&mut a.stage);
    assert!(a.conn.status().unsynced);

    std::fs::rename(&away, &dir).unwrap();
    wait("back, caught up", LONG, || {
        a.conn.pump(&mut a.stage);
        b.conn.pump(&mut b.stage);
        a.conn.is_online()
            && b.conn.is_online()
            && !a.conn.status().unsynced
            && b.opacity() == Some(Value::Float(3.0))
    });
}

/// The folder goes away and an edit comes at once, before the next poll
/// could notice (the default poll interval, 1 s): the edit fails the link
/// instead of recreating the folder on the local disk (the project
/// directory with `updates/`, our log in it, where nobody reads it): A goes
/// offline with the edit unsynced, nothing is created at the folder's
/// path, so the folder can be moved back, and then the edit reaches B.
/// Both with a log of A's for the document already (the edit finds it
/// gone) and without (the edit starts it). (Unix: Windows does not let a
/// folder with an open lock file be moved away.)
#[cfg(unix)]
#[test]
fn an_edit_right_after_the_folder_goes_away_is_not_written_locally() {
    for logged in [false, true] {
        let (tmp, dir) = project_dir();
        let mut slow = config("alice");
        slow.folder.poll_interval = Duration::from_secs(1);
        let mut a = App::join(&dir, slow);
        let mut b = App::join(&dir, config("bob"));
        wait("both online", LONG, || {
            a.pump();
            b.pump();
            a.conn.is_online() && b.conn.is_online()
        });
        if logged {
            a.set_opacity(1.0);
            wait("first edit synced", LONG, || {
                a.pump();
                b.pump();
                b.opacity() == Some(Value::Float(1.0)) && !a.conn.status().unsynced
            });
        }
        // Longer than `min_send_interval` (300 ms): the edit goes out at once.
        let quiet = Instant::now();
        while quiet.elapsed() < Duration::from_millis(400) {
            a.pump();
            b.pump();
            std::thread::sleep(Duration::from_millis(2));
        }

        let away = tmp.path().join("Away.bae");
        std::fs::rename(&dir, &away).unwrap();
        a.set_opacity(3.0);
        wait("offline", LONG, || {
            a.conn.pump(&mut a.stage);
            !a.conn.is_online()
        });
        assert!(matches!(
            a.conn.status().state,
            ConnectionState::Offline { .. } | ConnectionState::Unresponsive { .. }
        ));
        assert!(a.conn.status().unsynced, "logged: {logged}");
        // Retries meanwhile (100 ms backoff) do not create it either.
        let retrying = Instant::now();
        while retrying.elapsed() < Duration::from_millis(300) {
            a.conn.pump(&mut a.stage);
            std::thread::sleep(Duration::from_millis(2));
        }
        assert!(!dir.exists(), "logged: {logged}");

        std::fs::rename(&away, &dir).unwrap();
        wait("back, caught up", LONG, || {
            a.conn.pump(&mut a.stage);
            b.conn.pump(&mut b.stage);
            a.conn.is_online()
                && b.conn.is_online()
                && !a.conn.status().unsynced
                && b.opacity() == Some(Value::Float(3.0))
        });
    }
}

/// The folder is replaced by an empty directory (the mount point a NAS
/// share leaves on Linux when it is unmounted): the link goes offline and
/// does not come back on the empty directory, which is not taken for a new
/// project folder, and nothing is written into it, not even a presence
/// heartbeat due before the next poll (the folder is polled every second, a
/// heartbeat is due every 50 ms). Once the real folder is back the link is
/// online again. (Unix: see above.)
#[cfg(unix)]
#[test]
fn an_empty_mount_point_is_not_joined_again() {
    let (tmp, dir) = project_dir();
    let mut c = config("alice");
    c.folder.poll_interval = Duration::from_secs(1);
    let target = Target::Folder(dir.clone());
    let mut session = target.session_config(c.client.clone());
    session.presence_heartbeat = Duration::from_millis(50);
    c.session = Some(session);
    let mut a = App::join(&dir, c);
    a.conn.set_presence(state("alice"));
    wait("online", LONG, || {
        a.pump();
        a.conn.is_online()
    });

    let away = tmp.path().join("Away.bae");
    std::fs::rename(&dir, &away).unwrap();
    std::fs::create_dir(&dir).unwrap();
    wait("offline", LONG, || {
        a.conn.pump(&mut a.stage);
        !a.conn.is_online()
    });
    // Several retries (backoff 100 ms, 200 ms, 400 ms, 800 ms).
    let attempts = a.conn.connect_attempts();
    let retrying = Instant::now();
    while retrying.elapsed() < Duration::from_millis(1600) {
        a.conn.pump(&mut a.stage);
        assert!(!a.conn.is_online(), "online on the empty mount point");
        std::thread::sleep(Duration::from_millis(2));
    }
    assert!(a.conn.connect_attempts() >= attempts + 2);
    assert!(std::fs::read_dir(&dir).unwrap().next().is_none());

    // The share is mounted again.
    std::fs::remove_dir(&dir).unwrap();
    std::fs::rename(&away, &dir).unwrap();
    wait("back", LONG, || {
        a.conn.pump(&mut a.stage);
        a.conn.is_online()
    });
}

/// [`DirConfig::first`] counts until the first link: a project folder without
/// `updates/` where ours was is not the one we were linked to.
#[cfg(unix)]
#[test]
fn only_the_first_link_shares_a_project_folder() {
    let (tmp, dir) = project_dir();
    let mut c = config("alice");
    (c.folder.rejoin, c.folder.first) = (true, true);
    let mut a = App::join(&dir, c);
    wait("online", LONG, || {
        a.pump();
        a.conn.is_online()
    });
    assert!(dir.join("updates").is_dir());

    std::fs::rename(&dir, tmp.path().join("Away.bae")).unwrap();
    Project::new().save_as_folder(&dir).unwrap();
    wait("offline", LONG, || {
        a.conn.pump(&mut a.stage);
        !a.conn.is_online()
    });
    let attempts = a.conn.connect_attempts();
    wait("two attempts", LONG, || {
        a.conn.pump(&mut a.stage);
        assert!(!a.conn.is_online(), "online in another folder");
        a.conn.connect_attempts() >= attempts + 3
    });
    assert!(!dir.join("updates").exists());
}

#[test]
fn closing_writes_the_last_edits_to_the_folder() {
    let (_tmp, dir) = project_dir();
    let mut a = App::join(&dir, config("alice"));
    let mut b = App::join(&dir, config("bob"));
    a.conn.set_presence(state("alice"));
    wait("both online", LONG, || {
        a.pump();
        b.pump();
        a.conn.is_online() && b.conn.status().peers == 1
    });
    // The second edit would wait for `min_send_interval` (300 ms) in a pump.
    a.set_opacity(1.0);
    a.pump();
    a.set_opacity(2.0);
    let started = Instant::now();
    let mut closing = a.conn.close(&mut a.stage);
    assert!(started.elapsed() < Duration::from_secs(1));
    assert!(closing.unsynced().is_empty(), "{:?}", closing.unsynced());
    let result = closing.wait(LONG).expect("closed in time");
    assert!(result.is_ok(), "{result:?}");
    wait("the last edit and the leave", LONG, || {
        b.pump();
        b.opacity() == Some(Value::Float(2.0)) && b.conn.presence().is_empty()
    });
}

/// Closed while it still connects (a project opened and closed right away),
/// the link is done only once it let go of the folder: nobody has the project
/// open then, and whoever puts it away finds it so.
#[test]
fn closed_while_connecting_it_lets_go_of_the_folder_first() {
    let (_tmp, dir) = project_dir();
    for i in 0..20 {
        let mut a = App::join(&dir, config("alice"));
        std::thread::sleep(Duration::from_micros(200 * i));
        let result = a.conn.close(&mut a.stage).wait(LONG).map(|r| r.is_ok());
        assert_eq!(result, Some(true));
        assert!(!bae_sync::is_open(&dir), "{i}");
        assert!(dir.join("updates/alice.lock").exists(), "it had connected");
    }
}

/// Our log of a document is of a newer format version (a newer BAE ran as
/// this client ID, then this one): the link writes nothing for it. The app
/// sees which documents (`link_notes`), its edits to them count as unsynced
/// (status and `Closing`), and closing reports it; other documents sync.
#[test]
fn a_document_the_folder_does_not_write_is_reported() {
    let (_tmp, dir) = project_dir();
    let doc_dir = dir.join("updates").join("root");
    std::fs::create_dir_all(&doc_dir).unwrap();
    let header = format!(
        r#"{{"format":"{}","version":{},"doc":"root","client":"alice","generation":"x"}}"#,
        bae_sync::LOG_FORMAT,
        bae_sync::LOG_VERSION + 1
    );
    let mut log = (header.len() as u32).to_le_bytes().to_vec();
    log.extend_from_slice(&blake3::hash(header.as_bytes()).as_bytes()[..8]);
    log.extend_from_slice(header.as_bytes());
    let path = doc_dir.join("alice.log");
    std::fs::write(&path, &log).unwrap();

    let mut a = App::join(&dir, config("alice"));
    let mut b = App::join(&dir, config("bob"));
    wait("online", LONG, || {
        a.pump();
        b.pump();
        a.conn.is_online() && b.conn.is_online()
    });
    let root = DocKey::sublayer(&SublayerId::root());
    assert_eq!(
        a.conn.link_notes().not_written,
        [(
            root.clone(),
            NotWritten::NewerFormat {
                version: u64::from(bae_sync::LOG_VERSION) + 1
            }
        )]
    );
    assert!(
        a.conn
            .link_notes()
            .last_error
            .as_deref()
            .is_some_and(|e| e.contains("newer version")),
        "{:?}",
        a.conn.link_notes()
    );
    assert!(b.conn.link_notes().is_empty(), "{:?}", b.conn.link_notes());
    assert!(!a.conn.status().unsynced);

    let generation = a.conn.generation();
    a.set_opacity(3.0);
    a.create_layer("written");
    wait("the other document to arrive", LONG, || {
        a.pump();
        b.pump();
        b.has_layer("written")
    });
    for _ in 0..20 {
        a.pump();
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(a.conn.status().unsynced);
    assert!(a.conn.generation() > generation);
    assert_ne!(b.opacity(), Some(Value::Float(3.0)));
    assert_eq!(std::fs::read(&path).unwrap(), log, "left as it is");
    let mut closing = a.conn.close(&mut a.stage);
    assert_eq!(closing.unsynced(), [root]);
    let result = closing.wait(LONG).expect("closed in time");
    assert!(
        result
            .as_ref()
            .is_err_and(|e| e.to_string().contains("newer version")),
        "{result:?}"
    );
}

/// The largest record payload in any log under `updates/` of `dir`.
fn largest_record(dir: &Path) -> usize {
    fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
        for entry in std::fs::read_dir(dir).unwrap().flatten() {
            let path = entry.path();
            if path.is_dir() {
                walk(&path, out);
            } else if path.extension().is_some_and(|e| e == "log") {
                out.push(path);
            }
        }
    }
    let mut logs = Vec::new();
    walk(&dir.join("updates"), &mut logs);
    let mut largest = 0;
    for log in logs {
        let bytes = std::fs::read(&log).unwrap();
        let mut at = 0;
        while let Some(head) = bytes.get(at..at + 12) {
            let len = u32::from_le_bytes(head[..4].try_into().unwrap()) as usize;
            largest = largest.max(len);
            at += 12 + len;
        }
    }
    largest
}

/// Our log of a document lacks edits and is rewritten from a snapshot (the
/// record limit is lowered to 64 KiB here, 1 GiB for real). While it is,
/// `link_notes` lists it and its edits are unsynced; once the snapshot is
/// written they are synced. If the snapshot is larger than a log record
/// (here an edit of random letters larger than one, which Loro cannot
/// compress: its snapshot is larger still), it cannot be written:
/// the document stays unsynced, closing lists it and fails, other documents
/// sync, and nothing larger than a record is written. The session counted
/// the edits as delivered when it sent them, so before `not_written` listed
/// such documents they showed as synced.
#[test]
fn a_log_that_cannot_be_written_yet_is_unsynced() {
    const LIMIT: usize = 64 << 10;
    let (_tmp, dir) = project_dir();
    let mut alice = config("alice");
    alice.folder.record_limit = LIMIT;
    let mut a = App::join(&dir, alice);
    let mut b = App::join(&dir, config("bob"));
    wait("online", LONG, || {
        a.pump();
        b.pump();
        a.conn.is_online() && b.conn.is_online()
    });
    a.create_layer("first");
    wait("the first layer", LONG, || {
        a.pump();
        b.pump();
        b.has_layer("first") && !a.conn.status().unsynced
    });

    // Deleted underneath us: the next edit has the log rewritten.
    let log = dir.join("updates").join("anim").join("a").join("alice.log");
    std::fs::remove_file(&log).unwrap();
    a.create_layer("second");
    wait("the rewritten log", LONG, || {
        a.pump();
        b.pump();
        if a.conn.link_notes().not_written.is_empty() {
            b.has_layer("second") && !a.conn.status().unsynced
        } else {
            assert_eq!(
                a.conn.link_notes().not_written,
                [(DocKey::sublayer(&sl("anim/a")), NotWritten::Rewriting)]
            );
            assert!(a.conn.status().unsynced);
            false
        }
    });
    assert!(log.exists());

    // An edit larger than a log record.
    let text: String = {
        let mut rng = Rng::new(7);
        (0..LIMIT + (16 << 10))
            .map(|_| char::from(b'a' + rng.below(26) as u8))
            .collect()
    };
    a.stage.set_edit_target(&SublayerId::root()).unwrap();
    a.stage
        .transact(&a.who, "note", |tx| {
            tx.apply(Op::SetValue {
                path: p("/comps/main"),
                attr: "note".into(),
                value: Some(Value::String(text)),
            })
        })
        .unwrap();
    let root = DocKey::sublayer(&SublayerId::root());
    wait("reported", LONG, || {
        a.pump();
        b.pump();
        matches!(
            &a.conn.link_notes().not_written[..],
            [(doc, NotWritten::TooLarge { size })] if *doc == root && *size > LIMIT as u64
        )
    });
    assert!(a.conn.status().unsynced);
    a.create_layer("third");
    wait("another document", LONG, || {
        a.pump();
        b.pump();
        b.has_layer("third")
    });
    for _ in 0..10 {
        a.pump();
        b.pump();
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(a.conn.status().unsynced);
    assert!(a.conn.link_notes().not_written.len() == 1);
    let mut closing = a.conn.close(&mut a.stage);
    assert_eq!(closing.unsynced(), std::slice::from_ref(&root));
    let result = closing.wait(LONG).expect("closed in time");
    assert!(
        result
            .as_ref()
            .is_err_and(|e| e.to_string().contains("larger than a log record")),
        "{result:?}"
    );
    assert!(largest_record(&dir) <= LIMIT);
}

/// A document whose log cannot be written on this link (`TooLarge`: an edit
/// larger than a log record, lowered to 64 KiB here) stays unsynced, but
/// the app is not woken every `min_send_interval` for it (300 ms for a
/// shared folder): nothing is held back, and pumping does not write it.
/// Nothing wakes the app on a timer here (no presence heartbeat, no full
/// checks of the folder), so an app that pumps only when woken is woken at
/// most a few times once the document was reported: for what the report
/// brings, however late a busy machine delivers that. It used to be woken
/// every 300 ms for as long as the link lasted (10 times in 3 seconds).
/// (The test used to compare that with how often the app was woken while
/// idle, by those timers, in another 3 seconds: how busy the machine was in
/// each decided the outcome.)
#[test]
fn a_document_that_cannot_be_written_does_not_keep_waking_the_app() {
    const LIMIT: usize = 64 << 10;
    let (_tmp, dir) = project_dir();
    let wakes = Arc::new(AtomicUsize::new(0));
    let mut alice = {
        let wakes = wakes.clone();
        let mut c = config("alice");
        c.wake = Arc::new(move || {
            wakes.fetch_add(1, Ordering::Relaxed);
        });
        let mut session = Target::Folder(dir.clone()).session_config(c.client.clone());
        session.presence_heartbeat = Duration::from_secs(3600);
        c.session = Some(session);
        // A full check (every 30 polls by default) hands on the saved
        // sublayers again.
        c.folder.full_check_every = 0;
        c
    };
    alice.folder.record_limit = LIMIT;
    let mut a = App::join(&dir, alice);
    wait("online", LONG, || {
        a.pump();
        a.conn.is_online()
    });
    // Pumps whenever woken for `time`; how often it was woken.
    let woken_for = |a: &mut App, time: Duration| -> usize {
        let start = wakes.load(Ordering::Relaxed);
        let mut seen = start;
        let until = Instant::now() + time;
        while Instant::now() < until {
            let now = wakes.load(Ordering::Relaxed);
            if now != seen {
                seen = now;
                a.pump();
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        wakes.load(Ordering::Relaxed) - start
    };
    woken_for(&mut a, Duration::from_millis(500));
    let idle = woken_for(&mut a, Duration::from_secs(1));

    let text: String = {
        let mut rng = Rng::new(7);
        (0..LIMIT + (16 << 10))
            .map(|_| char::from(b'a' + rng.below(26) as u8))
            .collect()
    };
    a.stage.set_edit_target(&SublayerId::root()).unwrap();
    a.stage
        .transact(&a.who, "note", |tx| {
            tx.apply(Op::SetValue {
                path: p("/comps/main"),
                attr: "note".into(),
                value: Some(Value::String(text)),
            })
        })
        .unwrap();
    let root = DocKey::sublayer(&SublayerId::root());
    wait("reported", LONG, || {
        a.pump();
        matches!(
            &a.conn.link_notes().not_written[..],
            [(doc, NotWritten::TooLarge { .. })] if *doc == root
        )
    });
    woken_for(&mut a, Duration::from_millis(500));
    let wakes = woken_for(&mut a, Duration::from_secs(3));
    assert!(a.conn.status().unsynced);
    assert!(
        wakes <= 3,
        "woken {wakes} times in 3 s ({idle} times in a second when idle)"
    );
}

#[test]
fn a_client_id_in_use_needs_attention_and_no_retry_loop() {
    let (_tmp, dir) = project_dir();
    let mut a = App::join(&dir, config("same"));
    wait("first online", LONG, || {
        a.pump();
        a.conn.is_online()
    });
    let mut cfg = config("same");
    cfg.backoff.failed_retry = None;
    let mut b = App::join(&dir, cfg);
    wait("the second one fails", LONG, || {
        b.pump();
        matches!(
            b.conn.status().state,
            ConnectionState::Failed {
                failure: Failure::ClientIdInUse,
                ..
            }
        )
    });
    // A few quick retries first (it might have been our own link letting
    // go), then none on their own.
    let attempts = b.conn.connect_attempts();
    assert!((2..10).contains(&attempts), "{attempts}");
    let started = Instant::now();
    while started.elapsed() < Duration::from_millis(300) {
        b.pump();
        std::thread::sleep(Duration::from_millis(2));
    }
    assert_eq!(
        b.conn.connect_attempts(),
        attempts,
        "no retries on their own"
    );

    // The other session quits; an explicit retry gets through.
    let result = a.conn.close(&mut a.stage).wait(LONG).map(|r| r.is_ok());
    assert_eq!(result, Some(true));
    b.conn.retry();
    assert_eq!(b.conn.connect_attempts(), attempts + 1);
    wait("online after retry", LONG, || {
        b.pump();
        b.conn.is_online()
    });
}

/// Sharing the same folder again right after dropping or closing the
/// connection: the old link may still hold the folder's lock for our client
/// ID on its own thread for a moment. That is no conflict.
#[test]
fn sharing_the_same_folder_again_at_once_is_no_conflict() {
    let (_tmp, dir) = project_dir();
    let mut a = App::join(&dir, config("alice"));
    let online = |a: &mut App| {
        wait("online", LONG, || {
            a.pump();
            assert!(
                !matches!(a.conn.status().state, ConnectionState::Failed { .. }),
                "{:?}",
                a.conn.status()
            );
            a.conn.is_online()
        })
    };
    online(&mut a);
    for round in 0..6 {
        let old = std::mem::replace(
            &mut a.conn,
            Connection::start(Target::Folder(dir.clone()), config("alice")),
        );
        if round % 2 == 0 {
            drop(old);
        } else {
            let _closing = old.close(&mut a.stage);
        }
        online(&mut a);
    }
}

/// First wait the connection chose after each of the next `n` failed
/// attempts (the countdown as first seen, a little under the real wait).
fn observe_backoff(app: &mut App, n: usize) -> Vec<Duration> {
    let mut seen: Vec<(u64, Duration)> = Vec::new();
    wait("failed attempts", LONG, || {
        app.pump();
        if let ConnectionState::Offline { retry_in, .. } = app.conn.status().state {
            let attempt = app.conn.connect_attempts();
            if seen.last().is_none_or(|(a, _)| *a != attempt) {
                seen.push((attempt, retry_in));
            }
        }
        seen.len() > n
    });
    // The first one may have been seen late (it started before we looked).
    seen.into_iter().skip(1).map(|(_, d)| d).collect()
}

#[test]
fn a_folder_that_is_not_there_yet_is_retried_with_backoff() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("Film.bae");
    let base = base_snapshots();
    let mut a = App {
        stage: client_stage(&base),
        conn: Connection::start(Target::Folder(dir.clone()), config("alice")),
        who: author("user:alice"),
    };
    let delays = observe_backoff(&mut a, 3);
    for pair in delays.windows(2) {
        assert!(pair[1] * 2 >= pair[0] * 3, "{delays:?}");
    }
    assert!(
        delays.iter().all(|d| *d <= Duration::from_secs(2)),
        "{delays:?}"
    );
    match a.conn.status().state {
        ConnectionState::Offline { error, .. } => {
            assert!(error.contains("not a project directory"), "{error}")
        }
        other => panic!("{other:?}"),
    }
    a.set_opacity(5.0);
    a.pump();
    assert!(a.conn.status().unsynced);

    // The share comes back: the connection joins it and writes what it has.
    Project::from_stage(client_stage(&base))
        .save_as_folder(&dir)
        .unwrap();
    a.conn.retry();
    wait("online and synced", LONG, || {
        a.pump();
        a.conn.is_online() && !a.conn.status().unsynced
    });
    let mut b = App::join(&dir, config("bob"));
    wait("the other app reads it", LONG, || {
        b.pump();
        b.opacity() == Some(Value::Float(5.0))
    });
}

/// An idle app pumps only when woken. The alarm wakes it when a pump is due
/// on its own: a retry while the folder is not there, and an edit held back
/// by `min_send_interval` (the end of a drag).
#[test]
fn an_app_that_pumps_only_when_woken_retries_and_sends_held_back_edits() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("Film.bae");
    let base = base_snapshots();
    let woken = Arc::new(AtomicUsize::new(0));
    let w = woken.clone();
    let mut cfg = config("alice");
    cfg.wake = Arc::new(move || {
        w.fetch_add(1, Ordering::SeqCst);
    });
    let mut a = App {
        stage: client_stage(&base),
        conn: Connection::start(Target::Folder(dir.clone()), cfg),
        who: author("user:alice"),
    };
    let pump_if_woken = |a: &mut App| {
        if woken.swap(0, Ordering::SeqCst) > 0 {
            a.pump();
        }
    };
    wait("retries while the folder is not there", LONG, || {
        pump_if_woken(&mut a);
        a.conn.connect_attempts() >= 3
    });
    Project::from_stage(client_stage(&base))
        .save_as_folder(&dir)
        .unwrap();
    wait("online once it is there", LONG, || {
        pump_if_woken(&mut a);
        a.conn.is_online()
    });

    let mut b = App::join(&dir, config("bob"));
    wait("bob online", LONG, || {
        b.pump();
        b.conn.is_online()
    });
    // A drag: the last step is held back by `min_send_interval`.
    for i in 1..=5 {
        a.set_opacity(f64::from(i));
        a.pump();
    }
    wait("the last step of the drag", LONG, || {
        pump_if_woken(&mut a);
        b.pump();
        b.opacity() == Some(Value::Float(5.0))
    });
}

#[test]
fn wake_is_called_when_a_connect_attempt_finishes() {
    let (_tmp, dir) = project_dir();
    let woken = Arc::new(AtomicUsize::new(0));
    let w = woken.clone();
    let mut cfg = config("alice");
    cfg.wake = Arc::new(move || {
        w.fetch_add(1, Ordering::SeqCst);
    });
    let mut a = App::join(&dir, cfg);
    wait("a wake", LONG, || woken.load(Ordering::SeqCst) > 0);
    let before = a.conn.generation();
    // Pump only when woken, as the app does when idle.
    wait("online", LONG, || {
        if woken.swap(0, Ordering::SeqCst) > 0 {
            a.pump();
        }
        a.conn.is_online()
    });
    assert!(a.conn.generation() > before);
}

/// A shared folder this user may not write: read access, nothing written.
#[cfg(unix)]
#[test]
fn a_folder_we_cannot_write_is_joined_read_only() {
    use std::os::unix::fs::PermissionsExt;

    struct Restore(PathBuf);
    impl Drop for Restore {
        fn drop(&mut self) {
            let _ = std::fs::set_permissions(&self.0, std::fs::Permissions::from_mode(0o755));
        }
    }

    let (_tmp, dir) = project_dir();
    let mut w = App::join(&dir, config("writer"));
    wait("writer online", LONG, || {
        w.pump();
        w.conn.is_online()
    });
    w.set_opacity(3.0);
    let r = w.conn.close(&mut w.stage).wait(LONG).map(|r| r.is_ok());
    assert_eq!(r, Some(true));

    let updates = dir.join("updates");
    std::fs::set_permissions(&updates, std::fs::Permissions::from_mode(0o555)).unwrap();
    let _restore = Restore(updates.clone());
    let probe = updates.join("probe");
    if std::fs::write(&probe, b"").is_ok() {
        // Permissions do not apply (running as root): nothing to test here.
        let _ = std::fs::remove_file(&probe);
        return;
    }

    let mut reader = App::join(&dir, config("reader"));
    reader.conn.set_presence(state("reader"));
    wait("reader online with the edit", LONG, || {
        reader.pump();
        reader.conn.is_online() && reader.opacity() == Some(Value::Float(3.0))
    });
    assert_eq!(reader.conn.access(), Access::Read);
    assert_eq!(reader.conn.status().access, Access::Read);
    assert!(!reader.conn.session().config().send_data);

    reader.set_opacity(9.0);
    let started = Instant::now();
    while started.elapsed() < Duration::from_millis(500) {
        reader.pump();
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(reader.conn.status().unsynced, "the edit is reported unsent");
    assert_eq!(reader.conn.session().stats().bytes_sent, 0);
    assert!(!updates.join("root/reader.log").exists());
    assert!(!dir.join("presence/reader.presence").exists());
}

/// Our own lock file cannot be opened for writing (copied read-only, made by
/// another user) while `updates/` can be written: after a few attempts the
/// folder is joined read-only (our earlier edits are read like anyone's),
/// not left offline for good; and the write check, which tries the lock file
/// too, does not reconnect while it stays so.
#[cfg(unix)]
#[test]
fn a_lock_file_we_cannot_open_joins_read_only() {
    use std::os::unix::fs::PermissionsExt;

    let (_tmp, dir) = project_dir();
    let mut w = App::join(&dir, config("locked"));
    wait("online", LONG, || {
        w.pump();
        w.conn.is_online()
    });
    w.set_opacity(5.0);
    let r = w.conn.close(&mut w.stage).wait(LONG).map(|r| r.is_ok());
    assert_eq!(r, Some(true));

    let lock = dir.join("updates/locked.lock");
    std::fs::set_permissions(&lock, std::fs::Permissions::from_mode(0o444)).unwrap();
    if std::fs::OpenOptions::new().write(true).open(&lock).is_ok() {
        // Permissions do not apply (running as root): nothing to test here.
        return;
    }
    let mut cfg = config("locked");
    cfg.backoff.failed_retry = Some(Duration::from_millis(200));
    let mut a = App::join(&dir, cfg);
    let mut offline = false;
    wait("online read-only", LONG, || {
        a.pump();
        offline |= matches!(a.conn.status().state, ConnectionState::Offline { .. });
        a.conn.is_online() && a.opacity() == Some(Value::Float(5.0))
    });
    assert!(offline, "the denied attempts went offline first");
    assert_eq!(a.conn.access(), Access::Read);
    let attempts = a.conn.connect_attempts();
    assert!(attempts > 1, "{attempts}");
    let started = Instant::now();
    while started.elapsed() < Duration::from_secs(1) {
        a.pump();
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(a.conn.is_online());
    assert_eq!(a.conn.access(), Access::Read);
    assert_eq!(a.conn.connect_attempts(), attempts);
}

/// A session configured not to send data (a viewer) keeps it off on a
/// folder it could write: the access is reported, the edits stay unsynced.
#[test]
fn a_viewer_sends_no_edits_where_it_could() {
    let (_tmp, dir) = project_dir();
    let mut cfg = config("viewer");
    let mut session = Target::Folder(dir.clone()).session_config(cfg.client.clone());
    session.send_data = false;
    cfg.session = Some(session);
    let mut v = App::join(&dir, cfg);
    wait("viewer online", LONG, || {
        v.pump();
        v.conn.is_online()
    });
    assert_eq!(v.conn.access(), Access::Write);
    assert!(!v.conn.session().config().send_data);
    v.set_opacity(4.0);
    let started = Instant::now();
    while started.elapsed() < Duration::from_millis(500) {
        v.pump();
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(v.conn.status().unsynced);
    assert_eq!(v.conn.session().stats().bytes_sent, 0);
    assert!(!dir.join("updates/root/viewer.log").exists());
    let closing = v.conn.close(&mut v.stage);
    assert_eq!(
        closing.unsynced(),
        [bae_sync::DocKey::sublayer(&SublayerId::root())]
    );
}

/// Connecting to a hub that never answers (the handshake hangs until the
/// timeout) never holds up the thread that pumps, nor closing.
#[cfg(feature = "hub")]
#[test]
fn pump_never_waits_for_a_hanging_connect() {
    // Accepted by the OS (backlog), never by anyone: the handshake hangs.
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("ws://{}/projects/film", listener.local_addr().unwrap());
    let mut cfg = config("waiting");
    cfg.hub_timeout = Duration::from_secs(5);
    let mut conn = Connection::start(Target::Hub { url, token: None }, cfg);
    let mut stage = client_stage(&base_snapshots());
    let started = Instant::now();
    let mut slowest = Duration::ZERO;
    while started.elapsed() < Duration::from_millis(500) {
        let t = Instant::now();
        conn.pump(&mut stage);
        slowest = slowest.max(t.elapsed());
        assert_eq!(conn.status().state, ConnectionState::Connecting);
        std::thread::sleep(Duration::from_millis(5));
    }
    eprintln!("slowest pump while the connect hangs: {slowest:?}");
    assert!(slowest < Duration::from_millis(250), "{slowest:?}");
    assert_eq!(conn.connect_attempts(), 1);

    let t = Instant::now();
    let mut closing = conn.close(&mut stage);
    assert!(
        t.elapsed() < Duration::from_millis(250),
        "{:?}",
        t.elapsed()
    );
    assert!(matches!(closing.try_result(), Some(Ok(()))));
    // Never connected: every document counts as not sent.
    assert!(!closing.unsynced().is_empty());
    drop(listener);
}

/// A hub that does not answer (here the handshake never comes) is reported
/// offline each time the connect times out, never "not responding" for a
/// moment before that, also with `unresponsive_after` as short as
/// `hub_timeout`: the attempt ends on its own timeouts.
#[cfg(feature = "hub")]
#[test]
fn a_hub_connect_that_times_out_is_offline_not_unresponsive() {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("ws://{}/projects/film", listener.local_addr().unwrap());
    let mut cfg = config("waiting");
    cfg.hub_timeout = Duration::from_millis(300);
    cfg.unresponsive_after = Duration::from_millis(300);
    let mut conn = Connection::start(Target::Hub { url, token: None }, cfg);
    let mut stage = client_stage(&base_snapshots());
    let kind = |s: &ConnectionState| match s {
        ConnectionState::Connecting => "connecting",
        ConnectionState::Unresponsive { .. } => "unresponsive",
        ConnectionState::Online { .. } => "online",
        ConnectionState::Offline { .. } => "offline",
        ConnectionState::Failed { .. } => "failed",
    };
    let mut seen: Vec<&str> = Vec::new();
    wait("three timed-out attempts", LONG, || {
        conn.pump(&mut stage);
        let now = kind(&conn.status().state);
        if seen.last() != Some(&now) {
            seen.push(now);
        }
        seen.iter().filter(|k| **k == "offline").count() >= 3
    });
    assert!(!seen.contains(&"unresponsive"), "{seen:?}");
    assert!(conn.connect_attempts() >= 3);
    drop(listener);
}

/// A hub that does not send `x-bae-access` in the handshake (bae-hub 0.0.1)
/// is asked `GET /v1/status` with the same token on the connect thread: a
/// read-only token there makes the link `Read` (no edits sent), as with a
/// hub that says so. Before, the access stayed `Unknown`, and the hub
/// dropped every edit the client sent (again after each of its `Hello`s).
#[cfg(feature = "hub")]
#[test]
fn an_old_hub_that_does_not_send_the_access_is_asked_for_its_status() {
    use std::io::{Read, Write};

    use bae_sync::{HubTransport, SessionConfig, SyncSession};

    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("ws://{}/projects/film", listener.local_addr().unwrap());
    let (asked_tx, asked) = std::sync::mpsc::channel::<String>();
    let (stop_tx, stop) = std::sync::mpsc::channel::<()>();
    let hub = std::thread::spawn(move || {
        let (stream, _) = listener.accept().unwrap();
        // As bae-hub 0.0.1: no access header.
        let mut link = HubTransport::accept(stream, Some("viewer-token")).unwrap();
        listener.set_nonblocking(true).unwrap();
        let mut stage = client_stage(&base_snapshots());
        let mut config = SessionConfig::new(ClientId::new("hub").unwrap());
        config.hello_interval = None;
        let mut session = SyncSession::new(config);
        while stop.try_recv().is_err() {
            if let Ok((mut status, _)) = listener.accept() {
                status.set_nonblocking(false).unwrap();
                let mut request = Vec::new();
                let mut byte = [0u8; 1];
                while !request.ends_with(b"\r\n\r\n") {
                    status.read_exact(&mut byte).unwrap();
                    request.push(byte[0]);
                }
                let _ = asked_tx.send(String::from_utf8(request).unwrap());
                let body = r#"{"service":"bae-hub","token":"viewer","access":"read"}"#;
                write!(
                    status,
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                )
                .unwrap();
            }
            if session.pump(&mut stage, &mut link).is_err() {
                break;
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        session.stats().bytes_received
    });
    let mut app = App {
        stage: client_stage(&base_snapshots()),
        conn: Connection::start(
            Target::Hub {
                url,
                token: Some("viewer-token".into()),
            },
            config("viewer"),
        ),
        who: author("user:viewer"),
    };
    wait("online", LONG, || {
        app.pump();
        app.conn.is_online()
    });
    assert_eq!(app.conn.access(), Access::Read);
    let request = asked.recv_timeout(LONG).unwrap();
    assert!(
        request.starts_with("GET /v1/status HTTP/1.1\r\n"),
        "{request}"
    );
    assert!(
        request.contains("\r\nAuthorization: Bearer viewer-token\r\n"),
        "{request}"
    );
    app.set_opacity(5.0);
    for _ in 0..20 {
        app.pump();
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(app.conn.status().unsynced);
    assert_eq!(app.conn.session().stats().bytes_sent, 0);
    drop(app);
    let _ = stop_tx.send(());
    assert_eq!(hub.join().unwrap(), 0, "no edits arrived");
}

/// `n` pseudo-random letters (Loro does not get them much smaller).
#[cfg(feature = "hub")]
fn text(seed: u64, n: usize) -> String {
    let mut x = seed | 1;
    (0..n)
        .map(|_| {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            char::from(b'a' + (x % 26) as u8)
        })
        .collect()
}

/// Closing right after sharing a large project with a hub that reads slowly
/// (one message per 100 ms): most of it is still held back by flow control.
/// The rest goes out on the closing thread as the link takes it; all of it
/// at once went over the link's `max_unsent` (here as the defaults are made,
/// scaled down), the link failed and the hub got a few layers and a reset.
#[cfg(feature = "hub")]
#[test]
fn closing_after_a_large_held_back_share_delivers_it() {
    use bae_model::loro::{ExportMode, LoroDoc};
    use bae_sync::Transport;
    use bae_sync::{DocKey, HubLimits, HubTransport, MemDocs, Message, PROTOCOL_VERSION};

    const MIB: usize = 1 << 20;
    const LAYERS: usize = 8;
    let limits = HubLimits {
        max_message: 8 * MIB,
        max_incoming: 8 * MIB,
        max_backlog: MIB,
        max_unsent: HubLimits::max_unsent_for(8 * MIB, MIB),
        stall_timeout: Duration::from_secs(30),
    };
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("ws://{}/projects/film", listener.local_addr().unwrap());
    let (got_tx, got) = std::sync::mpsc::channel::<Result<String, String>>();
    let hub = std::thread::spawn(move || {
        let (stream, _) = listener.accept().unwrap();
        let mut link = HubTransport::accept_granting(stream, None, limits, Access::Write).unwrap();
        link.send(Message::Hello {
            protocol: PROTOCOL_VERSION,
            client: ClientId::new("hub").unwrap(),
            versions: Vec::new(),
            seq: 1,
            ack: Some(0),
        })
        .unwrap();
        let deadline = Instant::now() + LONG;
        while Instant::now() < deadline {
            match link.recv() {
                Ok(Some(Message::Updates { doc, .. })) => {
                    let _ = got_tx.send(Ok(doc.to_string()));
                    std::thread::sleep(Duration::from_millis(100));
                }
                Ok(Some(_)) => {}
                Ok(None) => std::thread::sleep(Duration::from_millis(5)),
                Err(e) => {
                    let _ = got_tx.send(Err(e.to_string()));
                    return;
                }
            }
        }
    });

    let mut docs = MemDocs::new();
    for i in 0..LAYERS {
        let d = LoroDoc::new();
        d.get_map("m")
            .insert("v", text(i as u64 + 7, 5 * MIB))
            .unwrap();
        d.commit();
        docs.load(
            DocKey::parse(&format!("layer{i}")).unwrap(),
            &d.export(ExportMode::Snapshot).unwrap(),
        )
        .unwrap();
    }
    let mut cfg = config("app");
    cfg.hub_limits = limits;
    let target = Target::Hub { url, token: None };
    let mut session = target.session_config(cfg.client.clone());
    session.max_backlog = Some(limits.max_backlog);
    cfg.session = Some(session);
    let mut conn = Connection::start(target, cfg);
    wait("online", LONG, || {
        conn.pump(&mut docs);
        conn.is_online()
    });
    let started = Instant::now();
    while started.elapsed() < Duration::from_millis(300) {
        conn.pump(&mut docs);
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(conn.session().stats().held_back > 0);
    let mut closing = conn.close(&mut docs);
    assert!(closing.unsynced().is_empty(), "{:?}", closing.unsynced());
    let result = closing
        .wait(LONG)
        .map(|r| r.as_ref().map_err(ToString::to_string).copied());
    assert_eq!(result, Some(Ok(())));
    hub.join().unwrap();
    let mut layers: Vec<String> = got.try_iter().filter_map(Result::ok).collect();
    layers.sort();
    layers.dedup();
    assert_eq!(layers.len(), LAYERS, "{layers:?}");
}

/// A hub stand-in for links that fail in ways a real hub does not show on
/// demand: it accepts one client, says it has the same base project, takes
/// the client's `Hello`, then reads and sends nothing more (a hub that lost
/// power, a dropped VPN) until [`FakeHub::hang_up`] cuts the connection.
#[cfg(feature = "hub")]
struct FakeHub {
    url: String,
    ready: std::sync::mpsc::Receiver<()>,
    hang_up: Option<std::sync::mpsc::Sender<()>>,
    cut: std::sync::mpsc::Receiver<()>,
}

#[cfg(feature = "hub")]
impl FakeHub {
    fn start() -> FakeHub {
        use bae_sync::{HubLimits, HubTransport, SessionConfig, SyncSession};

        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("ws://{}/projects/film", listener.local_addr().unwrap());
        let (ready_tx, ready) = std::sync::mpsc::channel();
        let (hang_up, hung_up) = std::sync::mpsc::channel::<()>();
        let (cut_tx, cut) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            // To cut the connection the way a crash or a reset does.
            let wire = stream.try_clone().unwrap();
            let mut link =
                HubTransport::accept_granting(stream, None, HubLimits::default(), Access::Write)
                    .unwrap();
            let mut stage = client_stage(&base_snapshots());
            let mut config = SessionConfig::new(ClientId::new("hub").unwrap());
            config.hello_interval = None;
            let mut session = SyncSession::new(config);
            let deadline = Instant::now() + LONG;
            while !session.is_connected() {
                assert!(Instant::now() < deadline, "the client never said hello");
                session.pump(&mut stage, &mut link).unwrap();
                std::thread::sleep(Duration::from_millis(2));
            }
            let _ = ready_tx.send(());
            // Silent; later connect attempts hang in the listen backlog.
            let _ = hung_up.recv();
            // No closing frame: the link's own close on drop finds the
            // socket shut down. A hub that closed the WebSocket itself
            // would complete the handshake of the client's close.
            let _ = wire.shutdown(std::net::Shutdown::Both);
            drop(link);
            let _ = cut_tx.send(());
            let _ = hung_up.recv();
            drop(listener);
        });
        FakeHub {
            url,
            ready,
            hang_up: Some(hang_up),
            cut,
        }
    }

    /// Wait until the hub took the client's `Hello`: from now on it reads
    /// nothing.
    fn wait_ready(&self) {
        self.ready
            .recv_timeout(LONG)
            .expect("the hub took our Hello");
    }

    /// Cut the connection as a crash or a reset does (no WebSocket closing
    /// frame), without reading what the client sent since; returns once it
    /// is cut.
    fn hang_up(&self) {
        let _ = self.hang_up.as_ref().unwrap().send(());
        self.cut.recv_timeout(LONG).expect("the hub hung up");
    }

    fn join(&self, id: &str, config: ConnectionConfig) -> App {
        App {
            stage: client_stage(&base_snapshots()),
            conn: Connection::start(
                Target::Hub {
                    url: self.url.clone(),
                    token: None,
                },
                config,
            ),
            who: author(&format!("user:{id}")),
        }
    }
}

/// The first `Offline` error while pumping.
#[cfg(feature = "hub")]
fn wait_offline(app: &mut App) -> String {
    let mut error = None;
    wait("offline", LONG, || {
        app.pump();
        if let ConnectionState::Offline { error: e, .. } = app.conn.status().state {
            error = Some(e);
        }
        error.is_some()
    });
    error.unwrap()
}

/// A hub that goes silent without closing the connection (power loss, a
/// dropped VPN: no reset arrives, TCP takes many minutes to notice): the
/// connection is lost after `hub_idle_timeout`, and the edit sent into the
/// silence counts as unsynced.
#[cfg(feature = "hub")]
#[test]
fn a_hub_that_goes_silent_is_lost() {
    let hub = FakeHub::start();
    let mut cfg = config("alice");
    cfg.hub_idle_timeout = Some(Duration::from_millis(500));
    let mut a = hub.join("alice", cfg);
    wait("online", LONG, || {
        a.pump();
        a.conn.is_online()
    });
    hub.wait_ready();
    assert!(!a.conn.status().unsynced);
    a.set_opacity(3.0);
    a.pump();
    let error = wait_offline(&mut a);
    assert!(error.contains("nothing received"), "{error}");
    assert!(a.conn.status().unsynced);
    let closing = a.conn.close(&mut a.stage);
    let root = bae_sync::DocKey::sublayer(&SublayerId::root());
    assert!(
        closing.unsynced().contains(&root),
        "{:?}",
        closing.unsynced()
    );
}

/// An edit handed to the link just before the hub went away (a crash, a
/// reset connection) never arrived. Offline, it counts as unsynced and
/// closing lists it, so the app warns before quitting. Closed before a
/// pump noticed the loss, closing lists it only if the link's I/O thread
/// had reported the loss by then (the unit test
/// `close_lists_edits_a_lost_link_reported_before_any_pump_saw_it`), which
/// nothing here can wait for: other wake-ups (the edit leaving the link's
/// queue, the hub's last message arriving late) come just as well. Either
/// way closing fails, since the hub never answers the client's close (spec
/// 7.7 step 3): that is what warns then.
#[cfg(feature = "hub")]
#[test]
fn edits_a_lost_link_did_not_confirm_stay_unsynced() {
    let root = bae_sync::DocKey::sublayer(&SublayerId::root());
    for noticed in [true, false] {
        let hub = FakeHub::start();
        let mut a = hub.join("alice", config("alice"));
        wait("online", LONG, || {
            a.pump();
            a.conn.is_online()
        });
        hub.wait_ready();
        a.set_opacity(4.0);
        a.pump();
        assert!(!a.conn.status().unsynced, "handed to the link");
        hub.hang_up();
        if noticed {
            wait_offline(&mut a);
            assert!(a.conn.status().unsynced);
            let closing = a.conn.close(&mut a.stage);
            assert!(
                closing.unsynced().contains(&root),
                "{:?}",
                closing.unsynced()
            );
        } else {
            let mut closing = a.conn.close(&mut a.stage);
            let result = closing
                .wait(LONG)
                .map(|r| r.as_ref().map_err(ToString::to_string).copied());
            assert!(matches!(result, Some(Err(_))), "{result:?}");
        }
    }
}

/// A silent hub is reported once: the link's I/O thread gives up instead of
/// reporting it again and waking the app on every tick until the next pump
/// (an agent busy with a long job, an app that only pumps when woken).
#[cfg(feature = "hub")]
#[test]
fn a_silent_hub_wakes_the_app_once() {
    let hub = FakeHub::start();
    let woken = Arc::new(AtomicUsize::new(0));
    let w = woken.clone();
    let mut cfg = config("alice");
    cfg.hub_idle_timeout = Some(Duration::from_millis(300));
    cfg.wake = Arc::new(move || {
        w.fetch_add(1, Ordering::SeqCst);
    });
    let mut a = hub.join("alice", cfg);
    wait("online", LONG, || {
        a.pump();
        a.conn.is_online()
    });
    hub.wait_ready();
    a.pump();
    let before = woken.load(Ordering::SeqCst);
    // No pump until well past the idle timeout (the next keep-alive is 5 s
    // away).
    std::thread::sleep(Duration::from_millis(1300));
    let wakes = woken.load(Ordering::SeqCst) - before;
    assert!((1..=4).contains(&wakes), "{wakes} wakes");
    let error = wait_offline(&mut a);
    assert!(error.contains("nothing received"), "{error}");
}

#[test]
fn live_folder_converges_during_pointer_motion_and_publishes_the_final_state() {
    let (_tmp, dir) = project_dir();
    let live = |name| {
        let mut c = config(name);
        c.folder.live = true;
        let mut s = Target::Folder(dir.clone()).session_config(c.client.clone());
        s.min_send_interval = Duration::from_millis(15);
        s.max_backlog = Some(0);
        c.session = Some(s);
        App::join(&dir, c)
    };
    let mut a = live("one");
    let mut b = live("two");
    let mut cursor = state("one");
    a.conn.set_presence(cursor.clone());
    b.conn.set_presence(state("two"));
    wait("connected", LONG, || {
        a.pump();
        b.pump();
        !a.conn.presence().is_empty() && !b.conn.presence().is_empty()
    });
    a.set_opacity(10.);
    wait("first append", LONG, || {
        a.pump();
        b.pump();
        b.opacity() == Some(Value::Float(10.))
    });
    for i in 0..80 {
        cursor.pointer = Some(bae_sync::PointerPos {
            at: Some([i as f64, 1.]),
            ..Default::default()
        });
        a.conn.set_presence(cursor.clone());
        a.set_opacity(11. + i as f64);
        a.pump();
        b.pump();
    }
    cursor.name = "finished".into();
    cursor.pointer = None;
    a.conn.set_presence(cursor.clone());
    b.create_layer("concurrent");
    wait("edits and final status", LONG, || {
        a.pump();
        b.pump();
        a.has_layer("concurrent")
            && b.opacity() == Some(Value::Float(90.))
            && b.conn.presence().iter().any(|p| p.state == cursor)
    });
    assert_eq!(fingerprint(&a.stage), fingerprint(&b.stage));
    a.conn.clear_presence();
    wait("leave", LONG, || {
        a.pump();
        b.pump();
        b.conn.presence().is_empty()
    });
}
