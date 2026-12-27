use std::sync::{Arc, Mutex};
use std::time::Instant;

use bae_model::{
    AuthorId, Change, CommandError, CommandRegistry, EventOrigin, Keyframe, ModelError, Op,
    PrimPath, PrimType, Specifier, Stage, StageEvent, Sublayer, SublayerId, Time, TimeRange, Value,
};
use serde_json::json;

fn p(s: &str) -> PrimPath {
    PrimPath::new(s).unwrap()
}

fn sl(s: &str) -> SublayerId {
    SublayerId::new(s).unwrap()
}

fn author(s: &str) -> AuthorId {
    AuthorId::new(s).unwrap()
}

fn run(
    reg: &CommandRegistry,
    stage: &mut Stage,
    who: &str,
    id: &str,
    params: serde_json::Value,
) -> StageEvent {
    reg.execute(stage, &author(who), id, params)
        .unwrap_or_else(|e| panic!("{id}: {e}"))
        .event
}

/// /comps (Folder) / main (Comp) / layers (Folder) / title (Layer, opacity 100)
fn base_stage(reg: &CommandRegistry) -> Stage {
    let mut stage = Stage::new();
    for (path, t) in [
        ("/comps", "Folder"),
        ("/comps/main", "Comp"),
        ("/comps/main/layers", "Folder"),
        ("/comps/main/layers/title", "Layer"),
    ] {
        run(
            reg,
            &mut stage,
            "user:a",
            "prim.create",
            json!({"path": path, "prim_type": t}),
        );
    }
    run(
        reg,
        &mut stage,
        "user:a",
        "attr.set",
        json!({"path": "/comps/main/layers/title", "attr": "opacity", "value": {"type": "float", "value": 100.0}}),
    );
    stage
}

fn float(stage: &Stage, path: &str, attr: &str) -> Option<f64> {
    stage.prim(&p(path))?.value(attr)?.as_f64()
}

fn trees_json(stage: &Stage, id: &SublayerId) -> serde_json::Value {
    serde_json::to_value(stage.sublayer(id).unwrap().to_trees()).unwrap()
}

#[test]
fn stronger_sublayer_wins_and_clear_reveals_weaker() {
    let reg = CommandRegistry::with_builtins();
    let mut stage = base_stage(&reg);
    run(
        &reg,
        &mut stage,
        "user:a",
        "sublayer.create",
        json!({"id": "anim/shot010"}),
    );
    assert_eq!(
        stage.layer_stack(),
        &[sl("anim/shot010"), SublayerId::root()]
    );
    run(
        &reg,
        &mut stage,
        "user:a",
        "sublayer.set_edit_target",
        json!({"id": "anim/shot010"}),
    );

    let title = "/comps/main/layers/title";
    run(
        &reg,
        &mut stage,
        "user:a",
        "attr.set",
        json!({"path": title, "attr": "opacity", "value": {"type": "float", "value": 50.0}}),
    );
    assert_eq!(float(&stage, title, "opacity"), Some(50.0));
    assert_eq!(
        stage.prim(&p(title)).unwrap().attr_source("opacity"),
        Some(&sl("anim/shot010"))
    );
    // The weak layer is untouched; the strong one got `over` specs for the ancestors.
    let root = stage.sublayer(&SublayerId::root()).unwrap();
    assert_eq!(
        root.attr(&p(title), "opacity").unwrap().value,
        Some(Value::Float(100.0))
    );
    let anim = stage.sublayer(&sl("anim/shot010")).unwrap();
    for a in ["/comps", "/comps/main", "/comps/main/layers", title] {
        assert_eq!(anim.spec(&p(a)).unwrap().specifier, Specifier::Over, "{a}");
    }
    // Type comes from the weak `def`.
    assert_eq!(
        stage.prim(&p(title)).unwrap().prim_type(),
        Some(&PrimType::LAYER)
    );

    run(
        &reg,
        &mut stage,
        "user:a",
        "attr.clear",
        json!({"path": title, "attr": "opacity"}),
    );
    assert_eq!(float(&stage, title, "opacity"), Some(100.0));
    assert_eq!(
        stage.prim(&p(title)).unwrap().attr_source("opacity"),
        Some(&SublayerId::root())
    );

    // Moving the sublayer below root flips the winner.
    run(
        &reg,
        &mut stage,
        "user:a",
        "attr.set",
        json!({"path": title, "attr": "opacity", "value": {"type": "float", "value": 25.0}}),
    );
    stage.move_sublayer(&sl("anim/shot010"), 1).unwrap();
    assert_eq!(float(&stage, title, "opacity"), Some(100.0));
}

#[test]
fn over_only_prims_are_not_on_the_stage() {
    let mut stage = Stage::new();
    stage
        .apply_edits(
            &AuthorId::system(),
            "over",
            vec![bae_model::Edit::new(
                SublayerId::root(),
                Op::CreatePrim {
                    path: p("/ghost"),
                    specifier: Specifier::Over,
                    prim_type: None,
                    index: None,
                },
            )],
        )
        .unwrap();
    assert!(!stage.has_prim(&p("/ghost")));
    assert!(stage.traverse().is_empty());
}

#[test]
fn undo_is_per_author() {
    let reg = CommandRegistry::with_builtins();
    let mut stage = base_stage(&reg);
    let title = "/comps/main/layers/title";
    let set =
        |v: f64| json!({"path": title, "attr": "opacity", "value": {"type": "float", "value": v}});
    run(&reg, &mut stage, "user:alice", "attr.set", set(10.0));
    run(
        &reg,
        &mut stage,
        "user:bob",
        "attr.set",
        json!({"path": title, "attr": "scale", "value": {"type": "vec2", "value": [50.0, 50.0]}}),
    );
    assert_eq!(stage.undo_label(&author("user:alice")), Some("Set Value"));

    let ev = stage.undo(&author("user:alice")).unwrap();
    assert_eq!(ev.origin, EventOrigin::Undo);
    assert_eq!(float(&stage, title, "opacity"), Some(100.0));
    // Bob's change survives Alice's undo.
    assert_eq!(
        stage.prim(&p(title)).unwrap().value("scale"),
        Some(&Value::Vec2([50.0, 50.0]))
    );

    stage.redo(&author("user:alice")).unwrap();
    assert_eq!(float(&stage, title, "opacity"), Some(10.0));
    assert!(!stage.can_redo(&author("user:alice")));

    // A new edit clears the redo stack.
    stage.undo(&author("user:alice")).unwrap();
    run(&reg, &mut stage, "user:alice", "attr.set", set(20.0));
    assert!(!stage.can_redo(&author("user:alice")));
    assert!(stage.undo(&author("user:nobody")).is_none());
}

/// A merge that brought nothing: Undo takes back the last thing that did.
#[test]
fn a_step_without_edits_is_no_step() {
    let reg = CommandRegistry::with_builtins();
    let mut stage = base_stage(&reg);
    let alice = author("user:alice");
    let title = "/comps/main/layers/title";
    let set = json!({"path": title, "attr": "opacity", "value": {"type": "float", "value": 7.0}});
    run(&reg, &mut stage, "user:alice", "attr.set", set);
    let label = stage.undo_label(&alice).map(str::to_owned);
    stage.push_undo(&alice, "Merge", Vec::new());
    assert_eq!(stage.undo_label(&alice).map(str::to_owned), label);
}

