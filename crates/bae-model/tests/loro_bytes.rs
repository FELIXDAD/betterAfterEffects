//! The vendored Loro (vendor/loro-common/BAE-PATCH.md,
//! vendor/loro-internal/BAE-PATCH.md) writes exactly the bytes crates.io's loro
//! 1.18.0 writes: a fixed sequence of edits with nested mergeable maps (as
//! bae-model's specs use them) exports a snapshot and updates whose hashes were
//! taken with the unpatched crate, and reads back. Encoding ahead in steps
//! (`flush_for_export_step`) between and after edits changes none of it, nor does
//! letting go of what was encoded (`drop_decoded_step`) or writing the tables with the
//! document free (`export_snapshot_aside`).

use loro::{ExportMode, LoroDoc, LoroValue, TreeID};
use loro_internal::loro::{ExportFlushCursor, ExportFlushStep};

fn edits() -> LoroDoc {
    edits_with(|_| {})
}

/// [`edits`], calling `after_commit` after each commit.
fn edits_with(mut after_commit: impl FnMut(&LoroDoc)) -> LoroDoc {
    let doc = LoroDoc::new();
    doc.set_peer_id(7).unwrap();
    let tree = doc.get_tree("prims");
    let mut parent = None;
    for (i, name) in ["comp", "layer > 1", "形状/图层", "back\\slash"]
        .iter()
        .enumerate()
    {
        let node = tree.create(parent).unwrap();
        let meta = tree.get_meta(node).unwrap();
        meta.insert("name", *name).unwrap();
        let spec = meta.ensure_mergeable_map("spec").unwrap();
        let attrs = spec.ensure_mergeable_map("attrs").unwrap();
        for attr in ["position", "opacity", "a>b", "c/d\\e", "\u{4e2d}"] {
            let a = attrs.ensure_mergeable_map(attr).unwrap();
            a.insert("value", i as f64 * 1.5).unwrap();
            let keys = a.ensure_mergeable_map("keys").unwrap();
            keys.insert("0", "k0").unwrap();
            keys.insert("705600000", i as i64).unwrap();
        }
        doc.commit();
        after_commit(&doc);
        parent = Some(node);
    }
    doc
}

/// Changes to maps that were encoded ahead already, and a new one.
fn more_edits(doc: &LoroDoc) {
    let tree = doc.get_tree("prims");
    let root = tree.roots()[0];
    let meta = tree.get_meta(root).unwrap();
    let attrs = meta
        .ensure_mergeable_map("spec")
        .unwrap()
        .ensure_mergeable_map("attrs")
        .unwrap();
    let opacity = attrs.ensure_mergeable_map("opacity").unwrap();
    opacity.insert("value", 9.0).unwrap();
    opacity.delete("keys").unwrap();
    attrs
        .ensure_mergeable_map("scale")
        .unwrap()
        .insert("value", 2)
        .unwrap();
    doc.commit();
}

/// Steps until done, at most `steps` (all of them: `usize::MAX`); how many
/// encoded something.
fn flush(doc: &LoroDoc, cursor: &mut ExportFlushCursor, steps: usize) -> usize {
    for n in 0..steps {
        match doc.inner().flush_for_export_step(cursor, 1, 3) {
            ExportFlushStep::More => {}
            ExportFlushStep::Done => return n,
            ExportFlushStep::Busy => panic!("no edit is open"),
        }
    }
    steps
}

fn hash(bytes: &[u8]) -> String {
    blake3::hash(bytes).to_hex().to_string()
}

#[test]
fn vendored_loro_writes_the_bytes_of_upstream() {
    let doc = edits();
    let snapshot = doc.export(ExportMode::Snapshot).unwrap();
    let updates = doc.export(ExportMode::all_updates()).unwrap();
    assert_eq!(
        hash(&snapshot),
        "11829332311f3484d628a12826012c720090cbb868243b6b56f713d51200bec8"
    );
    assert_eq!(
        hash(&updates),
        "2e4ce5fc20a3d722b159d6dea0d3da4c7c6e8614d7c125d57c31c5732fafc2b9"
    );
    // And the markers still read as the containers they stand for.
    let other = LoroDoc::new();
    other.import(&snapshot).unwrap();
    assert_eq!(other.get_deep_value(), doc.get_deep_value());
    let LoroValue::Map(_) = other.get_deep_value() else {
        panic!("a map")
    };
}

