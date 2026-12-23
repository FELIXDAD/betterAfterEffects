//! A person's command does the same whether what they see was proposed by an
//! agent (still in its sublayer, not reviewed) or is all in their own.

use bae_model::effect::{EffectDef, EffectParamDef, ParamFlags, ParamKind};
use bae_model::{AuthorId, CommandRegistry, PrimPath, Stage, SublayerId};
use serde_json::{Value as Json, json};

const SECOND: i64 = 705_600_000;

struct Fx {
    stage: Stage,
    reg: CommandRegistry,
}

fn root() -> SublayerId {
    SublayerId::root()
}

fn proposal() -> SublayerId {
    SublayerId::new("agent/claude").unwrap()
}

impl Fx {
    fn run(&mut self, author: &str, into: &SublayerId, id: &str, p: Json) -> Result<Json, String> {
        self.stage.set_edit_target(into).unwrap();
        let author = AuthorId::new(author).unwrap();
        let out = self.reg.execute(&mut self.stage, &author, id, p);
        self.stage.set_edit_target(&root()).unwrap();
        out.map(|o| o.output).map_err(|e| e.to_string())
    }

    fn user(&mut self, id: &str, p: Json) -> Result<Json, String> {
        self.run("user:test", &root(), id, p)
    }

    fn tree(&self, path: &PrimPath) -> Json {
        let mut list = self.stage.flatten();
        for name in path.as_str().split('/').skip(1) {
            let found = list.into_iter().find(|t| t.name == name).unwrap();
            if found.name == path.name() {
                return serde_json::to_value(found).unwrap();
            }
            list = found.children;
        }
        panic!("{path}")
    }

    /// What people see: the composed project.
    fn seen(&self) -> Json {
        serde_json::to_value(self.stage.flatten()).unwrap()
    }
}

struct Names {
    comp: PrimPath,
    a: PrimPath,
    b: PrimPath,
    title: PrimPath,
    light: PrimPath,
    pre: PrimPath,
    shape: PrimPath,
}

fn path(v: &Json) -> PrimPath {
    PrimPath::new(v.as_str().unwrap()).unwrap()
}