/// AE: Preferences > General > Levels of Undo.
#[test]
fn undo_limit_drops_the_oldest_steps() {
    let reg = CommandRegistry::with_builtins();
    let mut stage = base_stage(&reg);
    let title = "/comps/main/layers/title";
    let set =
        |v: f64| json!({"path": title, "attr": "opacity", "value": {"type": "float", "value": v}});
    let alice = author("user:alice");
    for v in 1..=5 {
        run(
            &reg,
            &mut stage,
            "user:alice",
            "attr.set",
            set(f64::from(v)),
        );
    }
    stage.set_undo_limit(3);
    assert_eq!(stage.undo_limit(), 3);
    run(&reg, &mut stage, "user:alice", "attr.set", set(6.0));
    let mut steps = 0;
    while stage.undo(&alice).is_some() {
        steps += 1;
    }
    assert_eq!(steps, 3);
    assert_eq!(float(&stage, title, "opacity"), Some(3.0));
    stage.set_undo_limit(0);
    assert_eq!(stage.undo_limit(), 1, "at least one level");
}

#[test]
fn delete_and_undo_restore_the_whole_subtree() {
    let reg = CommandRegistry::with_builtins();
    let mut stage = base_stage(&reg);
    let title = "/comps/main/layers/title";
    run(
        &reg,
        &mut stage,
        "user:a",
        "prim.create",
        json!({"path": "/comps/main/layers/bg", "prim_type": "Layer"}),
    );
    for (t, v) in [(0, 0.0), (705_600_000, 100.0)] {
        run(
            &reg,
            &mut stage,
            "user:a",
            "key.set",
            json!({"path": title, "attr": "opacity", "time": t, "keyframe": {"value": {"type": "float", "value": v}}}),
        );
    }
    run(
        &reg,
        &mut stage,
        "user:a",
        "attr.set_expression",
        json!({"path": title, "attr": "rotation", "source": "time * 36"}),
    );
    let before = trees_json(&stage, &SublayerId::root());

    run(
        &reg,
        &mut stage,
        "user:a",
        "prim.delete",
        json!({"path": "/comps/main"}),
    );
    assert!(!stage.has_prim(&p(title)));
    assert_eq!(stage.traverse(), vec![p("/comps")]);

    stage.undo(&author("user:a")).unwrap();
    assert_eq!(trees_json(&stage, &SublayerId::root()), before);
    assert_eq!(
        stage.children(&p("/comps/main/layers")),
        vec![p(title), p("/comps/main/layers/bg")]
    );
    stage.redo(&author("user:a")).unwrap();
    assert!(!stage.has_prim(&p("/comps/main")));
}

/// Up and down the whole history again and again: each step leads to the same
/// state every time. What a step brings back is another node than before, and
/// the steps around it still find it.
#[test]
fn undo_and_redo_lead_through_the_same_states_every_time() {
    let reg = CommandRegistry::with_builtins();
    let mut stage = base_stage(&reg);
    let layers = "/comps/main/layers";
    let steps = [
        (
            "prim.create",
            json!({"path": format!("{layers}/bg"), "prim_type": "Layer"}),
        ),
        (
            "prim.create",
            json!({"path": format!("{layers}/bg/effects"), "prim_type": "Folder"}),
        ),
        (
            "prim.create",
            json!({"path": format!("{layers}/bg/effects/blur"), "prim_type": "Effect"}),
        ),
        (
            "attr.set",
            json!({"path": format!("{layers}/bg/effects/blur"), "attr": "name",
                   "value": {"type": "string", "value": "Blur"}}),
        ),
        (
            "prim.delete",
            json!({"path": format!("{layers}/bg/effects/blur")}),
        ),
        (
            "prim.create",
            json!({"path": format!("{layers}/bg/effects/blur"), "prim_type": "Effect"}),
        ),
        (
            "prim.rename",
            json!({"path": format!("{layers}/bg"), "name": "back"}),
        ),
        (
            "prim.delete",
            json!({"path": format!("{layers}/back/effects/blur")}),
        ),
        ("prim.delete", json!({"path": format!("{layers}/back")})),
        ("prim.delete", json!({"path": "/comps/main"})),
    ];
    let who = author("user:a");
    let state = |stage: &Stage| trees_json(stage, &SublayerId::root());
    let mut states = vec![state(&stage)];
    for (id, params) in steps {
        run(&reg, &mut stage, "user:a", id, params);
        states.push(state(&stage));
    }
    let last = states.len() - 1;
    for round in 0..3 {
        for at in (0..last).rev() {
            stage.undo(&who).unwrap();
            assert_eq!(state(&stage), states[at], "round {round}, back to {at}");
        }
        for (at, there) in states.iter().enumerate().skip(1) {
            stage.redo(&who).unwrap();
            assert_eq!(&state(&stage), there, "round {round}, on to {at}");
        }
    }
}

#[test]
fn rename_moves_overrides_in_every_sublayer() {
    let reg = CommandRegistry::with_builtins();
    let mut stage = base_stage(&reg);
    run(
        &reg,
        &mut stage,
        "user:a",
        "sublayer.create",
        json!({"id": "anim"}),
    );
    run(
        &reg,
        &mut stage,
        "user:a",
        "sublayer.set_edit_target",
        json!({"id": "anim"}),
    );
    run(
        &reg,
        &mut stage,
        "user:a",
        "attr.set",
        json!({"path": "/comps/main/layers/title", "attr": "opacity", "value": {"type": "float", "value": 5.0}}),
    );

    run(
        &reg,
        &mut stage,
        "user:a",
        "prim.rename",
        json!({"path": "/comps/main", "name": "hero"}),
    );
    assert!(!stage.has_prim(&p("/comps/main")));
    assert_eq!(
        float(&stage, "/comps/hero/layers/title", "opacity"),
        Some(5.0)
    );
    assert!(
        stage
            .sublayer(&sl("anim"))
            .unwrap()
            .has_spec(&p("/comps/hero/layers/title"))
    );

    stage.undo(&author("user:a")).unwrap();
    assert_eq!(
        float(&stage, "/comps/main/layers/title", "opacity"),
        Some(5.0)
    );
    assert!(!stage.has_prim(&p("/comps/hero")));
}

#[test]
fn reorder_and_move_between_parents() {
    let reg = CommandRegistry::with_builtins();
    let mut stage = base_stage(&reg);
    for n in ["a", "b", "c"] {
        run(
            &reg,
            &mut stage,
            "user:a",
            "prim.create",
            json!({"path": format!("/comps/main/layers/{n}"), "prim_type": "Layer"}),
        );
    }
    let layers = |s: &Stage| -> Vec<String> {
        s.children(&p("/comps/main/layers"))
            .iter()
            .map(|c| c.name().to_owned())
            .collect()
    };
    assert_eq!(layers(&stage), ["title", "a", "b", "c"]);
    run(
        &reg,
        &mut stage,
        "user:a",
        "prim.move",
        json!({"from": "/comps/main/layers/c", "to": "/comps/main/layers/c", "index": 0}),
    );
    assert_eq!(layers(&stage), ["c", "title", "a", "b"]);
    run(
        &reg,
        &mut stage,
        "user:a",
        "prim.move",
        json!({"from": "/comps/main/layers/title", "to": "/comps/main/layers/title", "index": 3}),
    );
    assert_eq!(layers(&stage), ["c", "a", "b", "title"]);
    stage.undo(&author("user:a")).unwrap();
    assert_eq!(layers(&stage), ["c", "title", "a", "b"]);

    run(
        &reg,
        &mut stage,
        "user:a",
        "prim.move",
        json!({"from": "/comps/main/layers/a", "to": "/comps/a"}),
    );
    assert_eq!(layers(&stage), ["c", "title", "b"]);
    assert_eq!(
        stage.children(&p("/comps")),
        vec![p("/comps/main"), p("/comps/a")]
    );

    let err = reg
        .execute(
            &mut stage,
            &author("user:a"),
            "prim.move",
            json!({"from": "/comps", "to": "/comps/main/x"}),
        )
        .unwrap_err();
    assert!(
        matches!(err, CommandError::Model(ModelError::CyclicMove { .. })),
        "{err}"
    );
}

