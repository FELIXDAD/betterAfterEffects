//! A member who may only read a shared project (a hub's read-only token, a
//! shared folder they cannot write: `Access::Read`) cannot change it from
//! the app: no edit, undo or redo, no named version, branch or automatic
//! snapshot (#737 E, #892 4; spec 7.5). What they do could never reach the
//! others, so it would only be lost.

use std::sync::Arc;
use std::time::{Duration, Instant};

use bae_sync::{Access, ClientId, Line};
use bae_ui::Invocation;
use bae_ui::action::ids;

use crate::document::{Document, Outcome};

const LONG: Duration = Duration::from_secs(60);
const WRITE: &str = "writer-token-0123456789";
const READ: &str = "reader-token-0123456789";

fn create(doc: &mut Document, path: &str) -> Outcome {
    doc.run(&Invocation::with_params(
        "prim.create",
        serde_json::json!({ "path": path, "prim_type": "Comp" }),
    ))
}

fn has(doc: &Document, path: &str) -> bool {
    doc.stage().prim(&path.parse().unwrap()).is_some()
}

fn access(doc: &Document) -> Option<Access> {
    doc.sharing()
        .and_then(|s| s.connection())
        .map(|c| c.status().access)
}

fn online(doc: &Document) -> bool {
    doc.sharing()
        .and_then(|s| s.connection())
        .is_some_and(|c| c.is_online())
}

