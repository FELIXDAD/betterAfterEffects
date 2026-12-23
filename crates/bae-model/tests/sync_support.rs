//! Interfaces bae-sync relies on (requests from workstream 09).

use std::sync::{Arc, Mutex};

use bae_model::{
    AuthorId, Change, CommandRegistry, EventOrigin, ModelError, PrimPath, Stage, StageEvent,
    Sublayer, SublayerId,
};
use serde_json::json;

fn p(s: &str) -> PrimPath {
    PrimPath::new(s).unwrap()
}

fn run(reg: &CommandRegistry, stage: &mut Stage, id: &str, params: serde_json::Value) {
    reg.execute(stage, &AuthorId::new("user:a").unwrap(), id, params)
        .unwrap();
}

#[test]
fn batch_import_rebuilds_once_and_emits_one_event() {
    let reg = CommandRegistry::with_builtins();
    let root = SublayerId::root();
    let mut a = Stage::new();
    run(
        &reg,
        &mut a,
        "prim.create",
        json!({"path": "/comps", "prim_type": "Folder"}),
    );
    let base = a.sublayer(&root).unwrap().export_snapshot().unwrap();
    let mut b =
        Stage::from_sublayers(vec![Sublayer::from_snapshot(root.clone(), &base).unwrap()]).unwrap();

    // Three separate small updates from A, as a hub would deliver them.
    let mut blobs = Vec::new();
    for name in ["one", "two", "three"] {
        let v = a.sublayer(&root).unwrap().version();
        run(
            &reg,
            &mut a,
            "prim.create",
            json!({"path": format!("/comps/{name}"), "prim_type": "Comp"}),
        );
        blobs.push(a.sublayer(&root).unwrap().export_updates(&v).unwrap());
    }
    let events: Arc<Mutex<Vec<StageEvent>>> = Arc::default();
    let sink = events.clone();
    b.subscribe(move |e| sink.lock().unwrap().push(e.clone()));

    let ev = b.import_updates_batch(&root, &blobs).unwrap();
    assert_eq!(ev.origin, EventOrigin::Remote);
    assert_eq!(events.lock().unwrap().len(), 1);
    let created: Vec<&str> = ev
        .changes
        .iter()
        .filter_map(|c| match c {
            Change::PrimCreated { path } => Some(path.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(created.len(), 3, "{created:?}");
    assert_eq!(b.children(&p("/comps")).len(), 3);
}

#[test]
fn tree_nodes_map_to_paths_and_commits_carry_timestamps() {
    let reg = CommandRegistry::with_builtins();
    let mut s = Stage::new();
    run(
        &reg,
        &mut s,
        "prim.create",
        json!({"path": "/comps", "prim_type": "Folder"}),
    );
    run(
        &reg,
        &mut s,
        "prim.create",
        json!({"path": "/comps/main", "prim_type": "Comp"}),
    );
    let layer = s.sublayer(&SublayerId::root()).unwrap();
    let id = layer.node_id(&p("/comps/main")).unwrap();
    assert_eq!(layer.node_path(id), Some(&p("/comps/main")));

    run(
        &reg,
        &mut s,
        "prim.rename",
        json!({"path": "/comps/main", "name": "hero"}),
    );
    let layer = s.sublayer(&SublayerId::root()).unwrap();
    assert_eq!(
        layer.node_path(id),
        Some(&p("/comps/hero")),
        "node id is stable across renames"
    );

    let doc = layer.doc();
    let last = doc.oplog_frontiers().iter().next().expect("has history");
    let change = doc.get_change(last).expect("change meta");
    assert!(change.timestamp > 0, "commit timestamps are recorded");
}

#[test]
fn sublayer_ids_differing_only_in_case_are_rejected() {
    let mut s = Stage::new();
    s.create_sublayer(SublayerId::new("anim").unwrap(), 0)
        .unwrap();
    let err = s
        .create_sublayer(SublayerId::new("Anim").unwrap(), 0)
        .unwrap_err();
    assert!(matches!(err, ModelError::SublayerExists(_)), "{err}");
    let err = Stage::from_sublayers(vec![
        Sublayer::new(SublayerId::new("Root").unwrap()),
        Sublayer::new(SublayerId::root()),
    ])
    .unwrap_err();
    assert!(matches!(err, ModelError::SublayerExists(_)), "{err}");
}

#[test]
fn stage_can_be_shared_across_threads() {
    fn assert_send_sync<T: Send + Sync>() {}
    assert_send_sync::<Stage>();
    assert_send_sync::<Sublayer>();

    // Parallel read-only evaluation over one stage.
    let reg = CommandRegistry::with_builtins();
    let mut s = Stage::new();
    run(
        &reg,
        &mut s,
        "prim.create",
        json!({"path": "/comps", "prim_type": "Folder"}),
    );
    for i in 0..8 {
        run(
            &reg,
            &mut s,
            "prim.create",
            json!({"path": format!("/comps/c{i}"), "prim_type": "Comp"}),
        );
    }
    let stage = &s;
    let counts: Vec<usize> = std::thread::scope(|scope| {
        let handles: Vec<_> = (0..4)
            .map(|_| scope.spawn(move || stage.traverse().len()))
            .collect();
        handles.into_iter().map(|h| h.join().unwrap()).collect()
    });
    assert!(counts.iter().all(|&n| n == 9), "{counts:?}");
}

/// Two people each make a layer at once in a shared project: both get AE
/// id 1. After their edits meet, both machines resolve the clash the same
/// way (the older node keeps 1, the other takes 2), with no further edit;
/// a layer made after that takes 3.
#[test]
fn layers_made_at_once_on_two_machines_get_distinct_ae_ids() {
    let reg = CommandRegistry::with_builtins();
    let root = SublayerId::root();
    let mut a = Stage::new();
    for (path, t) in [
        ("/comps", "Folder"),
        ("/comps/main", "Comp"),
        ("/comps/main/layers", "Folder"),
    ] {
        run(
            &reg,
            &mut a,
            "prim.create",
            json!({"path": path, "prim_type": t}),
        );
    }
    let base = a.sublayer(&root).unwrap().export_snapshot().unwrap();
    let mut b =
        Stage::from_sublayers(vec![Sublayer::from_snapshot(root.clone(), &base).unwrap()]).unwrap();
    let (va, vb) = (
        a.sublayer(&root).unwrap().version(),
        b.sublayer(&root).unwrap().version(),
    );
    for (stage, name) in [(&mut a, "from_a"), (&mut b, "from_b")] {
        run(
            &reg,
            stage,
            "prim.create",
            json!({"path": format!("/comps/main/layers/{name}"), "prim_type": "Layer"}),
        );
    }
    let (la, lb) = (
        p("/comps/main/layers/from_a"),
        p("/comps/main/layers/from_b"),
    );
    // The comp is 1 (items and layers share AE's count).
    assert_eq!((a.ae_id(&la), b.ae_id(&lb)), (Some(2), Some(2)));
    let to_b = a.sublayer(&root).unwrap().export_updates(&va).unwrap();
    let to_a = b.sublayer(&root).unwrap().export_updates(&vb).unwrap();
    a.import_updates_batch(&root, &[to_a]).unwrap();
    b.import_updates_batch(&root, &[to_b]).unwrap();
    let ids = |s: &Stage| (s.ae_id(&la).unwrap(), s.ae_id(&lb).unwrap());
    assert_eq!(ids(&a), ids(&b));
    let (x, y) = ids(&a);
    assert_eq!((x.min(y), x.max(y)), (2, 3));
    run(
        &reg,
        &mut a,
        "prim.create",
        json!({"path": "/comps/main/layers/later", "prim_type": "Layer"}),
    );
    assert_eq!(a.ae_id(&p("/comps/main/layers/later")), Some(4));
}

/// Comps (project items) made at once on two machines: the same clash rule
/// as layers, the same result on both.
#[test]
fn comps_made_at_once_on_two_machines_get_distinct_ae_ids() {
    let reg = CommandRegistry::with_builtins();
    let root = SublayerId::root();
    let mut a = Stage::new();
    run(
        &reg,
        &mut a,
        "prim.create",
        json!({"path": "/comps", "prim_type": "Folder"}),
    );
    let base = a.sublayer(&root).unwrap().export_snapshot().unwrap();
    let mut b =
        Stage::from_sublayers(vec![Sublayer::from_snapshot(root.clone(), &base).unwrap()]).unwrap();
    let (va, vb) = (
        a.sublayer(&root).unwrap().version(),
        b.sublayer(&root).unwrap().version(),
    );
    for (stage, name) in [(&mut a, "from_a"), (&mut b, "from_b")] {
        run(
            &reg,
            stage,
            "prim.create",
            json!({"path": format!("/comps/{name}"), "prim_type": "Comp"}),
        );
    }
    let (ca, cb) = (p("/comps/from_a"), p("/comps/from_b"));
    assert_eq!((a.ae_id(&ca), b.ae_id(&cb)), (Some(1), Some(1)));
    let to_b = a.sublayer(&root).unwrap().export_updates(&va).unwrap();
    let to_a = b.sublayer(&root).unwrap().export_updates(&vb).unwrap();
    a.import_updates_batch(&root, &[to_a]).unwrap();
    b.import_updates_batch(&root, &[to_b]).unwrap();
    let ids = |s: &Stage| (s.ae_id(&ca).unwrap(), s.ae_id(&cb).unwrap());
    assert_eq!(ids(&a), ids(&b));
    let (x, y) = ids(&a);
    assert_eq!((x.min(y), x.max(y)), (1, 2));
    // What scripts and plug-ins see is the same id.
    assert_eq!(a.persistent_id(&ca), b.persistent_id(&ca));
}

/// Two clients of one root sublayer, `/f` holding `x`, `w`, `l`, `y` where
/// `w` (by b) and `l` (by a) went in at the same place at once, so they share
/// a fractional index, `l` after `w`.
fn siblings_sharing_a_position() -> (CommandRegistry, Stage, Stage) {
    let reg = CommandRegistry::with_builtins();
    let root = SublayerId::root();
    let mut a = Stage::new();
    for (path, prim_type) in [
        ("/f", "Folder"),
        ("/g", "Folder"),
        ("/f/x", "Folder"),
        ("/f/y", "Folder"),
    ] {
        run(
            &reg,
            &mut a,
            "prim.create",
            json!({"path": path, "prim_type": prim_type}),
        );
    }
    let base = a.sublayer(&root).unwrap().export_snapshot().unwrap();
    let mut b =
        Stage::from_sublayers(vec![Sublayer::from_snapshot(root.clone(), &base).unwrap()]).unwrap();
    let (va, vb) = versions(&a, &b);
    run(
        &reg,
        &mut b,
        "prim.create",
        json!({"path": "/f/w", "prim_type": "Folder", "index": 1}),
    );
    // Later ops sort later among equal positions.
    for i in 0..3 {
        run(
            &reg,
            &mut a,
            "prim.create",
            json!({"path": format!("/g/a{i}"), "prim_type": "Folder"}),
        );
    }
    run(
        &reg,
        &mut a,
        "prim.create",
        json!({"path": "/f/l", "prim_type": "Folder", "index": 1}),
    );
    exchange(&mut a, &mut b, &va, &vb);
    assert_eq!(names(&a, "/f"), ["x", "w", "l", "y"]);
    assert_eq!(names(&b, "/f"), ["x", "w", "l", "y"]);
    (reg, a, b)
}

fn versions(
    a: &Stage,
    b: &Stage,
) -> (
    bae_model::loro::VersionVector,
    bae_model::loro::VersionVector,
) {
    let root = SublayerId::root();
    (
        a.sublayer(&root).unwrap().version(),
        b.sublayer(&root).unwrap().version(),
    )
}

/// Each side imports what the other made since `va` / `vb`; the events, a's
/// first.
fn exchange(
    a: &mut Stage,
    b: &mut Stage,
    va: &bae_model::loro::VersionVector,
    vb: &bae_model::loro::VersionVector,
) -> (StageEvent, StageEvent) {
    let root = SublayerId::root();
    let from_a = a.sublayer(&root).unwrap().export_updates(vb).unwrap();
    let from_b = b.sublayer(&root).unwrap().export_updates(va).unwrap();
    (
        a.import_updates(&root, &from_b).unwrap(),
        b.import_updates(&root, &from_a).unwrap(),
    )
}

fn names(s: &Stage, parent: &str) -> Vec<String> {
    s.children(&p(parent))
        .iter()
        .map(|c| c.name().to_owned())
        .collect()
}

fn mentions(e: &StageEvent, path: &str) -> bool {
    e.changes.iter().any(|c| format!("{c:?}").contains(path))
}

/// Another order of the same siblings (layers one above the other) is a
/// change like any other: a picture made with the old one is out of date.
#[test]
fn another_order_of_siblings_is_told() {
    let (reg, mut a, mut b) = siblings_sharing_a_position();
    let (va, vb) = versions(&a, &b);
    run(
        &reg,
        &mut a,
        "prim.move",
        json!({"from": "/f/y", "to": "/f/y", "index": 0}),
    );
    let (_, eb) = exchange(&mut a, &mut b, &va, &vb);
    assert_eq!(names(&b, "/f"), ["y", "x", "w", "l"]);
    assert!(mentions(&eb, "/f/y"), "{:?}", eb.changes);
    assert!(!mentions(&eb, "/g"), "{:?}", eb.changes);
}

/// #1244: b inserts between `w` and `l` without having seen a's delete of
/// `l`. Loro gives `l` a new position for that (a move), and a move made
/// later wins over the delete: `l` came back on both sides, with everything
/// below it, though b never touched it. a deletes it again on import.
#[test]
fn a_delete_stays_when_someone_inserts_next_to_the_prim_at_once() {
    let (reg, mut a, mut b) = siblings_sharing_a_position();
    let (va, vb) = versions(&a, &b);
    run(&reg, &mut a, "prim.delete", json!({"path": "/f/l"}));
    for i in 0..30 {
        run(
            &reg,
            &mut b,
            "prim.create",
            json!({"path": format!("/g/b{i}"), "prim_type": "Folder"}),
        );
    }
    run(
        &reg,
        &mut b,
        "prim.create",
        json!({"path": "/f/z", "prim_type": "Folder", "index": 2}),
    );
    let (ea, eb) = exchange(&mut a, &mut b, &va, &vb);
    assert_eq!(names(&a, "/f"), ["x", "w", "z", "y"]);
    assert!(!mentions(&ea, "/f/l"), "{:?}", ea.changes);
    // b had `l` the whole time; a's second delete takes it away.
    assert_eq!(names(&b, "/f"), ["x", "w", "z", "l", "y"]);
    assert!(!mentions(&eb, "/f/l"), "{:?}", eb.changes);
    let (va, vb) = versions(&a, &b);
    let (ea, eb) = exchange(&mut a, &mut b, &va, &vb);
    assert!(ea.changes.is_empty(), "{:?}", ea.changes);
    assert!(
        eb.changes
            .contains(&Change::PrimRemoved { path: p("/f/l") })
    );
    assert_eq!(names(&b, "/f"), ["x", "w", "z", "y"]);
    let root = SublayerId::root();
    let doc = a.sublayer(&root).unwrap().doc();
    assert_eq!(doc.oplog_vv(), b.sublayer(&root).unwrap().doc().oplog_vv());
    // The repeated delete carries the first one's commit message (author, step).
    let last = |n: usize| {
        let peer = doc.peer_id();
        let end = doc.oplog_vv().get(&peer).copied().unwrap();
        doc.get_change(bae_model::loro::ID::new(peer, end - 1 - n as i32))
            .unwrap()
    };
    let again = last(0);
    assert!(again.message.is_some());
    let first = (0..)
        .map(last)
        .find(|c| c.id.counter < again.id.counter)
        .unwrap();
    assert_eq!(again.message, first.message);
}

/// A reorder made without knowing of the delete does not undo it either.
#[test]
fn a_reorder_made_without_seeing_a_delete_does_not_undo_it() {
    let (reg, mut a, mut b) = siblings_sharing_a_position();
    let (va, vb) = versions(&a, &b);
    run(&reg, &mut a, "prim.delete", json!({"path": "/f/l"}));
    for i in 0..30 {
        run(
            &reg,
            &mut b,
            "prim.create",
            json!({"path": format!("/g/b{i}"), "prim_type": "Folder"}),
        );
    }
    run(
        &reg,
        &mut b,
        "prim.move",
        json!({"from": "/f/l", "to": "/f/l", "index": 0}),
    );
    exchange(&mut a, &mut b, &va, &vb);
    let (va, vb) = versions(&a, &b);
    exchange(&mut a, &mut b, &va, &vb);
    assert_eq!(names(&a, "/f"), ["x", "w", "y"]);
    assert_eq!(names(&b, "/f"), ["x", "w", "y"]);
}

/// A move into another parent still wins over a delete made at once (spec:
/// sync.md 6.4, `RemovalUndone`), and a prim brought back by someone who saw
/// the delete stays.
#[test]
fn a_move_elsewhere_still_wins_over_a_delete_made_at_once() {
    let (reg, mut a, mut b) = siblings_sharing_a_position();
    let (va, vb) = versions(&a, &b);
    run(&reg, &mut a, "prim.delete", json!({"path": "/f/l"}));
    for i in 0..30 {
        run(
            &reg,
            &mut b,
            "prim.create",
            json!({"path": format!("/g/b{i}"), "prim_type": "Folder"}),
        );
    }
    run(
        &reg,
        &mut b,
        "prim.move",
        json!({"from": "/f/l", "to": "/g/l"}),
    );
    exchange(&mut a, &mut b, &va, &vb);
    let (va, vb) = versions(&a, &b);
    exchange(&mut a, &mut b, &va, &vb);
    for s in [&a, &b] {
        assert_eq!(names(s, "/f"), ["x", "w", "y"]);
        assert!(s.has_prim(&p("/g/l")));
    }
}

/// A copy pinned for another thread is what the project was then, while it is
/// edited on.
#[test]
fn a_copy_is_read_while_the_project_is_edited() {
    let reg = CommandRegistry::with_builtins();
    let mut stage = Stage::new();
    for i in 0..300 {
        let path = format!("/comp_{i}");
        run(
            &reg,
            &mut stage,
            "prim.create",
            json!({"path": path, "prim_type": "Comp"}),
        );
    }
    let edit = |stage: &mut Stage, i: usize| {
        let value = json!({"type": "int", "value": i});
        run(
            &reg,
            stage,
            "attr.set",
            json!({"path": format!("/comp_{}", i % 7), "attr": "width", "value": value}),
        );
    };
    for i in 0..20 {
        let pinned = stage.flatten();
        let read = stage.snapshot_reader();
        // Also when it was edited before anybody reads.
        if i % 2 == 0 {
            edit(&mut stage, i);
        }
        let reading = std::thread::spawn(move || read().unwrap().flatten());
        while !reading.is_finished() {
            edit(&mut stage, i);
        }
        assert_eq!(reading.join().unwrap(), pinned);
    }
}