#[test]
fn failed_transaction_rolls_back_without_event_or_undo() {
    let reg = CommandRegistry::with_builtins();
    let mut stage = base_stage(&reg);
    let events = Arc::new(Mutex::new(0));
    let counter = events.clone();
    stage.subscribe(move |_| *counter.lock().unwrap() += 1);
    let before = trees_json(&stage, &SublayerId::root());
    let undo_before = stage.undo_label(&author("user:a")).map(str::to_owned);

    let res = stage.transact(&author("user:a"), "broken", |tx| {
        tx.apply(Op::CreatePrim {
            path: p("/comps/tmp"),
            specifier: Specifier::Def,
            prim_type: Some(PrimType::COMP),
            index: None,
        })?;
        tx.apply(Op::SetValue {
            path: p("/comps/tmp"),
            attr: "opacity".into(),
            value: Some(Value::Float(1.0)),
        })?;
        // Fails: no such prim.
        tx.apply(Op::DeletePrim { path: p("/nope") })
    });
    assert!(res.is_err());
    assert_eq!(trees_json(&stage, &SublayerId::root()), before);
    assert_eq!(*events.lock().unwrap(), 0);
    assert_eq!(
        stage.undo_label(&author("user:a")).map(str::to_owned),
        undo_before
    );
}

#[test]
fn guarded_transaction_never_writes_denied_sublayers() {
    let reg = CommandRegistry::with_builtins();
    let mut stage = base_stage(&reg);
    stage.create_sublayer(sl("agent/x"), 0).unwrap();
    stage.set_edit_target(&sl("agent/x")).unwrap();
    let root_version = stage.sublayer(&SublayerId::root()).unwrap().version();
    let only_agent = |id: &SublayerId| id.as_str().starts_with("agent/");
    let delete = reg.get("prim.delete").unwrap().clone();

    // A namespace edit would touch root: refused before anything is written.
    let res = stage.transact_guarded(&author("agent:x"), "delete", &only_agent, |tx| {
        delete.run_json(tx, json!({"path": "/comps/main/layers/title"}))
    });
    assert!(
        matches!(res, Err(CommandError::Model(ModelError::WriteDenied(ref id))) if *id == SublayerId::root()),
        "{res:?}"
    );
    assert_eq!(
        stage.sublayer(&SublayerId::root()).unwrap().version(),
        root_version
    );
    assert!(stage.has_prim(&p("/comps/main/layers/title")));

    // Stack and edit-target changes are guarded too.
    let res = stage.transact_guarded(&author("agent:x"), "t", &only_agent, |tx| {
        tx.set_edit_target(&SublayerId::root())
    });
    assert!(matches!(res, Err(ModelError::WriteDenied(_))));
    let res = stage.transact_guarded(&author("agent:x"), "t", &only_agent, |tx| {
        tx.create_sublayer(sl("anim/y"), 0)
    });
    assert!(matches!(res, Err(ModelError::WriteDenied(_))));
    assert_eq!(stage.layer_stack(), &[sl("agent/x"), SublayerId::root()]);

    // Allowed writes go through, with the usual undo.
    let set = reg.get("attr.set").unwrap().clone();
    stage
        .transact_guarded(&author("agent:x"), "set", &only_agent, |tx| {
            assert!(tx.may_write(&sl("agent/x")) && !tx.may_write(&SublayerId::root()));
            set.run_json(
                tx,
                json!({"path": "/comps/main/layers/title", "attr": "opacity", "value": {"type": "float", "value": 50.0}}),
            )
        })
        .unwrap();
    assert_eq!(
        float(&stage, "/comps/main/layers/title", "opacity"),
        Some(50.0)
    );
    assert!(stage.undo(&author("agent:x")).is_some());
    assert_eq!(
        float(&stage, "/comps/main/layers/title", "opacity"),
        Some(100.0)
    );
}

#[test]
fn events_report_paths_and_keyframe_ranges() {
    let reg = CommandRegistry::with_builtins();
    let mut stage = base_stage(&reg);
    let seen: Arc<Mutex<Vec<StageEvent>>> = Arc::default();
    let sink = seen.clone();
    let sub = stage.subscribe(move |e| sink.lock().unwrap().push(e.clone()));
    let title = "/comps/main/layers/title";
    for t in [10, 20, 30] {
        run(
            &reg,
            &mut stage,
            "user:a",
            "key.set",
            json!({"path": title, "attr": "opacity", "time": t, "keyframe": {"value": {"type": "float", "value": 1.0}}}),
        );
    }
    let ev = run(
        &reg,
        &mut stage,
        "user:a",
        "key.set",
        json!({"path": title, "attr": "opacity", "time": 20, "keyframe": {"value": {"type": "float", "value": 2.0}}}),
    );
    assert_eq!(
        ev.changes,
        vec![Change::AttrChanged {
            path: p(title),
            attr: "opacity".into(),
            range: TimeRange::new(Time(10), Time(31)),
        }]
    );
    assert!(ev.touches(&p("/comps/main")));
    assert!(!ev.touches(&p("/comps/other")));
    assert_eq!(seen.lock().unwrap().len(), 4);
    assert!(stage.unsubscribe(sub));
    run(
        &reg,
        &mut stage,
        "user:a",
        "key.remove",
        json!({"path": title, "attr": "opacity", "time": 30}),
    );
    assert_eq!(seen.lock().unwrap().len(), 4);
}