/// Pump both until `done` (a minute at most). A minute is no slow machine
/// but a state never reached: the message then says where each stands.
fn pump_until(a: &mut Document, b: &mut Document, done: impl Fn(&Document, &Document) -> bool) {
    let deadline = Instant::now() + LONG;
    let failed = |doc: &Document| {
        doc.sharing()
            .and_then(|s| s.connection())
            .is_some_and(|c| matches!(c.status().state, bae_sync::ConnectionState::Failed { .. }))
    };
    while !done(a, b) {
        // A failed link tries again only after `Backoff::failed_retry` (a
        // minute): say so now rather than at the deadline.
        assert!(
            Instant::now() < deadline && !failed(a) && !failed(b),
            "the shared documents never got there:\n  {}\n  {}",
            describe("first", a),
            describe("second", b)
        );
        a.pump_sync();
        b.pump_sync();
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// Where a shared document stands: its link's state and access, what went
/// over it, and what of the project it has.
fn describe(name: &str, doc: &Document) -> String {
    let link = doc.sharing().and_then(|s| s.connection());
    let state = match (doc.sharing(), link) {
        (None, _) => "not shared".to_owned(),
        (Some(_), None) => "working offline".to_owned(),
        (Some(_), Some(c)) => format!("{:?}", c.status().state),
    };
    let traffic = link.map(|c| {
        let stats = c.session().stats();
        format!(
            "{} B in, {} B out, {} attempts",
            stats.bytes_received,
            stats.bytes_sent,
            c.connect_attempts()
        )
    });
    let stage = doc.stage();
    let layers: Vec<String> = stage
        .layer_stack()
        .iter()
        .filter_map(|id| Some(format!("{id} {:?}", stage.sublayer(id)?.version())))
        .collect();
    format!(
        "{name}: {state}, access {:?}, unsynced {:?}, {}, /Comp1 {}, named versions {}, layers {layers:?}",
        access(doc),
        link.map(|c| c.status().unsynced),
        traffic.unwrap_or_default(),
        has(doc, "/Comp1"),
        doc.versions()
            .lock()
            .history
            .named_checkpoints(&Line::Main)
            .len(),
    )
}

/// A hub with a token that may write and one that may only read.
fn hub(data: &std::path::Path) -> bae_hub::RunningHub {
    let mut config = bae_hub::HubConfig::new(data);
    config.listen = std::net::SocketAddr::from(([127, 0, 0, 1], 0));
    config.tokens = [
        ("writer", WRITE, bae_hub::Access::Write),
        ("reader", READ, bae_hub::Access::Read),
    ]
    .map(|(name, token, access)| bae_hub::TokenConfig {
        name: name.into(),
        token: token.into(),
        access,
        projects: None,
    })
    .into();
    bae_hub::start(config).unwrap()
}

fn join(doc: &mut Document, hub: &bae_hub::RunningHub, client: &str, token: &str) {
    doc.share_hub(
        &hub.local_addr().to_string(),
        "film",
        Some(token.to_owned()),
        ClientId::new(client).unwrap(),
        Arc::new(|| {}),
    );
}

/// Alice may write and made the project (a comp, a named version, a
/// branch); Bob may only read and has all of it.
fn alice_and_bob(hub: &bae_hub::RunningHub) -> (Document, Document) {
    let mut alice = Document::new(None);
    assert!(matches!(create(&mut alice, "/Comp1"), Outcome::Changed));
    alice.create_version("Cut 1", "").unwrap();
    join(&mut alice, hub, "alice", WRITE);
    // The project is on the hub once Alice is online. A read-only token
    // cannot make it: Bob joining before that gets "no such project" and
    // tries again only after `Backoff::failed_retry` (a minute), which a
    // slow machine took past the deadline (Windows CI).
    let mut idle = Document::new(None);
    pump_until(&mut alice, &mut idle, |a, _| online(a));
    let mut bob = Document::new(None);
    join(&mut bob, hub, "bob", READ);
    pump_until(&mut alice, &mut bob, |a, b| {
        online(a)
            && online(b)
            && access(b) == Some(Access::Read)
            && has(b, "/Comp1")
            && b.versions()
                .lock()
                .history
                .named_checkpoints(&Line::Main)
                .len()
                == 1
    });
    (alice, bob)
}

fn stop(doc: &mut Document) {
    doc.stop_sharing();
    let deadline = Instant::now() + Duration::from_secs(10);
    doc.wait_own_link(deadline);
    doc.wait_other_links(deadline);
}

/// No edit, undo or redo; nothing is left unsaved. Working offline keeps
/// what the hub said (an edit made then could not be sent either).
#[test]
fn a_read_only_member_cannot_edit_undo_or_redo() {
    let data = tempfile::tempdir().unwrap();
    let hub = hub(data.path());
    let (mut alice, mut bob) = alice_and_bob(&hub);
    assert!(matches!(create(&mut bob, "/Mine"), Outcome::ReadOnly));
    assert!(!has(&bob, "/Mine"));
    for id in [ids::UNDO, ids::REDO] {
        assert!(matches!(bob.run(&Invocation::new(id)), Outcome::ReadOnly));
    }
    assert!(!bob.is_dirty());

    bob.work_offline();
    assert!(matches!(create(&mut bob, "/Offline"), Outcome::ReadOnly));
    bob.work_online();
    assert!(matches!(create(&mut bob, "/Again"), Outcome::ReadOnly));
    assert!(!bob.is_dirty());

    // Alice's edits still come in.
    assert!(matches!(create(&mut alice, "/Comp2"), Outcome::Changed));
    pump_until(&mut alice, &mut bob, |_, b| online(b) && has(b, "/Comp2"));
    assert!(matches!(create(&mut bob, "/Mine"), Outcome::ReadOnly));
    stop(&mut alice);
    // Not shared any more: the project is Bob's own copy.
    stop(&mut bob);
    assert!(matches!(create(&mut bob, "/Mine"), Outcome::Changed));
}

/// Named versions and branches are the project's too: none is made,
/// renamed, deleted, restored or merged; looking at one is fine.
#[test]
fn a_read_only_member_cannot_change_versions_or_branches() {
    let data = tempfile::tempdir().unwrap();
    let hub = hub(data.path());
    let (mut alice, mut bob) = alice_and_bob(&hub);
    let branch = match alice.create_branch("Client", "", None).unwrap() {
        Line::Branch(id) => id,
        Line::Main => unreachable!(),
    };
    alice.switch_line(&Line::Main).unwrap();
    pump_until(&mut alice, &mut bob, |_, b| {
        b.versions().lock().history.branch(&branch).is_some()
    });
    let before = bob.versions().lock().history.version();
    let cut = bob.versions().lock().history.named_checkpoints(&Line::Main)[0].clone();

    assert!(bob.create_version("Mine", "").is_err());
    assert!(bob.rename_version(&cut.id, "Renamed", "").is_err());
    assert!(bob.delete_version(&cut.id).is_err());
    assert!(bob.restore_version(&cut.id).is_err());
    let comp = "/Comp1".parse().unwrap();
    assert!(bob.restore_layer(&cut.id, &comp, "Comp1").is_err());
    assert!(bob.create_branch("Mine", "", None).is_err());
    assert!(bob.rename_branch(&branch, "Renamed", "").is_err());
    assert!(bob.delete_branch(&branch).is_err());
    assert_eq!(bob.versions().lock().history.version(), before);
    assert_eq!(bob.line(), Line::Main);
    assert!(!bob.is_dirty());

    bob.view_version(&cut.id, "Cut 1").unwrap();
    bob.return_to_current();
    stop(&mut alice);
    stop(&mut bob);
}

/// #892 4: a read-only member makes no automatic snapshots (they could not
/// be sent, and the project would stay unsaved for good).
#[test]
fn a_read_only_member_makes_no_automatic_snapshots() {
    let data = tempfile::tempdir().unwrap();
    let hub = hub(data.path());
    let (mut alice, mut bob) = alice_and_bob(&hub);
    bob.versions().lock().auto.interval = Duration::ZERO;
    bob.tick_versions(Instant::now());
    assert!(matches!(create(&mut alice, "/Comp2"), Outcome::Changed));
    pump_until(&mut alice, &mut bob, |_, b| has(b, "/Comp2"));
    bob.tick_versions(Instant::now());
    assert!(
        bob.versions()
            .lock()
            .history
            .auto_snapshots(&Line::Main)
            .is_empty()
    );
    for _ in 0..20 {
        bob.pump_sync();
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(!bob.is_dirty(), "{}", bob.title());
    stop(&mut alice);
    stop(&mut bob);
}

/// Scripts still run for a read-only member (a ScriptUI window must still
/// close, a script may only look): one that only reads gets its answer,
/// one that writes stops at the first write and changes nothing.
#[test]
fn a_read_only_member_runs_scripts_that_only_read() {
    let data = tempfile::tempdir().unwrap();
    let hub = hub(data.path());
    let (mut alice, mut bob) = alice_and_bob(&hub);
    let mut builder = bae_app::AppBuilder::new();
    builder.add_module(bae_ui_motion::MotionUiModule);
    let app = builder.build();
    bob.add_module_commands(&app);
    let script = |source: &str| {
        Invocation::with_params(
            bae_script::RUN_SCRIPT,
            serde_json::json!({ "source": source }),
        )
    };
    let comps = bae_motion::query::comps(bob.stage());
    let (outcome, report) = bob.run_with_output(&script("app.project.numItems"));
    assert!(matches!(outcome, Outcome::Unchanged), "{outcome:?}");
    assert!(report["error"].is_null(), "{report}");
    let (outcome, report) = bob.run_with_output(&script(
        "app.project.items.addComp('Mine', 64, 64, 1, 1, 24)",
    ));
    assert!(
        matches!(outcome, Outcome::Unchanged | Outcome::ReadOnly),
        "{outcome:?}"
    );
    assert!(
        report.is_null() || !report["error"].is_null(),
        "the write went through: {report}"
    );
    assert_eq!(bae_motion::query::comps(bob.stage()), comps);
    assert!(!bob.is_dirty());
    stop(&mut alice);
    stop(&mut bob);
}

/// The toolbar says "Read-only" whatever the link's state (offline too),
/// and Edit ▸ Undo / Redo are greyed: steps made before the project became
/// read-only cannot be undone either.
#[test]
fn a_read_only_project_says_so_and_greys_undo() {
    let data = tempfile::tempdir().unwrap();
    let hub = hub(data.path());
    let (mut alice, _) = alice_and_bob(&hub);
    let mut bob = Document::new(None);
    assert!(matches!(create(&mut bob, "/Mine"), Outcome::Changed));
    assert!(bob.undo_state().0.is_some());
    join(&mut bob, &hub, "bob", READ);
    let mut idle = Document::new(None);
    pump_until(&mut bob, &mut idle, |b, _| {
        online(b) && access(b) == Some(Access::Read)
    });
    assert!(bob.read_only());
    assert_eq!(bob.undo_state(), (None, None));

    let view = |doc: &Document| crate::collab::sync_view(doc).unwrap();
    let online_view = view(&bob);
    let (line, _) = crate::collab::status_line(online_view.status.as_ref().unwrap(), true);
    assert_eq!(
        crate::collab::read_only_text(&online_view, line.clone()),
        line,
        "\"Shared (read-only)\" says it already"
    );
    bob.work_offline();
    let offline = crate::collab::read_only_text(&view(&bob), "Working Offline".into());
    assert_eq!(offline, "Read-only · Working Offline");
    let writer = crate::collab::read_only_text(&view(&alice), "Shared".into());
    assert_eq!(writer, "Shared");
    stop(&mut alice);
    stop(&mut bob);
}

/// The name one goes by is written to the project's history by those who
/// may write it only (#1158): Bob's stays his, in nobody's history.
#[test]
fn a_read_only_member_writes_no_name() {
    let data = tempfile::tempdir().unwrap();
    let hub = hub(data.path());
    let (mut alice, mut bob) = alice_and_bob(&hub);
    bob.set_display_name("Alex");
    // Bob pumps while online, read-only, until Alice's next edit is his.
    assert!(matches!(create(&mut alice, "/Comp2"), Outcome::Changed));
    pump_until(&mut alice, &mut bob, |_, b| online(b) && has(b, "/Comp2"));
    for _ in 0..20 {
        alice.pump_sync();
        bob.pump_sync();
        std::thread::sleep(Duration::from_millis(10));
    }
    for doc in [&alice, &bob] {
        assert!(doc.versions().lock().history.names().is_empty());
    }
    assert!(!bob.is_dirty());
    stop(&mut alice);
    stop(&mut bob);
}
