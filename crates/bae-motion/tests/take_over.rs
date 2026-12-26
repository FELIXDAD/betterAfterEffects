//! A person editing an attribute an agent's proposal decides takes it over:
//! the edit shows (ARCHITECTURE §4.3, `docs/spec/data-model.md` "用户接手").
//! The five cases of the investigation (position and text of a layer the
//! agent made, an opacity the agent never set, an opacity the agent
//! overrode on the user's layer, an effect parameter), keyframes and
//! expressions, undo and redo, and what must not take over: the agent's own
//! commands, importers' raw edits, edits synced in from a collaborator.

use bae_model::{
    AuthorId, CommandRegistry, EditNote, Op, PrimPath, Stage, SublayerId, Time, Value,
};
use bae_motion::query;
use serde_json::{Value as Json, json};

struct Fx {
    stage: Stage,
    reg: CommandRegistry,
    agent: AuthorId,
    user: AuthorId,
    comp: PrimPath,
}

fn proposal() -> SublayerId {
    SublayerId::new("agent/claude").unwrap()
}

impl Fx {
    /// A comp made by the user, and the agent's proposal sublayer above root.
    fn new() -> Fx {
        let mut reg = CommandRegistry::with_builtins();
        bae_motion::register_commands(&mut reg);
        bae_motion::effect::register_effect_commands(&mut reg, Default::default());
        let mut fx = Fx {
            stage: Stage::new(),
            reg,
            agent: AuthorId::new("agent:claude").unwrap(),
            user: AuthorId::new("user:test").unwrap(),
            comp: PrimPath::root(),
        };
        let comp = fx.user(
            "comp.create",
            json!({"width": 640, "height": 360, "fps": 30}),
        );
        fx.comp = path(&comp["path"]);
        fx.stage.create_sublayer(proposal(), 0).unwrap();
        fx
    }

    /// The agent runs a command in its proposal sublayer.
    fn agent(&mut self, id: &str, p: Json) -> Json {
        self.stage.set_edit_target(&proposal()).unwrap();
        let out = self
            .reg
            .execute(&mut self.stage, &self.agent, id, p)
            .unwrap_or_else(|e| panic!("{id}: {e}"))
            .output;
        self.stage.set_edit_target(&SublayerId::root()).unwrap();
        out
    }

    /// The user runs a command in root; its step's notes.
    fn run_user(&mut self, id: &str, p: Json) -> (Json, Vec<EditNote>) {
        self.stage.set_edit_target(&SublayerId::root()).unwrap();
        let out = self
            .reg
            .execute(&mut self.stage, &self.user, id, p)
            .unwrap_or_else(|e| panic!("{id}: {e}"));
        (out.output, out.event.notes)
    }

    fn user(&mut self, id: &str, p: Json) -> Json {
        self.run_user(id, p).0
    }

    fn value(&self, path: &PrimPath, attr: &str) -> Option<Value> {
        query::static_value(&self.stage.prim(path).unwrap(), attr)
    }

    fn source(&self, path: &PrimPath, attr: &str) -> Option<String> {
        self.stage
            .prim(path)
            .unwrap()
            .attr_source(attr)
            .map(|s| s.to_string())
    }

    fn proposes(&self, path: &PrimPath, attr: &str) -> bool {
        self.stage
            .sublayer(&proposal())
            .unwrap()
            .attr(path, attr)
            .is_some()
    }
}

fn path(v: &Json) -> PrimPath {
    PrimPath::new(v.as_str().unwrap()).unwrap()
}

fn set(path: &PrimPath, attr: &str, kind: &str, value: Json) -> Json {
    json!({"path": path, "attr": attr, "value": {"type": kind, "value": value}})
}

fn taken(path: &PrimPath, attr: &str) -> EditNote {
    EditNote::TakenOver {
        path: path.clone(),
        attr: attr.to_owned(),
        proposal: proposal(),
    }
}

