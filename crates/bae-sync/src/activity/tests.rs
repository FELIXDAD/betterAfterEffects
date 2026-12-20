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

/// Another stage with the same history.
fn copy(stage: &Stage) -> Stage {
    let layer = stage.sublayer(&root()).unwrap();
    Stage::from_sublayers(vec![
        bae_model::Sublayer::from_snapshot(root(), &layer.export_snapshot().unwrap()).unwrap(),
    ])
    .unwrap()
}

/// The value `attr` of `path` holds in the root sublayer.
fn value(stage: &Stage, path: &str, attr: &str) -> Option<Value> {
    stage
        .sublayer(&root())
        .unwrap()
        .attr(&p(path), attr)
        .and_then(|a| a.value.clone())
}

/// A project of one comp with a layer, then Alice's opacity, Bob's
/// rotation and Alice's opacity again (three entries after the setup).
fn three_edits() -> (Stage, AuthorId, AuthorId) {
    let alice = who("user:alice");
    let bob = who("user:bob");
    let mut stage = Stage::new();
    edit(
        &mut stage,
        &alice,
        "Setup",
        vec![
            create("/C", "Comp"),
            scope("/C/layers"),
            create("/C/layers/A", "Layer"),
        ],
    );
    edit(
        &mut stage,
        &alice,
        "Opacity",
        vec![set("/C/layers/A", "opacity", 10.0)],
    );
    edit(
        &mut stage,
        &bob,
        "Rotation",
        vec![set("/C/layers/A", "rotation", 45.0)],
    );
    edit(
        &mut stage,
        &alice,
        "Opacity",
        vec![set("/C/layers/A", "opacity", 50.0)],
    );
    (stage, alice, bob)
}

/// Going back to before Bob's rotation: it and Alice's later opacity are
/// taken back, her first opacity stays. It is one undoable edit, listed
/// as an entry of its own (not part of her opacity drag), and undo brings
/// both back.
#[test]
fn going_back_to_before_an_entry_takes_back_it_and_everything_after() {
    let (mut stage, alice, bob) = three_edits();
    let mut activity = Activity::new();
    activity.update(&stage);
    let entries = activity.entries();
    assert_eq!(entries[1].author.as_ref(), Some(&bob));
    let label = format!("{}“Rotation”", super::GO_BACK_LABEL);
    let event = super::go_back(&mut stage, &bob, &label, &activity, &entries[1]).unwrap();
    assert!(!event.is_empty());
    assert_eq!(
        value(&stage, "/C/layers/A", "opacity"),
        Some(Value::Float(10.0))
    );
    assert_eq!(value(&stage, "/C/layers/A", "rotation"), None);

    assert!(activity.update(&stage));
    let after = activity.entries();
    assert_eq!(after.len(), entries.len() + 1);
    assert_eq!(after[0].author.as_ref(), Some(&bob));
    assert_eq!(after[0].label.as_deref(), Some(label.as_str()));
    assert!(super::is_going_back(after[0].label.as_deref()));

    assert!(stage.undo(&bob).is_some());
    assert_eq!(
        value(&stage, "/C/layers/A", "opacity"),
        Some(Value::Float(50.0))
    );
    assert_eq!(
        value(&stage, "/C/layers/A", "rotation"),
        Some(Value::Float(45.0))
    );
    let _ = alice;
}

/// Going back before the first entry empties what was made.
#[test]
fn going_back_to_before_the_first_entry_empties_the_project() {
    let (mut stage, alice, _) = three_edits();
    let mut activity = Activity::new();
    activity.update(&stage);
    let entries = activity.entries();
    let first = entries.last().unwrap();
    super::go_back(
        &mut stage,
        &alice,
        "go back to before “Setup”",
        &activity,
        first,
    )
    .unwrap();
    assert!(stage.prim(&p("/C")).is_none());
}

