//! `Stage::transact_writing_specs_after`: the prims are there at once, their
//! specs go into the document on another thread, and every use of the
//! document waits for them.

use std::collections::BTreeMap;

use bae_model::{
    AttrSpec, AuthorId, Keyframe, ModelError, Op, PrimPath, PrimSpec, PrimTree, PrimType,
    Specifier, Stage, Sublayer, Time, Value,
};

fn p(s: &str) -> PrimPath {
    PrimPath::new(s).unwrap()
}

fn user() -> AuthorId {
    AuthorId::new("user:a").unwrap()
}

/// A comp of `n` layers with values and keyframes.
fn comp(n: usize) -> PrimTree {
    let layer = |i: usize| {
        let mut attrs = BTreeMap::new();
        attrs.insert("name".into(), AttrSpec::with_value(format!("Layer {i}")));
        attrs.insert(
            "kind".into(),
            AttrSpec::with_value(Value::Enum("solid".into())),
        );
        let mut opacity = AttrSpec::default();
        for (t, v) in [(0, 0.0), (1, i as f64)] {
            opacity.keyframes.insert(
                Time::from_seconds(t as f64),
                Keyframe::linear(Value::Float(v)),
            );
        }
        attrs.insert("transform:opacity".into(), opacity);
        PrimTree {
            name: format!("layer_{i}"),
            spec: PrimSpec {
                specifier: Specifier::Def,
                prim_type: Some(PrimType::LAYER),
                attrs,
                ..PrimSpec::default()
            },
            children: Vec::new(),
        }
    };
    PrimTree {
        name: "main".into(),
        spec: PrimSpec {
            specifier: Specifier::Def,
            prim_type: Some(PrimType::new("Comp")),
            ..PrimSpec::default()
        },
        children: (0..n).map(layer).collect(),
    }
}

fn open(stage: &mut Stage, tree: &PrimTree, later: bool) {
    let f = |tx: &mut bae_model::Transaction<'_>| -> Result<(), ModelError> {
        tx.apply(Op::RestorePrim {
            path: p("/main"),
            tree: tree.clone(),
            index: None,
        })?;
        Ok(())
    };
    if later {
        stage
            .transact_writing_specs_after(&AuthorId::system(), "Open Project", f)
            .unwrap();
    } else {
        stage
            .transact(&AuthorId::system(), "Open Project", f)
            .unwrap();
    }
    stage.clear_undo();
}

/// The specs the document has, read back from its bytes.
fn reloaded(layer: &Sublayer) -> Option<PrimTree> {
    let bytes = layer.export_snapshot().unwrap();
    Sublayer::from_snapshot(layer.id().clone(), &bytes)
        .unwrap()
        .subtree(&p("/main"))
}

#[test]
fn specs_written_after_are_there_for_every_use() {
    let tree = comp(400);
    let mut plain = Stage::new();
    open(&mut plain, &tree, false);
    let mut stage = Stage::new();
    open(&mut stage, &tree, true);
    let target = stage.edit_target().clone();
    // At once in the stage: what the UI and playback read.
    assert_eq!(
        stage.prim(&p("/main/layer_399")).unwrap().value("name"),
        Some(&Value::String("Layer 399".into()))
    );
    // Taken now (the emergency save's reader), read on another thread: the
    // whole document, never half of it.
    let read = stage.snapshot_reader();
    let copy = std::thread::spawn(read).join().unwrap().unwrap();
    assert_eq!(
        copy.sublayer(&target).unwrap().subtree(&p("/main")),
        plain
            .sublayer(plain.edit_target())
            .unwrap()
            .subtree(&p("/main"))
    );
    // An edit right away waits for the writes, then lands; undo takes it back.
    stage
        .transact(&user(), "edit", |tx| -> Result<(), ModelError> {
            tx.apply(Op::SetValue {
                path: p("/main/layer_7"),
                attr: "name".into(),
                value: Some(Value::String("Edited".into())),
            })?;
            Ok(())
        })
        .unwrap();
    assert!(!stage.writes_pending());
    let layer = stage.sublayer(&target).unwrap();
    let saved = reloaded(layer).unwrap();
    assert_eq!(
        saved.children[7].spec.attrs["name"].value,
        Some(Value::String("Edited".into()))
    );
    assert!(stage.undo(&user()).is_some());
    // Saved: the same specs as written in the transaction.
    let layer = stage.sublayer(&target).unwrap();
    assert_eq!(
        reloaded(layer),
        reloaded(plain.sublayer(plain.edit_target()).unwrap())
    );
    // The version once written is the one the document has.
    assert!(layer.written_version().is_some());
}

#[test]
fn saving_or_closing_right_after_does_not_lose_or_hang() {
    let tree = comp(300);
    let mut plain = Stage::new();
    open(&mut plain, &tree, false);
    // Saved at once: the snapshot waits for the specs.
    let mut stage = Stage::new();
    open(&mut stage, &tree, true);
    let layer = stage.sublayer(stage.edit_target()).unwrap();
    assert_eq!(
        reloaded(layer),
        reloaded(plain.sublayer(plain.edit_target()).unwrap())
    );
    // Closed at once: the writes end on their own.
    let mut stage = Stage::new();
    open(&mut stage, &tree, true);
    drop(stage);
}