/// The agent made the layer (its position and text are proposed): the
/// user's position and text show, and are no longer proposed.
#[test]
fn position_and_text_of_a_layer_the_agent_made() {
    let mut fx = Fx::new();
    let comp = fx.comp.clone();
    let text = path(
        &fx.agent(
            "layer.create",
            json!({"comp": comp, "kind": "text", "text": "Hi"}),
        )["path"],
    );
    let pos = "transform:position";
    let (_, notes) = fx.run_user(
        "attr.set",
        set(&text, pos, "vec3", json!([10.0, 20.0, 0.0])),
    );
    assert_eq!(fx.value(&text, pos), Some(Value::Vec3([10.0, 20.0, 0.0])));
    assert_eq!(fx.source(&text, pos).as_deref(), Some("root"));
    assert!(!fx.proposes(&text, pos));
    assert_eq!(notes, vec![taken(&text, pos)]);
    let (_, notes) = fx.run_user("text.set_text", json!({"layer": text, "text": "Bye"}));
    match fx.value(&text, "text:source") {
        Some(Value::TextDocument(d)) => assert_eq!(d.text, "Bye"),
        other => panic!("{other:?}"),
    }
    assert_eq!(notes, vec![taken(&text, "text:source")]);
    // The rest of the proposal stays up for review.
    assert!(fx.proposes(&text, "name"));
}

/// An attribute the agent never set: nothing to take over.
#[test]
fn an_attribute_the_agent_did_not_set() {
    let mut fx = Fx::new();
    let comp = fx.comp.clone();
    let text = path(
        &fx.agent(
            "layer.create",
            json!({"comp": comp, "kind": "text", "text": "Hi"}),
        )["path"],
    );
    let (_, notes) = fx.run_user(
        "attr.set",
        set(&text, "transform:opacity", "float", json!(50.0)),
    );
    assert_eq!(
        fx.value(&text, "transform:opacity"),
        Some(Value::Float(50.0))
    );
    assert!(notes.is_empty(), "{notes:?}");
}

/// The user's own layer, its opacity overridden by the agent.
#[test]
fn an_override_of_the_users_layer() {
    let mut fx = Fx::new();
    let comp = fx.comp.clone();
    let solid = path(&fx.user("layer.create", json!({"comp": comp, "kind": "solid"}))["path"]);
    let op = "transform:opacity";
    fx.agent("attr.set", set(&solid, op, "float", json!(40.0)));
    assert_eq!(fx.value(&solid, op), Some(Value::Float(40.0)));
    let (_, notes) = fx.run_user("attr.set", set(&solid, op, "float", json!(75.0)));
    assert_eq!(fx.value(&solid, op), Some(Value::Float(75.0)));
    assert_eq!(notes, vec![taken(&solid, op)]);
    // One undo step puts the proposal and the user's earlier value back.
    fx.stage.undo(&fx.user).unwrap();
    assert_eq!(fx.value(&solid, op), Some(Value::Float(40.0)));
    assert!(fx.proposes(&solid, op));
    assert_eq!(
        fx.stage
            .sublayer(&SublayerId::root())
            .unwrap()
            .attr(&solid, op)
            .and_then(|a| a.value.clone()),
        None,
        "root had no opacity before"
    );
    fx.stage.redo(&fx.user).unwrap();
    assert_eq!(fx.value(&solid, op), Some(Value::Float(75.0)));
    assert!(!fx.proposes(&solid, op));
}

/// An effect the agent added: the user's parameter value shows.
#[test]
fn an_effect_parameter() {
    let mut fx = Fx::new();
    let comp = fx.comp.clone();
    let solid = path(&fx.user("layer.create", json!({"comp": comp, "kind": "solid"}))["path"]);
    let folder = solid.child("effects").unwrap();
    let effect = folder.child("Blur").unwrap();
    fx.agent(
        "prim.create",
        json!({"path": folder, "prim_type": "Folder"}),
    );
    fx.agent(
        "prim.create",
        json!({"path": effect, "prim_type": "Effect"}),
    );
    fx.agent("attr.set", set(&effect, "param:0001", "float", json!(10.0)));
    let (_, notes) = fx.run_user("attr.set", set(&effect, "param:0001", "float", json!(30.0)));
    assert_eq!(fx.value(&effect, "param:0001"), Some(Value::Float(30.0)));
    assert_eq!(notes, vec![taken(&effect, "param:0001")]);
}