/// A thousand objects come on each side at once, and some of what was there changes on both: the
/// two are the same afterwards, with all of it, also when saved and read again.
#[test]
fn two_large_pastes_at_once_converge() {
    use bae_model::{AttrMap, AttrSpec, PrimSpec, PrimTree};
    fn object(who: &str, i: usize) -> PrimTree {
        let child = |name: &str, kind: &'static str, attrs: Vec<(&str, Value)>| PrimTree {
            name: name.into(),
            spec: PrimSpec {
                attrs: attrs
                    .into_iter()
                    .map(|(n, v)| (n, AttrSpec::with_value(v)))
                    .collect::<AttrMap>(),
                ..PrimSpec::def(PrimType::new(kind))
            },
            children: Vec::new(),
        };
        let mut group = child(
            &format!("{who}_{i}"),
            "ShapeGroup",
            vec![("name", Value::String(format!("{who} {i}")))],
        );
        group.children = vec![
            child(
                "Path_1",
                "Path",
                vec![
                    ("size", Value::Vec2([i as f64, 2.0])),
                    ("name", Value::String("Path 1".into())),
                ],
            ),
            child(
                "Fill_1",
                "Fill",
                vec![("color", Value::Color([0.1, 0.2, i as f64 / 1000.0, 1.0]))],
            ),
        ];
        group
    }
    fn paste(stage: &mut Stage, who: &str) {
        let author = author(&format!("user:{who}"));
        for part in 0..10 {
            let done: Result<_, ModelError> = stage.transact(&author, "Paste", |tx| {
                for i in part * 100..(part + 1) * 100 {
                    let tree = object(who, i);
                    let path = p("/comps/main/layers/title").child(&tree.name).unwrap();
                    let index = None;
                    tx.apply(Op::RestorePrim { path, tree, index })?;
                }
                Ok(())
            });
            done.unwrap();
        }
    }
    let reg = CommandRegistry::with_builtins();
    let mut a = base_stage(&reg);
    paste(&mut a, "first");
    let root = SublayerId::root();
    let read = |snapshot: &[u8]| {
        let layer = bae_model::Sublayer::from_snapshot(root.clone(), snapshot).unwrap();
        Stage::from_sublayers(vec![layer]).unwrap()
    };
    let mut b = read(&a.sublayer(&root).unwrap().export_snapshot().unwrap());
    let versions = [&a, &b].map(|s| s.sublayer(&root).unwrap().version());
    for (stage, who, x) in [(&mut a, "ann", 1.0), (&mut b, "bob", 2.0)] {
        paste(stage, who);
        for i in 0..50 {
            // The same path on both sides, and one of its own.
            let own = 100 + i + 100 * x as usize;
            for (i, attr) in [(i, "size"), (own, "position")] {
                let path = format!("/comps/main/layers/title/first_{i}/Path_1");
                let value = json!({"type": "vec2", "value": [x, i]});
                let params = json!({"path": path, "attr": attr, "value": value});
                run(&reg, stage, &format!("user:{who}"), "attr.set", params);
            }
        }
    }
    let news = |s: &Stage, since| s.sublayer(&root).unwrap().export_updates(since).unwrap();
    let (from_a, from_b) = (news(&a, &versions[0]), news(&b, &versions[1]));
    a.import_updates(&root, &from_b).unwrap();
    b.import_updates(&root, &from_a).unwrap();
    let all = trees_json(&a, &root);
    assert_eq!(all, trees_json(&b, &root));
    let title = p("/comps/main/layers/title");
    assert_eq!(a.children(&title).len(), 3000);
    for (who, i) in [("ann", 7), ("bob", 999), ("first", 400)] {
        let path = title.child(&format!("{who}_{i}")).unwrap();
        let there = a.sublayer(&root).unwrap().subtree(&path);
        assert_eq!(there, Some(object(who, i)), "{path}");
    }
    let again = read(&a.sublayer(&root).unwrap().export_snapshot().unwrap());
    assert_eq!(all, trees_json(&again, &root));
}

#[test]
fn two_stages_editing_one_sublayer_converge() {
    let reg = CommandRegistry::with_builtins();
    let mut a = base_stage(&reg);
    let root = SublayerId::root();
    let snapshot = a.sublayer(&root).unwrap().export_snapshot().unwrap();
    let mut b = Stage::from_sublayers(vec![
        bae_model::Sublayer::from_snapshot(root.clone(), &snapshot).unwrap(),
    ])
    .unwrap();
    assert_eq!(trees_json(&a, &root), trees_json(&b, &root));
    let va = a.sublayer(&root).unwrap().version();
    let vb = b.sublayer(&root).unwrap().version();

    let title = "/comps/main/layers/title";
    // Concurrent edits: different attributes of the same prim, a keyframe, two new
    // layers with the same name, and a rename on one side.
    run(
        &reg,
        &mut a,
        "user:a",
        "attr.set",
        json!({"path": title, "attr": "scale", "value": {"type": "vec2", "value": [1.0, 2.0]}}),
    );
    run(
        &reg,
        &mut a,
        "user:a",
        "prim.create",
        json!({"path": "/comps/main/layers/dup", "prim_type": "Layer"}),
    );
    run(
        &reg,
        &mut b,
        "user:b",
        "key.set",
        json!({"path": title, "attr": "position", "time": 0, "keyframe": {"value": {"type": "vec2", "value": [0.0, 0.0]}}}),
    );
    run(
        &reg,
        &mut b,
        "user:b",
        "prim.create",
        json!({"path": "/comps/main/layers/dup", "prim_type": "Layer"}),
    );
    run(
        &reg,
        &mut b,
        "user:b",
        "prim.rename",
        json!({"path": "/comps/main/layers/title", "name": "headline"}),
    );

    let a_updates = a.sublayer(&root).unwrap().export_updates(&va).unwrap();
    let b_updates = b.sublayer(&root).unwrap().export_updates(&vb).unwrap();
    let ev_b = b.import_updates(&root, &a_updates).unwrap();
    let ev_a = a.import_updates(&root, &b_updates).unwrap();
    assert_eq!(ev_a.origin, EventOrigin::Remote);
    assert!(
        ev_a.changes
            .iter()
            .any(|c| matches!(c, Change::PrimMoved { to, .. } if to.name() == "headline"))
    );
    assert!(!ev_b.is_empty());

    assert_eq!(trees_json(&a, &root), trees_json(&b, &root));
    let headline = "/comps/main/layers/headline";
    for s in [&a, &b] {
        let prim = s.prim(&p(headline)).expect("rename merged");
        assert_eq!(prim.value("scale"), Some(&Value::Vec2([1.0, 2.0])));
        assert_eq!(prim.attr("position").unwrap().keyframes.len(), 1);
        assert_eq!(prim.value("opacity"), Some(&Value::Float(100.0)));
        // Both same-named layers survive under deterministic, distinct paths.
        let dups = s
            .children(&p("/comps/main/layers"))
            .into_iter()
            .filter(|c| c.name().starts_with("dup"))
            .count();
        assert_eq!(dups, 2);
    }
    // Local undo still works after a merge and only touches local changes.
    b.undo(&author("user:b")).unwrap();
    assert!(b.has_prim(&p(title)));
    assert_eq!(
        b.prim(&p(title)).unwrap().value("scale"),
        Some(&Value::Vec2([1.0, 2.0]))
    );
}

#[test]
fn registry_metadata_and_param_validation() {
    let reg = CommandRegistry::with_builtins();
    assert!(reg.len() >= 12);
    let info = reg.get("key.set").unwrap().info();
    let schema = &info.params_schema;
    for field in ["path", "attr", "time", "keyframe"] {
        assert!(
            schema["properties"].get(field).is_some(),
            "{field} missing in {schema:?}"
        );
    }
    assert!(serde_json::to_string(schema).unwrap().contains("flicks"));

    let mut stage = Stage::new();
    let err = reg
        .execute(
            &mut stage,
            &author("user:a"),
            "prim.create",
            json!({"path": "no-slash", "prim_type": "Comp"}),
        )
        .unwrap_err();
    assert!(matches!(err, CommandError::InvalidParams { .. }), "{err}");
    let err = reg
        .execute(
            &mut stage,
            &author("user:a"),
            "prim.create",
            json!({"path": "/a/b", "prim_type": "Comp"}),
        )
        .unwrap_err();
    assert!(
        matches!(err, CommandError::Model(ModelError::NoSuchPrim(_))),
        "{err}"
    );
    assert!(matches!(
        reg.execute(&mut stage, &author("user:a"), "nope", json!({})),
        Err(CommandError::Unknown(_))
    ));
}

