//! Reading a shared folder with everyone's logs without joining it
//! (`read_logs`, spec 4.9): what someone sharing the folder has, the main
//! line, a sublayer they made, their versions and branches; nothing in the
//! folder changes; and a reader in one process while a sharing process keeps
//! writing (and compacting) in another.
//!
//! The writer is this test binary started again (`common/procs.rs`), like
//! the clients of `multiprocess_dir.rs`.

mod common;
#[path = "common/procs.rs"]
mod procs;

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use bae_model::project::Project;
use bae_model::{AuthorId, Op, PrimType, Specifier, Stage, SublayerId, Value};
use bae_sync::{
    ClientId, DirConfig, DirTransport, History, Line, Lines, Message, ProjectDocs, ProjectVersion,
    SessionConfig, SyncError, SyncSession, ThreadedTransport, Transport, fork, read_logs,
};
use common::*;
use procs::*;

/// The test that runs the writer (see the module docs).
const ENTRY: &str = "mp_child";

/// Generous: debug builds on a busy CI machine.
const START: Duration = Duration::from_secs(60);
const ANSWER: Duration = Duration::from_secs(60);

/// A project folder with the base project saved in it, as before sharing.
fn project_dir() -> (tempfile::TempDir, PathBuf) {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("Film.bae");
    let mut project = Project::from_stage(client_stage(&base_snapshots()));
    project.save_as_folder(&dir).unwrap();
    (tmp, dir)
}

/// Every file under `dir` and its bytes; for a sharer's lock file
/// (`updates/<client>.lock`), its length: Windows refuses to read a file
/// someone holds a lock on.
fn files(dir: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    let mut paths = Vec::new();
    files_under(dir, &mut paths);
    paths
        .into_iter()
        .map(|p| {
            let bytes = if p.extension().is_some_and(|e| e == "lock") {
                fs::metadata(&p).unwrap().len().to_le_bytes().to_vec()
            } else {
                fs::read(&p).unwrap()
            };
            (p, bytes)
        })
        .collect()
}

/// Someone sharing the folder: the main line, the history, branches.
struct Sharer {
    who: AuthorId,
    stage: Stage,
    history: History,
    lines: Lines,
    line: Line,
    session: SyncSession,
    link: DirTransport,
}

impl Sharer {
    fn join(dir: &Path, id: &str) -> Self {
        let mut config = SessionConfig::new(ClientId::new(id).unwrap());
        config.hello_interval = None;
        config.min_send_interval = Duration::ZERO;
        let folder = DirConfig {
            poll_interval: Duration::ZERO,
            watch: false,
            ..DirConfig::default()
        };
        Sharer {
            who: author(&format!("user:{id}")),
            stage: Project::open(dir).unwrap().stage,
            history: History::new(),
            lines: Lines::new(),
            line: Line::Main,
            session: SyncSession::new(config),
            link: DirTransport::open(dir, ClientId::new(id).unwrap(), folder).unwrap(),
        }
    }

    /// Pump until the folder has everything.
    fn settle(&mut self) {
        for _ in 0..50 {
            let mut docs = ProjectDocs::with_lines(
                &mut self.stage,
                &mut self.history,
                &self.line,
                &mut self.lines,
            );
            let out = self.session.pump(&mut docs, &mut self.link).unwrap();
            assert!(out.errors.is_empty(), "{:?}", out.errors);
            assert!(
                self.link.last_error().is_none(),
                "{:?}",
                self.link.last_error()
            );
            let docs = ProjectDocs::with_lines(
                &mut self.stage,
                &mut self.history,
                &self.line,
                &mut self.lines,
            );
            if self.session.unsynced(&docs).is_empty() {
                return;
            }
        }
        panic!("the folder did not get everything");
    }

    fn edit(&mut self, op: Op) {
        self.stage
            .transact(&self.who, "edit", |tx| tx.apply(op))
            .unwrap_or_else(|e: bae_model::ModelError| panic!("{e}"));
    }

    fn switch(&mut self, to: &Line) {
        self.lines
            .switch(&mut self.stage, &mut self.line, to, &self.history)
            .unwrap();
    }
}