/// Keyframes: the user adds one to the agent's animation and sees all of
/// it; expressions the same.
#[test]
fn keyframes_and_expressions_start_from_the_proposal() {
    let mut fx = Fx::new();
    let comp = fx.comp.clone();
    let solid = path(&fx.user("layer.create", json!({"comp": comp, "kind": "solid"}))["path"]);
    let op = "transform:opacity";
    for (t, v) in [(0, 0.0), (Time::FLICKS_PER_SECOND, 100.0)] {
        fx.agent(
            "key.set",
            json!({"path": solid, "attr": op, "time": t, "keyframe": {"value": {"type": "float", "value": v}}}),
        );
    }
    fx.user(
        "key.set",
        json!({"path": solid, "attr": op, "time": Time::FLICKS_PER_SECOND / 2,
               "keyframe": {"value": {"type": "float", "value": 30.0}}}),
    );
    let spec = query::attr_spec(&fx.stage, &solid, op).unwrap().clone();
    assert_eq!(spec.keyframes.len(), 3, "{spec:?}");
    assert_eq!(fx.source(&solid, op).as_deref(), Some("root"));
    let rot = "transform:rotation";
    fx.agent(
        "attr.set_expression",
        json!({"path": solid, "attr": rot, "source": "time * 10"}),
    );
    let (_, notes) = fx.run_user(
        "attr.set_expression",
        json!({"path": solid, "attr": rot, "source": "time * 20"}),
    );
    assert_eq!(notes, vec![taken(&solid, rot)]);
    let spec = query::attr_spec(&fx.stage, &solid, rot).unwrap().clone();
    assert_eq!(spec.expression.unwrap().source, "time * 20");
}

/// What does not take over: the agent's own commands (also into root),
/// clearing one's own opinion, importers' raw edits and edits synced in.
#[test]
fn agents_importers_and_sync_do_not_take_over() {
    let mut fx = Fx::new();
    let comp = fx.comp.clone();
    let solid = path(&fx.user("layer.create", json!({"comp": comp, "kind": "solid"}))["path"]);
    let op = "transform:opacity";
    fx.agent("attr.set", set(&solid, op, "float", json!(40.0)));
    // The agent writing root (any-layer permission).
    let out = fx
        .reg
        .execute(
            &mut fx.stage,
            &fx.agent,
            "attr.set",
            set(&solid, op, "float", json!(60.0)),
        )
        .unwrap();
    assert!(out.event.notes.is_empty());
    assert!(fx.proposes(&solid, op));
    // Clearing the user's own opinion.
    let (_, notes) = fx.run_user("attr.clear", json!({"path": solid, "attr": op}));
    assert!(notes.is_empty());
    assert!(fx.proposes(&solid, op));
    // An importer's raw edits.
    fx.stage
        .apply_edits(
            &fx.user,
            "import",
            vec![bae_model::Edit::new(
                SublayerId::root(),
                Op::SetValue {
                    path: solid.clone(),
                    attr: op.into(),
                    value: Some(Value::Float(70.0)),
                },
            )],
        )
        .unwrap();
    assert!(fx.proposes(&solid, op));
    // A collaborator's edit of root synced in: their step took over in their
    // project; only root's updates arrive here, and nothing is taken over.
    let before = fx.stage.sublayer(&SublayerId::root()).unwrap().version();
    let mut theirs = Stage::from_sublayers(
        fx.stage
            .layer_stack()
            .iter()
            .map(|id| {
                bae_model::Sublayer::from_snapshot(
                    id.clone(),
                    &fx.stage.sublayer(id).unwrap().export_snapshot().unwrap(),
                )
                .unwrap()
            })
            .collect(),
    )
    .unwrap();
    theirs.set_edit_target(&SublayerId::root()).unwrap();
    fx.reg
        .execute(
            &mut theirs,
            &fx.user,
            "attr.set",
            set(&solid, op, "float", json!(80.0)),
        )
        .unwrap();
    let update = theirs
        .sublayer(&SublayerId::root())
        .unwrap()
        .export_updates(&before)
        .unwrap();
    let event = fx
        .stage
        .import_updates(&SublayerId::root(), &update)
        .unwrap();
    assert!(event.notes.is_empty());
    assert!(fx.proposes(&solid, op), "a sync import takes nothing over");
}