/// A project of the user's, then changes to it: `proposed` by an agent, or
/// made by the user.
fn scene(proposed: bool) -> (Fx, Names) {
    let mut reg = CommandRegistry::with_builtins();
    bae_motion::register_commands(&mut reg);
    let defs = std::sync::Arc::new(bae_app::Registry::<EffectDef>::new());
    let def = EffectDef {
        match_name: "Blur".into(),
        name: "Blur".into(),
        category: String::new(),
        plugin: None,
        params: vec![EffectParamDef {
            id: 1,
            name: "Amount".into(),
            match_name: None,
            kind: ParamKind::Angle,
            default: Some(bae_model::Value::Float(5.0)),
            flags: ParamFlags::default(),
        }],
        thread_safe: true,
        gpu: false,
    };
    defs.register(bae_app::Owner::plugin("test"), "blur".to_owned(), def)
        .unwrap();
    bae_motion::effect::register_effect_commands(&mut reg, defs);
    let mut fx = Fx {
        stage: Stage::new(),
        reg,
    };
    let size = json!({"width": 640, "height": 360, "fps": 30, "duration": 10 * SECOND});
    let comp = path(&fx.user("comp.create", size.clone()).unwrap()["path"]);
    let inner = path(&fx.user("comp.create", size).unwrap()["path"]);
    fx.stage.create_sublayer(proposal(), 0).unwrap();
    let mut layer = |kind: &str, comp: &PrimPath, more: Json| {
        let mut p = json!({"comp": comp, "kind": kind});
        p.as_object_mut()
            .unwrap()
            .extend(more.as_object().unwrap().clone());
        path(&fx.user("layer.create", p).unwrap()["path"])
    };
    let n = Names {
        a: layer("solid", &comp, json!({"name": "A"})),
        b: layer("solid", &comp, json!({"name": "B"})),
        light: layer("light", &comp, json!({"name": "Light"})),
        pre: layer("pre_comp", &comp, json!({"source": inner, "name": "Pre"})),
        shape: layer("shape", &comp, json!({"name": "Shape"})),
        title: layer("solid", &inner, json!({"name": "Inner"})),
        comp: comp.clone(),
    };
    for layer in [&n.a, &n.b] {
        fx.user(
            "effect.apply",
            json!({"layers": [layer], "match_name": "Blur"}),
        )
        .unwrap();
        fx.user(
            "mask.create",
            json!({"layer": layer, "kind": "rect", "rect": [0.0, 0.0, 50.0, 50.0]}),
        )
        .unwrap();
        fx.user(
            "marker.add",
            json!({"owner": layer, "time": SECOND, "comment": "one"}),
        )
        .unwrap();
    }
    let (author, into) = match proposed {
        true => ("agent:claude", proposal()),
        false => ("user:test", root()),
    };
    let mut n = n;
    for (id, p) in changes(&n) {
        let out = fx.run(author, &into, id, p.clone()).unwrap_or_else(|e| {
            println!("BAD {id} {p}: {e}");
            Json::Null
        });
        if id == "layer.create" && !out.is_null() {
            n.title = path(&out["path"]);
        }
    }
    let title = n.title.clone();
    for (id, p) in [
        (
            "text.animate",
            json!({"layers": [title], "property": "opacity"}),
        ),
        (
            "effect.apply",
            json!({"layers": [title], "match_name": "Blur"}),
        ),
        (
            "marker.add",
            json!({"owner": title, "time": SECOND, "comment": "new"}),
        ),
    ] {
        fx.run(author, &into, id, p.clone()).unwrap_or_else(|e| {
            println!("BAD {id} {p}: {e}");
            Json::Null
        });
    }
    (fx, n)
}

fn set(path: &PrimPath, attr: &str, kind: &str, value: Json) -> Json {
    json!({"path": path, "attr": attr, "value": {"type": kind, "value": value}})
}

fn changes(n: &Names) -> Vec<(&'static str, Json)> {
    let Names {
        comp,
        a,
        b,
        light,
        pre,
        shape,
        ..
    } = n;
    let blur = a.child("effects").unwrap().child("Blur").unwrap();
    vec![
        (
            "layer.create",
            json!({"comp": comp, "kind": "text", "text": "Hi", "name": "Title"}),
        ),
        (
            "attr.set",
            set(a, "transform:opacity", "float", json!(40.0)),
        ),
        ("attr.set", set(a, "name", "string", json!("Proposed"))),
        (
            "attr.set_animated",
            json!({"path": a, "attr": "transform:rotation", "animated": true, "time": 0}),
        ),
        (
            "attr.set_at",
            json!({"path": a, "attr": "transform:rotation", "time": SECOND, "value": {"type": "float", "value": 90.0}}),
        ),
        (
            "attr.set_expression",
            json!({"path": a, "attr": "transform:scale", "source": "[50, 50]"}),
        ),
        ("attr.set", set(&blur, "param:0001", "float", json!(33.0))),
        ("effect.apply", json!({"layers": [a], "match_name": "Blur"})),
        (
            "effect.set_enabled",
            json!({"effects": [blur], "enabled": false}),
        ),
        (
            "mask.create",
            json!({"layer": a, "kind": "ellipse", "rect": [0.0, 0.0, 30.0, 30.0]}),
        ),
        (
            "marker.add",
            json!({"owner": a, "time": 2 * SECOND, "comment": "two"}),
        ),
        (
            "marker.add",
            json!({"owner": comp, "time": 2 * SECOND, "comment": "comp"}),
        ),
        ("layer.set_parent", json!({"layers": [a], "parent": b})),
        (
            "layer.set_track_matte",
            json!({"layers": [b], "matte": "alpha", "source": a}),
        ),
        (
            "layer.time_remap",
            json!({"layers": [pre], "enabled": true}),
        ),
        (
            "layer.time_stretch",
            json!({"layers": [b], "stretch": 50.0}),
        ),
        (
            "layer.styles",
            json!({"layers": [a], "operation": "add", "style": "dropShadow"}),
        ),
        (
            "layer.auto_orient",
            json!({"layers": [b], "mode": "along_path"}),
        ),
        (
            "attr.set",
            json!({"path": light, "attr": "light:source", "value": {"type": "prim_ref", "value": b}}),
        ),
        (
            "shape.add",
            json!({"layer": shape, "kind": "rect", "size": [10.0, 10.0]}),
        ),
        (
            "comp.set_settings",
            json!({"comp": comp, "bg_color": [1.0, 0.0, 0.0, 1.0], "name": "Main"}),
        ),
        (
            "comp.set_work_area",
            json!({"comp": comp, "start": SECOND, "end": 3 * SECOND}),
        ),
        (
            "essential.add",
            json!({"path": a, "attr": "transform:opacity"}),
        ),
        ("layer.trim", json!({"layers": [a], "in_point": SECOND})),
    ]
}