/// Taking back Alice's first opacity alone: the opacity gets the opinion
/// it had before it (none), Bob's rotation stays; her later opacity is
/// what it overwrites. Taking back Bob's rotation alone leaves her
/// opacities as they are.
#[test]
fn one_entry_is_taken_back_alone() {
    let (stage, alice, bob) = three_edits();
    let mut activity = Activity::new();
    activity.update(&stage);
    let entries = activity.entries();
    let (rotation, first_opacity) = (&entries[1], &entries[2]);
    assert!(super::can_undo_one(first_opacity));
    let over = super::overwritten(&stage, &entries, first_opacity);
    assert_eq!(over.len(), 1);
    assert_eq!(over[0].author.as_ref(), Some(&alice));
    assert!(super::overwritten(&stage, &entries, rotation).is_empty());

    let mut one = copy(&stage);
    super::undo_one(&mut one, &bob, "undo one edit “Opacity”", first_opacity).unwrap();
    assert_eq!(value(&one, "/C/layers/A", "opacity"), None);
    assert_eq!(
        value(&one, "/C/layers/A", "rotation"),
        Some(Value::Float(45.0))
    );

    let mut two = stage;
    super::undo_one(&mut two, &alice, "undo one edit “Rotation”", rotation).unwrap();
    assert_eq!(value(&two, "/C/layers/A", "rotation"), None);
    assert_eq!(
        value(&two, "/C/layers/A", "opacity"),
        Some(Value::Float(50.0))
    );
}

/// A deleted layer comes back with what was in it, where it was; a layer
/// made since with its name keeps it. Taking back the making of a layer
/// deletes it, and says which later edits of it go with it.
#[test]
fn a_deleted_layer_comes_back_and_a_made_one_goes() {
    let alice = who("user:alice");
    let bob = who("user:bob");
    let mut stage = Stage::new();
    edit(
        &mut stage,
        &alice,
        "Setup",
        vec![
            create("/C", "Comp"),
            scope("/C/layers"),
            create("/C/layers/A", "Layer"),
            create("/C/layers/A/fx", "Effect"),
            create("/C/layers/B", "Layer"),
        ],
    );
    edit(
        &mut stage,
        &alice,
        "Opacity",
        vec![set("/C/layers/A/fx", "amount", 3.0)],
    );
    edit(
        &mut stage,
        &bob,
        "Delete",
        vec![Op::DeletePrim {
            path: p("/C/layers/A"),
        }],
    );
    edit(
        &mut stage,
        &alice,
        "New Layer",
        vec![create("/C/layers/A", "Layer")],
    );
    edit(
        &mut stage,
        &bob,
        "Amount",
        vec![set("/C/layers/A", "opacity", 7.0)],
    );

    let mut activity = Activity::new();
    activity.update(&stage);
    let entries = activity.entries();
    let (made, deleted) = (&entries[1], &entries[2]);
    assert!(matches!(made.what, What::Created { .. }));
    assert!(matches!(deleted.what, What::Deleted { .. }));

    let over = super::overwritten(&stage, &entries, made);
    assert_eq!(over.len(), 1);
    assert_eq!(over[0].author.as_ref(), Some(&bob));

    let mut back = copy(&stage);
    super::undo_one(&mut back, &alice, "undo one edit “Delete”", deleted).unwrap();
    let layer = back.sublayer(&root()).unwrap();
    let children: Vec<String> = layer
        .children(&p("/C/layers"))
        .iter()
        .map(|c| c.name().to_owned())
        .collect();
    assert_eq!(children.len(), 3, "{children:?}");
    let restored = children
        .iter()
        .find(|n| n.starts_with("A_"))
        .expect("the restored layer has its own suffix");
    let fx = format!("/C/layers/{restored}/fx");
    assert_eq!(value(&back, &fx, "amount"), Some(Value::Float(3.0)));
    assert_eq!(
        value(&back, "/C/layers/A", "opacity"),
        Some(Value::Float(7.0))
    );

    let mut gone = stage;
    super::undo_one(&mut gone, &bob, "undo one edit “New Layer”", made).unwrap();
    assert!(gone.prim(&p("/C/layers/A")).is_none());
    assert!(gone.prim(&p("/C/layers/B")).is_some());
}