/// A stronger sublayer that is not a proposal (a colleague's) is not
/// cleared: the edit stays hidden under it and the step says so.
#[test]
fn a_colleagues_sublayer_is_not_taken_over() {
    let mut fx = Fx::new();
    let comp = fx.comp.clone();
    let solid = path(&fx.user("layer.create", json!({"comp": comp, "kind": "solid"}))["path"]);
    let anim = SublayerId::new("anim/shot010").unwrap();
    fx.stage.create_sublayer(anim.clone(), 1).unwrap();
    fx.stage.set_edit_target(&anim).unwrap();
    let bob = AuthorId::new("user:bob").unwrap();
    let op = "transform:opacity";
    fx.reg
        .execute(
            &mut fx.stage,
            &bob,
            "attr.set",
            set(&solid, op, "float", json!(20.0)),
        )
        .unwrap();
    let (_, notes) = fx.run_user("attr.set", set(&solid, op, "float", json!(90.0)));
    assert_eq!(fx.value(&solid, op), Some(Value::Float(20.0)));
    assert_eq!(
        notes,
        vec![EditNote::Hidden {
            path: solid.clone(),
            attr: op.into(),
            by: anim,
        }]
    );
}

/// “Edit in That Layer” (`opinion.move_up`): every hidden edit of a step
/// moves up into the sublayer that hides it, in one undo step.
#[test]
fn hidden_edits_move_up_into_the_layers_that_hide_them_in_one_step() {
    let mut fx = Fx::new();
    let comp = fx.comp.clone();
    let a = path(&fx.user("layer.create", json!({"comp": comp, "kind": "solid"}))["path"]);
    let b = path(&fx.user("layer.create", json!({"comp": comp, "kind": "solid"}))["path"]);
    let anim = SublayerId::new("anim/shot010").unwrap();
    fx.stage.create_sublayer(anim.clone(), 1).unwrap();
    fx.stage.set_edit_target(&anim).unwrap();
    let bob = AuthorId::new("user:bob").unwrap();
    let op = "transform:opacity";
    for layer in [&a, &b] {
        fx.reg
            .execute(
                &mut fx.stage,
                &bob,
                "attr.set",
                set(layer, op, "float", json!(20.0)),
            )
            .unwrap();
    }
    let edits: Vec<Json> = [&a, &b]
        .iter()
        .map(|l| json!({"path": l, "attr": op, "time": 0, "value": {"type": "float", "value": 90.0}}))
        .collect();
    let (_, notes) = fx.run_user("attr.set_many", json!({ "edits": edits }));
    assert_eq!(notes.len(), 2, "{notes:?}");
    let moves: Vec<Json> = notes
        .iter()
        .map(|n| match n {
            EditNote::Hidden { path, attr, by } => {
                json!({"path": path, "attr": attr, "from": "root", "to": by})
            }
            other => panic!("{other:?}"),
        })
        .collect();
    fx.user("opinion.move_up", json!({ "moves": moves }));
    for layer in [&a, &b] {
        assert_eq!(fx.value(layer, op), Some(Value::Float(90.0)));
        assert_eq!(fx.source(layer, op).as_deref(), Some("anim/shot010"));
        assert!(
            fx.stage
                .sublayer(&SublayerId::root())
                .unwrap()
                .attr(layer, op)
                .is_none()
        );
    }
    fx.stage.undo(&fx.user.clone()).unwrap();
    for layer in [&a, &b] {
        assert_eq!(fx.value(layer, op), Some(Value::Float(20.0)), "one undo");
    }
}