#[test]
fn encoding_ahead_in_steps_changes_no_bytes() {
    let plain = edits();
    more_edits(&plain);
    // Partly encoded after every commit, a cursor going on across edits; then
    // all of it, and changes to what was encoded.
    let mut cursor = ExportFlushCursor::default();
    let ahead = edits_with(|doc| assert_eq!(flush(doc, &mut cursor, 2), 2));
    assert!(flush(&ahead, &mut cursor, usize::MAX) > 2);
    more_edits(&ahead);
    let mut again = ExportFlushCursor::default();
    assert_eq!(flush(&ahead, &mut again, 1), 1);
    for mode in [ExportMode::Snapshot, ExportMode::all_updates()] {
        assert_eq!(
            hash(&ahead.export(mode.clone()).unwrap()),
            hash(&plain.export(mode).unwrap())
        );
    }
    // Exported once, encoded ahead again, exported again: still the same.
    more_edits(&plain);
    more_edits(&ahead);
    assert!(flush(&ahead, &mut ExportFlushCursor::default(), usize::MAX) > 0);
    assert_eq!(
        hash(&ahead.export(ExportMode::Snapshot).unwrap()),
        hash(&plain.export(ExportMode::Snapshot).unwrap())
    );
}

/// One edit of a project: the same for the same document and `seed`. `nodes`: those made so far.
fn random_edit(doc: &LoroDoc, seed: u32, nodes: &mut Vec<TreeID>) {
    let mut dice = seed.wrapping_mul(2_654_435_761) | 1;
    let mut roll = |n: usize| {
        dice = dice.wrapping_mul(1_103_515_245).wrapping_add(12_345) % (1 << 31);
        (dice / 65_536) as usize % n
    };
    let tree = doc.get_tree("prims");
    let what = roll(20);
    if nodes.is_empty() || what < 4 {
        let parent = (!nodes.is_empty() && roll(3) > 0).then(|| nodes[roll(nodes.len())]);
        let parent = parent.filter(|p| !tree.is_node_deleted(p).unwrap());
        let node = tree.create(parent).unwrap();
        let meta = tree.get_meta(node).unwrap();
        meta.insert("name", format!("n{seed}")).unwrap();
        nodes.push(node);
        return;
    }
    let node = nodes[roll(nodes.len())];
    if tree.is_node_deleted(&node).unwrap() {
        return;
    }
    let meta = tree.get_meta(node).unwrap();
    let attr = ["position", "opacity", "a>b", "path"][roll(4)];
    match what {
        4..=15 => {
            let attrs = meta.ensure_mergeable_map("attrs").unwrap();
            let attr = attrs.ensure_mergeable_map(attr).unwrap();
            attr.insert("value", f64::from(seed)).unwrap();
            if roll(4) == 0 {
                let keys = attr.ensure_mergeable_map("keys").unwrap();
                keys.insert(&roll(5).to_string(), "k").unwrap();
            }
        }
        16 => {
            let attrs = meta.ensure_mergeable_map("attrs").unwrap();
            _ = attrs.delete(attr);
        }
        17 => tree.delete(node).unwrap(),
        // (Not into itself.)
        _ => _ = tree.mov(node, nodes[roll(nodes.len())]),
    }
}

/// Steps until done, at most `steps`, letting go of what is encoded.
fn let_go(doc: &LoroDoc, steps: usize) {
    let mut cursor = ExportFlushCursor::default();
    for _ in 0..steps {
        if doc.inner().drop_decoded_step(&mut cursor, 1, 3) != ExportFlushStep::More {
            break;
        }
    }
}

/// A document that lets go of what is encoded, now and then and only partly, while it is edited
/// and others' changes come in, is the one that never does: what it says and every byte.
#[test]
fn letting_go_of_what_is_encoded_changes_nothing() {
    let docs = [LoroDoc::new(), LoroDoc::new()];
    for doc in &docs {
        doc.set_peer_id(7).unwrap();
    }
    let mut nodes: [Vec<TreeID>; 2] = Default::default();
    // Somebody else, who gets everything now and then.
    let other = LoroDoc::new();
    other.set_peer_id(9).unwrap();
    for step in 0..3000_u32 {
        for (doc, nodes) in docs.iter().zip(&mut nodes) {
            random_edit(doc, step, nodes);
            if step % 5 == 0 {
                doc.commit();
            }
        }
        assert_eq!(nodes[0], nodes[1]);
        let turn = step.wrapping_mul(2_654_435_761) >> 20;
        if turn.is_multiple_of(17) {
            docs[1].commit();
            docs[0].commit();
            flush(&docs[1], &mut ExportFlushCursor::default(), usize::MAX);
            let_go(
                &docs[1],
                if turn.is_multiple_of(2) {
                    9
                } else {
                    usize::MAX
                },
            );
        }
        if turn.is_multiple_of(101) {
            let news = docs[0].export(ExportMode::updates(&other.oplog_vv()));
            other.import(&news.unwrap()).unwrap();
            let mut theirs = nodes[0].clone();
            for more in 0..20 {
                random_edit(&other, step * 31 + more, &mut theirs);
            }
            other.commit();
            let news = other
                .export(ExportMode::updates(&docs[0].oplog_vv()))
                .unwrap();
            for doc in &docs {
                doc.import(&news).unwrap();
            }
        }
        if step % 700 == 699 {
            for mode in [ExportMode::Snapshot, ExportMode::all_updates()] {
                let [plain, lets_go] = docs.each_ref().map(|d| d.export(mode.clone()).unwrap());
                assert!(plain == lets_go, "step {step}");
            }
            assert_eq!(docs[0].get_deep_value(), docs[1].get_deep_value());
        }
    }
    let versions = docs[0].oplog_vv();
    assert!(versions.len() == 2, "others' changes are in it");
}