fn set(attr: &str, v: f64) -> Op {
    Op::SetValue {
        path: p("/comps/main"),
        attr: attr.into(),
        value: Some(Value::Float(v)),
    }
}

/// Someone shares the folder and, without anyone saving: edits the main
/// line, makes a sublayer, saves a version, makes a branch and edits it.
/// A reader of the folder (the base snapshots `Project::open`,
/// `History::load` and `Lines::load` read, then `read_logs`) has all of it:
/// the main line as the sharer has it (the new sublayer at the weakest end,
/// where the sharer put it too), the version, the branch as the sharer has
/// it. Not a byte in the folder changes, and no file is added.
#[test]
fn a_reader_has_what_someone_sharing_the_folder_has() {
    let (_tmp, dir) = project_dir();
    let mut alice = Sharer::join(&dir, "alice");
    alice.settle();
    alice.edit(set("opacity", 40.0));
    alice
        .stage
        .create_sublayer(sl("notes"), usize::MAX)
        .unwrap();
    alice.stage.set_edit_target(&sl("notes")).unwrap();
    alice.edit(Op::CreatePrim {
        path: p("/notes"),
        specifier: Specifier::Def,
        prim_type: Some(PrimType::new("Folder")),
        index: None,
    });
    alice.stage.set_edit_target(&SublayerId::root()).unwrap();
    let who = alice.who.clone();
    alice
        .history
        .create_checkpoint(&Line::Main, &alice.stage, &who, "First cut", "")
        .unwrap();
    let base = ProjectVersion::current(&alice.stage);
    let stack = alice.stage.layer_stack().to_vec();
    let branch = alice
        .history
        .create_branch(&who, "Option B", "", &Line::Main, None, &base, &stack)
        .unwrap();
    let line = Line::Branch(branch.id);
    alice
        .lines
        .insert(line.clone(), fork(&alice.stage, &base, &stack).unwrap());
    alice.switch(&line);
    alice.edit(set("opacity", 75.0));
    alice.switch(&Line::Main);
    alice.edit(set("opacity", 50.0));
    alice.settle();

    let before = files(&dir);
    let mut project = Project::open(&dir).unwrap();
    let mut history = History::load(&dir).unwrap();
    let mut lines = Lines::load(&dir, &history, &mut project.stage).unwrap();
    assert!(history.checkpoints(&Line::Main).is_empty(), "nobody saved");
    let read = read_logs(
        &dir,
        &mut project.stage,
        Some(&mut history),
        Some(&mut lines),
    )
    .unwrap();
    assert_eq!(files(&dir), before, "the folder is as it was");

    assert!(read.records > 0);
    assert_eq!(read.added_sublayers, vec![sl("notes")]);
    assert!(
        read.incomplete.is_empty() && read.skipped.is_empty(),
        "{read:?}"
    );
    assert_eq!(fingerprint(&project.stage), fingerprint(&alice.stage));
    let names: Vec<String> = history
        .checkpoints(&Line::Main)
        .into_iter()
        .map(|c| c.name)
        .collect();
    assert_eq!(names, ["First cut"]);
    assert_eq!(
        fingerprint(lines.stage(&line).expect("the branch is read")),
        fingerprint(alice.lines.stage(&line).unwrap())
    );

    // Read again with nothing new: the same, still nothing written.
    let mut again = Project::open(&dir).unwrap();
    read_logs(&dir, &mut again.stage, None, None).unwrap();
    assert_eq!(fingerprint(&again.stage), fingerprint(&alice.stage));
    assert_eq!(files(&dir), before);
}