#[test]
fn plugin_commands_can_be_unregistered_by_owner() {
    struct Hello;
    #[derive(serde::Deserialize, schemars::JsonSchema)]
    struct HelloParams {}
    impl bae_model::Command for Hello {
        type Params = HelloParams;
        type Output = &'static str;
        const ID: &'static str = "com.example.hello";
        const TITLE: &'static str = "Hello";
        const DESCRIPTION: &'static str = "Says hello.";
        fn run(
            &self,
            _: &mut bae_model::Transaction<'_>,
            _: HelloParams,
        ) -> Result<&'static str, CommandError> {
            Ok("hello")
        }
    }
    let mut reg = CommandRegistry::with_builtins();
    let n = reg.len();
    reg.register_owned(Hello, Some("com.example")).unwrap();
    assert!(matches!(
        reg.register(Hello),
        Err(CommandError::Duplicate(_))
    ));
    let out = reg
        .execute(
            &mut Stage::new(),
            &author("user:a"),
            "com.example.hello",
            json!({}),
        )
        .unwrap();
    assert_eq!(out.output, json!("hello"));
    assert!(out.event.is_empty());
    assert_eq!(reg.unregister_owner("com.example"), 1);
    assert_eq!(reg.len(), n);
}

/// Acceptance: 10k prims open in < 500 ms; one attribute edit to event < 1 ms.
/// Timing asserts only run in optimized builds (`cargo test --release`).
#[test]
fn performance_budget() {
    let mut stage = Stage::new();
    let root = SublayerId::root();
    let n = 10_000;
    stage
        .transact(&AuthorId::system(), "build", |tx| {
            tx.apply(Op::CreatePrim {
                path: p("/comp"),
                specifier: Specifier::Def,
                prim_type: Some(PrimType::COMP),
                index: None,
            })?;
            for i in 0..n {
                let path = p(&format!("/comp/l{i}"));
                tx.apply(Op::CreatePrim {
                    path: path.clone(),
                    specifier: Specifier::Def,
                    prim_type: Some(PrimType::LAYER),
                    index: None,
                })?;
                tx.apply(Op::SetValue {
                    path: path.clone(),
                    attr: "opacity".into(),
                    value: Some(Value::Float(100.0)),
                })?;
                tx.apply(Op::SetKeyframe {
                    path,
                    attr: "transform:position".into(),
                    time: Time(0),
                    keyframe: Keyframe::linear([0.0, 0.0]),
                })?;
            }
            Ok::<_, ModelError>(())
        })
        .unwrap();
    let snapshot = stage.sublayer(&root).unwrap().export_snapshot().unwrap();

    let t0 = Instant::now();
    let layer = bae_model::Sublayer::from_snapshot(root.clone(), &snapshot).unwrap();
    let open = t0.elapsed();
    assert_eq!(layer.len(), n + 1);
    let mut opened = Stage::from_sublayers(vec![layer]).unwrap();
    let fired = Arc::new(Mutex::new(None));
    let sink = fired.clone();
    opened.subscribe(move |_| *sink.lock().unwrap() = Some(Instant::now()));

    let rounds = 200;
    let mut total = std::time::Duration::ZERO;
    for i in 0..rounds {
        let t = Instant::now();
        opened
            .apply_edits(
                &AuthorId::system(),
                "edit",
                vec![bae_model::Edit::new(
                    root.clone(),
                    Op::SetValue {
                        path: p("/comp/l5000"),
                        attr: "opacity".into(),
                        value: Some(Value::Float(i as f64)),
                    },
                )],
            )
            .unwrap();
        total += fired.lock().unwrap().unwrap() - t;
    }
    let per_edit = total / rounds;
    eprintln!(
        "open {n} prims: {open:?} ({} KiB snapshot); edit→event: {per_edit:?}",
        snapshot.len() / 1024
    );
    if !cfg!(debug_assertions) {
        assert!(open.as_millis() < 500, "open took {open:?}");
        assert!(per_edit.as_micros() < 1000, "edit→event took {per_edit:?}");
    }
}

/// Work of many parts that fails is gone, also what came before and after something the
/// user did meanwhile; that stays, and there is no step of the work to undo or redo.
#[test]
fn a_group_is_taken_back_and_nothing_else() {
    use bae_model::UndoGroup;
    let reg = CommandRegistry::with_builtins();
    let mut stage = base_stage(&reg);
    let (a, b) = (author("user:a"), author("user:b"));
    let title = "/comps/main/layers/title";
    let new = |stage: &mut Stage, by: &AuthorId, group: Option<UndoGroup>, name: &str| {
        let path = p("/comps/main/layers").child(name).unwrap();
        let made = stage.transact(by, "Paste", |tx| {
            if let Some(g) = group {
                tx.join_undo_group(g);
            }
            tx.apply(Op::CreatePrim {
                path: path.clone(),
                specifier: Default::default(),
                prim_type: Some(PrimType::LAYER),
                index: None,
            })
        });
        made.unwrap();
        path
    };
    let label = stage.undo_label(&a).map(str::to_owned);
    let (group, others) = (UndoGroup::new(), UndoGroup::new());
    assert!(stage.take_back(&a, group).is_none());
    let one = new(&mut stage, &a, Some(group), "one");
    let two = new(&mut stage, &a, Some(group), "two");
    stage
        .transact(&a, "Opacity", |tx| {
            tx.apply(Op::SetValue {
                path: p(title),
                attr: "opacity".into(),
                value: Some(Value::Float(40.0)),
            })
        })
        .unwrap();
    let three = new(&mut stage, &a, Some(group), "three");
    let theirs = new(&mut stage, &b, Some(others), "theirs");
    let event = stage.take_back(&a, group).unwrap();
    assert!(!event.changes.is_empty());
    for gone in [one, two, three] {
        assert!(!stage.has_prim(&gone), "{gone}");
    }
    assert!(stage.has_prim(&theirs));
    assert_eq!(float(&stage, title, "opacity"), Some(40.0));
    assert!(!stage.can_redo(&a));
    assert_eq!(stage.undo_label(&a), Some("Opacity"));
    stage.undo(&a).unwrap();
    assert_eq!(stage.undo_label(&a).map(str::to_owned), label);
    // What was undone of it while it went on does not come back either.
    let group = UndoGroup::new();
    let one = new(&mut stage, &a, Some(group), "one");
    stage.undo(&a).unwrap();
    assert!(stage.can_redo(&a));
    stage.take_back(&a, group);
    assert!(!stage.can_redo(&a) && !stage.has_prim(&one));
}

/// Transactions of one undo group are one step while nothing else happens in
/// between (a script run that waited for a dialog); the group can name it.
#[test]
fn an_undo_group_joins_transactions_into_one_step() {
    use bae_model::UndoGroup;
    let reg = CommandRegistry::with_builtins();
    let mut stage = base_stage(&reg);
    let a = author("user:a");
    let title = p("/comps/main/layers/title");
    let set = |stage: &mut Stage, group: Option<UndoGroup>, label: Option<&str>, v: f64| {
        stage
            .transact(&a, "Run Script", |tx| {
                if let Some(g) = group {
                    tx.join_undo_group(g);
                }
                if let Some(l) = label {
                    tx.set_undo_label(l);
                }
                tx.apply(Op::SetValue {
                    path: title.clone(),
                    attr: "opacity".into(),
                    value: Some(Value::Float(v)),
                })
            })
            .unwrap();
    };
    let run = UndoGroup::new();
    set(&mut stage, Some(run), None, 10.0);
    set(&mut stage, Some(run), Some("Bounce"), 20.0);
    set(&mut stage, Some(run), None, 30.0);
    assert_eq!(stage.undo_label(&a), Some("Bounce"));
    stage.undo(&a).unwrap();
    assert_eq!(
        float(&stage, "/comps/main/layers/title", "opacity"),
        Some(100.0)
    );
    assert_eq!(
        stage.undo_label(&a),
        Some("Set Value"),
        "one step for the run"
    );
    stage.redo(&a).unwrap();
    assert_eq!(
        float(&stage, "/comps/main/layers/title", "opacity"),
        Some(30.0)
    );

    // Another step in between: the group's next transaction is a step of its own.
    let other = UndoGroup::new();
    set(&mut stage, Some(other), None, 40.0);
    set(&mut stage, None, None, 50.0);
    set(&mut stage, Some(other), None, 60.0);
    stage.undo(&a).unwrap();
    assert_eq!(
        float(&stage, "/comps/main/layers/title", "opacity"),
        Some(50.0)
    );
    // Without a group a label still names the step.
    set(&mut stage, None, Some("Named"), 70.0);
    assert_eq!(stage.undo_label(&a), Some("Named"));
}

