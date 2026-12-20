use bae_model::{AuthorId, Op, PrimPath, PrimType, Specifier, Stage, SublayerId, Value};

use super::{Activity, What, node_info};

fn who(name: &str) -> AuthorId {
    AuthorId::new(name).unwrap()
}

fn p(path: &str) -> PrimPath {
    path.parse().unwrap()
}

fn create(path: &str, kind: &str) -> Op {
    Op::CreatePrim {
        path: p(path),
        specifier: Specifier::Def,
        prim_type: Some(PrimType::new(kind.to_owned())),
        index: None,
    }
}

/// A comp's `layers` scope.
fn scope(path: &str) -> Op {
    Op::CreatePrim {
        path: p(path),
        specifier: Specifier::Def,
        prim_type: None,
        index: None,
    }
}

fn set(path: &str, attr: &str, v: f64) -> Op {
    Op::SetValue {
        path: p(path),
        attr: attr.into(),
        value: Some(Value::Float(v)),
    }
}

fn edit(stage: &mut Stage, author: &AuthorId, label: &str, ops: Vec<Op>) {
    stage
        .transact(author, label, |tx| {
            for op in ops {
                tx.apply(op)?;
            }
            Ok::<_, bae_model::ModelError>(())
        })
        .unwrap();
}

fn root() -> SublayerId {
    SublayerId::root()
}

/// Every edit, newest first, by who made it: a comp and a layer made, a
/// value dragged (forty edits, one entry), another property, a layer
/// deleted. Read again, nothing doubles; a collaborator's edits that come
/// in later are added where they belong.
#[test]
fn edits_are_listed_newest_first_with_a_drag_as_one_entry() {
    let alice = who("user:alice");
    let bob = who("user:bob");
    let mut stage = Stage::new();
    edit(
        &mut stage,
        &alice,
        "New Composition",
        vec![
            create("/Intro", "Comp"),
            scope("/Intro/layers"),
            create("/Intro/layers/Title", "Layer"),
        ],
    );
    for i in 0..40 {
        edit(
            &mut stage,
            &alice,
            "Opacity",
            vec![set("/Intro/layers/Title", "opacity", f64::from(i))],
        );
    }
    edit(
        &mut stage,
        &alice,
        "Rotation",
        vec![set("/Intro/layers/Title", "rotation", 5.0)],
    );
    edit(
        &mut stage,
        &alice,
        "New Layer",
        vec![create("/Intro/layers/Background", "Layer")],
    );
    edit(
        &mut stage,
        &alice,
        "Delete",
        vec![Op::DeletePrim {
            path: p("/Intro/layers/Background"),
        }],
    );

    let mut activity = Activity::new();
    assert!(activity.update(&stage));
    assert!(!activity.update(&stage), "nothing new");
    let entries = activity.entries();
    let layer = stage.sublayer(&root()).unwrap();
    let title = layer.node_id(&p("/Intro/layers/Title")).unwrap();
    let kinds: Vec<&What> = entries.iter().map(|e| &e.what).collect();
    assert!(matches!(kinds[0], What::Deleted { more: 0, .. }));
    assert!(matches!(kinds[1], What::Created { more: 0, .. }));
    assert_eq!(
        *kinds[2],
        What::Changed {
            node: title,
            attr: "rotation".into(),
            keyframes: false
        }
    );
    assert_eq!(
        *kinds[3],
        What::Changed {
            node: title,
            attr: "opacity".into(),
            keyframes: false
        }
    );
    // Loro keeps a run of commits with the same message as one change, or
    // as several: one entry either way.
    assert!(entries[3].edits >= 1);
    let comp = layer.node_id(&p("/Intro")).unwrap();
    assert_eq!(
        *kinds[4],
        What::Created {
            node: comp,
            more: 0
        }
    );
    assert_eq!(entries.len(), 5);
    assert!(entries.iter().all(|e| e.author.as_ref() == Some(&alice)));
    assert_eq!(entries[1].label.as_deref(), Some("New Layer"));

    // The deleted layer is still named, with its type.
    let What::Deleted { node, .. } = entries[0].what else {
        unreachable!()
    };
    let info = node_info(&stage, &root(), node).unwrap();
    assert_eq!(info.path, None);
    assert_eq!(info.name, "Background");
    assert_eq!(info.kind.as_deref(), Some("Layer"));
    assert!(!super::is_live(&stage, &root(), node));
    let info = node_info(&stage, &root(), title).unwrap();
    assert_eq!(info.path, Some(p("/Intro/layers/Title")));

    // Bob's copy: his edit comes in with the sync.
    let mut bobs = Stage::from_sublayers(vec![
        bae_model::Sublayer::from_snapshot(root(), &layer.export_snapshot().unwrap()).unwrap(),
    ])
    .unwrap();
    edit(
        &mut bobs,
        &bob,
        "Position",
        vec![set("/Intro/layers/Title", "scale", 2.0)],
    );
    let theirs = bobs
        .sublayer(&root())
        .unwrap()
        .export_updates(&layer.version())
        .unwrap();
    stage.import_updates(&root(), &theirs).unwrap();
    assert!(activity.update(&stage));
    let entries = activity.entries();
    assert_eq!(entries.len(), 6);
    assert_eq!(entries[0].author.as_ref(), Some(&bob));
    assert!(matches!(&entries[0].what, What::Changed { attr, .. } if attr == "scale"));
}

/// Someone else's edit in between ends a run: Alice's drag, Bob's edit of
/// the same property, Alice's again are three entries. Several properties
/// in one edit, and edits of several prims, are one entry each.
#[test]
fn runs_end_where_someone_else_edits_and_one_edit_is_one_entry() {
    let alice = who("user:alice");
    let bob = who("agent:claude");
    let mut stage = Stage::new();
    edit(
        &mut stage,
        &alice,
        "Setup",
        vec![
            create("/C", "Comp"),
            scope("/C/layers"),
            create("/C/layers/A", "Layer"),
            create("/C/layers/B", "Layer"),
        ],
    );
    for (author, v) in [(&alice, 1.0), (&bob, 2.0), (&alice, 3.0)] {
        edit(
            &mut stage,
            author,
            "Opacity",
            vec![set("/C/layers/A", "opacity", v)],
        );
    }
    edit(
        &mut stage,
        &alice,
        "Two",
        vec![
            set("/C/layers/A", "opacity", 4.0),
            set("/C/layers/A", "rotation", 2.0),
        ],
    );
    edit(
        &mut stage,
        &alice,
        "Both",
        vec![
            set("/C/layers/A", "opacity", 5.0),
            set("/C/layers/B", "opacity", 5.0),
        ],
    );
    let mut activity = Activity::new();
    activity.update(&stage);
    let entries = activity.entries();
    assert!(matches!(&entries[0].what, What::Edited { more: 1, .. }));
    assert!(matches!(&entries[1].what, What::ChangedSeveral { attrs, .. } if attrs.len() == 2));
    let authors: Vec<_> = entries[2..5].iter().map(|e| e.author.clone()).collect();
    assert_eq!(
        authors,
        [Some(alice.clone()), Some(bob), Some(alice.clone())]
    );
    assert!(
        matches!(&entries[5].what, What::Created { more: 0, .. }),
        "the comp, with its layers"
    );
    assert_eq!(entries.len(), 6);
}
