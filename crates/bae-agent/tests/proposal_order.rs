//! Proposal review must preserve ordered children, including across partial
//! transfers, undo, exports and remote imports of the underlying Loro trees.
use bae_model::{AuthorId, CommandRegistry, PrimPath, Stage, Sublayer, SublayerId, Value};
use serde_json::{Value as Json, json};

fn id(s: &str) -> SublayerId {
    SublayerId::new(s).unwrap()
}
fn path(s: &str) -> PrimPath {
    PrimPath::new(s).unwrap()
}
fn user() -> AuthorId {
    AuthorId::new("user:reviewer").unwrap()
}
fn registry() -> CommandRegistry {
    let mut reg = CommandRegistry::with_builtins();
    bae_agent::register_commands(&mut reg);
    reg
}
fn run(reg: &CommandRegistry, stage: &mut Stage, cmd: &str, args: Json) {
    reg.execute(stage, &user(), cmd, args).unwrap();
}
fn create(reg: &CommandRegistry, stage: &mut Stage, p: &str, ty: &str, index: usize) {
    let author = AuthorId::new("agent:maker").unwrap();
    reg.execute(
        stage,
        &author,
        "prim.create",
        json!({"path":p,"prim_type":ty,"index":index}),
    )
    .unwrap();
    reg.execute(
        stage,
        &author,
        "attr.set",
        json!({"path":p,"attr":"name","value":Value::String(path(p).name().into())}),
    )
    .unwrap();
}
fn propose(reg: &CommandRegistry, s: &mut Stage, agent: &str, prefix: &str, n: usize, ty: &str) {
    s.create_sublayer(id(agent), 0).unwrap();
    s.set_edit_target(&id(agent)).unwrap();
    for i in 0..n {
        create(reg, s, &format!("/items/{prefix}{i}"), ty, 0);
    }
    s.set_edit_target(&SublayerId::root()).unwrap();
}
fn items(s: &Stage) -> Vec<PrimPath> {
    s.children(&path("/items"))
}
fn base(reg: &CommandRegistry) -> Stage {
    let mut s = Stage::new();
    create(reg, &mut s, "/items", "Folder", 0);
    s
}

#[test]
fn whole_subtree_attribute_and_takeover_keep_every_kind_in_place() {
    let reg = registry();
    for ty in [
        "Layer",
        "Effect",
        "Mask",
        "ShapeGroup",
        "TextAnimator",
        "Folder",
    ] {
        let mut s = base(&reg);
        propose(&reg, &mut s, "agent/a", "item", 30, ty);
        let before = items(&s);
        assert_eq!(before[29], path("/items/item0"));
        for (cmd, params) in [
            ("proposal.accept", json!({"sublayer":"agent/a"})),
            (
                "proposal.accept",
                json!({"sublayer":"agent/a","path":before[29]}),
            ),
            (
                "proposal.accept",
                json!({"sublayer":"agent/a","path":before[29],"attr":"name"}),
            ),
            (
                "attr.set",
                json!({"path":before[29],"attr":"name","value":Value::String("Taken".into())}),
            ),
        ] {
            run(&reg, &mut s, cmd, params.clone());
            assert_eq!(items(&s), before, "{ty} {params}");
            if params.get("path").is_some() {
                assert!(
                    !s.sublayer(&SublayerId::root())
                        .unwrap()
                        .has_spec(&before[0])
                );
            }
            s.undo(&user()).unwrap();
            assert_eq!(items(&s), before, "undo {ty}");
            s.redo(&user()).unwrap();
            assert_eq!(items(&s), before, "redo {ty}");
            s.undo(&user()).unwrap();
        }
    }
}

#[test]
fn arbitrary_insertions_then_arbitrary_subsets_preserve_the_order() {
    let reg = registry();
    let mut seed = 47u32;
    let mut random = |n: usize| {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        ((seed >> 8) as usize) % n
    };
    for _ in 0..12 {
        let mut s = base(&reg);
        let n = 6 + random(25);
        s.create_sublayer(id("agent/a"), 0).unwrap();
        s.set_edit_target(&id("agent/a")).unwrap();
        for i in 0..n {
            create(
                &reg,
                &mut s,
                &format!("/items/p{i}"),
                "Layer",
                random(i + 1),
            );
        }
        s.set_edit_target(&SublayerId::root()).unwrap();
        let before = items(&s);
        let mut left = before.clone();
        for _ in 0..1 + random(n - 1) {
            let p = left.swap_remove(random(left.len()));
            let mut params = json!({"sublayer":"agent/a","path":p});
            if random(3) == 0 {
                params["attr"] = json!("name");
            }
            run(&reg, &mut s, "proposal.accept", params);
            assert_eq!(items(&s), before);
        }
        run(
            &reg,
            &mut s,
            "proposal.accept",
            json!({"sublayer":"agent/a"}),
        );
        assert_eq!(items(&s), before);
        assert_eq!(
            s.sublayer(&SublayerId::root())
                .unwrap()
                .children(&path("/items")),
            before
        );
        s.undo(&user()).unwrap();
        assert_eq!(items(&s), before);
    }
}