/// The commands of a dialog's OK carry one `undo_group`: one step.
#[test]
fn commands_of_one_undo_group_are_one_step() {
    use bae_model::{UNDO_GROUP, UndoGroup};
    let reg = CommandRegistry::with_builtins();
    let mut stage = base_stage(&reg);
    let a = author("user:a");
    let before = stage.undo_label(&a).map(str::to_owned);
    let ok = UndoGroup::new();
    for v in [10.0, 20.0, 30.0] {
        let mut params = opacity(v);
        params[UNDO_GROUP] = json!(ok);
        reg.execute(&mut stage, &a, "attr.set", params).unwrap();
    }
    stage.undo(&a).unwrap();
    assert_eq!(title_opacity(&stage), Some(100.0));
    assert_eq!(stage.undo_label(&a).map(str::to_owned), before);
}

fn opacity(v: f64) -> serde_json::Value {
    json!({"path": "/comps/main/layers/title", "attr": "opacity", "value": {"type": "float", "value": v}})
}

fn title_opacity(stage: &Stage) -> Option<f64> {
    float(stage, "/comps/main/layers/title", "opacity")
}

/// A dialog's live preview shows its values and leaves no trace: nothing in
/// the documents (what is saved and synced), no step to undo, and what could
/// be redone still can.
#[test]
fn a_preview_is_shown_but_not_in_the_project() {
    use bae_model::PREVIEW;
    let reg = CommandRegistry::with_builtins();
    let mut stage = base_stage(&reg);
    let a = author("user:a");
    run(&reg, &mut stage, "user:a", "attr.set", opacity(80.0));
    stage.undo(&a).unwrap();
    let root = SublayerId::root();
    let saved = |stage: &Stage| {
        let layer = stage.sublayer(&root).unwrap();
        let file = layer.export_snapshot().unwrap();
        let file = Sublayer::from_snapshot(root.clone(), &file).unwrap();
        (layer.version(), file.to_trees())
    };
    let (before, undo) = (saved(&stage), stage.undo_label(&a).map(str::to_owned));
    let events = Arc::new(Mutex::new(Vec::new()));
    let seen = events.clone();
    stage.subscribe(move |e| seen.lock().unwrap().push(e.origin));

    for v in [10.0, 20.0] {
        let mut params = opacity(v);
        params[PREVIEW] = json!(true);
        reg.execute(&mut stage, &a, "attr.set", params).unwrap();
        assert!(stage.has_preview());
        assert_eq!(title_opacity(&stage), Some(v));
        assert!(saved(&stage) == before, "written to the document");
    }
    let edition = stage.sublayer(&root).unwrap().preview_edition();
    assert!(edition.is_some());
    let back = stage.end_preview().unwrap();
    assert!(back.touches(&p("/comps/main/layers/title")));
    assert_eq!(title_opacity(&stage), Some(100.0));
    assert!(!stage.has_preview() && stage.end_preview().is_none());
    assert_eq!(stage.sublayer(&root).unwrap().preview_edition(), None);
    assert_eq!(*events.lock().unwrap(), [EventOrigin::Preview; 3]);
    assert!(saved(&stage) == before);
    assert_eq!(stage.undo_label(&a).map(str::to_owned), undo);
    assert!(stage.can_redo(&a), "a preview is no step");

    // A real step takes an open preview back first.
    let mut params = opacity(5.0);
    params[PREVIEW] = json!(true);
    reg.execute(&mut stage, &a, "attr.set", params).unwrap();
    run(
        &reg,
        &mut stage,
        "user:a",
        "attr.set",
        json!({"path": "/comps/main", "attr": "name", "value": {"type": "string", "value": "Main"}}),
    );
    assert_eq!(title_opacity(&stage), Some(100.0));
}

/// What a preview shows is what the same edits come to for real, for every
/// kind of edit, and taking it back shows what was there, order included.
#[test]
fn a_preview_shows_what_the_edits_come_to() {
    let reg = CommandRegistry::with_builtins();
    let build = || {
        let mut stage = base_stage(&reg);
        for name in ["one", "two", "three"] {
            let path = format!("/comps/main/layers/{name}");
            let params = json!({"path": path, "prim_type": "Layer"});
            run(&reg, &mut stage, "user:a", "prim.create", params);
        }
        stage
    };
    let layer = |name: &str| p("/comps/main/layers").child(name).unwrap();
    let key = |v: f64| Keyframe::linear(Value::Float(v));
    let second = Time::from_seconds(1.0);
    let attr = |name: &str| (layer(name), "opacity".to_owned());
    let edits = |tx: &mut bae_model::Transaction<'_>| -> Result<(), ModelError> {
        let (path, attr) = attr("one");
        for time in [Time::ZERO, second] {
            tx.apply(Op::SetKeyframe {
                path: path.clone(),
                attr: attr.clone(),
                time,
                keyframe: key(time.as_seconds()),
            })?;
        }
        tx.apply(Op::RemoveKeyframe {
            path,
            attr,
            time: Time::ZERO,
        })?;
        tx.apply(Op::MovePrim {
            from: layer("three"),
            to: layer("first"),
            index: Some(0),
        })?;
        tx.apply(Op::MovePrim {
            from: layer("one"),
            to: layer("one"),
            index: Some(2),
        })?;
        tx.apply(Op::CreatePrim {
            path: layer("new"),
            specifier: Specifier::Def,
            prim_type: Some(PrimType::LAYER),
            index: Some(1),
        })?;
        tx.apply(Op::MovePrim {
            from: layer("title"),
            to: layer("new").child("title").unwrap(),
            index: None,
        })?;
        tx.apply(Op::DeletePrim { path: layer("two") })?;
        tx.apply(Op::SetPrimType {
            path: layer("one"),
            prim_type: None,
        })?;
        tx.apply(Op::SetMeta {
            key: "note".into(),
            value: Some("x".into()),
        })
    };
    let shown = |stage: &Stage| {
        let root = stage.sublayer(&SublayerId::root()).unwrap();
        (root.to_trees(), root.meta("note").map(str::to_owned))
    };
    let a = author("user:a");
    let mut real = build();
    real.transact(&a, "edits", edits).unwrap();
    let mut stage = build();
    let before = shown(&stage);
    stage.preview(&a, &|_| true, edits).unwrap();
    assert_eq!(shown(&stage), shown(&real));
    stage.end_preview().unwrap();
    assert_eq!(shown(&stage), before);
    // The documents were left alone: the same edits still work for real.
    stage.transact(&a, "edits", edits).unwrap();
    assert_eq!(shown(&stage), shown(&real));
}