/// An agent's proposal layer someone made while sharing, only in the logs:
/// the reader stacks it on top, where the agent's machine put it (spec 2.5,
/// #1125), so a render from the folder shows the proposal. It used to go to
/// the bottom, under root.
#[test]
fn a_proposal_layer_only_the_logs_have_is_read_on_top() {
    let (_tmp, dir) = project_dir();
    let mut alice = Sharer::join(&dir, "alice");
    alice.settle();
    let comp = p("/comps/main");
    alice.stage.set_edit_target(&SublayerId::root()).unwrap();
    alice.edit(set("opacity", 10.0));
    let proposal = sl("agent/claude");
    alice.stage.create_sublayer(proposal.clone(), 0).unwrap();
    alice.stage.set_edit_target(&proposal).unwrap();
    for path in [p("/comps"), comp.clone()] {
        alice.edit(Op::CreatePrim {
            path,
            specifier: Specifier::Over,
            prim_type: None,
            index: None,
        });
    }
    alice.edit(set("opacity", 90.0));
    alice.stage.set_edit_target(&SublayerId::root()).unwrap();
    alice.settle();

    let mut project = Project::open(&dir).unwrap();
    let read = read_logs(&dir, &mut project.stage, None, None).unwrap();
    assert_eq!(read.added_sublayers, vec![proposal]);
    assert_eq!(project.stage.layer_stack(), alice.stage.layer_stack());
    let opacity = |stage: &Stage| stage.prim(&comp)?.attr("opacity")?.value.clone();
    assert_eq!(opacity(&project.stage), Some(Value::Float(90.0)));
}

// ---- a writer in another process ----

#[test]
fn mp_child() {
    match role().as_deref() {
        None => {}
        Some("writer") => writer(),
        Some(other) => panic!("unknown role {other}"),
    }
}

/// Counts the snapshots the session hands the folder: each one rewrites
/// (compacts) the writer's log.
struct Counted {
    inner: DirTransport,
    compactions: Arc<AtomicU64>,
}

impl Transport for Counted {
    fn send(&mut self, msg: Message) -> Result<(), SyncError> {
        let snapshot = matches!(msg, Message::Snapshot { .. });
        self.inner.send(msg)?;
        if snapshot {
            self.compactions.fetch_add(1, Ordering::Relaxed);
        }
        Ok(())
    }

    fn recv(&mut self) -> Result<Option<Message>, SyncError> {
        self.inner.recv()
    }

    fn close(&mut self) -> Result<(), SyncError> {
        self.inner.close()
    }
}

/// Shares `BAE_MP_DIR` as `BAE_MP_ID` (as the app does: a `DirTransport`
/// in a `ThreadedTransport`) with logs compacted early, so that they are
/// rewritten many times while the parent reads. Commands: `edit <count> <ms
/// between>` (no answer), `stop` (stops editing, waits until the folder has
/// everything: `stopped fp= compactions=`), `quit` (`bye close=ok|<error>`).
fn writer() {
    let dir = PathBuf::from(env("BAE_MP_DIR"));
    let id = ClientId::new(&env("BAE_MP_ID")).unwrap();
    let who = author("user:writer");
    let mut rng = Rng::new(env("BAE_MP_SEED").parse().unwrap());
    let mut stage = Project::open(&dir).unwrap().stage;
    let folder = DirTransport::open(
        &dir,
        id.clone(),
        DirConfig {
            poll_interval: Duration::from_millis(10),
            compact_min_bytes: 8 * 1024,
            compact_ratio: 2,
            watch: false,
            ..DirConfig::default()
        },
    )
    .unwrap();
    let compactions = Arc::new(AtomicU64::new(0));
    let (wake, input) = input();
    let mut link = ThreadedTransport::spawn(
        Counted {
            inner: folder,
            compactions: compactions.clone(),
        },
        Duration::from_millis(5),
        move || {
            let _ = wake.send(Input::Wake);
        },
    );
    let mut config = SessionConfig::new(id);
    config.hello_interval = None;
    config.min_send_interval = Duration::from_millis(10);
    let mut session = SyncSession::new(config);
    reply("ready", "");
    let (mut schedule, mut n) = (Schedule::default(), 0);
    loop {
        for _ in 0..schedule.due(Instant::now()) {
            if rng.chance(70) {
                stage.set_edit_target(&SublayerId::root()).unwrap();
                let value = Value::Float(rng.below(1000) as f64);
                stage
                    .transact(&who, "drag", |tx| {
                        tx.apply(Op::SetValue {
                            path: p("/comps/main"),
                            attr: "bgColor".into(),
                            value: Some(value),
                        })
                    })
                    .unwrap();
            } else {
                random_edit_with(&mut stage, &who, &mut rng, "w", &mut n, false);
            }
        }
        if let Err(e) = session.pump(&mut stage, &mut link) {
            eprintln!("writer: {e}");
        }
        let (lines, eof) = commands(&input, schedule.wait());
        for line in lines {
            let words: Vec<&str> = line.split_whitespace().collect();
            match words.as_slice() {
                ["edit", count, ms] => schedule.start(
                    count.parse().unwrap(),
                    Duration::from_millis(ms.parse().unwrap()),
                ),
                ["stop"] => {
                    schedule.stop();
                    let deadline = Instant::now() + ANSWER;
                    loop {
                        session.pump(&mut stage, &mut link).unwrap();
                        session.flush(&stage, &mut link).unwrap();
                        if session.unsynced(&stage).is_empty() && link.backlog() == 0 {
                            break;
                        }
                        assert!(
                            Instant::now() < deadline,
                            "the folder did not get everything"
                        );
                        std::thread::sleep(Duration::from_millis(5));
                    }
                    reply(
                        "stopped",
                        &format!(
                            "fp={} compactions={}",
                            digest(&fingerprint(&stage)),
                            compactions.load(Ordering::Relaxed)
                        ),
                    );
                }
                ["quit"] => {
                    let closed = link.close();
                    reply(
                        "bye",
                        &format!(
                            "close={}",
                            closed
                                .map_or_else(|e| e.to_string().replace(' ', "_"), |_| "ok".into())
                        ),
                    );
                    return;
                }
                other => panic!("unknown command {other:?}"),
            }
        }
        if eof {
            return;
        }
    }
}