/// Until each has all of the other's: a computer may join or repeat something
/// when it gets the other's edits.
fn exchange(a: &mut Stage, b: &mut Stage) {
    let send = |from: &Stage, to: &mut Stage| {
        for layer in from.sublayers() {
            let has = to.sublayer(layer.id()).unwrap().version();
            let update = layer.export_updates(&has).unwrap();
            to.import_updates(layer.id(), &update).unwrap();
        }
    };
    for _ in 0..3 {
        send(a, b);
        send(b, a);
    }
}
fn sync(s: &Stage, peer: &mut Stage) {
    for layer in s.sublayers() {
        let v = peer.sublayer(layer.id()).unwrap().version();
        peer.import_updates(layer.id(), &layer.export_updates(&v).unwrap())
            .unwrap();
    }
    assert_eq!(items(peer), items(s));
    let playback = Stage::from_sublayers(
        s.sublayers()
            .map(|l| Sublayer::from_mirror(l.mirror()))
            .collect(),
    )
    .unwrap();
    assert_eq!(items(&playback), items(s));
}

#[test]
fn interleaved_agents_accept_reject_and_sync() {
    let reg = registry();
    let mut s = base(&reg);
    create(&reg, &mut s, "/items/original", "Layer", 0);
    propose(&reg, &mut s, "agent/a", "a", 4, "Layer");
    propose(&reg, &mut s, "agent/b", "b", 4, "Layer");
    let before = items(&s);
    let mut peer = s.snapshot_reader()().unwrap();
    for (agent, name) in [("agent/b", "b1"), ("agent/a", "a0"), ("agent/b", "b3")] {
        run(
            &reg,
            &mut s,
            "proposal.accept",
            json!({"sublayer":agent,"path":format!("/items/{name}")}),
        );
        assert_eq!(items(&s), before);
        sync(&s, &mut peer);
    }
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("interleaved.bae");
    bae_model::Project::from_stage(s.snapshot_reader()().unwrap())
        .save_as(&file)
        .unwrap();
    assert_eq!(
        items(&bae_model::Project::open(file).unwrap().stage),
        before
    );
    run(
        &reg,
        &mut s,
        "proposal.reject",
        json!({"sublayer":"agent/a"}),
    );
    let remaining: Vec<_> = before
        .iter()
        .filter(|p| !p.name().starts_with('a') || p.name() == "a0")
        .cloned()
        .collect();
    assert_eq!(items(&s), remaining);
    sync(&s, &mut peer);
    s.undo(&user()).unwrap();
    assert_eq!(items(&s), before);
    sync(&s, &mut peer);
    run(
        &reg,
        &mut s,
        "proposal.accept",
        json!({"sublayer":"agent/a"}),
    );
    run(
        &reg,
        &mut s,
        "proposal.accept",
        json!({"sublayer":"agent/b"}),
    );
    assert_eq!(items(&s), before);
    sync(&s, &mut peer);
}

#[test]
fn older_trees_without_order_metadata_keep_their_weakest_occurrence() {
    let reg = registry();
    let mut s = base(&reg);
    propose(&reg, &mut s, "agent/a", "p", 3, "Layer");
    // An old project where editing p0 already put an over in root. Loading
    // it must not silently change its current picture to the proposal's order.
    s.transact(&user(), "legacy over", |tx| {
        tx.apply(bae_model::Op::CreatePrim {
            path: path("/items/p0"),
            specifier: bae_model::Specifier::Over,
            prim_type: None,
            index: None,
        })
    })
    .unwrap();
    let original = ["p0", "p2", "p1"].map(|n| path(&format!("/items/{n}")));
    assert_eq!(items(&s), original);
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("legacy.bae");
    bae_model::Project::from_stage(s).save_as(&file).unwrap();
    let mut reopened = bae_model::Project::open(file).unwrap().stage;
    assert_eq!(items(&reopened), original);
    run(
        &reg,
        &mut reopened,
        "proposal.accept",
        json!({"sublayer":"agent/a"}),
    );
    assert_eq!(items(&reopened), original);
}

