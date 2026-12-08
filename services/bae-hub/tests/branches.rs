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
