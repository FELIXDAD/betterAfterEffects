//! Branches (`docs/spec/sync.md` §5.7) through a running hub: a collaborator
//! on the main line gets a branch someone made, and the hub keeps it for
//! whoever joins after a restart.

mod common;

use std::sync::Arc;
use std::time::{Duration, Instant};

use bae_model::{AuthorId, Op, Stage, SublayerId, Value};
use bae_sync::{
    Backoff, ClientId, Connection, ConnectionConfig, History, Line, Lines, ProjectDocs,
    ProjectVersion, Target, fork,
};
use common::*;

const PROJECT: &str = "film";
const LONG: Duration = Duration::from_secs(30);

/// An app on one line of a project shared through the hub.
struct App {
    who: AuthorId,
    stage: Stage,
    line: Line,
    lines: Lines,
    history: History,
    conn: Connection,
}

impl App {
    fn join(addr: std::net::SocketAddr, id: &str, base: &[(SublayerId, Vec<u8>)]) -> App {
        let mut config = ConnectionConfig::new(ClientId::new(id).unwrap(), Arc::new(|| {}));
        config.backoff = Backoff {
            first: Duration::from_millis(100),
            max: Duration::from_secs(2),
            jitter: 0.0,
            ..Backoff::default()
        };
        let target = Target::Hub {
            url: url(addr, PROJECT),
            token: Some(WRITE.to_owned()),
        };
        App {
            who: author(&format!("user:{id}")),
            stage: client_stage(base),
            line: Line::Main,
            lines: Lines::new(),
            history: History::new(),
            conn: Connection::start(target, config),
        }
    }

    fn pump(&mut self) {
        let out = self.conn.pump(&mut ProjectDocs::with_lines(
            &mut self.stage,
            &mut self.history,
            &self.line,
            &mut self.lines,
        ));
        assert!(out.errors.is_empty(), "{:?}", out.errors);
        self.lines
            .refresh(&self.history, &self.line, &mut self.stage)
            .unwrap();
    }

    fn opacity(stage: &Stage) -> Option<Value> {
        stage
            .sublayer(&SublayerId::root())?
            .attr(&p(&format!("{LAYERS}/title")), "opacity")?
            .value
            .clone()
    }
}

fn wait(what: &str, apps: &mut [&mut App], mut done: impl FnMut(&[&mut App]) -> bool) {
    let deadline = Instant::now() + LONG;
    loop {
        for a in apps.iter_mut() {
            a.pump();
        }
        if done(apps) {
            return;
        }
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(2));
    }
}

#[test]
fn a_branch_travels_through_the_hub_and_stays_there() {
    let data = tempfile::tempdir().unwrap();
    let hub = start(config(data.path()));
    let base = base_snapshots();
    let mut a = App::join(hub.local_addr(), "alice", &base);
    let mut b = App::join(hub.local_addr(), "bob", &base);
    wait("both online", &mut [&mut a, &mut b], |apps| {
        apps.iter().all(|a| a.conn.is_online())
    });

    let version = ProjectVersion::current(&a.stage);
    let branch = a
        .history
        .create_branch(
            &a.who,
            "Client A",
            "",
            &Line::Main,
            None,
            &version,
            a.stage.layer_stack(),
        )
        .unwrap();
    let line = Line::Branch(branch.id);
    let forked = fork(&a.stage, &version, a.stage.layer_stack()).unwrap();
    a.lines.insert(line.clone(), forked);
    a.lines
        .switch(&mut a.stage, &mut a.line, &line, &a.history)
        .unwrap();
    a.stage.set_edit_target(&SublayerId::root()).unwrap();
    a.stage
        .transact(&a.who, "edit", |tx| {
            tx.apply(Op::SetValue {
                path: p(&format!("{LAYERS}/title")),
                attr: "opacity".into(),
                value: Some(Value::Float(20.0)),
            })
        })
        .unwrap();

    wait("the branch at Bob's", &mut [&mut a, &mut b], |apps| {
        apps[1]
            .lines
            .stage(&line)
            .is_some_and(|s| App::opacity(s) == Some(Value::Float(20.0)))
    });
    assert_eq!(App::opacity(&b.stage), None, "Bob stays on the main line");
    wait("synced", &mut [&mut a, &mut b], |apps| {
        apps.iter().all(|a| !a.conn.status().unsynced)
    });
    drop((a, b));

    // The hub kept it: someone joining after a restart gets it from the hub.
    hub.shutdown();
    let hub = start(config(data.path()));
    let mut c = App::join(hub.local_addr(), "carol", &base);
    wait("the branch at Carol's", &mut [&mut c], |apps| {
        apps[0].lines.lines().any(|l| *l == line)
    });
    c.lines
        .switch(&mut c.stage, &mut c.line, &line, &c.history)
        .unwrap();
    wait("its edit", &mut [&mut c], |apps| {
        App::opacity(&apps[0].stage) == Some(Value::Float(20.0))
    });
}