#[test]
fn peers_accept_different_children_concurrently() {
    let reg = registry();
    let mut a = base(&reg);
    propose(&reg, &mut a, "agent/a", "p", 7, "Layer");
    let original = items(&a);
    let mut b = a.snapshot_reader()().unwrap();
    run(
        &reg,
        &mut a,
        "proposal.accept",
        json!({"sublayer":"agent/a","path":original[5]}),
    );
    run(
        &reg,
        &mut b,
        "proposal.accept",
        json!({"sublayer":"agent/a","path":original[2]}),
    );
    sync(&a, &mut b);
    sync(&b, &mut a);
    assert_eq!(items(&a), original);
    run(
        &reg,
        &mut b,
        "proposal.accept",
        json!({"sublayer":"agent/a"}),
    );
    sync(&b, &mut a);
    assert_eq!(items(&a), original);
}

/// One person accepts a proposed layer while the other changes it, or works in
/// it: it is one layer for both, with the change.
#[test]
fn a_layer_accepted_while_somebody_changes_it_stays_one() {
    let reg = registry();
    // Whose is the later one is up to their documents' numbers.
    for round in 0..8 {
        let mut a = base(&reg);
        propose(&reg, &mut a, "agent/a", "p", 3, "Layer");
        let original = items(&a);
        let mut b = a.snapshot_reader()().unwrap();
        run(
            &reg,
            &mut a,
            "proposal.accept",
            json!({"sublayer":"agent/a"}),
        );
        let layer = &original[1];
        let opacity = json!({"path":layer,"attr":"opacity","value":Value::Float(40.0)});
        run(&reg, &mut b, "attr.set", opacity);
        let mask = format!("{layer}/mask");
        run(
            &reg,
            &mut b,
            "prim.create",
            json!({"path":mask,"prim_type":"Mask"}),
        );
        exchange(&mut a, &mut b);
        for (who, stage) in [("a", &a), ("b", &b)] {
            assert_eq!(items(stage), original, "round {round}, {who}");
            let view = stage.prim(layer).unwrap();
            let value = |attr: &str| view.value(attr).cloned();
            assert_eq!(value("opacity"), Some(Value::Float(40.0)), "round {round}");
            let name = Value::String(layer.name().into());
            assert_eq!(value("name"), Some(name), "round {round}, {who}");
            assert_eq!(stage.children(layer), [path(&mask)], "round {round}, {who}");
        }
    }
}

/// The agent on one computer goes on proposing at the moment somebody accepts
/// or rejects, on another, what it has proposed so far.
#[test]
fn what_an_agent_proposes_while_somebody_decides_stays() {
    let reg = registry();
    let maker = AuthorId::new("agent:maker").unwrap();
    for decide in ["proposal.accept", "proposal.reject"] {
        let mut a = base(&reg);
        propose(&reg, &mut a, "agent/a", "p", 3, "Layer");
        let kept = path("/items/kept");
        create(&reg, &mut a, "/items/kept", "Layer", 0);
        a.set_edit_target(&id("agent/a")).unwrap();
        let opacity = |v: f64| json!({"path":kept,"attr":"opacity","value":Value::Float(v)});
        reg.execute(&mut a, &maker, "attr.set", opacity(40.0))
            .unwrap();
        a.set_edit_target(&SublayerId::root()).unwrap();
        let mut b = a.snapshot_reader()().unwrap();
        a.set_names_apart(true);
        b.set_names_apart(true);
        b.set_edit_target(&id("agent/a")).unwrap();

        let all = json!({"sublayer":"agent/a"});
        run(&reg, &mut a, decide, all.clone());
        // One more layer, and masks on the layer it changed and on one it made.
        create(&reg, &mut b, "/items/later", "Layer", 0);
        create(&reg, &mut b, "/items/kept/mask", "Mask", 0);
        create(&reg, &mut b, "/items/p0/mask", "Mask", 0);
        exchange(&mut a, &mut b);

        let accepted = decide == "proposal.accept";
        for (who, stage) in [("a", &a), ("b", &b)] {
            let mut now = items(stage);
            now.sort();
            let mut expected = vec![kept.clone(), path("/items/later")];
            if accepted {
                expected.extend((0..3).map(|i| path(&format!("/items/p{i}"))));
            }
            expected.sort();
            assert_eq!(now, expected, "{decide}, {who}");
            assert_eq!(
                stage.children(&kept),
                [path("/items/kept/mask")],
                "{decide}, {who}"
            );
            let opacity = stage.prim(&kept).unwrap().value("opacity").cloned();
            let proposed = opacity == Some(Value::Float(40.0));
            assert_eq!(proposed, accepted, "{decide}, {who}");
            // (A layer that was rejected is gone with all that is on it.)
            let on_new = stage.children(&path("/items/p0"));
            assert_eq!(on_new.len(), usize::from(accepted), "{decide}, {who}");
        }

        // Decided once more, nothing is proposed any more, on either.
        run(&reg, &mut a, decide, all.clone());
        exchange(&mut a, &mut b);
        for stage in [&a, &b] {
            let left = bae_agent::proposal::summarize(stage, &id("agent/a")).unwrap();
            assert!(left.is_empty(), "{decide}: {left:?}");
        }
        assert!(
            reg.execute(&mut a, &user(), "proposal.accept", all)
                .is_err()
        );
        // One step, and back.
        a.undo(&user()).unwrap();
        exchange(&mut a, &mut b);
        for stage in [&a, &b] {
            assert_eq!(stage.children(&kept), [path("/items/kept/mask")]);
            assert!(items(stage).contains(&path("/items/later")), "{decide}");
        }
        // Alone again, what was left empty goes with the next decision.
        a.set_names_apart(false);
        run(&reg, &mut a, decide, json!({"sublayer":"agent/a"}));
        let layer = a.sublayer(&id("agent/a")).unwrap();
        assert!(layer.children(&PrimPath::root()).is_empty(), "{decide}");
    }
}