/// A step never commits an open edit (an export would, splitting it in two).
#[test]
fn encoding_ahead_waits_for_open_edits() {
    let doc = edits();
    let changes = doc.len_changes();
    let map = doc.get_map("open");
    map.insert("a", 1).unwrap();
    let mut cursor = ExportFlushCursor::default();
    assert_eq!(
        doc.inner().flush_for_export_step(&mut cursor, 1, 3),
        ExportFlushStep::Busy
    );
    map.insert("b", 2).unwrap();
    doc.set_next_commit_message("both");
    doc.commit();
    assert_eq!(doc.len_changes(), changes + 1);
    assert!(flush(&doc, &mut cursor, usize::MAX) > 0);
}

/// The snapshot written aside is byte for byte the one `export` writes, each time
/// again, with edits in between.
#[test]
fn a_snapshot_written_aside_has_the_same_bytes() {
    let (plain, aside) = (edits(), edits());
    for _ in 0..3 {
        assert_eq!(
            hash(&aside.inner().export_snapshot_aside().unwrap().unwrap().0),
            hash(&plain.export(ExportMode::Snapshot).unwrap())
        );
        more_edits(&plain);
        more_edits(&aside);
    }
    // And after it an ordinary export too.
    assert_eq!(
        hash(&aside.export(ExportMode::Snapshot).unwrap()),
        hash(&plain.export(ExportMode::Snapshot).unwrap())
    );
}

/// It never commits an open edit, and leaves detached documents to `export`.
#[test]
fn a_snapshot_is_not_written_aside_of_an_open_edit() {
    let doc = edits();
    let changes = doc.len_changes();
    doc.get_map("open").insert("a", 1).unwrap();
    assert!(doc.inner().export_snapshot_aside().unwrap().is_none());
    doc.get_map("open").insert("b", 2).unwrap();
    doc.set_next_commit_message("both");
    doc.commit();
    assert_eq!(doc.len_changes(), changes + 1);
    assert!(doc.inner().export_snapshot_aside().unwrap().is_some());
    doc.detach();
    assert!(doc.inner().export_snapshot_aside().unwrap().is_none());
}

/// Edits made while snapshots are written on another thread: every snapshot is the
/// document at one moment, and nothing is lost.
#[test]
fn snapshots_written_aside_of_edits_on_another_thread() {
    let doc = edits();
    let (stop, seen) = (std::sync::atomic::AtomicBool::new(false), |d: &LoroDoc| {
        let map = d.get_map("counts");
        let at = |k| map.get(k).map(|v| v.get_deep_value());
        (at("a"), at("b"))
    });
    let snapshots = std::thread::scope(|s| {
        let writer = s.spawn(|| {
            let mut out = Vec::new();
            while !stop.load(std::sync::atomic::Ordering::Acquire) {
                out.extend(doc.inner().export_snapshot_aside().unwrap());
            }
            out
        });
        for i in 0..2000 {
            let map = doc.get_map("counts");
            map.insert("a", i).unwrap();
            map.insert("b", i).unwrap();
            doc.commit();
        }
        stop.store(true, std::sync::atomic::Ordering::Release);
        writer.join().unwrap()
    });
    let step = (snapshots.len() / 50).max(1);
    for (bytes, version) in snapshots.iter().step_by(step) {
        let other = LoroDoc::new();
        other.import(bytes).unwrap();
        assert_eq!(other.oplog_vv(), *version);
        let (a, b) = seen(&other);
        assert_eq!(a, b);
    }
    let last = LoroDoc::new();
    let (bytes, version) = doc.inner().export_snapshot_aside().unwrap().unwrap();
    last.import(&bytes).unwrap();
    assert_eq!(last.get_deep_value(), doc.get_deep_value());
    assert_eq!(last.oplog_vv(), doc.oplog_vv());
    assert_eq!(version, doc.oplog_vv());
}