/// A branch deleted by someone on the hub leaves it (spec 5.7): the hub's
/// own log of it in its project directory is deleted, and after a restart
/// the hub does not load it (that nobody is sent it again:
/// `crates/bae-sync/tests/branches.rs`,
/// `a_branch_deleted_through_a_hub_leaves_it`). It used to stay in
/// the hub's documents, be sent again to every client after every `Hello`,
/// and come back with every restart.
#[test]
fn a_branch_deleted_through_the_hub_leaves_it() {
    let data = tempfile::tempdir().unwrap();
    let hub = start(config(data.path()));
    let base = base_snapshots();
    let mut a = App::join(hub.local_addr(), "alice", &base);
    let mut b = App::join(hub.local_addr(), "bob", &base);
    wait("both online", &mut [&mut a, &mut b], |apps| {
        apps.iter().all(|a| a.conn.is_online())
    });
    let version = ProjectVersion::current(&a.stage);
    let branch = a
        .history
        .create_branch(
            &a.who,
            "Client A",
            "",
            &Line::Main,
            None,
            &version,
            a.stage.layer_stack(),
        )
        .unwrap();
    let line = Line::Branch(branch.id.clone());
    let forked = fork(&a.stage, &version, a.stage.layer_stack()).unwrap();
    a.lines.insert(line.clone(), forked);
    let hub_log = config(data.path())
        .projects_dir()
        .join(PROJECT)
        .join("updates")
        .join(bae_sync::DocKey::in_line(&line, &SublayerId::root()).as_str())
        .join("hub.log");
    wait(
        "the branch at Bob's and saved",
        &mut [&mut a, &mut b],
        |apps| {
            apps[1].lines.stage(&line).is_some()
                && apps.iter().all(|a| !a.conn.status().unsynced)
                && hub_log.is_file()
        },
    );

    b.history.delete_branch(&branch.id, &b.who).unwrap();
    wait("deleted everywhere", &mut [&mut a, &mut b], |apps| {
        apps[0].lines.stage(&line).is_none() && !hub_log.exists()
    });
    drop((a, b));

    hub.shutdown();
    let hub = start(config(data.path()));
    let mut c = App::join(hub.local_addr(), "carol", &base);
    wait("carol synced", &mut [&mut c], |apps| {
        apps[0].conn.is_online() && !apps[0].conn.status().unsynced
    });
    let until = Instant::now() + Duration::from_secs(1);
    wait("a second", &mut [&mut c], |_| Instant::now() >= until);
    assert!(c.lines.stage(&line).is_none());
    assert!(!hub_log.exists(), "the restarted hub wrote it again");
    drop(hub);
}

/// A project whose layout someone published (spec 2.5, `History::layout`)
/// joined by a client that does not read it (an older BAE: a plain session
/// here): it syncs as before, without errors, and carries the layout along
/// in the history it saves.
#[test]
fn a_client_that_does_not_know_the_layout_joins_as_before() {
    let data = tempfile::tempdir().unwrap();
    let hub = start(config(data.path()));
    let base = base_snapshots();
    let mut a = App::join(hub.local_addr(), "alice", &base);
    let layout = bae_sync::Layout {
        layer_stack: a.stage.layer_stack().to_vec(),
        path_mappings: vec![bae_model::PathMapping {
            from: "Z:/".into(),
            to: "/Volumes/NAS/".into(),
        }],
    };
    a.history.set_layout(&a.who, &layout).unwrap();
    let mut b = App::join(hub.local_addr(), "bob", &base);
    wait(
        "bob has the project and its history",
        &mut [&mut a, &mut b],
        |apps| apps[1].history.layout().is_some() && !apps[0].conn.status().unsynced,
    );
    assert_eq!(b.history.layout(), Some(layout));
}

/// Where a sublayer made while shared goes (`History::placements`, spec
/// 2.5) is in the history: a client that does not read it (an older BAE)
/// syncs as before, with no error, and passes it on untouched; so does the
/// hub.
#[test]
fn a_client_that_does_not_know_placements_syncs_as_before() {
    let data = tempfile::tempdir().unwrap();
    let hub = start(config(data.path()));
    let base = base_snapshots();
    let mut a = App::join(hub.local_addr(), "alice", &base);
    let made = SublayerId::new("anim/new").unwrap();
    a.stage.create_sublayer(made.clone(), 0).unwrap();
    let below = a.stage.layer_stack().get(1).cloned();
    assert!(
        a.history
            .place(&a.who, &made, None, below.as_ref())
            .unwrap()
    );
    let placements = a.history.placements();
    let mut b = App::join(hub.local_addr(), "bob", &base);
    wait("bob has the history", &mut [&mut a, &mut b], |apps| {
        !apps[1].history.placements().is_empty() && !apps[0].conn.status().unsynced
    });
    assert_eq!(b.history.placements(), placements);
    b.history.set_name(&b.who, Some("Bob")).unwrap();
    wait("alice has bob's name", &mut [&mut a, &mut b], |apps| {
        apps[0].history.name_of(&apps[1].who).is_some()
    });
    assert_eq!(a.history.placements(), placements);
}