/// One process shares the folder and keeps editing, its log compacted again
/// and again; this one reads the folder over and over meanwhile. Every read
/// either succeeds with a consistent state (every claim met, nothing
/// skipped), never older than the one before, or says to try again
/// (`FolderBusy`); no other error. Once the writer stops and the folder has
/// everything, a read has exactly what the writer has, and the read leaves
/// the folder byte for byte as it was.
#[test]
fn a_reader_in_another_process_than_the_writer_sees_what_it_wrote() {
    let (_tmp, dir) = project_dir();
    let mut writer = Proc::spawn(
        ENTRY,
        "writer",
        "writer",
        &[
            ("BAE_MP_DIR", dir.display().to_string()),
            ("BAE_MP_ID", "writer".to_owned()),
            ("BAE_MP_SEED", "17".to_owned()),
        ],
    );
    writer.wait_for("ready", START);
    writer.send("edit 1500 2");
    let (mut reads, mut busy) = (0, 0);
    let mut last: Option<ProjectVersion> = None;
    let deadline = Instant::now() + Duration::from_secs(4);
    while Instant::now() < deadline {
        let mut stage = Project::open(&dir).unwrap().stage;
        match read_logs(&dir, &mut stage, None, None) {
            Ok(read) => {
                assert!(
                    read.incomplete.is_empty() && read.skipped.is_empty(),
                    "{read:?}"
                );
                let now = ProjectVersion::current(&stage);
                if let Some(before) = &last {
                    assert!(now.includes(before), "a read older than the one before");
                }
                last = Some(now);
                reads += 1;
            }
            Err(SyncError::FolderBusy(_)) => busy += 1,
            Err(e) => panic!("{e}"),
        }
    }
    assert!(reads > 0, "{busy} reads were busy, none succeeded");
    let stopped = writer.ask("stop", "stopped", ANSWER);
    assert!(
        field_u64(&stopped, "compactions") > 0,
        "the writer's log was rewritten while the folder was read: {stopped}"
    );

    let before = files(&dir);
    let mut stage = Project::open(&dir).unwrap().stage;
    let read = read_logs(&dir, &mut stage, None, None).unwrap();
    assert_eq!(files(&dir), before, "the folder is as it was");
    assert!(
        read.incomplete.is_empty() && read.skipped.is_empty(),
        "{read:?}"
    );
    assert_eq!(digest(&fingerprint(&stage)), field(&stopped, "fp"));
    eprintln!("{reads} reads, {busy} busy, {stopped}");
    let bye = writer.ask("quit", "bye", ANSWER);
    assert_eq!(field(&bye, "close"), "ok", "{bye}");
    writer.wait_exit(ANSWER);
}