/// A collaborator's edit that arrives while a preview is shown takes the
/// preview back (the dialog shows it again) and is kept; one that fails
/// half way leaves the preview as it was.
#[test]
fn imports_and_failures_during_a_preview() {
    let reg = CommandRegistry::with_builtins();
    let mut stage = base_stage(&reg);
    let root = SublayerId::root();
    let layer = stage.sublayer(&root).unwrap();
    let copy = layer.export_snapshot().unwrap();
    let since = layer.version();
    let mut other = Stage::from_sublayers(vec![
        bae_model::Sublayer::from_snapshot(root.clone(), &copy).unwrap(),
    ])
    .unwrap();
    run(&reg, &mut other, "user:b", "attr.set", opacity(40.0));
    let update = other
        .sublayer(&root)
        .unwrap()
        .export_updates(&since)
        .unwrap();

    let a = author("user:a");
    let set = |tx: &mut bae_model::Transaction<'_>, v: f64| {
        tx.apply(Op::SetValue {
            path: p("/comps/main/layers/title"),
            attr: "opacity".into(),
            value: Some(Value::Float(v)),
        })
    };
    stage.preview(&a, &|_| true, |tx| set(tx, 10.0)).unwrap();
    let failed = stage.preview(&a, &|_| true, |tx| {
        set(tx, 20.0)?;
        tx.apply(Op::DeletePrim { path: p("/none") })
    });
    assert!(failed.is_err());
    assert_eq!(title_opacity(&stage), Some(10.0));
    stage.import_updates(&root, &update).unwrap();
    assert!(!stage.has_preview());
    assert_eq!(title_opacity(&stage), Some(40.0));
    // Nothing of the preview reaches them.
    let back = stage.sublayer(&root).unwrap();
    assert_eq!(back.version(), other.sublayer(&root).unwrap().version());
}

/// A step that adds a layer in an agent's proposal (with the `over` specs
/// it makes there for the comp above) and turns back to root at the end
/// leaves the AE ids of what was there alone, even two comps that carry
/// one id after a merge (the reader tells them apart): only what the step
/// made is numbered (#1249).
#[test]
fn adding_in_a_proposal_leaves_existing_ae_ids_alone() {
    let reg = CommandRegistry::with_builtins();
    let mut stage = base_stage(&reg);
    run(
        &reg,
        &mut stage,
        "user:a",
        "prim.create",
        json!({"path": "/comps/second", "prim_type": "Comp"}),
    );
    let stored =
        |stage: &Stage, path: &str| stage.prim(&p(path)).and_then(|v| v.value("ae_id").cloned());
    // Two comps with one id, as comps made on two machines at once merge.
    stage
        .transact(&author("user:a"), "merged", |tx| {
            tx.apply(Op::SetValue {
                path: p("/comps/second"),
                attr: "ae_id".into(),
                value: Some(Value::Int(1)),
            })
        })
        .unwrap();
    stage.create_sublayer(sl("agent/x"), 0).unwrap();
    let before: Vec<_> = ["/comps/main", "/comps/main/layers/title", "/comps/second"]
        .iter()
        .map(|path| stored(&stage, path))
        .collect();
    let create = reg.get("prim.create").unwrap().clone();
    let event = stage
        .transact(
            &author("agent:x"),
            "add",
            |tx| -> Result<(), CommandError> {
                tx.set_edit_target(&sl("agent/x"))?;
                create.run_json(
                    tx,
                    json!({"path": "/comps/main/layers/new", "prim_type": "Layer"}),
                )?;
                tx.set_edit_target(&SublayerId::root())?;
                Ok(())
            },
        )
        .unwrap()
        .1;
    let after: Vec<_> = ["/comps/main", "/comps/main/layers/title", "/comps/second"]
        .iter()
        .map(|path| stored(&stage, path))
        .collect();
    assert_eq!(after, before);
    assert!(
        !event.sublayers.contains(&SublayerId::root()),
        "root written: {event:?}"
    );
    // The new layer has an id of its own, in the proposal, after every id
    // scripts see.
    let Some(Value::Int(new)) = stored(&stage, "/comps/main/layers/new") else {
        panic!("no id")
    };
    let ids = stage.ae_ids();
    assert!(
        ids.values().filter(|id| **id == new).count() == 1,
        "{ids:?}"
    );
}

/// AE's layer ids (`ae_id`): new layers count up from 1, a deleted layer
/// brought back by undo keeps its id, and a new layer after that takes the
/// next one.
#[test]
fn layers_and_items_get_ae_ids() {
    let reg = CommandRegistry::with_builtins();
    let mut stage = base_stage(&reg);
    let id = |stage: &Stage, path: &str| match stage
        .prim(&p(path))
        .and_then(|v| v.value("ae_id").cloned())
    {
        Some(Value::Int(i)) => i,
        other => panic!("{path}: {other:?}"),
    };
    // One count for project items and layers, as in AE; the model's
    // top-level containers are not items.
    let title = "/comps/main/layers/title";
    assert_eq!(id(&stage, "/comps/main"), 1);
    assert_eq!(id(&stage, title), 2);
    assert!(stage.prim(&p("/comps")).unwrap().value("ae_id").is_none());
    run(
        &reg,
        &mut stage,
        "user:a",
        "prim.create",
        json!({"path": "/comps/main/layers/bg", "prim_type": "Layer"}),
    );
    assert_eq!(id(&stage, "/comps/main/layers/bg"), 3);
    run(
        &reg,
        &mut stage,
        "user:a",
        "prim.delete",
        json!({"path": title}),
    );
    stage.undo(&author("user:a")).unwrap();
    assert_eq!(id(&stage, title), 2);
    run(
        &reg,
        &mut stage,
        "user:a",
        "prim.create",
        json!({"path": "/comps/main/layers/fx", "prim_type": "Layer"}),
    );
    assert_eq!(id(&stage, "/comps/main/layers/fx"), 4);
    run(
        &reg,
        &mut stage,
        "user:a",
        "prim.create",
        json!({"path": "/comps/second", "prim_type": "Comp"}),
    );
    assert_eq!(id(&stage, "/comps/second"), 5);
    // What scripts and plug-ins see; a prim with no AE id by a stable hash.
    assert_eq!(stage.persistent_id(&p("/comps/second")), 5);
    let hash = stage.persistent_id(&p("/comps"));
    assert!((1..1 << 31).contains(&hash));
    assert_eq!(stage.persistent_id(&p("/comps")), hash);
}

/// A copy brings the id of its original along and gets another; the original keeps its own. That
/// the project was opened again meanwhile, so that Loro counts what is made from 0 and takes the
/// copy for the older of the two, makes no difference.
#[test]
fn a_copy_leaves_the_ae_id_to_its_original() {
    let reg = CommandRegistry::with_builtins();
    let mut stage = base_stage(&reg);
    let (title, copy) = (p("/comps/main/layers/title"), p("/comps/main/layers/copy"));
    let bg = json!({"path": "/comps/main/layers/bg", "prim_type": "Layer"});
    run(&reg, &mut stage, "user:a", "prim.create", bg);
    let root = SublayerId::root();
    for opened_again in [false, true] {
        if opened_again {
            let file = stage.sublayer(&root).unwrap().export_snapshot().unwrap();
            let layer = Sublayer::from_snapshot(root.clone(), &file).unwrap();
            stage = Stage::from_sublayers(vec![layer]).unwrap();
        }
        let mut tree = stage.sublayer(&root).unwrap().subtree(&title).unwrap();
        tree.name = "copy".into();
        let paste = |tx: &mut bae_model::Transaction<'_>| {
            tx.apply(Op::RestorePrim {
                path: copy.clone(),
                tree,
                index: None,
            })
        };
        stage.transact(&author("user:a"), "copy", paste).unwrap();
        let ids = [&title, &copy].map(|path| stage.ae_id(path));
        assert_eq!(ids, [Some(2), Some(4)], "opened again: {opened_again}");
        stage.undo(&author("user:a")).unwrap();
    }
}