/// Commands of a person, each on the scene as `changes` left it.
fn commands(fx: &Fx, n: &Names) -> Vec<(&'static str, Json)> {
    let Names {
        comp,
        a,
        b,
        title,
        light,
        pre,
        shape,
    } = n;
    let below = |path: &PrimPath, folder: &str| -> Vec<PrimPath> {
        fx.stage.children(&path.child(folder).unwrap())
    };
    let first = |path: &PrimPath, folder: &str| below(path, folder)[0].clone();
    let last = |path: &PrimPath, folder: &str| below(path, folder).last().unwrap().clone();
    let (old_blur, new_blur) = (first(a, "effects"), last(a, "effects"));
    let copied = json!([fx.tree(&first(b, "effects"))]);
    let rotation = |time: i64| json!([{"path": a, "attr": "transform:rotation", "time": time}]);
    let mut out = vec![
        ("layer.delete", json!({"layers": [a]})),
        ("layer.delete", json!({"layers": [b]})),
        ("layer.delete", json!({"layers": [title]})),
        ("layer.duplicate", json!({"layers": [a]})),
        ("layer.duplicate", json!({"layers": [title]})),
        ("layer.reorder", json!({"layers": [title], "index": 3})),
        ("layer.reorder", json!({"layers": [a], "index": 0})),
        ("layer.set_parent", json!({"layers": [a], "parent": null})),
        ("layer.set_parent", json!({"layers": [a], "parent": light})),
        (
            "layer.set_track_matte",
            json!({"layers": [b], "matte": "none"}),
        ),
        (
            "layer.time_remap",
            json!({"layers": [pre], "enabled": false}),
        ),
        (
            "layer.time_stretch",
            json!({"layers": [b], "stretch": 200.0}),
        ),
        ("layer.time_reverse", json!({"layers": [a]})),
        (
            "layer.freeze_frame",
            json!({"layers": [pre], "time": SECOND}),
        ),
        ("layer.split", json!({"layers": [a], "time": 2 * SECOND})),
        (
            "layer.split",
            json!({"layers": [title], "time": 2 * SECOND}),
        ),
        (
            "layer.trim",
            json!({"layers": [a], "out_point": 4 * SECOND}),
        ),
        ("layer.shift_time", json!({"layers": [a], "delta": SECOND})),
        ("layer.precompose", json!({"layers": [a, b]})),
        ("layer.precompose", json!({"layers": [title]})),
        ("layer.precompose", json!({"layers": [a], "mode": "leave"})),
        ("layer.auto_orient", json!({"layers": [b], "mode": "off"})),
        (
            "layer.styles",
            json!({"layers": [a], "operation": "remove_all"}),
        ),
        (
            "layer.styles",
            json!({"layers": [a], "operation": "show_all"}),
        ),
        (
            "layer.styles",
            json!({"layers": [a], "operation": "convert"}),
        ),
        (
            "layer.set_attr",
            json!({"layers": [a, title], "attr": "enabled", "value": {"type": "bool", "value": false}}),
        ),
        (
            "attr.set_animated",
            json!({"path": a, "attr": "transform:rotation", "animated": false, "time": SECOND}),
        ),
        (
            "attr.set_expression",
            json!({"path": a, "attr": "transform:scale", "source": null}),
        ),
        (
            "attr.set_expression",
            json!({"path": a, "attr": "transform:scale", "source": "[50, 50]", "enabled": false}),
        ),
        ("attr.clear", json!({"path": light, "attr": "light:source"})),
        ("key.delete", json!({"keys": rotation(SECOND)})),
        (
            "key.move",
            json!({"keys": rotation(SECOND), "delta": SECOND}),
        ),
        (
            "key.set_interpolation",
            json!({"keys": rotation(0), "interp_out": "hold"}),
        ),
        ("effect.remove", json!({"effects": [old_blur]})),
        ("effect.remove", json!({"effects": [new_blur]})),
        (
            "effect.remove",
            json!({"effects": [first(title, "effects")]}),
        ),
        ("effect.remove_all", json!({"layers": [a, title]})),
        ("effect.reorder", json!({"effects": [new_blur], "index": 0})),
        ("effect.duplicate", json!({"effects": [old_blur]})),
        ("effect.duplicate", json!({"effects": [new_blur]})),
        (
            "effect.set_enabled",
            json!({"effects": [old_blur, new_blur], "enabled": true}),
        ),
        ("effect.reset", json!({"effects": [old_blur]})),
        ("effect.paste", json!({"layers": [a], "effects": copied})),
        (
            "effect.paste",
            json!({"layers": [a], "effects": copied, "selected": [old_blur]}),
        ),
        (
            "effect.paste",
            json!({"layers": [a], "effects": copied, "selected": [new_blur]}),
        ),
        (
            "effect.paste",
            json!({"layers": [title], "effects": copied}),
        ),
        ("marker.delete", json!({"markers": [last(a, "markers")]})),
        (
            "marker.delete",
            json!({"markers": [first(comp, "markers")]}),
        ),
        (
            "marker.move",
            json!({"markers": below(a, "markers"), "delta": SECOND}),
        ),
        (
            "marker.edit",
            json!({"path": last(a, "markers"), "comment": "mine"}),
        ),
        ("prim.delete", json!({"path": last(a, "masks")})),
        ("prim.delete", json!({"path": first(a, "masks")})),
        ("text.set_text", json!({"layer": title, "text": "Bye"})),
        ("text.remove_animators", json!({"layers": [title]})),
        (
            "text.animate",
            json!({"layers": [title], "property": "scale"}),
        ),
        ("text.create_shapes", json!({"layers": [title]})),
        ("text.convert_kind", json!({"layer": title})),
        (
            "comp.set_settings",
            json!({"comp": comp, "bg_color": [0.0, 0.0, 1.0, 1.0], "name": "Mine"}),
        ),
        ("comp.set_work_area", json!({"comp": comp})),
        ("comp.trim_to_work_area", json!({"comp": comp})),
        (
            "essential.remove",
            json!({"paths": [first(comp, "essential")]}),
        ),
        ("shape.group", json!({"items": below(shape, "contents")})),
        ("prim.delete", json!({"path": first(shape, "contents")})),
        ("layer.sequence", json!({"layers": [a, b]})),
        ("layer.solo_only", json!({"layer": title})),
        (
            "layer.replace_source",
            json!({"layers": [a], "source": "/comps/Comp_2"}),
        ),
        (
            "effect.apply",
            json!({"layers": [a, title], "match_name": "Blur"}),
        ),
        (
            "mask.create",
            json!({"layer": a, "kind": "rect", "rect": [0.0, 0.0, 9.0, 9.0]}),
        ),
    ];
    // Every property the agent set, to a value and back to nothing.
    for (path, attr, kind, value) in [
        (a, "name", "string", json!("Mine")),
        (a, "transform:opacity", "float", json!(1.0)),
        (a, "transform:rotation", "float", json!(1.0)),
        (a, "transform:scale", "vec3", json!([1.0, 1.0, 1.0])),
        (&old_blur, "param:0001", "float", json!(1.0)),
    ] {
        out.push(("attr.set", set(path, attr, kind, value)));
    }
    out
}

