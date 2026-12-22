//! The vendored Loro (vendor/loro-common/BAE-PATCH.md,
//! vendor/loro-internal/BAE-PATCH.md) writes exactly the bytes crates.io's loro
//! 1.18.0 writes: a fixed sequence of edits with nested mergeable maps (as
//! bae-model's specs use them) exports a snapshot and updates whose hashes were
//! taken with the unpatched crate, and reads back. Encoding ahead in steps
//! (`flush_for_export_step`) between and after edits changes none of it, nor does
//! writing the tables with the document free (`export_snapshot_aside`).

use loro::{ExportMode, LoroDoc, LoroValue};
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