/// The ids are worked out again when a prim comes, goes or is numbered, not
/// when something else is set, as on every step of a drag.
#[test]
fn ae_ids_stay_worked_out_while_other_attributes_change() {
    let reg = CommandRegistry::with_builtins();
    let mut stage = base_stage(&reg);
    let title = "/comps/main/layers/title";
    let set = |stage: &mut Stage, attr: &str, value: Value| {
        let params = json!({"path": title, "attr": attr, "value": value});
        run(&reg, stage, "user:a", "attr.set", params);
    };
    let before = stage.ae_ids();
    set(&mut stage, "opacity", Value::Float(40.0));
    stage.undo(&author("user:a")).unwrap();
    assert!(Arc::ptr_eq(&before, &stage.ae_ids()));
    set(&mut stage, "ae_id", Value::Int(70));
    assert_eq!(stage.ae_id(&p(title)), Some(70));
    // A step reads them half way and fails: they are as before it.
    let failed = stage.transact(&author("user:a"), "fails", |tx| {
        tx.apply(Op::DeletePrim { path: p(title) })?;
        assert_eq!(tx.stage().ae_id(&p(title)), None);
        Err::<(), _>(ModelError::RootNotEditable)
    });
    assert!(failed.is_err());
    assert_eq!(stage.ae_id(&p(title)), Some(70));
    let renamed = json!({"path": title, "name": "heading"});
    run(&reg, &mut stage, "user:a", "prim.rename", renamed);
    assert_eq!(stage.ae_id(&p("/comps/main/layers/heading")), Some(70));
    assert_eq!(stage.ae_id(&p(title)), None);
}

fn curve(keys: &[(f64, f64)]) -> bae_model::AttrSpec {
    let mut spec = bae_model::AttrSpec::default();
    for (time, value) in keys {
        let key = Keyframe::linear(Value::Float(*value));
        spec.keyframes.insert(Time::from_seconds(*time), key);
    }
    spec
}

fn whole(path: &PrimPath, keys: &[(f64, f64)]) -> Op {
    Op::SetAttr {
        path: path.clone(),
        attr: "opacity".into(),
        spec: Some(curve(keys)),
    }
}

/// Two people each change another keyframe of a property at the same time, by commands that
/// write the property whole: both have both changes, whoever has edited more until then.
#[test]
fn keyframes_changed_by_two_people_at_once_all_stay() {
    let reg = CommandRegistry::with_builtins();
    let root = SublayerId::root();
    let title = p("/comps/main/layers/title");
    let start = [(0.0, 1.0), (1.0, 2.0), (2.0, 3.0)];
    for busy in [0, 1] {
        let mut a = base_stage(&reg);
        let who = [author("user:a"), author("user:b")];
        let write = |stage: &mut Stage, who: &AuthorId, op: Op| {
            stage.transact(who, "edit", |tx| tx.apply(op)).unwrap();
        };
        write(&mut a, &who[0], whole(&title, &start));
        let snapshot = a.sublayer(&root).unwrap().export_snapshot().unwrap();
        let b = bae_model::Sublayer::from_snapshot(root.clone(), &snapshot).unwrap();
        let mut both = [a, Stage::from_sublayers(vec![b]).unwrap()];
        let since = both
            .each_ref()
            .map(|s| s.sublayer(&root).unwrap().version());
        // (Of two edits of one thing the one that knows of more goes.)
        for n in 0..20 {
            let value = Some(Value::Float(f64::from(n)));
            let (path, attr) = (title.clone(), "scale".to_owned());
            write(
                &mut both[busy],
                &who[busy],
                Op::SetValue { path, attr, value },
            );
        }
        let ann = [(0.0, 10.0), (1.0, 2.0), (2.0, 3.0)];
        let bob = [(0.0, 1.0), (1.0, 2.0), (2.0, 30.0), (3.0, 4.0)];
        write(&mut both[0], &who[0], whole(&title, &ann));
        write(&mut both[1], &who[1], whole(&title, &bob));
        let updates = [0, 1].map(|i| {
            let layer = both[i].sublayer(&root).unwrap();
            layer.export_updates(&since[i]).unwrap()
        });
        both[0].import_updates(&root, &updates[1]).unwrap();
        both[1].import_updates(&root, &updates[0]).unwrap();
        let all = curve(&[(0.0, 10.0), (1.0, 2.0), (2.0, 30.0), (3.0, 4.0)]);
        for stage in &both {
            assert_eq!(stage.prim(&title).unwrap().attr("opacity"), Some(&all));
        }
    }
}

/// A step that writes a property again and again, among other edits and moves of its prim,
/// goes back at once to how all was, comes again as it was, and leaves nothing when it fails.
#[test]
fn a_step_that_writes_a_property_many_times_undoes_at_once() {
    let reg = CommandRegistry::with_builtins();
    let mut stage = base_stage(&reg);
    let root = SublayerId::root();
    let ann = author("user:a");
    let title = p("/comps/main/layers/title");
    let other = p("/comps/main/layers/other");
    let start = [(0.0, 1.0), (1.0, 2.0)];
    let first = whole(&title, &start);
    stage.transact(&ann, "start", |tx| tx.apply(first)).unwrap();
    let before = trees_json(&stage, &root);
    let edits = |tx: &mut bae_model::Transaction<'_>| -> Result<(), ModelError> {
        let mut keys = start.to_vec();
        for n in 0..60 {
            keys.push((2.0 + f64::from(n), f64::from(n)));
            tx.apply(whole(&title, &keys))?;
            tx.apply(Op::SetKeyframe {
                path: title.clone(),
                attr: "opacity".into(),
                time: Time::ZERO,
                keyframe: Keyframe::linear(Value::Float(f64::from(-n))),
            })?;
            tx.apply(Op::SetValue {
                path: title.clone(),
                attr: "scale".into(),
                value: Some(Value::Float(f64::from(n))),
            })?;
        }
        let there_and_back = [(&title, &other), (&other, &title), (&title, &other)];
        for (n, (from, to)) in there_and_back.into_iter().enumerate() {
            tx.apply(Op::MovePrim {
                from: from.clone(),
                to: to.clone(),
                index: None,
            })?;
            tx.apply(whole(to, &[(n as f64, 5.0)]))?;
            tx.apply(whole(to, &keys[n..]))?;
        }
        Ok(())
    };
    stage.transact(&ann, "many", edits).unwrap();
    let after = trees_json(&stage, &root);
    assert_ne!(before, after);
    for _ in 0..2 {
        stage.undo(&ann).unwrap();
        assert_eq!(trees_json(&stage, &root), before);
        stage.redo(&ann).unwrap();
        assert_eq!(trees_json(&stage, &root), after);
    }
    stage.undo(&ann).unwrap();
    let failed = stage.transact(&ann, "fails", |tx| {
        edits(tx)?;
        Err::<(), _>(ModelError::PrimNotFound {
            sublayer: root.clone(),
            path: p("/nowhere"),
        })
    });
    assert!(failed.is_err());
    assert_eq!(trees_json(&stage, &root), before);
}