/// Stack `[agent/claude, anim/shot010, root]`, both upper sublayers set the
/// attribute: the edit in root is hidden by the colleague's sublayer; moved
/// up there it takes the proposal above it over (#1113), so it shows, in the
/// same undo step.
#[test]
fn moving_up_under_a_proposal_takes_the_proposal_over() {
    let mut fx = Fx::new();
    let comp = fx.comp.clone();
    let solid = path(&fx.user("layer.create", json!({"comp": comp, "kind": "solid"}))["path"]);
    let anim = SublayerId::new("anim/shot010").unwrap();
    fx.stage.create_sublayer(anim.clone(), 1).unwrap();
    assert_eq!(
        fx.stage.layer_stack(),
        &[proposal(), anim.clone(), SublayerId::root()]
    );
    let op = "transform:opacity";
    fx.stage.set_edit_target(&anim).unwrap();
    let bob = AuthorId::new("user:bob").unwrap();
    fx.reg
        .execute(
            &mut fx.stage,
            &bob,
            "attr.set",
            set(&solid, op, "float", json!(20.0)),
        )
        .unwrap();
    fx.agent("attr.set", set(&solid, op, "float", json!(50.0)));
    let (_, notes) = fx.run_user("attr.set", set(&solid, op, "float", json!(90.0)));
    assert_eq!(
        notes,
        vec![EditNote::Hidden {
            path: solid.clone(),
            attr: op.into(),
            by: anim.clone(),
        }]
    );
    assert_eq!(fx.value(&solid, op), Some(Value::Float(50.0)));
    let out = fx
        .reg
        .execute(
            &mut fx.stage,
            &fx.user.clone(),
            "opinion.move_up",
            json!({"moves": [{"path": solid, "attr": op, "from": "root", "to": anim}]}),
        )
        .unwrap();
    assert_eq!(out.event.notes, vec![taken(&solid, op)]);
    assert_eq!(fx.value(&solid, op), Some(Value::Float(90.0)));
    assert_eq!(fx.source(&solid, op).as_deref(), Some("anim/shot010"));
    assert!(!fx.proposes(&solid, op));
    fx.stage.undo(&fx.user.clone()).unwrap();
    assert_eq!(fx.value(&solid, op), Some(Value::Float(50.0)));
    assert!(fx.proposes(&solid, op));
    assert_eq!(
        fx.stage
            .sublayer(&anim)
            .unwrap()
            .attr(&solid, op)
            .and_then(|s| s.value.clone()),
        Some(Value::Float(20.0))
    );
    assert_eq!(
        fx.stage
            .sublayer(&SublayerId::root())
            .unwrap()
            .attr(&solid, op)
            .and_then(|s| s.value.clone()),
        Some(Value::Float(90.0))
    );
}

#[test]
fn taking_over_the_background_keeps_it_last_until_an_explicit_reorder() {
    let mut fx = Fx::new();
    let comp = fx.comp.clone();
    let layers: Vec<_> = (0..30)
        .map(|i| {
            path(
                &fx.agent(
                    "layer.create",
                    json!({"comp":comp,"name":format!("Layer{i}"),"kind":"null"}),
                )["path"],
            )
        })
        .collect();
    let before = query::comp_layers(&fx.stage, &comp);
    assert_eq!(before.last(), Some(&layers[0]));
    let (_, notes) = fx.run_user(
        "attr.set",
        set(&layers[0], "name", "string", json!("Background")),
    );
    assert_eq!(notes, vec![taken(&layers[0], "name")]);
    assert_eq!(query::comp_layers(&fx.stage, &comp), before);
    fx.user("layer.reorder", json!({"layers":[layers[0]],"index":4}));
    let mut moved = before.clone();
    moved.pop();
    moved.insert(4, layers[0].clone());
    assert_eq!(query::comp_layers(&fx.stage, &comp), moved);
    fx.stage.undo(&fx.user).unwrap();
    assert_eq!(query::comp_layers(&fx.stage, &comp), before);
    fx.stage.undo(&fx.user).unwrap();
    assert!(fx.proposes(&layers[0], "name"));
    assert_eq!(query::comp_layers(&fx.stage, &comp), before);
}

