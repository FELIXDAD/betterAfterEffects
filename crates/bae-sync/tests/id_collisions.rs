//! Sublayer and client IDs as file names in a shared folder (spec 4.1):
//! macOS, Windows and most SMB shares ignore case and the Unicode
//! normalization form in file names, and Windows takes some names for
//! devices.

mod common;

use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use bae_model::project::Project;
use bae_model::{AuthorId, Op, Specifier, Stage, Sublayer, SublayerId};
use bae_sync::{ClientId, DirConfig, DirTransport, DocKey, SessionConfig, SyncSession};
use common::*;

fn project_dir() -> (tempfile::TempDir, PathBuf) {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("Film.bae");
    let base = base_snapshots();
    let mut project = Project::from_stage(client_stage(&base));
    project.save_as_folder(&dir).unwrap();
    (tmp, dir)
}

struct Client {
    stage: Stage,
    session: SyncSession,
    dir: DirTransport,
    who: AuthorId,
}

impl Client {
    fn open(project: &Path, id: &str) -> Self {
        let mut config = SessionConfig::new(ClientId::new(id).unwrap());
        config.hello_interval = None;
        let folder = DirConfig {
            poll_interval: Duration::ZERO,
            watch: false,
            ..DirConfig::default()
        };
        Client {
            stage: Project::open(project).unwrap().stage,
            session: SyncSession::new(config),
            dir: DirTransport::open(project, ClientId::new(id).unwrap(), folder).unwrap(),
            who: author(&format!("user:{id}")),
        }
    }

    /// One pump; sublayers someone made are added as the app adds them,
    /// except one that would share the files of one we have.
    fn pump(&mut self) {
        let out = self.session.pump(&mut self.stage, &mut self.dir).unwrap();
        assert!(out.errors.is_empty(), "{:?}", out.errors);
        for doc in &out.unknown_docs {
            if let DocKey::Sublayer(id) = doc
                && self.stage.sublayer_sharing_files(id).is_none()
            {
                let at = bae_sync::arriving_sublayer_index(&self.stage, id);
                self.stage
                    .insert_sublayer(Sublayer::new(id.clone()), at)
                    .unwrap();
            }
        }
    }

    /// Make `prim` in `layer`, creating the layer first if need be.
    fn make(&mut self, layer: &SublayerId, prim: &str) {
        if self.stage.sublayer(layer).is_none() {
            self.stage.create_sublayer(layer.clone(), 0).unwrap();
        }
        self.stage.set_edit_target(layer).unwrap();
        self.stage
            .transact(&self.who, "edit", |tx| {
                tx.apply(Op::CreatePrim {
                    path: p(prim),
                    specifier: Specifier::Def,
                    prim_type: None,
                    index: None,
                })
            })
            .unwrap();
    }

    fn has(&self, layer: &SublayerId, prim: &str) -> bool {
        self.stage
            .sublayer(layer)
            .is_some_and(|l| l.has_spec(&p(prim)))
    }
}

/// Every file under `dir`, relative to it.
fn files(dir: &Path) -> Vec<String> {
    let mut out = Vec::new();
    let mut todo = vec![dir.to_owned()];
    while let Some(d) = todo.pop() {
        for e in fs::read_dir(&d).unwrap().flatten() {
            let path = e.path();
            if path.is_dir() {
                todo.push(path);
            } else {
                out.push(path.strip_prefix(dir).unwrap().display().to_string());
            }
        }
    }
    out.sort();
    out
}

/// Alice and Bob each make a sublayer, `agent/Claude` and `agent/claude`:
/// where file names ignore case (this folder on macOS and Windows) their
/// logs share one folder, listed with the spelling it was made with. Each
/// keeps their own layer and their log; neither log is set aside as damaged
/// (Bob's was, again on every write, and his edits were then in no file); a
/// reader adds one layer and says which one it left out; after a restart
/// Bob goes on appending to his log.
#[test]
fn sublayers_named_alike_on_two_machines_keep_their_logs() {
    let (_tmp, dir) = project_dir();
    let (upper, lower) = (sl("agent/Claude"), sl("agent/claude"));
    let mut a = Client::open(&dir, "alice");
    let mut b = Client::open(&dir, "bob");
    a.pump();
    b.pump();
    a.make(&upper, "/a1");
    a.pump();
    b.make(&lower, "/b1");
    for _ in 0..5 {
        a.pump();
        b.pump();
    }
    a.make(&upper, "/a2");
    b.make(&lower, "/b2");
    for _ in 0..5 {
        a.pump();
        b.pump();
    }
    assert_eq!(a.stage.layer_stack()[0], upper);
    assert_eq!(b.stage.layer_stack()[0], lower);
    assert!(a.stage.sublayer(&lower).is_none());
    assert!(b.stage.sublayer(&upper).is_none());
    for c in [&a, &b] {
        assert_eq!(c.dir.stats().repairs, 0);
        assert!(c.dir.last_error().is_none(), "{:?}", c.dir.last_error());
    }
    let listed = files(&dir.join("updates"));
    assert!(!listed.iter().any(|f| f.contains("corrupt")), "{listed:?}");

    // A reader takes the one it reads first, and names the other.
    let mut stage = Project::open(&dir).unwrap().stage;
    let read = bae_sync::read_logs(&dir, &mut stage, None, None).unwrap();
    assert_eq!(read.added_sublayers.len(), 1, "{read:?}");
    let added = read.added_sublayers[0].clone();
    let other = if added == upper { &lower } else { &upper };
    assert_eq!(read.not_added, [(other.clone(), added.clone())]);
    let (one, two) = if added == upper {
        ("/a1", "/a2")
    } else {
        ("/b1", "/b2")
    };
    let layer = stage.sublayer(&added).unwrap();
    assert!(layer.has_spec(&p(one)) && layer.has_spec(&p(two)));

    // Bob restarts: his log is his, under whichever spelling it is listed.
    drop(b);
    let mut b = Client::open(&dir, "bob");
    b.stage.create_sublayer(lower.clone(), 0).unwrap();
    b.pump();
    b.make(&lower, "/b3");
    b.pump();
    b.pump();
    assert_eq!(b.dir.stats().repairs, 0);
    let listed = files(&dir.join("updates"));
    assert!(!listed.iter().any(|f| f.contains("corrupt")), "{listed:?}");
    assert!(b.has(&lower, "/b1") && b.has(&lower, "/b3"));
}

#[test]
fn client_ids_named_like_windows_devices_are_refused() {
    for bad in ["nul", "CON", "aux", "prn", "com1", "LPT9"] {
        assert!(ClientId::new(bad).is_err(), "{bad}");
    }
    for ok in ["console", "nul2", "com10", "alice", "hub"] {
        assert!(ClientId::new(ok).is_ok(), "{ok}");
    }
}