#[test]
fn a_command_does_the_same_on_what_an_agent_proposed() {
    let (with, names) = scene(true);
    let (own, _) = scene(false);
    let same = |with: &Fx, own: &Fx| diff("", &own.seen(), &with.seen());
    let known = same(&with, &own);
    for line in &known {
        println!("SCENE {line}");
    }
    let list = commands(&with, &names);
    let mut wrong = 0;
    for (id, p) in list {
        let ((mut with, _), (mut own, _)) = (scene(true), scene(false));
        let before = with.seen();
        let (one, two) = (with.user(id, p.clone()), own.user(id, p.clone()));
        let short: String = p.to_string().chars().take(150).collect();
        if let Err(e) = &two {
            println!("BAD {id} {short}: {e}");
            continue;
        }
        if let Err(e) = &one {
            println!("FAILS {id} {short}: {e}");
            wrong += 1;
            continue;
        }
        let mut d = same(&with, &own);
        d.retain(|line| !known.contains(line));
        if !d.is_empty() {
            wrong += 1;
            println!("DIFFERS {id} {short}");
            for line in d.iter().take(12) {
                println!("    {line}");
            }
        }
        if with.seen() == before {
            continue;
        }
        with.stage
            .undo(&AuthorId::new("user:test").unwrap())
            .unwrap();
        if with.seen() != before {
            wrong += 1;
            println!("UNDO {id} {short}: {:?}", diff("", &before, &with.seen()));
        }
    }
    assert_eq!(wrong, 0);
}