/// Footage an agent imported is in its sublayer alone: a person's Reload and
/// Replace Footage read it all the same, and what the new file does not say
/// is gone, as the agent's opinion too.
#[test]
fn footage_the_agent_imported_is_read_again() {
    let dir = tempfile::tempdir().unwrap();
    let picture = dir.path().join("picture.png");
    std::fs::write(&picture, b"a picture").unwrap();
    let file = |width: i64, length: Option<Value>| {
        let mut attrs = json!({"width": Value::Int(width), "height": Value::Int(10)});
        if let Some(length) = length {
            attrs["duration"] = json!(length);
        }
        json!({"path": picture, "attrs": attrs})
    };
    let length = Value::Time(Time::from_seconds(5.0));
    for replace in [false, true] {
        let mut fx = Fx::new();
        let files = json!({"files": [file(10, Some(length.clone()))]});
        let item = path(&fx.agent("item.import", files)["items"][0]);
        assert_eq!(fx.source(&item, "width").as_deref(), Some("agent/claude"));
        let new = file(20, None);
        match replace {
            false => {
                let items = json!({"items": [{"item": item, "file": new}]});
                fx.user("item.reload_files", items)
            }
            true => fx.user("item.replace_file", json!({"item": item, "file": new})),
        };
        assert_eq!(fx.value(&item, "width"), Some(Value::Int(20)));
        assert_eq!(fx.value(&item, "duration"), None);
        fx.stage.undo(&fx.user).unwrap();
        assert_eq!(fx.value(&item, "width"), Some(Value::Int(10)));
        assert_eq!(fx.value(&item, "duration"), Some(length.clone()));
    }
}

/// The same for the layers of a Photoshop file, those it no longer has among
/// them; and a person makes the layer styles of such a layer its own.
#[test]
fn photoshop_layers_the_agent_imported_are_read_again() {
    let art = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../bae-interop-psd/tests/fixtures/art.psd"
    );
    let parsed = bae_interop_psd::format::PsdFile::from_bytes(&std::fs::read(art).unwrap());
    let mut doc = bae_interop_psd::import::describe(&parsed.unwrap()).unwrap();
    let mut fx = Fx::new();
    let made = fx.agent(
        "item.import_photoshop",
        json!({"file": art, "document": doc, "kind": "retain_size", "editable": false,
            "ignore_styles": false, "fps": 30.0}),
    );
    let styled = |fx: &Fx, comp: &PrimPath| -> Vec<PrimPath> {
        let has = |l: &PrimPath| bae_model::layer_styles::source_styles(&fx.stage, l).is_some();
        let comps = query::with_nested_comps(&fx.stage, comp);
        let layers = comps.iter().flat_map(|c| query::comp_layers(&fx.stage, c));
        layers.filter(has).collect()
    };
    let layer = styled(&fx, &path(&made))[0].clone();
    let source = fx.stage.prim(&layer).unwrap().value("source").cloned();
    let item = source.unwrap().as_prim_ref().unwrap().clone();
    assert_eq!(
        fx.source(&item, "psd:layer").as_deref(),
        Some("agent/claude")
    );
    fx.user(
        "layer.styles",
        json!({"layers": [layer], "operation": "convert"}),
    );
    let own = layer.child(bae_model::layer_styles::PRIM).unwrap();
    assert!(fx.stage.has_prim(&own));

    let reload = |doc: &bae_interop_psd::import::Document| json!({"file": art, "document": doc, "items": [item]});
    fx.user("item.reload_photoshop", reload(&doc));
    assert!(bae_model::asset::file_revision(&fx.stage.prim(&item).unwrap()) > 0);
    doc.layers.clear();
    let known = fx.value(&item, "psd:layer_name");
    fx.user("item.reload_photoshop", reload(&doc));
    assert_eq!(fx.value(&item, "psd:layer_name"), known);
    assert_eq!(fx.source(&item, "file:size").as_deref(), Some("root"));
}

/// An animation preset with nothing but keys or an expression, on a layer the
/// agent made.
#[test]
fn a_preset_goes_on_a_layer_the_agent_made() {
    let key = bae_model::Keyframe::linear(Value::Float(25.0));
    for property in [
        json!({"attr": "transform:opacity", "keys": [[Time::ZERO, key]]}),
        json!({"attr": "transform:opacity", "expression": "25"}),
    ] {
        let mut fx = Fx::new();
        let new = json!({"comp": fx.comp, "kind": "solid"});
        let layer = path(&fx.agent("layer.create", new)["path"]);
        let preset = json!({"layers": [layer], "properties": [property]});
        fx.user("effect.apply_preset", preset);
        let comp = bae_anim::evaluate_comp(&fx.stage, &fx.comp, Time::ZERO).unwrap();
        assert_eq!(comp.layers[0].opacity, 0.25);
    }
}
