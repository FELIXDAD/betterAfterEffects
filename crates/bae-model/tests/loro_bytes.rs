//! The vendored Loro (vendor/loro-common/BAE-PATCH.md) writes exactly the bytes
//! crates.io's loro 1.18.0 writes: a fixed sequence of edits with nested
//! mergeable maps (as bae-model's specs use them) exports a snapshot and
//! updates whose hashes were taken with the unpatched crate, and reads back.

use loro::{ExportMode, LoroDoc, LoroValue};

fn edits() -> LoroDoc {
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
        parent = Some(node);
    }
    doc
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