/// Where `is` is not as it `should` be.
fn diff(at: &str, should: &Json, is: &Json) -> Vec<String> {
    match (should, is) {
        (a, b) if a == b => Vec::new(),
        (Json::Object(a), Json::Object(b)) => {
            let mut keys: Vec<&String> = a.keys().chain(b.keys()).collect();
            keys.sort();
            keys.dedup();
            keys.into_iter()
                .flat_map(|k| {
                    let null = Json::Null;
                    diff(
                        &format!("{at}.{k}"),
                        a.get(k).unwrap_or(&null),
                        b.get(k).unwrap_or(&null),
                    )
                })
                .collect()
        }
        // Children by name, and their order.
        (Json::Array(a), Json::Array(b)) if (a.iter().chain(b)).all(|v| v["name"].is_string()) => {
            let names = |l: &[Json]| -> Vec<String> {
                l.iter()
                    .map(|v| v["name"].as_str().unwrap().to_owned())
                    .collect()
            };
            let (names_a, names_b) = (names(a), names(b));
            let mut out = Vec::new();
            if names_a != names_b {
                out.push(format!("{at}: should be {names_a:?} is {names_b:?}"));
            }
            for (name, a) in names_a.iter().zip(a) {
                if let Some(i) = names_b.iter().position(|n| n == name) {
                    out.extend(diff(&format!("{at}/{name}"), a, &b[i]));
                }
            }
            out
        }
        (a, b) => {
            let short = |v: &Json| v.to_string().chars().take(110).collect::<String>();
            vec![format!("{at}: should be {} is {}", short(a), short(b))]
        }
    }
}