#[test]
fn explicit_moves_rename_and_rejection_retire_the_interleaving() {
    let reg = registry();
    let mut s = base(&reg);
    propose(&reg, &mut s, "agent/a", "p", 5, "Layer");
    let mut order = items(&s);
    for i in [1, 4] {
        run(
            &reg,
            &mut s,
            "proposal.accept",
            json!({"sublayer":"agent/a","path":order[i]}),
        );
    }
    run(
        &reg,
        &mut s,
        "prim.move",
        json!({"from":order[4],"to":order[4],"index":2}),
    );
    let last = order.pop().unwrap();
    order.insert(2, last);
    assert_eq!(items(&s), order);
    run(
        &reg,
        &mut s,
        "prim.rename",
        json!({"path":order[1],"name":"renamed"}),
    );
    order[1] = path("/items/renamed");
    assert_eq!(items(&s), order);
    run(
        &reg,
        &mut s,
        "prim.rename",
        json!({"path":"/items","name":"other"}),
    );
    assert_eq!(
        s.children(&path("/other"))
            .iter()
            .map(PrimPath::name)
            .collect::<Vec<_>>(),
        order.iter().map(PrimPath::name).collect::<Vec<_>>()
    );
    s.undo(&user()).unwrap();
    assert_eq!(items(&s), order);
    run(
        &reg,
        &mut s,
        "proposal.reject",
        json!({"sublayer":"agent/a"}),
    );
    assert_eq!(items(&s), order[1..3]);
    assert_eq!(
        s.sublayer(&SublayerId::root())
            .unwrap()
            .meta_with_prefix("child_order ")
            .count(),
        0
    );
    s.undo(&user()).unwrap();
    assert_eq!(items(&s), order);
}

#[test]
fn order_only_changes_notify_remote_and_playback_readers() {
    let reg = registry();
    let mut s = base(&reg);
    propose(&reg, &mut s, "agent/a", "p", 3, "Layer");
    let root = SublayerId::root();
    let bottom = items(&s)[2].clone();
    run(
        &reg,
        &mut s,
        "proposal.accept",
        json!({"sublayer":"agent/a","path":bottom}),
    );
    let mut peer = s.snapshot_reader()().unwrap();
    let mut playback = Stage::from_sublayers(
        s.sublayers()
            .map(|l| Sublayer::from_mirror(l.mirror()))
            .collect(),
    )
    .unwrap();
    let v = s.sublayer(&root).unwrap().version();
    // The only item in root remains its only item. It moves relative to a
    // proposed sibling, without any native sibling indices changing.
    run(
        &reg,
        &mut s,
        "prim.move",
        json!({"from":bottom,"to":bottom,"index":1}),
    );
    assert_eq!(items(&s)[1], bottom);
    let layer = s.sublayer(&root).unwrap();
    let remote = peer
        .import_updates(&root, &layer.export_updates(&v).unwrap())
        .unwrap();
    let shown = playback.set_mirror(layer.mirror()).unwrap();
    for event in [remote, shown] {
        assert!(event.changes.contains(&bae_model::Change::Resynced {
            path: path("/items")
        }));
    }
    assert_eq!(items(&peer), items(&s));
    assert_eq!(items(&playback), items(&s));
}

#[test]
fn removing_the_weakest_occurrence_keeps_the_original_slot() {
    let reg = registry();
    let mut s = base(&reg);
    for n in ["bottom", "top"] {
        create(&reg, &mut s, &format!("/items/{n}"), "Layer", 0);
    }
    let before = items(&s);
    s.create_sublayer(id("review"), 0).unwrap();
    s.set_edit_target(&id("review")).unwrap();
    run(
        &reg,
        &mut s,
        "attr.set",
        json!({"path":before[0],"attr":"name","value":Value::String("Reviewed".into())}),
    );
    run(
        &reg,
        &mut s,
        "opinion.move",
        json!({"path":before[0],"from":"root","to":"review"}),
    );
    assert_eq!(items(&s), before);
    s.undo(&user()).unwrap();
    assert_eq!(items(&s), before);
}
