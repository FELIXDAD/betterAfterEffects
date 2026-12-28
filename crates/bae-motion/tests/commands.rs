//! Motion commands through the command registry, as the UI and agents run them.

use bae_anim::glam::DVec3;
use bae_model::{
    AuthorId, CommandRegistry, DynCommand, FrameRate, Interpolation, PrimPath, Stage, Time, Value,
};
use bae_motion::query;
use serde_json::{Value as Json, json};

struct Fx {
    stage: Stage,
    reg: CommandRegistry,
    author: AuthorId,
}

fn p(s: &str) -> PrimPath {
    PrimPath::new(s).unwrap()
}

const SEC: i64 = Time::FLICKS_PER_SECOND;

#[test]
fn precomp_creation_rejects_direct_and_transitive_cycles() {
    let mut f = Fx::new();
    let (a, b, c) = (f.comp(), f.comp(), f.comp());
    f.layer(&a, "pre_comp", json!({"source": b}));
    f.layer(&b, "pre_comp", json!({"source": c}));
    f.layer(&a, "pre_comp", json!({"source": c}));
    for source in [&c, &a] {
        assert!(
            f.try_run(
                "layer.create",
                json!({"comp": c, "kind": "pre_comp", "source": source})
            )
            .is_err()
        );
        assert!(query::comp_layers(&f.stage, &c).is_empty());
    }
}

impl Fx {
    fn new() -> Self {
        let mut reg = CommandRegistry::with_builtins();
        bae_motion::register_commands(&mut reg);
        Fx {
            stage: Stage::new(),
            reg,
            author: AuthorId::new("user:test").unwrap(),
        }
    }

    fn run(&mut self, id: &str, params: Json) -> Json {
        self.reg
            .execute(&mut self.stage, &self.author, id, params)
            .unwrap_or_else(|e| panic!("{id}: {e}"))
            .output
    }

    fn try_run(&mut self, id: &str, params: Json) -> Result<Json, String> {
        self.reg
            .execute(&mut self.stage, &self.author, id, params)
            .map(|o| o.output)
            .map_err(|e| e.to_string())
    }

    fn comp(&mut self) -> PrimPath {
        let out = self.run(
            "comp.create",
            json!({"width": 1920, "height": 1080, "fps": 30}),
        );
        p(out["path"].as_str().unwrap())
    }

    fn layer(&mut self, comp: &PrimPath, kind: &str, extra: Json) -> PrimPath {
        let mut params = json!({"comp": comp, "kind": kind});
        if let Json::Object(m) = extra {
            params.as_object_mut().unwrap().extend(m);
        }
        let out = self.run("layer.create", params);
        p(out["path"].as_str().unwrap())
    }

    fn value(&self, path: &PrimPath, attr: &str) -> Option<Value> {
        query::static_value(&self.stage.prim(path).unwrap(), attr)
    }

    fn keys(&self, path: &PrimPath, attr: &str) -> Vec<i64> {
        query::attr_spec(&self.stage, path, attr)
            .map(|s| s.keyframes.keys().map(|t| t.0).collect())
            .unwrap_or_default()
    }

    fn world_pos(&self, comp: &PrimPath, layer: &PrimPath) -> DVec3 {
        let e = bae_anim::evaluate_comp(&self.stage, comp, Time::ZERO).unwrap();
        e.layer(layer)
            .unwrap()
            .world_matrix
            .transform_point3(DVec3::ZERO)
    }
}

#[test]
fn source_styles_convert_with_keyframes_and_remove_per_instance() {
    use bae_model::layer_styles::{self as styles, effective_styles};
    let mut fx = Fx::new();
    let comp = fx.comp();
    let a = fx.layer(&comp, "solid", json!({}));
    let asset = fx
        .value(&a, "source")
        .unwrap()
        .as_prim_ref()
        .unwrap()
        .clone();
    let b = fx.layer(&comp, "solid", json!({"source":asset}));
    let source = asset.child(styles::PRIM).unwrap();
    fx.run("prim.create", json!({"path":source,"prim_type":"Effect"}));
    let attr = bae_model::effect::param_attr(styles::group("solidFill").unwrap().enabled);
    fx.run(
        "attr.set",
        json!({"path":source,"attr":"match_name","value":Value::String(styles::RENDER_ID.into())}),
    );
    fx.run(
        "attr.set",
        json!({"path":source,"attr":attr,"value":Value::Bool(true)}),
    );
    let opacity = "param:0703";
    fx.run(
        "attr.set",
        json!({"path":source,"attr":opacity,"value":Value::Float(10.)}),
    );
    fx.run(
        "attr.set_animated",
        json!({"path":source,"attr":opacity,"animated":true,"time":0}),
    );
    fx.run(
        "attr.set_at",
        json!({"path":source,"attr":opacity,"time":SEC,"value":Value::Float(90.)}),
    );
    fx.run("layer.styles", json!({"layers":[a],"operation":"convert"}));
    let local = a.child(styles::PRIM).unwrap();
    assert_eq!(effective_styles(&fx.stage, &a), Some(local.clone()));
    assert_eq!(effective_styles(&fx.stage, &b), Some(source.clone()));
    assert_eq!(fx.keys(&local, opacity), vec![0, SEC]);
    let sample = bae_anim::evaluate_comp(&fx.stage, &comp, Time::from_flicks(SEC)).unwrap();
    for layer in &sample.layers {
        assert_eq!(
            layer.layer_styles.as_ref().unwrap().param(703),
            Some(&Value::Float(90.))
        );
    }
    fx.run(
        "layer.styles",
        json!({"layers":[a],"operation":"remove_all"}),
    );
    assert_eq!(effective_styles(&fx.stage, &a), None);
    assert_eq!(effective_styles(&fx.stage, &b), Some(source));
}

#[test]
fn showing_all_styles_preserves_values_and_leaves_new_styles_disabled() {
    let mut fx = Fx::new();
    let comp = fx.comp();
    let a = fx.layer(&comp, "solid", json!({}));
    let local = a.child(bae_model::layer_styles::PRIM).unwrap();
    fx.run(
        "layer.styles",
        json!({"layers":[a],"operation":"add","style":"dropShadow"}),
    );
    fx.run(
        "attr.set",
        json!({"path":local,"attr":"param:0103","value":Value::Float(27.)}),
    );
    fx.run("layer.styles", json!({"layers":[a],"operation":"show_all"}));
    assert_eq!(fx.value(&local, "param:0103"), Some(Value::Float(27.)));
    assert_eq!(fx.value(&local, "param:0900"), Some(Value::Bool(false)));
    fx.run(
        "layer.styles",
        json!({"layers":[a],"operation":"add","style":"frameFX"}),
    );
    assert_eq!(fx.value(&local, "param:0900"), Some(Value::Bool(true)));
}

fn key(path: &PrimPath, attr: &str, t: i64) -> Json {
    json!({"path": path, "attr": attr, "time": t})
}

#[test]
fn create_comp_defaults_and_names() {
    let mut fx = Fx::new();
    let a = fx.comp();
    assert_eq!(a, p("/comps/Comp_1"));
    let info = query::comp_info(&fx.stage, &a).unwrap();
    assert_eq!(info.name, "Comp 1");
    assert_eq!((info.width, info.height), (1920, 1080));
    assert_eq!(info.frame_rate, FrameRate::FPS_30);
    assert_eq!(info.duration, Time::from_seconds(10.0));
    assert_eq!(info.work_area.end, info.duration);
    assert!(fx.stage.has_prim(&p("/comps/Comp_1/layers")));

    let out = fx.run(
        "comp.create",
        json!({"fps": 29.97, "name": "主合成", "duration": 5 * SEC}),
    );
    let b = p(out["path"].as_str().unwrap());
    let info = query::comp_info(&fx.stage, &b).unwrap();
    assert_eq!(info.frame_rate, FrameRate::FPS_29_97);
    assert_eq!(info.name, "主合成");
    assert_eq!(fx.comp(), p("/comps/Comp_2"));
    // The whole comp is one undo step.
    assert!(fx.stage.undo(&fx.author).is_some());
    assert!(!fx.stage.has_prim(&p("/comps/Comp_2")));
    assert!(fx.try_run("comp.create", json!({"width": 0})).is_err());
}

/// A composition's frame rate is 1–999 fps, as in AE 26, whether it is made
/// or changed (the dialogs, scripts and agents all go through these).
#[test]
fn composition_frame_rates_are_1_to_999() {
    let mut fx = Fx::new();
    let out = fx.run("comp.create", json!({"fps": 999}));
    let fast = p(out["path"].as_str().unwrap());
    let rate = |fx: &Fx| query::comp_info(&fx.stage, &fast).unwrap().frame_rate;
    assert_eq!(rate(&fx), FrameRate::new(999, 1));
    for fps in [0.5, 1000.0] {
        assert!(
            fx.try_run("comp.create", json!({"fps": fps})).is_err(),
            "{fps}"
        );
        assert!(
            fx.try_run("comp.set_settings", json!({"comp": fast, "fps": fps}))
                .is_err(),
            "{fps}"
        );
    }
    fx.run("comp.set_settings", json!({"comp": fast, "fps": 500}));
    assert_eq!(rate(&fx), FrameRate::new(500, 1));
    fx.run("comp.set_settings", json!({"comp": fast, "fps": 1}));
    assert_eq!(rate(&fx), FrameRate::new(1, 1));
}

#[test]
fn layers_are_added_on_top_with_ae_defaults() {
    let mut fx = Fx::new();
    let comp = fx.comp();
    let solid = fx.layer(&comp, "solid", json!({"color": [1.0, 0.0, 0.0, 1.0]}));
    let shape = fx.layer(&comp, "shape", json!({"shape": "rect"}));
    let text = fx.layer(&comp, "text", json!({"text": "Hello"}));
    let null = fx.layer(&comp, "null", json!({}));
    assert_eq!(
        query::comp_layers(&fx.stage, &comp),
        vec![null.clone(), text.clone(), shape.clone(), solid.clone()]
    );
    assert_eq!(query::display_name_of(&fx.stage, &shape), "Shape Layer 1");
    assert_eq!(query::display_name_of(&fx.stage, &text), "Hello");
    assert_eq!(query::display_name_of(&fx.stage, &solid), "Solid 1");
    // Solid: an asset in /assets/solids, anchored at its center, centered in the comp.
    let src = fx.value(&solid, "source").unwrap();
    let asset = src.as_prim_ref().unwrap().clone();
    assert!(asset.as_str().starts_with("/assets/solids/"));
    assert_eq!(
        fx.value(&solid, "transform:anchor_point"),
        Some(Value::Vec3([960.0, 540.0, 0.0]))
    );
    assert_eq!(
        fx.value(&shape, "transform:position"),
        Some(Value::Vec3([960.0, 540.0, 0.0]))
    );
    // Shape preset: contents > group > contents > rect + fill.
    assert!(fx.stage.has_prim(&p(&format!(
        "{}/contents/Rectangle_1/contents/Rectangle_Path_1",
        shape
    ))));
    // The animation evaluator sees all of it.
    let e = bae_anim::evaluate_comp(&fx.stage, &comp, Time::ZERO).unwrap();
    assert_eq!(e.layers.len(), 4);
    assert!(!e.layer(&shape).unwrap().contents.is_empty());
    assert_eq!(
        e.layer(&solid)
            .unwrap()
            .world_matrix
            .transform_point3(DVec3::ZERO),
        DVec3::new(0.0, 0.0, 0.0)
    );
    // Second shape layer is numbered.
    let shape2 = fx.layer(&comp, "shape", json!({"index": 4}));
    assert_eq!(query::display_name_of(&fx.stage, &shape2), "Shape Layer 2");
    assert_eq!(query::comp_layers(&fx.stage, &comp).last(), Some(&shape2));
    // Pre-comps need another comp as source.
    assert!(
        fx.try_run("layer.create", json!({"comp": comp, "kind": "pre_comp"}))
            .is_err()
    );
    let inner = fx.comp();
    let pre = fx.layer(&comp, "pre_comp", json!({"source": inner}));
    assert_eq!(query::display_name_of(&fx.stage, &pre), "Comp 2");
    assert_eq!(
        query::layer_timing(&fx.stage, &pre).out_point,
        Time(10 * SEC)
    );
}

#[test]
fn reorder_duplicate_split_trim() {
    let mut fx = Fx::new();
    let comp = fx.comp();
    let a = fx.layer(&comp, "solid", json!({"name": "A"}));
    let b = fx.layer(&comp, "solid", json!({"name": "B"}));
    let c = fx.layer(&comp, "solid", json!({"name": "C"}));
    assert_eq!(
        query::comp_layers(&fx.stage, &comp),
        vec![c.clone(), b.clone(), a.clone()]
    );
    fx.run("layer.reorder", json!({"layers": [c], "index": 99}));
    assert_eq!(
        query::comp_layers(&fx.stage, &comp),
        vec![b.clone(), a.clone(), c.clone()]
    );
    fx.run("layer.reorder", json!({"layers": [a, c], "index": 0}));
    assert_eq!(
        query::comp_layers(&fx.stage, &comp),
        vec![a.clone(), c.clone(), b.clone()]
    );

    // Duplicate goes right above the original, with its keyframes.
    fx.run("key.set", json!({"path": b, "attr": "transform:opacity", "time": 0, "keyframe": {"value": {"type": "float", "value": 0.0}}}));
    let out = fx.run("layer.duplicate", json!({"layers": [b]}));
    let b2 = p(out["paths"][0].as_str().unwrap());
    // AE 26.2: a layer still named after its source (a solid "B") keeps the
    // name; a renamed one is numbered.
    assert_eq!(query::display_name_of(&fx.stage, &b2), "B");
    assert_eq!(
        query::comp_layers(&fx.stage, &comp),
        vec![a.clone(), c.clone(), b2.clone(), b.clone()]
    );
    assert_eq!(fx.keys(&b2, "transform:opacity"), vec![0]);
    // Renamed, it is numbered: Hero → Hero 2 (AE 26.2).
    fx.run(
        "attr.set",
        json!({"path": b2, "attr": "name", "value": {"type": "string", "value": "Hero"}}),
    );
    let out = fx.run("layer.duplicate", json!({"layers": [b2]}));
    let hero2 = p(out["paths"][0].as_str().unwrap());
    assert_eq!(query::display_name_of(&fx.stage, &hero2), "Hero 2");
    fx.stage.undo(&fx.author).unwrap();
    fx.stage.undo(&fx.author).unwrap();

    // Split at 4 s.
    let out = fx.run("layer.split", json!({"layers": [a], "time": 4 * SEC}));
    let a2 = p(out["paths"][0].as_str().unwrap());
    assert_eq!(query::layer_timing(&fx.stage, &a).out_point, Time(4 * SEC));
    assert_eq!(query::layer_timing(&fx.stage, &a2).in_point, Time(4 * SEC));
    assert_eq!(query::comp_layers(&fx.stage, &comp)[0], a2);
    assert!(
        fx.try_run("layer.split", json!({"layers": [a], "time": 6 * SEC}))
            .is_err()
    );

    // Trim.
    fx.run(
        "layer.trim",
        json!({"layers": [c], "in_point": SEC, "out_point": 3 * SEC}),
    );
    let t = query::layer_timing(&fx.stage, &c);
    assert_eq!((t.in_point, t.out_point), (Time(SEC), Time(3 * SEC)));
    assert!(
        fx.try_run("layer.trim", json!({"layers": [c], "in_point": 5 * SEC}))
            .is_err()
    );
}

#[test]
fn parenting_keeps_the_layer_in_place() {
    let mut fx = Fx::new();
    let comp = fx.comp();
    let child = fx.layer(&comp, "null", json!({"position": [300.0, 200.0]}));
    let parent = fx.layer(&comp, "null", json!({"position": [1000.0, 500.0]}));
    fx.run("attr.set", json!({"path": parent, "attr": "transform:rotation", "value": {"type": "float", "value": 90.0}}));
    fx.run("attr.set", json!({"path": parent, "attr": "transform:scale", "value": {"type": "vec3", "value": [50.0, 50.0, 100.0]}}));
    let before = fx.world_pos(&comp, &child);
    fx.run(
        "layer.set_parent",
        json!({"layers": [child], "parent": parent}),
    );
    assert_eq!(
        fx.value(&child, "parent"),
        Some(Value::PrimRef(parent.clone()))
    );
    let after = fx.world_pos(&comp, &child);
    assert!((before - after).length() < 1e-6, "{before} vs {after}");
    assert!(
        (fx.value(&child, "transform:rotation")
            .unwrap()
            .as_f64()
            .unwrap()
            + 90.0)
            .abs()
            < 1e-9
    );
    // Cycles are refused.
    assert!(
        fx.try_run(
            "layer.set_parent",
            json!({"layers": [parent], "parent": child})
        )
        .is_err()
    );
    // Unparent: back in place too.
    fx.run(
        "layer.set_parent",
        json!({"layers": [child], "parent": null}),
    );
    assert_eq!(fx.value(&child, "parent"), None);
    let back = fx.world_pos(&comp, &child);
    assert!((before - back).length() < 1e-6);
    // Jump (no compensation).
    fx.run(
        "layer.set_parent",
        json!({"layers": [child], "parent": parent, "keep_transform": false}),
    );
    assert!((fx.world_pos(&comp, &child) - before).length() > 1.0);
    // Shift: onto the parent (its anchor point, on screen where the parent is).
    fx.run(
        "layer.set_parent",
        json!({"layers": [child], "parent": null, "keep_transform": false}),
    );
    fx.run(
        "layer.set_parent",
        json!({"layers": [child], "parent": parent, "move_to_parent": true}),
    );
    let at = fx.world_pos(&comp, &child);
    let p = fx.world_pos(&comp, &parent);
    let anchor = match fx.value(&parent, "transform:anchor_point") {
        Some(Value::Vec3(a)) => DVec3::from_array(a),
        _ => DVec3::ZERO,
    };
    let e = bae_anim::evaluate_comp(&fx.stage, &comp, Time::ZERO).unwrap();
    let parent_anchor = e
        .layer(&parent)
        .unwrap()
        .world_matrix
        .transform_point3(anchor);
    assert!(
        (at - parent_anchor).length() < 1e-6,
        "{at} vs {parent_anchor} ({p})"
    );
}

#[test]
fn stopwatch_set_at_and_keyframe_assistants() {
    let mut fx = Fx::new();
    let comp = fx.comp();
    let l = fx.layer(&comp, "shape", json!({"shape": "ellipse"}));
    let pos = "transform:position";
    // Stopwatch on: first key with the current value.
    fx.run(
        "attr.set_animated",
        json!({"path": l, "attr": pos, "animated": true, "time": 0}),
    );
    assert_eq!(fx.keys(&l, pos), vec![0]);
    // Editing at another time adds a key; at an existing key changes its value.
    fx.run("attr.set_at", json!({"path": l, "attr": pos, "time": SEC, "value": {"type": "vec3", "value": [100.0, 100.0, 0.0]}}));
    fx.run("attr.set_at", json!({"path": l, "attr": pos, "time": 2 * SEC, "value": {"type": "vec3", "value": [200.0, 100.0, 0.0]}}));
    assert_eq!(fx.keys(&l, pos), vec![0, SEC, 2 * SEC]);
    // Not animated: a static value.
    fx.run("attr.set_at", json!({"path": l, "attr": "transform:opacity", "time": SEC, "value": {"type": "float", "value": 50.0}}));
    assert_eq!(fx.value(&l, "transform:opacity"), Some(Value::Float(50.0)));
    assert!(fx.keys(&l, "transform:opacity").is_empty());
    // Type checks.
    assert!(
        fx.try_run(
            "attr.set_at",
            json!({"path": l, "attr": pos, "time": 0, "value": {"type": "bool", "value": true}})
        )
        .is_err()
    );

    // F9 on the middle key; scale gets one ease per dimension.
    fx.run("key.ease", json!({"keys": [key(&l, pos, SEC)]}));
    let spec = query::attr_spec(&fx.stage, &l, pos).unwrap();
    let k = &spec.keyframes[&Time(SEC)];
    assert_eq!(
        (k.interp_in, k.interp_out),
        (Interpolation::Bezier, Interpolation::Bezier)
    );
    assert_eq!(k.ease_in.len(), 1);
    assert_eq!(k.ease_in[0].speed, 0.0);
    assert!((k.ease_in[0].influence - 100.0 / 3.0).abs() < 1e-9);
    fx.run(
        "attr.set_animated",
        json!({"path": l, "attr": "transform:scale", "animated": true, "time": 0}),
    );
    fx.run(
        "key.ease",
        json!({"keys": [key(&l, "transform:scale", 0)], "mode": "ease_out"}),
    );
    let k = &query::attr_spec(&fx.stage, &l, "transform:scale")
        .unwrap()
        .keyframes[&Time(0)];
    assert_eq!(k.ease_out.len(), 3);
    assert_eq!(k.interp_in, Interpolation::Linear);
    // Hold.
    fx.run(
        "key.set_interpolation",
        json!({"keys": [key(&l, pos, 0)], "interp_out": "hold"}),
    );
    assert_eq!(
        query::attr_spec(&fx.stage, &l, pos).unwrap().keyframes[&Time(0)].interp_out,
        Interpolation::Hold
    );

    // Move two keys by half a second; output reports the new times.
    let out = fx.run(
        "key.move",
        json!({"keys": [key(&l, pos, SEC), key(&l, pos, 2 * SEC)], "delta": SEC / 2}),
    );
    assert_eq!(out["keys"].as_array().unwrap().len(), 2);
    assert_eq!(fx.keys(&l, pos), vec![0, 3 * SEC / 2, 5 * SEC / 2]);
    // Moving onto an existing key replaces it.
    fx.run(
        "key.move",
        json!({"keys": [key(&l, pos, 3 * SEC / 2)], "delta": -3 * SEC / 2}),
    );
    assert_eq!(fx.keys(&l, pos), vec![0, 5 * SEC / 2]);
    // Missing keys are an error and change nothing.
    assert!(
        fx.try_run("key.move", json!({"keys": [key(&l, pos, 7)], "delta": 1}))
            .is_err()
    );

    // Reverse.
    fx.run("attr.set_at", json!({"path": l, "attr": pos, "time": SEC, "value": {"type": "vec3", "value": [1.0, 2.0, 0.0]}}));
    fx.run(
        "key.reverse",
        json!({"keys": [key(&l, pos, 0), key(&l, pos, SEC), key(&l, pos, 5 * SEC / 2)]}),
    );
    assert_eq!(fx.keys(&l, pos), vec![0, 3 * SEC / 2, 5 * SEC / 2]);
    let spec = query::attr_spec(&fx.stage, &l, pos).unwrap();
    assert_eq!(
        spec.keyframes[&Time(3 * SEC / 2)].value,
        Value::Vec3([1.0, 2.0, 0.0])
    );
    // The eased key that replaced the first one is now last: its outgoing ease became
    // the incoming side.
    let last = &spec.keyframes[&Time(5 * SEC / 2)];
    assert_eq!(last.interp_in, Interpolation::Bezier);

    // Paste.
    let copied = json!([
        {"offset": 0, "keyframe": {"value": {"type": "float", "value": 10.0}}},
        {"offset": SEC, "keyframe": {"value": {"type": "float", "value": 90.0}}}
    ]);
    fx.run(
        "key.paste",
        json!({"path": l, "attr": "transform:rotation", "time": 2 * SEC, "keys": copied}),
    );
    assert_eq!(fx.keys(&l, "transform:rotation"), vec![2 * SEC, 3 * SEC]);
    // Paste Reversed Keyframes: the last copied value first.
    fx.run(
        "key.paste",
        json!({"path": l, "attr": "transform:rotation", "time": 5 * SEC, "keys": copied, "reversed": true}),
    );
    let at = |fx: &Fx, t: i64| {
        query::attr_spec(&fx.stage, &l, "transform:rotation")
            .and_then(|s| s.keyframes.get(&Time(t)).map(|k| k.value.clone()))
    };
    assert_eq!(at(&fx, 5 * SEC), Some(Value::Float(90.0)));
    assert_eq!(at(&fx, 6 * SEC), Some(Value::Float(10.0)));
    fx.stage.undo(&fx.author).unwrap();
    assert_eq!(fx.keys(&l, "transform:rotation"), vec![2 * SEC, 3 * SEC]);

    // Delete all: stopwatch off with the last deleted value.
    fx.run("key.delete", json!({"keys": [key(&l, "transform:rotation", 2 * SEC), key(&l, "transform:rotation", 3 * SEC)]}));
    assert!(fx.keys(&l, "transform:rotation").is_empty());
    assert_eq!(fx.value(&l, "transform:rotation"), Some(Value::Float(90.0)));

    // Stopwatch off keeps the value at the time.
    fx.run(
        "attr.set_animated",
        json!({"path": l, "attr": pos, "animated": false, "time": 3 * SEC / 2}),
    );
    assert!(fx.keys(&l, pos).is_empty());
    assert_eq!(fx.value(&l, pos), Some(Value::Vec3([1.0, 2.0, 0.0])));
    // Not animatable.
    assert!(
        fx.try_run(
            "attr.set_animated",
            json!({"path": l, "attr": "name", "animated": true, "time": 0})
        )
        .is_err()
    );
}

#[test]
fn work_area_and_trim_comp() {
    let mut fx = Fx::new();
    let comp = fx.comp();
    let l = fx.layer(&comp, "solid", json!({}));
    fx.run(
        "comp.set_work_area",
        json!({"comp": comp, "start": 2 * SEC, "end": 6 * SEC}),
    );
    let info = query::comp_info(&fx.stage, &comp).unwrap();
    assert_eq!(
        (info.work_area.start, info.work_area.end),
        (Time(2 * SEC), Time(6 * SEC))
    );
    // B and N where the other end is (AE 26.2.1): B at the end or after it goes on to
    // the comp's end, N before the start begins at 0. (In frames.)
    let frame = FrameRate::FPS_30.frame_duration().0;
    let duration = info.duration.0 / frame;
    for (key, at, now) in [
        ("start", 210, (210, duration)),
        ("start", 180, (180, duration)),
        ("start", 179, (179, 180)),
        ("start", duration - 1, (duration - 1, duration)),
        ("end", 61, (60, 61)),
        ("end", 60, (0, 60)),
        ("end", 16, (0, 16)),
        ("end", 1, (0, 1)),
    ] {
        let area = json!({"comp": comp, "start": 2 * SEC, "end": 6 * SEC});
        fx.run("comp.set_work_area", area);
        fx.run("comp.set_work_area", json!({"comp": comp, key: at * frame}));
        let area = query::comp_info(&fx.stage, &comp).unwrap().work_area;
        let got = (area.start.0 / frame, area.end.0 / frame);
        assert_eq!(got, now, "{key} at {at}");
    }
    fx.run(
        "comp.set_work_area",
        json!({"comp": comp, "start": 2 * SEC, "end": 6 * SEC}),
    );
    fx.run("comp.trim_to_work_area", json!({"comp": comp}));
    let info = query::comp_info(&fx.stage, &comp).unwrap();
    assert_eq!(info.duration, Time(4 * SEC));
    assert_eq!(
        query::layer_timing(&fx.stage, &l).start_time,
        Time(-2 * SEC)
    );
}

/// Trim Comp to Work Area and Extract Work Area as After Effects 26.2.1 leaves the layers
/// of a comp of 10 s, work area 1 to 8 s (in frames: in, out, start).
#[test]
fn layers_end_where_the_trimmed_comp_does() {
    let frame = FrameRate::FPS_30.frame_duration().0;
    let build = || {
        let mut fx = Fx::new();
        let comp = fx.comp();
        // Never trimmed: it ends with the comp.
        let mut layers = vec![fx.layer(&comp, "solid", json!({}))];
        for (from, to) in [(75, 195), (10, 60), (10, 290), (0, 30), (260, 290)] {
            let layer = fx.layer(&comp, "solid", json!({}));
            let span =
                json!({"layers": [layer], "in_point": from * frame, "out_point": to * frame});
            fx.run("layer.trim", span);
            layers.push(layer);
        }
        let area = json!({"comp": comp, "start": 30 * frame, "end": 240 * frame});
        fx.run("comp.set_work_area", area);
        (fx, comp, layers)
    };
    let at = |fx: &Fx, l: &PrimPath| {
        let t = query::layer_timing(&fx.stage, l);
        [t.in_point, t.out_point, t.start_time].map(|t| t.0 / frame)
    };
    let (mut fx, comp, layers) = build();
    let lock = json!({"path": layers[0], "attr": "locked", "value": Value::Bool(true)});
    fx.run("attr.set", lock);
    fx.run("comp.trim_to_work_area", json!({"comp": comp}));
    let info = query::comp_info(&fx.stage, &comp).unwrap();
    assert_eq!(info.duration.0 / frame, 210);
    let now: Vec<_> = layers.iter().map(|l| at(&fx, l)).collect();
    let ae = [[0, 210, -30], [45, 165, -30], [0, 30, -30], [0, 210, -30]];
    assert_eq!(now[..4], ae);
    // Outside the comp: gone from it, as long as they were (AE: a length of 0).
    assert_eq!(now[4..], [[-30, 0, -30], [230, 260, -30]]);

    let (mut fx, comp, layers) = build();
    let extract = json!({"comp": comp, "layers": [layers[0]], "extract": true});
    let later = &fx.run("comp.lift_work_area", extract)["paths"][0];
    let later: PrimPath = serde_json::from_value(later.clone()).unwrap();
    assert_eq!(at(&fx, &layers[0]), [0, 30, 0]);
    assert_eq!(at(&fx, &later), [30, 90, -210]);
}

#[test]
fn module_publishes_commands() {
    let mut b = bae_app::AppBuilder::new();
    b.add_module(bae_motion::MotionModule);
    let mut app = b.build();
    let reg = app.registry::<dyn DynCommand>();
    assert!(reg.contains("comp.create"));
    assert!(reg.contains("key.ease"));
    // Plus the effect commands, which read the app's effect definitions.
    assert!(reg.contains("effect.apply"));
    let effects = bae_motion::effect::effect_commands(Default::default()).len();
    assert_eq!(reg.len(), bae_motion::commands().len() + effects);
    // Every command has a JSON schema with documented parameters.
    for c in bae_motion::commands() {
        assert!(c.info().params_schema.is_object(), "{}", c.info().id);
    }
}

#[test]
fn delete_and_batch_edits() {
    let mut fx = Fx::new();
    let comp = fx.comp();
    let child = fx.layer(&comp, "null", json!({"position": [300.0, 200.0]}));
    let parent = fx.layer(&comp, "null", json!({"position": [1000.0, 500.0]}));
    fx.run("attr.set", json!({"path": parent, "attr": "transform:rotation", "value": {"type": "float", "value": 45.0}}));
    fx.run(
        "layer.set_parent",
        json!({"layers": [child], "parent": parent}),
    );
    let before = fx.world_pos(&comp, &child);
    // Deleting the parent unparents the child in place, in one undo step.
    fx.run("layer.delete", json!({"layers": [parent]}));
    assert!(!fx.stage.has_prim(&parent));
    assert_eq!(fx.value(&child, "parent"), None);
    assert!((fx.world_pos(&comp, &child) - before).length() < 1e-6);
    fx.stage.undo(&fx.author).unwrap();
    assert!(fx.stage.has_prim(&parent));
    assert_eq!(
        fx.value(&child, "parent"),
        Some(Value::PrimRef(parent.clone()))
    );

    // Several values in one step.
    fx.run("attr.set_many", json!({"edits": [
        {"path": child, "attr": "transform:opacity", "time": 0, "value": {"type": "float", "value": 10.0}},
        {"path": parent, "attr": "transform:opacity", "time": 0, "value": {"type": "float", "value": 20.0}}
    ]}));
    assert_eq!(
        fx.value(&child, "transform:opacity"),
        Some(Value::Float(10.0))
    );
    fx.stage.undo(&fx.author).unwrap();
    // Both are nulls: AE 26 makes nulls at 0% opacity.
    assert_eq!(
        fx.value(&parent, "transform:opacity"),
        Some(Value::Float(0.0))
    );
    assert_eq!(
        fx.value(&child, "transform:opacity"),
        Some(Value::Float(0.0))
    );

    // A solid layer from an existing solid item reuses it.
    let solid = fx.layer(&comp, "solid", json!({"size": [200, 100]}));
    let item = fx
        .value(&solid, "source")
        .unwrap()
        .as_prim_ref()
        .unwrap()
        .clone();
    let again = fx.layer(&comp, "solid", json!({"source": item}));
    assert_eq!(
        fx.value(&again, "source"),
        Some(Value::PrimRef(item.clone()))
    );
    assert_eq!(
        fx.value(&again, "transform:anchor_point"),
        Some(Value::Vec3([100.0, 50.0, 0.0]))
    );

    // Project items: a comp and a folder with contents, together.
    let out = fx.run("folder.create", json!({"name": "Old"}));
    let folder = p(out["path"].as_str().unwrap());
    let inner = fx.run("comp.create", json!({"parent": folder}));
    let inner = p(inner["path"].as_str().unwrap());
    fx.run("item.delete", json!({"paths": [folder, inner, comp]}));
    assert!(!fx.stage.has_prim(&folder));
    assert!(!fx.stage.has_prim(&comp));
    assert!(fx.stage.has_prim(&item));
}

/// As AE 26.2.1 does: the layers that show a deleted item are deleted with it,
/// locked ones and those of an item in a deleted folder too; what they were a
/// parent of stays, without one. One undo step.
#[test]
fn layers_go_with_the_item_they_show() {
    let mut fx = Fx::new();
    let comp = fx.comp();
    let folder = fx.run("folder.create", json!({"name": "F"}));
    let folder = p(folder["path"].as_str().unwrap());
    let [a, c] = [json!({"name": "A"}), json!({"name": "C", "parent": folder})]
        .map(|params| p(fx.run("comp.create", params)["path"].as_str().unwrap()));
    let of =
        |fx: &mut Fx, source: &PrimPath| fx.layer(&comp, "pre_comp", json!({ "source": source }));
    let shown = of(&mut fx, &a);
    let locked = of(&mut fx, &a);
    let nested = of(&mut fx, &c);
    let solid = fx.layer(&comp, "solid", json!({}));
    let child = fx.layer(&comp, "null", json!({}));
    fx.run(
        "layer.set_parent",
        json!({"layers": [child], "parent": shown}),
    );
    let lock = json!({"path": locked, "attr": "locked", "value": Value::Bool(true)});
    fx.run("attr.set", lock);
    let layers = |fx: &Fx| bae_motion::query::comp_layers(&fx.stage, &comp).len();
    assert_eq!(layers(&fx), 5);
    fx.run("item.delete", json!({"paths": [a]}));
    assert!(!fx.stage.has_prim(&shown) && !fx.stage.has_prim(&locked));
    assert!(fx.stage.has_prim(&nested) && fx.stage.has_prim(&solid));
    assert_eq!(fx.value(&child, "parent"), None);
    fx.run("item.delete", json!({"paths": [folder]}));
    assert!(!fx.stage.has_prim(&nested));
    assert_eq!(layers(&fx), 2);
    let author = fx.author.clone();
    fx.stage.undo(&author);
    fx.stage.undo(&author);
    assert_eq!(layers(&fx), 5);
    assert_eq!(fx.value(&child, "parent"), Some(Value::PrimRef(shown)));
}

/// Issue #124 (AE): a locked layer, its properties and keyframes cannot be
/// changed by commands until it is unlocked; the Lock switch itself still can.
#[test]
fn locked_layers_refuse_edits_until_unlocked() {
    let mut fx = Fx::new();
    let comp = fx.comp();
    let a = fx.layer(&comp, "solid", json!({}));
    let b = fx.layer(&comp, "solid", json!({}));
    fx.run(
        "attr.set_animated",
        json!({"path": b, "attr": "transform:opacity", "animated": true, "time": 0}),
    );
    let lock = |fx: &mut Fx, on: bool| {
        fx.run(
            "attr.set",
            json!({"path": b, "attr": "locked", "value": {"type": "bool", "value": on}}),
        );
    };
    lock(&mut fx, true);
    assert!(query::is_locked(&fx.stage, &b));
    let key = json!([{"path": b, "attr": "transform:opacity", "time": 0}]);
    for (id, params) in [
        ("layer.delete", json!({"layers": [b]})),
        ("layer.reorder", json!({"layers": [b], "index": 0})),
        ("layer.split", json!({"layers": [b], "time": SEC})),
        ("layer.trim", json!({"layers": [b], "in_point": SEC})),
        ("layer.shift_time", json!({"layers": [b], "delta": SEC})),
        ("layer.set_parent", json!({"layers": [b], "parent": a})),
        (
            "attr.set_at",
            json!({"path": b, "attr": "transform:rotation", "time": 0, "value": {"type": "float", "value": 45.0}}),
        ),
        ("key.delete", json!({"keys": key})),
        ("key.move", json!({"keys": key, "delta": SEC})),
    ] {
        let error = fx.try_run(id, params).expect_err(id);
        assert!(error.contains("locked"), "{id}: {error}");
    }
    // Other layers are unaffected, even when the locked one moves in the stack.
    fx.run("layer.reorder", json!({"layers": [a], "index": 1}));
    // Duplicating reads the locked layer without changing it.
    fx.run("layer.duplicate", json!({"layers": [b]}));
    // Unlocked: editable again.
    lock(&mut fx, false);
    fx.run("layer.delete", json!({"layers": [b]}));
    assert!(fx.stage.prim(&b).is_none());
}

#[test]
fn locked_layers_follow_comp_level_changes() {
    let mut fx = Fx::new();
    let comp = fx.comp();
    let child = fx.layer(&comp, "null", json!({"position": [300.0, 200.0]}));
    let parent = fx.layer(&comp, "null", json!({"position": [1000.0, 500.0]}));
    fx.run("attr.set", json!({"path": parent, "attr": "transform:rotation", "value": {"type": "float", "value": 90.0}}));
    fx.run(
        "layer.set_parent",
        json!({"layers": [child], "parent": parent}),
    );
    fx.run(
        "attr.set",
        json!({"path": child, "attr": "locked", "value": {"type": "bool", "value": true}}),
    );
    // The locked child itself: a typed error that names it.
    let error = fx
        .reg
        .execute(
            &mut fx.stage,
            &fx.author,
            "layer.set_parent",
            json!({"layers": [child], "parent": null}),
        )
        .unwrap_err();
    assert!(
        matches!(
            &error,
            bae_model::CommandError::Model(bae_model::ModelError::LayerLocked { layer, .. })
                if *layer == child
        ),
        "{error:?}"
    );
    // AE-PRJ-386: deleting the parent unparents the locked child in place.
    let before = fx.world_pos(&comp, &child);
    fx.run("layer.delete", json!({"layers": [parent]}));
    assert!(fx.stage.prim(&parent).is_none());
    assert_eq!(fx.value(&child, "parent"), None);
    let after = fx.world_pos(&comp, &child);
    assert!((before - after).length() < 1e-6, "{before} vs {after}");
    assert!(query::is_locked(&fx.stage, &child));
    // Still locked for direct edits afterwards.
    assert!(
        fx.try_run(
            "attr.set",
            json!({"path": child, "attr": "transform:opacity", "value": {"type": "float", "value": 5.0}}),
        )
        .unwrap_err()
        .contains("locked")
    );
    // AE-PRJ-319: Trim Comp to Work Area moves every layer, locked ones too.
    fx.run(
        "comp.set_work_area",
        json!({"comp": comp, "start": 2 * SEC, "end": 6 * SEC}),
    );
    fx.run("comp.trim_to_work_area", json!({"comp": comp}));
    assert_eq!(
        query::layer_timing(&fx.stage, &child).start_time,
        Time(-2 * SEC)
    );
}

#[test]
fn edit_keys_changes_time_value_and_ease_in_one_step() {
    let mut fx = Fx::new();
    let comp = fx.comp();
    let solid = fx.layer(&comp, "solid", json!({}));
    let attr = "transform:rotation";
    fx.run(
        "attr.set_animated",
        json!({"path": solid, "attr": attr, "animated": true, "time": 0}),
    );
    fx.run("attr.set_at", json!({"path": solid, "attr": attr, "time": SEC, "value": {"type": "float", "value": 90.0}}));
    let out = fx.run(
        "key.edit",
        json!({"edits": [{
            "key": key(&solid, attr, SEC),
            "time": 2 * SEC,
            "value": {"type": "float", "value": 180.0},
            "interp_in": "bezier",
            "ease_in": [{"speed": 10.0, "influence": 250.0}],
        }]}),
    );
    assert_eq!(out["keys"][0]["time"], json!(2 * SEC));
    assert_eq!(fx.keys(&solid, attr), vec![0, 2 * SEC]);
    let spec = query::attr_spec(&fx.stage, &solid, attr).unwrap();
    let k = &spec.keyframes[&Time(2 * SEC)];
    assert_eq!(k.value, Value::Float(180.0));
    assert_eq!(k.interp_in, Interpolation::Bezier);
    assert_eq!(k.interp_out, Interpolation::Linear);
    // Influence is clamped to AE's 0.1–100 %.
    assert_eq!((k.ease_in[0].speed, k.ease_in[0].influence), (10.0, 100.0));
    // One undo step restores the key at 1 s with its old value.
    fx.stage.undo(&fx.author).unwrap();
    assert_eq!(fx.keys(&solid, attr), vec![0, SEC]);
    let spec = query::attr_spec(&fx.stage, &solid, attr).unwrap();
    assert_eq!(spec.keyframes[&Time(SEC)].value, Value::Float(90.0));
}

#[test]
fn edit_keys_swaps_and_replaces() {
    let mut fx = Fx::new();
    let comp = fx.comp();
    let solid = fx.layer(&comp, "solid", json!({}));
    let attr = "transform:opacity";
    fx.run(
        "attr.set_animated",
        json!({"path": solid, "attr": attr, "animated": true, "time": 0}),
    );
    for (t, v) in [(SEC, 50.0), (2 * SEC, 0.0)] {
        fx.run(
            "attr.set_at",
            json!({"path": solid, "attr": attr, "time": t, "value": {"type": "float", "value": v}}),
        );
    }
    // Swap the keys at 0 and 1 s.
    fx.run(
        "key.edit",
        json!({"edits": [
            {"key": key(&solid, attr, 0), "time": SEC},
            {"key": key(&solid, attr, SEC), "time": 0},
        ]}),
    );
    let spec = query::attr_spec(&fx.stage, &solid, attr).unwrap();
    assert_eq!(spec.keyframes[&Time(0)].value, Value::Float(50.0));
    assert_eq!(spec.keyframes[&Time(SEC)].value, Value::Float(100.0));
    // A key moved onto an unedited key replaces it.
    fx.run(
        "key.edit",
        json!({"edits": [{"key": key(&solid, attr, 0), "time": 2 * SEC}]}),
    );
    assert_eq!(fx.keys(&solid, attr), vec![SEC, 2 * SEC]);
    let spec = query::attr_spec(&fx.stage, &solid, attr).unwrap();
    assert_eq!(spec.keyframes[&Time(2 * SEC)].value, Value::Float(50.0));
}

#[test]
fn auto_bezier_is_recomputed_after_edits_and_moves() {
    let mut fx = Fx::new();
    let comp = fx.comp();
    let solid = fx.layer(&comp, "solid", json!({}));
    let attr = "transform:rotation";
    fx.run(
        "attr.set_animated",
        json!({"path": solid, "attr": attr, "animated": true, "time": 0}),
    );
    for (t, v) in [(SEC, 100.0), (2 * SEC, 300.0)] {
        fx.run(
            "attr.set_at",
            json!({"path": solid, "attr": attr, "time": t, "value": {"type": "float", "value": v}}),
        );
    }
    // Cmd+click: Linear → Auto Bezier on the middle key.
    fx.run(
        "key.edit",
        json!({"edits": [{"key": key(&solid, attr, SEC), "auto_bezier": true}]}),
    );
    let speed = |fx: &Fx, t: i64| {
        let spec = query::attr_spec(&fx.stage, &solid, attr).unwrap();
        let k = &spec.keyframes[&Time(t)];
        assert!(k.flags.temporal_auto_bezier);
        (k.ease_in[0].speed, k.ease_out[0].speed)
    };
    // Slope between the neighbours: (300 − 0) / 2 s.
    assert_eq!(speed(&fx, SEC), (150.0, 150.0));
    // Moving the last key recomputes it: (300 − 0) / 3 s.
    fx.run(
        "key.move",
        json!({"keys": [key(&solid, attr, 2 * SEC)], "delta": SEC}),
    );
    assert_eq!(speed(&fx, SEC), (100.0, 100.0));
    // Dragging its handle makes it a continuous Bezier.
    fx.run(
        "key.edit",
        json!({"edits": [{"key": key(&solid, attr, SEC), "ease_out": [{"speed": 20.0, "influence": 50.0}]}]}),
    );
    let spec = query::attr_spec(&fx.stage, &solid, attr).unwrap();
    let k = &spec.keyframes[&Time(SEC)];
    assert!(!k.flags.temporal_auto_bezier && k.flags.temporal_continuous);
    assert_eq!(k.ease_out[0].speed, 20.0);
}

#[test]
fn edit_keys_sets_spatial_interpolation_and_roving() {
    let mut fx = Fx::new();
    let comp = fx.comp();
    let solid = fx.layer(&comp, "solid", json!({}));
    let attr = "transform:position";
    fx.run(
        "attr.set_animated",
        json!({"path": solid, "attr": attr, "animated": true, "time": 0}),
    );
    for (t, x, y) in [(SEC, 100.0, 0.0), (2 * SEC, 100.0, 100.0)] {
        fx.run(
            "attr.set_at",
            json!({"path": solid, "attr": attr, "time": t, "value": {"type": "vec3", "value": [x, y, 0.0]}}),
        );
    }
    let flags = |fx: &Fx, t: i64| {
        let spec = query::attr_spec(&fx.stage, &solid, attr).unwrap();
        let k = &spec.keyframes[&Time(t)];
        (
            k.flags.spatial_continuous,
            k.flags.spatial_auto_bezier,
            k.flags.roving,
            k.spatial_out,
        )
    };
    // Spatial Auto Bezier: continuous too, tangents computed from the neighbours.
    fx.run(
        "key.edit",
        json!({"edits": [{"key": key(&solid, attr, SEC), "spatial_auto_bezier": true}]}),
    );
    let (c, a, _, out) = flags(&fx, SEC);
    assert!(c && a);
    assert!(out.is_some_and(|t| t != [0.0; 3]), "{out:?}");
    // Continuous Bezier: keeps the tangents, no longer automatic.
    fx.run(
        "key.edit",
        json!({"edits": [{"key": key(&solid, attr, SEC), "spatial_auto_bezier": false, "spatial_continuous": true}]}),
    );
    let (c, a, _, kept) = flags(&fx, SEC);
    assert!(c && !a);
    assert_eq!(kept, out);
    // Linear: zero tangents, neither flag; and Rove Across Time.
    fx.run(
        "key.edit",
        json!({"edits": [{"key": key(&solid, attr, SEC), "spatial_in": [0.0, 0.0, 0.0], "spatial_out": [0.0, 0.0, 0.0], "spatial_continuous": false, "spatial_auto_bezier": false, "roving": true}]}),
    );
    let spec = query::attr_spec(&fx.stage, &solid, attr).unwrap();
    let k = spec.keyframes.values().nth(1).unwrap();
    assert!(!k.flags.spatial_continuous && !k.flags.spatial_auto_bezier && k.flags.roving);
    assert_eq!(k.spatial_out, Some([0.0; 3]));
    // Each edit is one undo step.
    fx.stage.undo(&fx.author).unwrap();
    let (c, a, r, _) = flags(&fx, SEC);
    assert!(c && !a && !r);
}

#[test]
fn separate_and_recombine_position() {
    let mut fx = Fx::new();
    let comp = fx.comp();
    let solid = fx.layer(&comp, "solid", json!({}));
    let pos = "transform:position";
    fx.run(
        "attr.set_animated",
        json!({"path": solid, "attr": pos, "animated": true, "time": 0}),
    );
    fx.run("attr.set_at", json!({"path": solid, "attr": pos, "time": 2 * SEC, "value": {"type": "vec3", "value": [1160.0, 340.0, 0.0]}}));
    let mid = |fx: &Fx| {
        let e = bae_anim::evaluate_comp(&fx.stage, &comp, Time(SEC)).unwrap();
        e.layer(&solid)
            .unwrap()
            .world_matrix
            .transform_point3(DVec3::ZERO)
    };
    let before = mid(&fx);
    fx.run("transform.separate_dimensions", json!({"layers": [solid]}));
    assert_eq!(
        fx.value(&solid, "transform:separate_dimensions"),
        Some(Value::Bool(true))
    );
    assert_eq!(fx.keys(&solid, "transform:position_x"), vec![0, 2 * SEC]);
    assert_eq!(fx.keys(&solid, "transform:position_y"), vec![0, 2 * SEC]);
    // 2D layer: Z stays static.
    assert!(fx.keys(&solid, "transform:position_z").is_empty());
    let spec = query::attr_spec(&fx.stage, &solid, "transform:position_x").unwrap();
    assert_eq!(spec.keyframes[&Time(2 * SEC)].value, Value::Float(1160.0));
    // A linear move evaluates the same separated.
    let after = mid(&fx);
    assert!((before - after).length() < 1e-6, "{before} {after}");
    // Move Y's last key in time: recombining keys every component key time.
    fx.run(
        "key.move",
        json!({"keys": [key(&solid, "transform:position_y", 2 * SEC)], "delta": SEC}),
    );
    fx.run(
        "transform.separate_dimensions",
        json!({"layers": [solid], "separated": false}),
    );
    assert_eq!(
        fx.value(&solid, "transform:separate_dimensions"),
        Some(Value::Bool(false))
    );
    assert_eq!(fx.keys(&solid, pos), vec![0, 2 * SEC, 3 * SEC]);
    let spec = query::attr_spec(&fx.stage, &solid, pos).unwrap();
    assert_eq!(
        spec.keyframes[&Time(3 * SEC)].value,
        Value::Vec3([1160.0, 340.0, 0.0])
    );
    // Undo goes back to separated.
    fx.stage.undo(&fx.author).unwrap();
    assert_eq!(
        fx.value(&solid, "transform:separate_dimensions"),
        Some(Value::Bool(true))
    );
}

#[test]
fn comp_settings_resize_keeps_layers_in_place_and_undo_restores() {
    let mut fx = Fx::new();
    let comp = fx.comp();
    let solid = fx.layer(&comp, "solid", json!({}));
    let nul = fx.layer(&comp, "null", json!({}));
    let child = fx.layer(&comp, "shape", json!({"shape": "rect"}));
    let camera = fx.layer(&comp, "camera", json!({}));
    fx.run(
        "layer.set_parent",
        json!({"layers": [child], "parent": nul}),
    );
    // A keyframed position moves with the frame, keyframes included.
    fx.run(
        "attr.set_animated",
        json!({"path": solid, "attr": "transform:position", "animated": true, "time": 0}),
    );
    fx.run(
        "attr.set_at",
        json!({"path": solid, "attr": "transform:position", "time": SEC, "value": {"type": "vec3", "value": [100.0, 200.0, 0.0]}}),
    );
    let child_before = fx.value(&child, "transform:position");
    let child_world = fx.world_pos(&comp, &child);
    fx.run(
        "comp.set_settings",
        json!({"comp": comp, "name": "Main", "width": 1280, "height": 720,
               "fps": 29.97, "duration": 5 * SEC, "bg_color": [1.0, 1.0, 1.0, 1.0],
               "start_timecode": SEC, "shutter_angle": 90.0, "renderer": "advanced_3d"}),
    );
    let info = query::comp_info(&fx.stage, &comp).unwrap();
    assert_eq!((info.width, info.height), (1280, 720));
    assert_eq!(info.name, "Main");
    assert_eq!(info.frame_rate, FrameRate::FPS_29_97);
    assert_eq!(info.duration, Time(5 * SEC));
    assert_eq!(info.display_start, Time(SEC));
    assert_eq!(info.bg_color, [1.0, 1.0, 1.0, 1.0]);
    assert_eq!(info.work_area.end, Time(5 * SEC));
    // Center anchor: top-level layers move by half the size change.
    let spec = query::attr_spec(&fx.stage, &solid, "transform:position").unwrap();
    let at = |t: i64| spec.keyframes.get(&Time(t)).unwrap().value.clone();
    assert_eq!(at(0), Value::Vec3([640.0, 360.0, 0.0]));
    assert_eq!(at(SEC), Value::Vec3([-220.0, 20.0, 0.0]));
    assert_eq!(
        fx.value(&nul, "transform:position"),
        Some(Value::Vec3([640.0, 360.0, 0.0]))
    );
    // The camera's point of interest moves too; children stay relative to
    // their parent (and so keep their place on screen).
    assert_eq!(
        fx.value(&camera, "transform:point_of_interest"),
        Some(Value::Vec3([640.0, 360.0, 0.0]))
    );
    assert_eq!(fx.value(&child, "transform:position"), child_before);
    let moved = fx.world_pos(&comp, &child);
    assert!((moved - child_world - DVec3::new(-320.0, -180.0, 0.0)).length() < 1e-6);
    assert_eq!(
        fx.value(&comp, "renderer"),
        Some(Value::Enum("advanced_3d".into()))
    );
    // One undo step restores everything.
    fx.stage.undo(&fx.author).unwrap();
    let info = query::comp_info(&fx.stage, &comp).unwrap();
    assert_eq!(
        (info.width, info.height, info.name.as_str()),
        (1920, 1080, "Comp 1")
    );
    assert_eq!(
        fx.value(&nul, "transform:position"),
        Some(Value::Vec3([960.0, 540.0, 0.0]))
    );
}

/// A comp's default camera keeps its zoom when the comp is resized (AE 26.2.1: 1080 across made
/// 2160 is still seen with 1500), and one with a place of its own its place around the middle.
#[test]
fn a_resized_comp_keeps_its_default_camera() {
    let mut fx = Fx::new();
    let comp = fx.comp();
    let kept = |fx: &Fx, attr: &str| fx.value(&comp, &format!("default_camera:{attr}"));
    let resize = |fx: &mut Fx, what: Json| {
        let mut p = what;
        p["comp"] = json!(comp);
        fx.run("comp.set_settings", p);
    };
    resize(&mut fx, json!({"fps": 25}));
    assert_eq!(kept(&fx, "zoom"), None);
    let of_1920 = Some(Value::Float(1920.0 * 50.0 / 36.0));
    resize(&mut fx, json!({"width": 3840, "height": 2160}));
    assert_eq!(kept(&fx, "zoom"), of_1920);
    assert_eq!(kept(&fx, "position"), None);
    resize(&mut fx, json!({"width": 1000, "pixel_aspect": 2.0}));
    assert_eq!(kept(&fx, "zoom"), of_1920);
    let at = |v: [f64; 3]| Some(Value::Vec3(v));
    fx.run(
        "attr.set",
        json!({"path": comp, "attr": "default_camera:position", "value": {"type": "vec3", "value": [500, 1080, -900]}}),
    );
    resize(
        &mut fx,
        json!({"width": 1200, "height": 2000, "anchor": "top_left"}),
    );
    assert_eq!(kept(&fx, "position"), at([600.0, 1000.0, -900.0]));
}

#[test]
fn comp_settings_anchor_and_validation() {
    let mut fx = Fx::new();
    let comp = fx.comp();
    let solid = fx.layer(&comp, "solid", json!({}));
    // Top-left anchor: layers keep their coordinates.
    fx.run(
        "comp.set_settings",
        json!({"comp": comp, "width": 1000, "height": 500, "anchor": "top_left"}),
    );
    assert_eq!(
        fx.value(&solid, "transform:position"),
        Some(Value::Vec3([960.0, 540.0, 0.0]))
    );
    // Bottom-right anchor: they move by the whole change.
    fx.run(
        "comp.set_settings",
        json!({"comp": comp, "width": 1100, "height": 600, "anchor": "bottom_right"}),
    );
    assert_eq!(
        fx.value(&solid, "transform:position"),
        Some(Value::Vec3([1060.0, 640.0, 0.0]))
    );
    assert!(
        fx.try_run("comp.set_settings", json!({"comp": comp, "width": 0}))
            .is_err()
    );
    assert!(
        fx.try_run("comp.set_settings", json!({"comp": comp, "name": "  "}))
            .is_err()
    );
    assert!(
        fx.try_run("comp.set_settings", json!({"comp": comp, "duration": 0}))
            .is_err()
    );
    // Shortening the comp clamps the work area.
    fx.run(
        "comp.set_work_area",
        json!({"comp": comp, "start": 2 * SEC, "end": 8 * SEC}),
    );
    fx.run(
        "comp.set_settings",
        json!({"comp": comp, "duration": 4 * SEC}),
    );
    let info = query::comp_info(&fx.stage, &comp).unwrap();
    assert_eq!(info.work_area.start, Time(2 * SEC));
    assert_eq!(info.work_area.end, Time(4 * SEC));
    // comp.create takes the same settings.
    let out = fx.run(
        "comp.create",
        json!({"width": 640, "height": 480, "fps": 25, "resolution": [2, 2],
               "start_timecode": SEC, "preserve_resolution": true, "drop_frame": false}),
    );
    let c2 = p(out["path"].as_str().unwrap());
    assert_eq!(fx.value(&c2, "resolution"), Some(Value::Vec2([2.0, 2.0])));
    assert_eq!(
        fx.value(&c2, "preserve_resolution"),
        Some(Value::Bool(true))
    );
    assert_eq!(
        fx.value(&c2, "display_start_time"),
        Some(Value::Time(Time(SEC)))
    );
}

#[test]
fn solid_settings_edit_the_solid_and_keep_the_layer_centered() {
    let mut fx = Fx::new();
    let comp = fx.comp();
    let layer = fx.layer(
        &comp,
        "solid",
        json!({"name": "Dark Gray Solid 1", "color": [0.2, 0.2, 0.2, 1.0], "pixel_aspect": 2.0}),
    );
    let item = bae_motion::solid::layer_solid(&fx.stage, &layer).unwrap();
    let info = bae_motion::solid::solid_info(&fx.stage, &item).unwrap();
    assert_eq!(
        (info.width, info.height, info.pixel_aspect),
        (1920, 1080, 2.0)
    );
    let out = fx.run(
        "solid.set_settings",
        json!({"target": layer, "name": "Red Solid 1", "width": 500, "height": 300,
               "pixel_aspect": 1.0, "color": [1.0, 0.0, 0.0, 1.0]}),
    );
    // The only user: the item changes in place.
    assert_eq!(out["solid"], json!(item));
    let info = bae_motion::solid::solid_info(&fx.stage, &item).unwrap();
    assert_eq!(info.name, "Red Solid 1");
    assert_eq!(
        (info.width, info.height, info.pixel_aspect),
        (500, 300, 1.0)
    );
    assert_eq!(info.color, [1.0, 0.0, 0.0, 1.0]);
    // The layer showed the solid's name and follows it; its anchor scales
    // with the size (AE), so the solid stays centered in the comp.
    assert_eq!(query::display_name_of(&fx.stage, &layer), "Red Solid 1");
    assert_eq!(
        fx.value(&layer, "transform:anchor_point"),
        Some(Value::Vec3([250.0, 150.0, 0.0]))
    );
    // An off-center anchor scales too (R1: [50,50] on 400x300 → [75,83.33] on 600x500).
    fx.run(
        "attr.set_at",
        json!({"path": layer, "attr": "transform:anchor_point", "time": 0, "value": {"type": "vec3", "value": [50.0, 50.0, 0.0]}}),
    );
    fx.run(
        "solid.set_settings",
        json!({"target": layer, "width": 750, "height": 500}),
    );
    match fx.value(&layer, "transform:anchor_point") {
        Some(Value::Vec3([x, y, _])) => {
            assert!(
                (x - 75.0).abs() < 1e-9 && (y - 50.0 * 500.0 / 300.0).abs() < 1e-9,
                "{x} {y}"
            )
        }
        other => panic!("{other:?}"),
    }
    fx.stage.undo(&fx.author).unwrap();
    fx.stage.undo(&fx.author).unwrap();
    // One undo step.
    fx.stage.undo(&fx.author).unwrap();
    let info = bae_motion::solid::solid_info(&fx.stage, &item).unwrap();
    assert_eq!(
        (info.name.as_str(), info.width),
        ("Dark Gray Solid 1", 1920)
    );
    assert_eq!(
        query::display_name_of(&fx.stage, &layer),
        "Dark Gray Solid 1"
    );
    assert_eq!(
        fx.value(&layer, "transform:anchor_point"),
        Some(Value::Vec3([960.0, 540.0, 0.0]))
    );
}

#[test]
fn solid_settings_fork_or_affect_all_layers_that_use_the_solid() {
    let mut fx = Fx::new();
    let comp = fx.comp();
    let a = fx.layer(&comp, "solid", json!({"name": "Gray Solid 1"}));
    let item = bae_motion::solid::layer_solid(&fx.stage, &a).unwrap();
    let b = fx.layer(&comp, "solid", json!({"source": item}));
    // A renamed layer keeps its own name.
    fx.run(
        "attr.set",
        json!({"path": b, "attr": "name", "value": {"type": "string", "value": "BG"}}),
    );
    assert_eq!(bae_motion::solid::solid_users(&fx.stage, &item).len(), 2);
    // Unchecked "Affect all layers that use this solid": A gets its own copy.
    let out = fx.run(
        "solid.set_settings",
        json!({"target": a, "name": "Blue Solid 1", "color": [0.0, 0.0, 1.0, 1.0]}),
    );
    let copy = p(out["solid"].as_str().unwrap());
    assert_ne!(copy, item);
    assert_eq!(
        bae_motion::solid::layer_solid(&fx.stage, &a),
        Some(copy.clone())
    );
    assert_eq!(
        bae_motion::solid::layer_solid(&fx.stage, &b),
        Some(item.clone())
    );
    let shared = bae_motion::solid::solid_info(&fx.stage, &item).unwrap();
    assert_eq!(shared.name, "Gray Solid 1");
    let forked = bae_motion::solid::solid_info(&fx.stage, &copy).unwrap();
    assert_eq!(
        (forked.name.as_str(), forked.color),
        ("Blue Solid 1", [0.0, 0.0, 1.0, 1.0])
    );
    assert_eq!((forked.width, forked.height), (shared.width, shared.height));
    fx.stage.undo(&fx.author).unwrap();
    assert!(!fx.stage.has_prim(&copy));
    assert_eq!(
        bae_motion::solid::layer_solid(&fx.stage, &a),
        Some(item.clone())
    );
    // Checked: the shared solid changes for both layers.
    fx.run(
        "solid.set_settings",
        json!({"target": a, "name": "Green Solid 1", "affect_all": true}),
    );
    assert_eq!(
        bae_motion::solid::layer_solid(&fx.stage, &a),
        Some(item.clone())
    );
    assert_eq!(query::display_name_of(&fx.stage, &item), "Green Solid 1");
    assert_eq!(query::display_name_of(&fx.stage, &a), "Green Solid 1");
    assert_eq!(query::display_name_of(&fx.stage, &b), "BG");
    // The solid item itself (Project panel) always affects every layer.
    let out = fx.run("solid.set_settings", json!({"target": item, "width": 100}));
    assert_eq!(out["layers"].as_array().unwrap().len(), 2);
    assert_eq!(out["solid"], json!(item));
}

#[test]
fn solid_settings_validation() {
    let mut fx = Fx::new();
    let comp = fx.comp();
    let solid = fx.layer(&comp, "solid", json!({}));
    let shape = fx.layer(&comp, "shape", json!({"shape": "rect"}));
    let adjustment = fx.layer(&comp, "adjustment", json!({}));
    assert!(
        fx.try_run("solid.set_settings", json!({"target": shape}))
            .is_err()
    );
    assert!(
        fx.try_run("solid.set_settings", json!({"target": comp}))
            .is_err()
    );
    for bad in [
        json!({"name": "  "}),
        json!({"width": 0}),
        json!({"height": 30001}),
        json!({"pixel_aspect": 0.0}),
    ] {
        let mut params = bad.clone();
        params["target"] = json!(solid);
        assert!(fx.try_run("solid.set_settings", params).is_err(), "{bad}");
    }
    // Adjustment layers use a solid too (AE: Solid Settings works on them).
    assert!(
        fx.try_run(
            "solid.set_settings",
            json!({"target": adjustment, "width": 640})
        )
        .is_ok()
    );
    assert!(
        fx.try_run(
            "layer.create",
            json!({"comp": comp, "kind": "solid", "pixel_aspect": -1.0})
        )
        .is_err()
    );
}

#[test]
fn new_cameras_and_lights_take_their_settings() {
    let mut fx = Fx::new();
    let comp = fx.comp();
    let cam = fx.layer(
        &comp,
        "camera",
        json!({"name": "Camera 1", "camera": {"camera_type": "one_node", "zoom": 1280.0,
               "depth_of_field": true, "focus_distance": 1000.0, "aperture": 50.0}}),
    );
    assert_eq!(
        fx.value(&cam, "camera:type"),
        Some(Value::Enum("one_node".into()))
    );
    assert_eq!(fx.value(&cam, "camera:zoom"), Some(Value::Float(1280.0)));
    assert_eq!(
        fx.value(&cam, "camera:depth_of_field"),
        Some(Value::Bool(true))
    );
    assert_eq!(
        fx.value(&cam, "camera:focus_distance"),
        Some(Value::Float(1000.0))
    );
    // The camera stands `zoom` in front of the comp.
    assert_eq!(
        fx.value(&cam, "transform:position"),
        Some(Value::Vec3([960.0, 540.0, -1280.0]))
    );
    // Without settings: AE's 50mm camera, focus distance = zoom.
    let default_cam = fx.layer(&comp, "camera", json!({}));
    let zoom = 1920.0 * 50.0 / 36.0;
    assert_eq!(
        fx.value(&default_cam, "camera:zoom"),
        Some(Value::Float(zoom))
    );
    assert_eq!(
        fx.value(&default_cam, "camera:focus_distance"),
        Some(Value::Float(zoom))
    );
    let light = fx.layer(
        &comp,
        "light",
        json!({"name": "Point Light 1", "light": {"light_type": "point", "intensity": 150.0,
               "color": [1.0, 0.5, 0.0, 1.0], "casts_shadows": true}}),
    );
    assert_eq!(
        fx.value(&light, "light:type"),
        Some(Value::Enum("point".into()))
    );
    assert_eq!(
        fx.value(&light, "light:intensity"),
        Some(Value::Float(150.0))
    );
    assert_eq!(
        fx.value(&light, "light:casts_shadows"),
        Some(Value::Bool(true))
    );
    assert!(
        fx.try_run(
            "layer.create",
            json!({"comp": comp, "kind": "light", "light": {"light_type": "laser"}})
        )
        .is_err()
    );
}

#[test]
fn camera_and_light_settings_edit_at_the_current_time_in_one_step() {
    let mut fx = Fx::new();
    let comp = fx.comp();
    let cam = fx.layer(&comp, "camera", json!({}));
    let light = fx.layer(&comp, "light", json!({}));
    // Zoom is keyframed: the edit adds a keyframe at the time; static values change.
    fx.run(
        "attr.set_animated",
        json!({"path": cam, "attr": "camera:zoom", "animated": true, "time": 0}),
    );
    fx.run(
        "camera.set_settings",
        json!({"layer": cam, "name": "Main Cam", "camera_type": "one_node", "zoom": 800.0,
               "blur_level": 50.0, "time": SEC}),
    );
    assert_eq!(fx.keys(&cam, "camera:zoom"), vec![0, SEC]);
    assert_eq!(
        fx.value(&cam, "camera:blur_level"),
        Some(Value::Float(50.0))
    );
    assert_eq!(query::display_name_of(&fx.stage, &cam), "Main Cam");
    // One-node: no longer aims at the point of interest.
    assert_eq!(
        fx.value(&cam, "auto_orient"),
        Some(Value::Enum("off".into()))
    );
    fx.stage.undo(&fx.author).unwrap();
    assert_eq!(fx.keys(&cam, "camera:zoom"), vec![0]);
    assert_eq!(query::display_name_of(&fx.stage, &cam), "Camera 1");
    fx.run(
        "light.set_settings",
        json!({"layer": light, "light_type": "parallel", "cone_angle": 45.0, "falloff": "smooth"}),
    );
    assert_eq!(
        fx.value(&light, "light:type"),
        Some(Value::Enum("parallel".into()))
    );
    assert_eq!(
        fx.value(&light, "light:falloff"),
        Some(Value::Enum("smooth".into()))
    );
    // Wrong kinds and out-of-range values are refused.
    assert!(
        fx.try_run("camera.set_settings", json!({"layer": light}))
            .is_err()
    );
    assert!(
        fx.try_run("light.set_settings", json!({"layer": cam}))
            .is_err()
    );
    assert!(
        fx.try_run(
            "light.set_settings",
            json!({"layer": light, "cone_angle": 270.0})
        )
        .is_err()
    );
    assert!(
        fx.try_run("camera.set_settings", json!({"layer": cam, "zoom": 0.0}))
            .is_err()
    );
    assert!(
        fx.try_run("camera.set_settings", json!({"layer": cam, "name": " "}))
            .is_err()
    );
}

#[test]
fn precompose_moves_layers_into_a_new_comp_in_one_step() {
    let mut fx = Fx::new();
    let comp = fx.comp();
    let nul = fx.layer(&comp, "null", json!({}));
    let solid = fx.layer(&comp, "solid", json!({"name": "BG"}));
    let shape = fx.layer(&comp, "shape", json!({"shape": "rect"}));
    let text = fx.layer(&comp, "text", json!({"text": "Hi"}));
    // Stack: text, shape, solid, null. The shape follows the solid (moved
    // along) and the solid follows the null (stays outside).
    fx.run(
        "layer.set_parent",
        json!({"layers": [shape], "parent": solid, "keep_transform": false}),
    );
    fx.run(
        "layer.set_parent",
        json!({"layers": [solid], "parent": nul, "keep_transform": false}),
    );
    let names = |fx: &Fx, c: &PrimPath| -> Vec<String> {
        query::comp_layers(&fx.stage, c)
            .iter()
            .map(|l| query::display_name_of(&fx.stage, l))
            .collect()
    };
    assert_eq!(
        bae_motion::precompose::default_precomp_name(&fx.stage, &[shape.clone(), solid.clone()]),
        "Pre-comp 1"
    );
    let solid_world = fx.world_pos(&comp, &solid);
    let out = fx.run(
        "layer.precompose",
        json!({"layers": [solid, shape], "mode": "move"}),
    );
    let inner = p(out["comp"].as_str().unwrap());
    let pre = p(out["layer"].as_str().unwrap());
    let info = query::comp_info(&fx.stage, &inner).unwrap();
    assert_eq!(info.name, "Pre-comp 1");
    assert_eq!(
        (info.width, info.height, info.duration),
        (1920, 1080, Time::from_seconds(10.0))
    );
    // The new comp holds the two layers in their order; the pre-comp layer
    // takes the topmost one's place.
    assert_eq!(names(&fx, &inner), ["Shape Layer 1", "BG"]);
    assert_eq!(names(&fx, &comp), ["Hi", "Pre-comp 1", "Null 1"]);
    assert_eq!(query::comp_layers(&fx.stage, &comp)[1], pre);
    assert_eq!(
        fx.value(&pre, "source"),
        Some(Value::PrimRef(inner.clone()))
    );
    // The parent inside the new comp follows; the one across comps is gone.
    let moved = query::comp_layers(&fx.stage, &inner);
    assert_eq!(
        fx.value(&moved[0], "parent"),
        Some(Value::PrimRef(moved[1].clone()))
    );
    assert_eq!(fx.value(&moved[1], "parent"), None);
    // … and the layer keeps its place on screen (AE bakes the parent in).
    assert!((fx.world_pos(&inner, &moved[1]) - solid_world).length() < 1e-6);
    let _ = text;
    // One undo step.
    fx.stage.undo(&fx.author).unwrap();
    assert!(!fx.stage.has_prim(&inner));
    assert_eq!(names(&fx, &comp), ["Hi", "Shape Layer 1", "BG", "Null 1"]);
    assert_eq!(
        fx.value(&solid, "parent"),
        Some(Value::PrimRef(nul.clone()))
    );
}

#[test]
fn precompose_adjusts_the_duration_to_the_layers() {
    let mut fx = Fx::new();
    let comp = fx.comp();
    let a = fx.layer(&comp, "solid", json!({"start": 2 * SEC}));
    let b = fx.layer(&comp, "null", json!({"start": 3 * SEC}));
    fx.run("layer.trim", json!({"layers": [a], "out_point": 5 * SEC}));
    let span_a = query::layer_timing(&fx.stage, &a);
    assert_eq!(
        (span_a.in_point, span_a.out_point),
        (Time(2 * SEC), Time(5 * SEC))
    );
    let out = fx.run(
        "layer.precompose",
        json!({"layers": [a, b], "adjust_duration": true, "name": "Part"}),
    );
    let inner = p(out["comp"].as_str().unwrap());
    let pre = p(out["layer"].as_str().unwrap());
    // From the earliest in point (2 s) to the latest out point (10 s).
    let info = query::comp_info(&fx.stage, &inner).unwrap();
    assert_eq!(info.duration, Time(8 * SEC));
    let moved = query::comp_layers(&fx.stage, &inner);
    let t = query::layer_timing(&fx.stage, &moved[1]);
    assert_eq!((t.in_point, t.out_point), (Time::ZERO, Time(3 * SEC)));
    let t = query::layer_timing(&fx.stage, &pre);
    assert_eq!(
        (t.start_time, t.in_point, t.out_point),
        (Time(2 * SEC), Time(2 * SEC), Time(10 * SEC))
    );
}

#[test]
fn replace_a_shared_solid_with_one_precomp_preserves_both_layer_instances() {
    let mut fx = Fx::new();
    let (a, b) = (fx.comp(), fx.comp());
    let first = fx.layer(&a, "solid", json!({"name":"Red","size":[40,30]}));
    let source = bae_motion::solid::layer_solid(&fx.stage, &first).unwrap();
    let second = fx.layer(&b, "solid", json!({"name":"Credit","source":source}));
    let out = fx.run("item.replace_with_precomp", json!({"item":source}));
    let wrapper = p(out["comp"].as_str().unwrap());
    for l in [&first, &second] {
        assert_eq!(query::precomp_source(&fx.stage, l).as_ref(), Some(&wrapper));
    }
    assert_eq!(query::display_name_of(&fx.stage, &second), "Credit");
    let inside = query::comp_layers(&fx.stage, &wrapper);
    assert_eq!(inside.len(), 1);
    assert_eq!(
        bae_motion::solid::layer_solid(&fx.stage, &inside[0]),
        Some(source)
    );
}

/// AE 26.2.1: a pre-comp has the switches, the shutter and the other settings of the comp it was
/// made in, so that layers with motion blur look the same in it; its start timecode is 0.
#[test]
fn precompose_keeps_the_comps_settings() {
    let mut fx = Fx::new();
    let comp = fx.comp();
    let bool = |on: bool| json!({"type": "bool", "value": on});
    let float = |v: f64| json!({"type": "float", "value": v});
    let int = |v: i64| json!({"type": "int", "value": v});
    let time = |s: i64| json!({"type": "time", "value": s * SEC});
    let settings = [
        ("motion_blur", bool(true)),
        ("frame_blending", bool(true)),
        ("shutter_angle", float(300.0)),
        ("shutter_phase", float(-100.0)),
        ("motion_blur_samples", int(20)),
        ("motion_blur_adaptive_limit", int(200)),
        ("hide_shy_layers", bool(true)),
        ("preserve_frame_rate", bool(true)),
        ("preserve_resolution", bool(true)),
        ("resolution", json!({"type": "vec2", "value": [2.0, 2.0]})),
        (
            "bg_color",
            json!({"type": "color", "value": [1.0, 0.0, 0.0, 1.0]}),
        ),
        ("label", int(3)),
        ("renderer", json!({"type": "enum", "value": "advanced_3d"})),
        ("work_area_start", time(1)),
        ("work_area_duration", time(2)),
        ("display_start_time", time(2)),
    ];
    for (attr, value) in &settings {
        fx.run(
            "attr.set",
            json!({"path": comp, "attr": attr, "value": value}),
        );
    }
    for (params, others) in [
        (json!({"mode": "move"}), &["display_start_time"][..]),
        (
            json!({"mode": "move", "adjust_duration": true}),
            &[
                "display_start_time",
                "work_area_start",
                "work_area_duration",
            ],
        ),
        (
            json!({"mode": "leave"}),
            &[
                "display_start_time",
                "work_area_start",
                "work_area_duration",
                "renderer",
            ],
        ),
    ] {
        let layer = fx.layer(&comp, "solid", json!({}));
        let mut params = params;
        params["layers"] = json!([layer]);
        let out = fx.run("layer.precompose", params.clone());
        let made = p(out["comp"].as_str().unwrap());
        for (attr, _) in &settings {
            let of = |c: &PrimPath| fx.stage.prim(c).unwrap().value(attr);
            let same = of(&made) == of(&comp);
            assert_eq!(same, !others.contains(attr), "{attr}, {params}");
        }
        let start = query::comp_info(&fx.stage, &made).unwrap().display_start;
        assert_eq!(start, Time::ZERO);
    }
}

#[test]
fn precompose_leaving_the_attributes_on_the_layer() {
    let mut fx = Fx::new();
    let comp = fx.comp();
    let solid = fx.layer(
        &comp,
        "solid",
        json!({"name": "Red Solid 1", "size": [400, 300]}),
    );
    let item = bae_motion::solid::layer_solid(&fx.stage, &solid).unwrap();
    fx.run(
        "attr.set_at",
        json!({"path": solid, "attr": "transform:position", "time": 0, "value": {"type": "vec3", "value": [100.0, 200.0, 0.0]}}),
    );
    assert_eq!(
        bae_motion::precompose::default_precomp_name(&fx.stage, std::slice::from_ref(&solid)),
        "Red Solid 1 Comp 1"
    );
    let out = fx.run(
        "layer.precompose",
        json!({"layers": [solid], "mode": "leave"}),
    );
    let inner = p(out["comp"].as_str().unwrap());
    assert_eq!(p(out["layer"].as_str().unwrap()), solid);
    // The new comp has the solid's size and holds the solid.
    let info = query::comp_info(&fx.stage, &inner).unwrap();
    assert_eq!((info.width, info.height), (400, 300));
    let inside = query::comp_layers(&fx.stage, &inner);
    assert_eq!(inside.len(), 1);
    // The inner layer starts at 0 (the layer's timing stays outside).
    assert_eq!(
        query::layer_timing(&fx.stage, &inside[0]).start_time,
        Time::ZERO
    );
    assert_eq!(fx.value(&inside[0], "source"), Some(Value::PrimRef(item)));
    // The layer keeps its place and attributes and now shows the new comp.
    assert_eq!(fx.value(&solid, "source"), Some(Value::PrimRef(inner)));
    assert_eq!(
        fx.value(&solid, "kind"),
        Some(Value::Enum("pre_comp".into()))
    );
    assert_eq!(
        fx.value(&solid, "transform:position"),
        Some(Value::Vec3([100.0, 200.0, 0.0]))
    );
    assert_eq!(
        query::display_name_of(&fx.stage, &solid),
        "Red Solid 1 Comp 1"
    );
    // Text and several layers cannot leave their attributes.
    let text = fx.layer(&comp, "text", json!({"text": "T"}));
    assert!(
        fx.try_run(
            "layer.precompose",
            json!({"layers": [text], "mode": "leave"})
        )
        .is_err()
    );
    assert!(
        fx.try_run(
            "layer.precompose",
            json!({"layers": [text, solid], "mode": "leave"})
        )
        .is_err()
    );
    assert!(
        fx.try_run("layer.precompose", json!({"layers": []}))
            .is_err()
    );
}

#[test]
fn import_creates_footage_items_in_one_step() {
    let dir = std::env::temp_dir().join(format!("bae-import-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("plates")).unwrap();
    let still = dir.join("logo.png");
    let frame = dir.join("plates").join("shot_0001.png");
    std::fs::write(&still, b"not really a png").unwrap();
    std::fs::write(&frame, b"frame").unwrap();
    let mut fx = Fx::new();
    let out = fx.run(
        "item.import",
        json!({"files": [
            {"path": still, "attrs": {
                "width": {"type": "int", "value": 640}, "height": {"type": "int", "value": 360}}},
            {"path": frame, "name": "shot_[0001-0024].png", "folder": "plates", "attrs": {
                "kind": {"type": "enum", "value": "sequence"},
                "sequence:first_frame": {"type": "int", "value": 1}}},
        ]}),
    );
    let items: Vec<PrimPath> = out["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| p(v.as_str().unwrap()))
        .collect();
    assert_eq!(items[0].parent().unwrap(), p(query::ASSETS_FOLDER));
    assert_eq!(query::display_name_of(&fx.stage, &items[0]), "logo.png");
    assert_eq!(
        fx.value(&items[0], "kind"),
        Some(Value::Enum("footage".into()))
    );
    assert_eq!(fx.value(&items[0], "width"), Some(Value::Int(640)));
    let original = fx.value(&items[0], "file:original").unwrap();
    assert!(
        original.as_str().unwrap().ends_with("logo.png"),
        "{original:?}"
    );
    assert_eq!(fx.value(&items[0], "file:size"), Some(Value::Int(16)));
    // A dropped folder keeps its structure.
    let folder = items[1].parent().unwrap();
    assert_eq!(query::display_name_of(&fx.stage, &folder), "plates");
    assert_eq!(folder.parent().unwrap(), p(query::ASSETS_FOLDER));
    assert_eq!(
        fx.value(&items[1], "kind"),
        Some(Value::Enum("sequence".into()))
    );
    assert_eq!(
        query::display_name_of(&fx.stage, &items[1]),
        "shot_[0001-0024].png"
    );
    // One undo step removes both (and the new folder).
    fx.stage.undo(&fx.author).unwrap();
    assert!(!fx.stage.has_prim(&items[0]) && !fx.stage.has_prim(&folder));
    // Missing files, unknown attributes and empty lists are refused.
    assert!(
        fx.try_run(
            "item.import",
            json!({"files": [{"path": dir.join("nope.png")}]})
        )
        .is_err()
    );
    assert!(
        fx.try_run(
            "item.import",
            json!({"files": [{"path": still, "attrs": {"name": {"type": "string", "value": "x"}}}]})
        )
        .is_err()
    );
    assert!(fx.try_run("item.import", json!({"files": []})).is_err());
    let _ = std::fs::remove_dir_all(&dir);
}

/// A file's markers (its XMP metadata) stay on the item; layers made of it
/// copy them at file time (AE's Create Layer Markers from Footage XMP
/// Metadata, on by default) unless told not to; Update Markers From Source
/// copies them again.
#[test]
fn footage_markers_reach_new_layers() {
    let dir = std::env::temp_dir().join(format!("bae-footage-markers-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("take.mov");
    std::fs::write(&file, b"movie").unwrap();
    let mut fx = Fx::new();
    let comp = fx.comp();
    let out = fx.run(
        "item.import",
        json!({"comp": comp, "files": [{"path": file, "attrs": {
            "width": {"type": "int", "value": 320}, "height": {"type": "int", "value": 180}},
            "markers": [{"time": SEC / 2, "duration": SEC * 3 / 10, "comment": "first",
                "chapter": "cue1", "cue_point_name": "cue1", "url": "https://example.com"}]}]}),
    );
    let item = p(out["items"][0].as_str().unwrap());
    let layer = p(out["layers"][0].as_str().unwrap());
    assert_eq!(bae_motion::markers::markers_of(&fx.stage, &item).len(), 1);
    let marks = bae_motion::markers::markers_of(&fx.stage, &layer);
    assert_eq!(marks.len(), 1);
    assert_eq!(marks[0].1, Time::from_flicks(SEC / 2));
    assert_eq!(
        fx.value(&marks[0].0, "comment"),
        Some(Value::String("first".into()))
    );
    assert_eq!(
        fx.value(&marks[0].0, "url"),
        Some(Value::String("https://example.com".into()))
    );
    // The preference off: no markers; Update Markers From Source adds them.
    let bare = fx.layer(
        &comp,
        "footage",
        json!({"source": item, "footage_markers": false}),
    );
    assert!(bae_motion::markers::markers_of(&fx.stage, &bare).is_empty());
    fx.run("marker.update_from_source", json!({"layers": [bare]}));
    assert_eq!(bae_motion::markers::markers_of(&fx.stage, &bare).len(), 1);
    let _ = std::fs::remove_dir_all(&dir);
}

/// Content-Aware Fill > Create Reference Frame: a one-frame still above the
/// filled layer, parented to it at the fill's origin and marked as a
/// reference; one undo step ("Create Reference Frame").
#[test]
fn reference_frame_is_a_marked_one_frame_layer_above_its_source() {
    let dir = std::env::temp_dir().join(format!("bae-reference-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let still = dir.join("frame_00000000.png");
    std::fs::write(&still, b"still").unwrap();
    let mut fx = Fx::new();
    let comp = fx.comp();
    let plate = fx.layer(&comp, "solid", json!({}));
    let frame = Time::from_seconds(1.0 / 30.0);
    let out = fx.run(
        "vision.reference_frame",
        json!({"layer": plate, "origin": [4.0, -2.0],
               "start": Time::from_seconds(1.0), "duration": frame,
               "file": {"path": still, "name": "Reference Frame", "folder": "Fills"}}),
    );
    let reference = p(out["path"].as_str().unwrap());
    assert_eq!(
        query::comp_layers(&fx.stage, &comp),
        [reference.clone(), plate.clone()]
    );
    assert_eq!(
        query::display_name_of(&fx.stage, &reference),
        "Reference Frame"
    );
    assert_eq!(
        fx.value(&reference, bae_vision::REFERENCE_FRAME),
        Some(Value::Bool(true))
    );
    assert_eq!(
        fx.value(&reference, "parent"),
        Some(Value::PrimRef(plate.clone()))
    );
    assert_eq!(
        fx.value(&reference, "transform:position"),
        Some(Value::Vec3([4.0, -2.0, 0.0]))
    );
    let timing = query::layer_timing(&fx.stage, &reference);
    assert_eq!(
        [timing.in_point, timing.out_point],
        [Time::from_seconds(1.0), Time::from_seconds(1.0) + frame]
    );
    assert_eq!(
        fx.stage.undo_label(&fx.author),
        Some("Create Reference Frame")
    );
    fx.stage.undo(&fx.author).unwrap();
    assert_eq!(
        query::comp_layers(&fx.stage, &comp),
        std::slice::from_ref(&plate)
    );
    // A generated fill is not a reference.
    let out = fx.run(
        "vision.fill_layer",
        json!({"layer": plate, "origin": [0.0, 0.0],
               "start": Time::ZERO, "duration": frame, "file": {"path": still}}),
    );
    let fill = p(out["path"].as_str().unwrap());
    assert_eq!(fx.value(&fill, bae_vision::REFERENCE_FRAME), None);
    // Delete Unused Fill Footage: only fill footage no layer uses.
    let item = match fx.value(&fill, "source") {
        Some(Value::PrimRef(item)) => item,
        other => panic!("{other:?}"),
    };
    assert!(bae_motion::fill::unused_fills(&fx.stage).is_empty());
    assert!(fx.try_run("vision.delete_unused_fills", json!({})).is_err());
    fx.run("item.delete", json!({"paths": [fill]}));
    assert_eq!(
        bae_motion::fill::unused_fills(&fx.stage),
        std::slice::from_ref(&item)
    );
    fx.run("vision.delete_unused_fills", json!({}));
    assert!(!fx.stage.has_prim(&item));
    assert_eq!(
        fx.stage.undo_label(&fx.author),
        Some("Delete Unused Fill Footage")
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// Files dropped on the Composition or Timeline panel (AE): imported and added
/// to the comp as layers, the first on top, in the same undo step.
#[test]
fn import_into_a_comp_adds_layers_in_the_same_step() {
    let dir = std::env::temp_dir().join(format!("bae-import-comp-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let (clip, music) = (dir.join("clip.png"), dir.join("music.wav"));
    std::fs::write(&clip, b"clip").unwrap();
    std::fs::write(&music, b"music").unwrap();
    let mut fx = Fx::new();
    let comp = fx.comp();
    let out = fx.run(
        "item.import",
        json!({"comp": comp, "files": [
            {"path": clip},
            {"path": music, "attrs": {
                "has_video": {"type": "bool", "value": false},
                "has_audio": {"type": "bool", "value": true}}},
        ]}),
    );
    let layers = query::comp_layers(&fx.stage, &comp);
    assert_eq!(out["layers"], json!(layers));
    let kinds: Vec<_> = layers
        .iter()
        .map(|l| query::layer_kind(&fx.stage, l).unwrap())
        .collect();
    assert_eq!(kinds, ["footage", "audio"]);
    assert_eq!(query::display_name_of(&fx.stage, &layers[0]), "clip.png");
    fx.stage.undo(&fx.author).unwrap();
    assert!(query::comp_layers(&fx.stage, &comp).is_empty());
    assert!(!fx.stage.has_prim(&p(out["items"][0].as_str().unwrap())));
    let _ = std::fs::remove_dir_all(&dir);
}

/// `layer.set_attr`: one undo step for several layers; only switches, quality
/// and label.
#[test]
fn set_layer_attr_sets_switches_in_one_step() {
    let mut fx = Fx::new();
    let comp = fx.comp();
    let a = fx.layer(&comp, "solid", json!({}));
    let b = fx.layer(&comp, "null", json!({}));
    let shy = |fx: &Fx, l: &PrimPath| {
        fx.stage
            .prim(l)
            .and_then(|v| query::static_value(&v, "shy"))
            .and_then(|v| v.as_bool())
            .unwrap_or(false)
    };
    fx.run(
        "layer.set_attr",
        json!({"layers": [a, b], "attr": "shy", "value": {"type": "bool", "value": true}}),
    );
    assert!(shy(&fx, &a) && shy(&fx, &b));
    assert_eq!(fx.stage.undo_label(&fx.author), Some("Change Layers"));
    fx.stage.undo(&fx.author).unwrap();
    assert!(!shy(&fx, &a) && !shy(&fx, &b), "one undo step");
    fx.run(
        "layer.set_attr",
        json!({"layers": [a], "attr": "label", "value": {"type": "int", "value": 9}}),
    );
    let label = fx
        .stage
        .prim(&a)
        .and_then(|v| query::static_value(&v, "label"))
        .and_then(|v| v.as_f64());
    assert_eq!(label, Some(9.0));
    assert!(
        fx.try_run(
            "layer.set_attr",
            json!({"layers": [a], "attr": "name", "value": {"type": "string", "value": "x"}}),
        )
        .is_err()
    );
}

/// `layer.split` puts the new layer above the original (AE's default) or,
/// with `above: false` (the preference off), below it.
#[test]
fn split_layer_above_or_below() {
    for above in [true, false] {
        let mut fx = Fx::new();
        let comp = fx.comp();
        let a = fx.layer(&comp, "solid", json!({}));
        let out = fx.run(
            "layer.split",
            json!({"layers": [a], "time": SEC, "above": above}),
        );
        let new = p(out["paths"][0].as_str().unwrap());
        let layers = query::comp_layers(&fx.stage, &comp);
        let (i_new, i_old) = (
            layers.iter().position(|l| *l == new).unwrap(),
            layers.iter().position(|l| *l == a).unwrap(),
        );
        assert_eq!(i_new < i_old, above, "above = {above}: {layers:?}");
        assert_eq!(query::layer_timing(&fx.stage, &new).in_point, Time(SEC));
        assert_eq!(query::layer_timing(&fx.stage, &a).out_point, Time(SEC));
    }
}

/// `layer.paste` (Edit > Paste): copies of the copied layers with their keyframes,
/// above a layer or on top, named like Duplicate, into the same or another comp,
/// in one undo step; the copies work after the originals are deleted (Cut).
#[test]
fn paste_layers_same_and_other_comp() {
    let mut fx = Fx::new();
    let comp = fx.comp();
    let a = fx.layer(&comp, "solid", json!({}));
    let b = fx.layer(&comp, "null", json!({}));
    fx.run(
        "attr.set_at",
        json!({"path": a, "attr": "transform:opacity", "time": 0, "value": {"type": "float", "value": 50.0}}),
    );
    fx.run(
        "attr.set_animated",
        json!({"path": a, "attr": "transform:opacity", "animated": true, "time": 0}),
    );
    let copied = bae_motion::copy_layers(&fx.stage, std::slice::from_ref(&a), Time::ZERO);
    // Same comp, above the null (top): named after its solid, it stays
    // "Solid 1" (AE 26.2).
    let out = fx.run(
        "layer.paste",
        json!({"comp": comp, "layers": copied, "above": b}),
    );
    let pasted = p(out["paths"][0].as_str().unwrap());
    let layers = query::comp_layers(&fx.stage, &comp);
    assert_eq!(layers[0], pasted, "{layers:?}");
    assert_eq!(query::display_name_of(&fx.stage, &pasted), "Solid 1");
    assert_eq!(
        query::attr_spec(&fx.stage, &pasted, "transform:opacity").map(|s| s.keyframes.len()),
        query::attr_spec(&fx.stage, &a, "transform:opacity").map(|s| s.keyframes.len())
    );
    assert_eq!(fx.stage.undo_label(&fx.author), Some("Paste"));
    fx.stage.undo(&fx.author).unwrap();
    assert_eq!(
        query::comp_layers(&fx.stage, &comp).len(),
        2,
        "one undo step"
    );
    // Cut: the original is gone, the clipboard still pastes, into another comp.
    fx.run("layer.delete", json!({"layers": [a]}));
    let other = fx.comp();
    let out = fx.run("layer.paste", json!({"comp": other, "layers": copied}));
    let pasted = p(out["paths"][0].as_str().unwrap());
    assert_eq!(query::comp_layers(&fx.stage, &other), vec![pasted.clone()]);
    assert_eq!(
        query::layer_kind(&fx.stage, &pasted).as_deref(),
        Some("solid")
    );
}

/// Copies made at once are named as if they were made one after another, and
/// links between them are the ones the originals had, also when a copy is where
/// another original was.
#[test]
fn many_copies_have_names_and_links_of_their_own() {
    let mut fx = Fx::new();
    let comp = fx.comp();
    let text = |fx: &mut Fx, name: &str| fx.layer(&comp, "text", json!({"name": name}));
    let same: Vec<PrimPath> = (0..3).map(|_| text(&mut fx, "Same")).collect();
    let names = |fx: &Fx, out: &Json| -> Vec<String> {
        let paths = out["paths"].as_array().unwrap().iter();
        paths
            .map(|l| query::display_name_of(&fx.stage, &p(l.as_str().unwrap())))
            .collect()
    };
    let out = fx.run("layer.duplicate", json!({"layers": same}));
    assert_eq!(names(&fx, &out), ["Same 2", "Same 3", "Same 4"]);
    let copied = bae_motion::copy_layers(&fx.stage, &same, Time::ZERO);
    let out = fx.run("layer.paste", json!({"comp": comp, "layers": copied}));
    assert_eq!(names(&fx, &out), ["Same 5", "Same 6", "Same 7"]);
    assert_eq!(query::comp_layers(&fx.stage, &comp).len(), 9);

    // Two layers cut after they swapped names: each is pasted where the other
    // was. The layers below them keep following the same one.
    let (one, two) = (text(&mut fx, "One"), text(&mut fx, "Two"));
    let under_one = text(&mut fx, "Under one");
    let under_two = text(&mut fx, "Under two");
    for (layer, name) in [(&one, "Two"), (&two, "One")] {
        fx.run(
            "attr.set",
            json!({"path": layer, "attr": "name", "value": {"type": "string", "value": name}}),
        );
    }
    for (layer, parent) in [(&under_one, &one), (&under_two, &two)] {
        fx.run(
            "layer.set_parent",
            json!({"layers": [layer], "parent": parent}),
        );
    }
    let cut = [one, two, under_one, under_two];
    let copied = bae_motion::copy_layers(&fx.stage, &cut, Time::ZERO);
    fx.run("layer.delete", json!({"layers": cut}));
    let out = fx.run("layer.paste", json!({"comp": comp, "layers": copied}));
    let new: Vec<PrimPath> = serde_json::from_value(out["paths"].clone()).unwrap();
    assert_eq!(new[..2], [cut[1].clone(), cut[0].clone()]);
    let parent = |layer: &PrimPath| {
        let view = fx.stage.prim(layer).unwrap();
        view.value("parent").and_then(Value::as_prim_ref).cloned()
    };
    assert_eq!(parent(&new[2]).as_ref(), Some(&new[0]));
    assert_eq!(parent(&new[3]).as_ref(), Some(&new[1]));
}

#[test]
fn markers_add_edit_move_delete() {
    let mut fx = Fx::new();
    let comp = fx.comp();
    let solid = fx.layer(&comp, "solid", json!({}));
    // A comp marker and a layer marker with a comment and a duration.
    let m1 = p(
        fx.run("marker.add", json!({"owner": comp, "time": SEC}))["path"]
            .as_str()
            .unwrap(),
    );
    let m2 = p(fx.run(
        "marker.add",
        json!({"owner": solid, "time": 2 * SEC, "comment": "hit", "duration": SEC}),
    )["path"]
        .as_str()
        .unwrap());
    assert_ne!(m1, m2);
    assert_eq!(
        bae_motion::markers::markers_of(&fx.stage, &comp),
        vec![(m1.clone(), Time(SEC))]
    );
    assert_eq!(fx.value(&m2, "comment"), Some(Value::String("hit".into())));
    assert_eq!(fx.value(&m2, "duration"), Some(Value::Time(Time(SEC))));
    // A second comp marker gets its own name; markers_of sorts by time.
    let m3 = p(
        fx.run("marker.add", json!({"owner": comp, "time": 0}))["path"]
            .as_str()
            .unwrap(),
    );
    let comp_markers: Vec<PrimPath> = bae_motion::markers::markers_of(&fx.stage, &comp)
        .into_iter()
        .map(|(p, _)| p)
        .collect();
    assert_eq!(comp_markers, vec![m3.clone(), m1.clone()]);
    // Edit (the Marker dialog), move (drag), delete; each one undo step.
    fx.run(
        "marker.edit",
        json!({"path": m1, "comment": "intro", "label": 3, "time": 3 * SEC}),
    );
    assert_eq!(
        fx.value(&m1, "comment"),
        Some(Value::String("intro".into()))
    );
    assert_eq!(fx.value(&m1, "label"), Some(Value::Int(3)));
    fx.run("marker.move", json!({"markers": [m1, m3], "delta": SEC}));
    assert_eq!(
        bae_motion::markers::marker_time(&fx.stage, &m1),
        Time(4 * SEC)
    );
    assert_eq!(bae_motion::markers::marker_time(&fx.stage, &m3), Time(SEC));
    fx.stage.undo(&fx.author).unwrap();
    assert_eq!(
        bae_motion::markers::marker_time(&fx.stage, &m1),
        Time(3 * SEC)
    );
    fx.run("marker.delete", json!({"markers": [m2]}));
    assert!(fx.stage.prim(&m2).is_none());
    fx.stage.undo(&fx.author).unwrap();
    assert!(fx.stage.prim(&m2).is_some());
    // Not a marker; not a comp or layer.
    assert!(
        fx.try_run("marker.delete", json!({"markers": [solid]}))
            .is_err()
    );
    assert!(
        fx.try_run("marker.add", json!({"owner": m1, "time": 0}))
            .is_err()
    );
    // A locked layer's markers cannot be added or changed (AE).
    fx.run(
        "attr.set",
        json!({"path": solid, "attr": "locked", "value": {"type": "bool", "value": true}}),
    );
    assert!(
        fx.try_run("marker.add", json!({"owner": solid, "time": 0}))
            .unwrap_err()
            .contains("locked")
    );
    assert!(
        fx.try_run("marker.move", json!({"markers": [m2], "delta": SEC}))
            .is_err()
    );
}

/// Sequences and footage have markers too, with a name and a type.
#[test]
fn markers_of_a_sequence_and_of_footage() {
    let mut fx = Fx::new();
    for (path, kind) in [("/cut", "Sequence"), ("/film", "Asset"), ("/bin", "Folder")] {
        fx.run("prim.create", json!({"path": path, "prim_type": kind}));
    }
    let made = fx.run(
        "marker.add",
        json!({"owner": "/cut", "time": SEC, "name": "Beat", "kind": "chapter", "label": 7}),
    );
    let marker = p(made["path"].as_str().unwrap());
    assert_eq!(
        fx.value(&marker, "name"),
        Some(Value::String("Beat".into()))
    );
    let kind = Some(Value::Enum("chapter".into()));
    assert_eq!(fx.value(&marker, "marker:type"), kind);
    fx.run("marker.add", json!({"owner": "/film", "time": 2 * SEC}));
    fx.run("marker.delete", json!({"markers": [marker]}));
    let left = |of: &str| bae_motion::markers::markers_of(&fx.stage, &p(of)).len();
    assert_eq!((left("/cut"), left("/film")), (0, 1));
    let no = [
        json!({"owner": "/bin", "time": 0}),
        json!({"owner": "/cut", "time": 0, "kind": "no such"}),
    ];
    for no in no {
        assert!(fx.try_run("marker.add", no).is_err());
    }
}

/// Layer > Markers > Update Markers From Source (AE 26.2): the layer's own
/// markers are replaced by copies of the pre-comp's comp markers, at the same
/// source time (layer time), comment, duration, chapter, URL and label kept.
#[test]
fn update_markers_from_source_replaces_layer_markers() {
    let mut fx = Fx::new();
    let main = fx.comp();
    let inner = fx.comp();
    let layer = fx.layer(
        &main,
        "pre_comp",
        json!({"source": inner, "start": 2 * SEC}),
    );
    fx.run(
        "marker.add",
        json!({"owner": inner, "time": SEC, "comment": "Inner A", "duration": SEC / 2,
               "chapter": "ch", "url": "http://x", "label": 3}),
    );
    fx.run(
        "marker.add",
        json!({"owner": inner, "time": 3 * SEC, "comment": "Inner B", "protected_region": true}),
    );
    fx.run(
        "marker.add",
        json!({"owner": layer, "time": SEC / 2, "comment": "Own"}),
    );
    fx.run("marker.update_from_source", json!({"layers": [layer]}));
    let markers = bae_motion::markers::markers_of(&fx.stage, &layer);
    let comments: Vec<_> = markers
        .iter()
        .map(|(m, t)| (fx.value(m, "comment"), *t))
        .collect();
    assert_eq!(
        comments,
        [
            (Some(Value::String("Inner A".into())), Time(SEC)),
            (Some(Value::String("Inner B".into())), Time(3 * SEC)),
        ]
    );
    let a = &markers[0].0;
    assert_eq!(fx.value(a, "duration"), Some(Value::Time(Time(SEC / 2))));
    assert_eq!(fx.value(a, "url"), Some(Value::String("http://x".into())));
    assert_eq!(fx.value(a, "label"), Some(Value::Int(3)));
    assert_eq!(
        fx.value(&markers[1].0, "protected_region"),
        Some(Value::Bool(false))
    );
    // One undo step brings the layer's own marker back.
    fx.stage.undo(&fx.author).unwrap();
    assert_eq!(bae_motion::markers::markers_of(&fx.stage, &layer).len(), 1);
    // Layers without a source are refused.
    let camera = fx.layer(&main, "camera", json!({}));
    assert!(
        fx.try_run("marker.update_from_source", json!({"layers": [camera]}))
            .is_err()
    );
}

/// As AE 26.2.1: a layer goes no further than a source that ends, at either end
/// and at any speed; with Time Remap, or of a picture that does not, it does.
#[test]
fn in_and_out_points_stop_at_the_source() {
    let mut fx = Fx::new();
    let main = fx.comp();
    let inner = fx.comp();
    let layer = fx.layer(&main, "pre_comp", json!({"source": inner}));
    let times = |fx: &Fx, layer: &PrimPath| {
        let t = query::layer_timing(&fx.stage, layer);
        (t.in_point.0 / SEC, t.out_point.0 / SEC)
    };
    let trim = |fx: &mut Fx, layer: &PrimPath, a: Option<i64>, b: Option<i64>| {
        fx.run(
            "layer.trim",
            json!({"layers": [layer], "in_point": a.map(|a| a * SEC), "out_point": b.map(|b| b * SEC)}),
        );
        times(fx, layer)
    };
    assert_eq!(trim(&mut fx, &layer, None, Some(25)), (0, 10));
    assert_eq!(trim(&mut fx, &layer, Some(-4), Some(6)), (0, 6));
    fx.run("layer.shift_time", json!({"layers": [layer], "delta": SEC}));
    assert_eq!(trim(&mut fx, &layer, Some(-4), Some(25)), (1, 11));
    let set = |fx: &mut Fx, layer: &PrimPath, attr: &str, value: Value| {
        fx.run(
            "attr.set",
            json!({"path": layer, "attr": attr, "value": value}),
        );
    };
    set(&mut fx, &layer, "stretch", Value::Float(200.0));
    assert_eq!(trim(&mut fx, &layer, None, Some(99)), (1, 21));
    // What an older project has past it stays in the layer, until that end is
    // set, though the layer ends with its source.
    let kept = |fx: &Fx| query::stored_timing(&fx.stage, &layer).out_point.0 / SEC;
    set(&mut fx, &layer, "out_point", Value::Time(Time(40 * SEC)));
    assert_eq!(trim(&mut fx, &layer, Some(3), None), (3, 21));
    assert_eq!(kept(&fx), 40);
    assert_eq!(trim(&mut fx, &layer, None, Some(35)), (3, 21));
    assert_eq!(kept(&fx), 21);
    fx.run(
        "layer.time_remap",
        json!({"layers": [layer], "enabled": true}),
    );
    assert_eq!(trim(&mut fx, &layer, Some(-2), Some(50)), (-2, 50));

    let solid = fx.layer(&main, "solid", json!({}));
    assert_eq!(trim(&mut fx, &solid, Some(-3), Some(30)), (-3, 30));
    // A still picture, with the length new layers of it get; and a movie.
    for (rate, ends) in [(None, (-1, 30)), (Some(FrameRate::FPS_24), (0, 2))] {
        let file = std::env::temp_dir().join(format!("bae-ends-{}.png", std::process::id()));
        std::fs::write(&file, b"x").unwrap();
        let mut attrs = json!({
            "has_audio": {"type": "bool", "value": false},
            "duration": {"type": "time", "value": 2 * SEC},
        });
        if let Some(rate) = rate {
            attrs["frame_rate"] = json!(Value::FrameRate(rate));
        }
        let made = fx.run(
            "item.import",
            json!({"files": [{"path": file, "attrs": attrs}]}),
        );
        let item = p(made["items"][0].as_str().unwrap());
        let layer = fx.layer(&main, "footage", json!({"source": item}));
        assert_eq!(times(&fx, &layer), (0, 2));
        assert_eq!(trim(&mut fx, &layer, Some(-1), Some(30)), ends);
        let _ = std::fs::remove_file(file);
    }
}

#[test]
fn slip_edit_moves_the_source_inside_fixed_in_and_out_points() {
    let mut fx = Fx::new();
    let main = fx.comp();
    // A 10 s pre-comp in the main comp, trimmed to 2 s .. 5 s.
    let inner = fx.comp();
    let layer = fx.layer(&main, "pre_comp", json!({"source": inner}));
    assert_eq!(
        query::source_duration(&fx.stage, &layer),
        Some(Time(10 * SEC))
    );
    fx.run(
        "layer.trim",
        json!({"layers": [layer], "in_point": 2 * SEC, "out_point": 5 * SEC}),
    );
    // Two keyframes: the one at layer time 3 s is selected and moves with the
    // source, the other keeps its comp time.
    let attr = "transform:rotation";
    fx.run(
        "attr.set_animated",
        json!({"path": layer, "attr": attr, "animated": true, "time": 3 * SEC}),
    );
    fx.run("attr.set_at", json!({"path": layer, "attr": attr, "time": 4 * SEC, "value": {"type": "float", "value": 90.0}}));
    fx.run(
        "layer.slip",
        json!({"layers": [layer], "delta": -SEC, "keys": [key(&layer, attr, 3 * SEC)]}),
    );
    let t = query::layer_timing(&fx.stage, &layer);
    assert_eq!(t.start_time, Time(-SEC));
    assert_eq!((t.in_point, t.out_point), (Time(2 * SEC), Time(5 * SEC)));
    // Kept key: layer time 3 s (comp 2 s); the other: comp 4 s = layer time 5 s.
    assert_eq!(fx.keys(&layer, attr), vec![3 * SEC, 5 * SEC]);
    // Clamped: the source (comp -1 s .. 9 s) cannot start after In (2 s).
    fx.run("layer.slip", json!({"layers": [layer], "delta": 10 * SEC}));
    assert_eq!(
        query::layer_timing(&fx.stage, &layer).start_time,
        Time(2 * SEC)
    );
    fx.stage.undo(&fx.author).unwrap();
    assert_eq!(
        query::layer_timing(&fx.stage, &layer).start_time,
        Time(-SEC)
    );
    fx.stage.undo(&fx.author).unwrap();
    assert_eq!(
        query::layer_timing(&fx.stage, &layer).start_time,
        Time::ZERO
    );
    assert_eq!(fx.keys(&layer, attr), vec![3 * SEC, 4 * SEC]);
    // Layers without a time-based source cannot slip.
    let solid = fx.layer(&main, "solid", json!({}));
    assert!(
        fx.try_run("layer.slip", json!({"layers": [solid], "delta": SEC}))
            .is_err()
    );
}

#[test]
fn set_expressions_edits_several_properties_in_one_step() {
    let mut fx = Fx::new();
    let comp = fx.comp();
    let a = fx.layer(&comp, "solid", json!({}));
    let b = fx.layer(&comp, "solid", json!({}));
    let expr = |fx: &Fx, l: &PrimPath, attr: &str| {
        query::attr_spec(&fx.stage, l, attr).and_then(|s| s.expression.clone())
    };
    fx.run(
        "attr.set_expressions",
        json!({"items": [
            {"path": a, "attr": "transform:position", "source": "transform.position"},
            {"path": b, "attr": "transform:opacity", "source": "50", "enabled": false},
        ]}),
    );
    assert_eq!(
        expr(&fx, &a, "transform:position").map(|e| (e.source, e.enabled)),
        Some(("transform.position".to_owned(), true))
    );
    assert_eq!(
        expr(&fx, &b, "transform:opacity").map(|e| (e.source, e.enabled)),
        Some(("50".to_owned(), false))
    );
    // Removing both is one step; undo brings both back.
    fx.run(
        "attr.set_expressions",
        json!({"items": [
            {"path": a, "attr": "transform:position", "source": null},
            {"path": b, "attr": "transform:opacity", "source": null},
        ]}),
    );
    assert!(expr(&fx, &a, "transform:position").is_none());
    assert!(expr(&fx, &b, "transform:opacity").is_none());
    fx.stage.undo(&fx.author).unwrap();
    assert!(expr(&fx, &a, "transform:position").is_some());
    assert!(expr(&fx, &b, "transform:opacity").is_some());
    // A locked layer is left alone (nothing changes).
    fx.run(
        "attr.set",
        json!({"path": b, "attr": "locked", "value": {"type": "bool", "value": true}}),
    );
    assert!(
        fx.try_run(
            "attr.set_expressions",
            json!({"items": [{"path": b, "attr": "transform:opacity", "source": null}]}),
        )
        .is_err()
    );
}

#[test]
fn text_animators_animate_add_selector_and_remove() {
    use bae_motion::text_animators::{animators_of, selectors_of};
    let mut fx = Fx::new();
    let comp = fx.comp();
    let text = fx.layer(&comp, "text", json!({"text": "Hello"}));
    // Animate Text > Position: a new animator with a Range Selector and Position.
    let out = fx.run(
        "text.animate",
        json!({"layers": [text], "property": "position"}),
    );
    let a1 = p(out["animators"][0].as_str().unwrap());
    assert_eq!(animators_of(&fx.stage, &text), vec![a1.clone()]);
    assert_eq!(selectors_of(&fx.stage, &a1).len(), 1);
    assert!(query::attr_spec(&fx.stage, &a1, "animator:position").is_some());
    assert!(
        query::attr_spec(&fx.stage, &a1, "animator:scale").is_none(),
        "only what was added"
    );
    // Again: a second animator. Fill Color comes in red (AE).
    fx.run(
        "text.animate",
        json!({"layers": [text], "property": "fill_rgb"}),
    );
    let all = animators_of(&fx.stage, &text);
    assert_eq!(all.len(), 2);
    assert_eq!(
        fx.value(&all[1], "animator:fill_color"),
        Some(Value::Color([1.0, 0.0, 0.0, 1.0]))
    );
    // The first animator's Add menu: Scale; Add > Selector > Range.
    fx.run("text.animate", json!({"animator": a1, "property": "scale"}));
    assert!(query::attr_spec(&fx.stage, &a1, "animator:scale").is_some());
    fx.run("text.add_selector", json!({"animator": a1}));
    assert_eq!(selectors_of(&fx.stage, &a1).len(), 2);
    // Wiggly and Expression Selectors come in AE's Intersect mode; an unknown
    // kind is refused.
    fx.run(
        "text.add_selector",
        json!({"animator": a1, "selector": "wiggly"}),
    );
    assert_eq!(selectors_of(&fx.stage, &a1).len(), 3);
    assert!(
        fx.try_run(
            "text.add_selector",
            json!({"animator": a1, "selector": "spiral"})
        )
        .is_err()
    );
    // Remove All Text Animators; each command is one undo step.
    fx.run("text.remove_animators", json!({"layers": [text]}));
    assert!(animators_of(&fx.stage, &text).is_empty());
    fx.stage.undo(&fx.author).unwrap();
    assert_eq!(animators_of(&fx.stage, &text).len(), 2);
    fx.stage.undo(&fx.author).unwrap();
    assert_eq!(selectors_of(&fx.stage, &a1).len(), 2);
    fx.stage.undo(&fx.author).unwrap();
    assert_eq!(selectors_of(&fx.stage, &a1).len(), 1);
    // Not a text layer.
    let solid = fx.layer(&comp, "solid", json!({}));
    assert!(
        fx.try_run(
            "text.animate",
            json!({"layers": [solid], "property": "position"})
        )
        .is_err()
    );
}

#[test]
fn text_animators_animate_font_axes_up_to_eight_per_layer() {
    use bae_motion::text_animators::animators_of;
    let mut fx = Fx::new();
    let comp = fx.comp();
    let text = fx.layer(&comp, "text", json!({"text": "Hello"}));
    // Animate Text > Variable Font Axes > Weight: Font Axis wght at 0.
    let out = fx.run(
        "text.animate",
        json!({"layers": [text], "property": "font_axes", "axes": ["wght"]}),
    );
    let a = p(out["animators"][0].as_str().unwrap());
    assert_eq!(fx.value(&a, "animator:axis:wght"), Some(Value::Float(0.0)));
    // Line Anchor comes in at 50 % (AE).
    fx.run(
        "text.animate",
        json!({"animator": a, "property": "line_anchor"}),
    );
    assert_eq!(
        fx.value(&a, "animator:line_anchor"),
        Some(Value::Float(50.0))
    );
    // Not a tag; no axes.
    for axes in [json!(["weight"]), json!([])] {
        assert!(
            fx.try_run(
                "text.animate",
                json!({"layers": [text], "property": "font_axes", "axes": axes}),
            )
            .is_err()
        );
    }
    // Seven more distinct axes fit (wght again is not a new one); a ninth
    // does not, on this layer, whichever animator it goes to.
    let seven = [
        "wdth", "slnt", "ital", "opsz", "GRAD", "XOPQ", "wght", "YTUC",
    ];
    fx.run(
        "text.animate",
        json!({"layers": [text], "property": "font_axes", "axes": seven}),
    );
    assert_eq!(animators_of(&fx.stage, &text).len(), 2);
    for target in [json!({"layers": [text]}), json!({"animator": a})] {
        let mut params = target.clone();
        params["property"] = json!("font_axes");
        params["axes"] = json!(["YOPQ"]);
        assert!(fx.try_run("text.animate", params).is_err());
    }
    assert_eq!(animators_of(&fx.stage, &text).len(), 2, "nothing added");
}

#[test]
fn set_track_matte_sets_type_source_and_hides_the_matte() {
    let mut fx = Fx::new();
    let comp = fx.comp();
    let a = fx.layer(&comp, "solid", json!({}));
    let b = fx.layer(&comp, "solid", json!({}));
    fx.run(
        "layer.set_track_matte",
        json!({"layers": [a], "matte": "luma_inverted", "source": b}),
    );
    assert_eq!(
        fx.value(&a, "track_matte"),
        Some(Value::Enum("luma_inverted".into()))
    );
    assert_eq!(
        fx.value(&a, "track_matte_layer"),
        Some(Value::PrimRef(b.clone()))
    );
    assert_eq!(fx.value(&b, "enabled"), Some(Value::Bool(false)));
    // Type only: the source stays.
    fx.run(
        "layer.set_track_matte",
        json!({"layers": [a], "matte": "alpha"}),
    );
    // A type for a layer without a matte layer: the layer above, stored (a
    // type alone does nothing, AE 2023+) and hidden.
    let c = fx.layer(&comp, "solid", json!({}));
    let order = query::comp_layers(&fx.stage, &comp);
    let i = order.iter().position(|l| *l == c).unwrap();
    let (below, above) = (order[i + 1].clone(), c.clone());
    assert_eq!(fx.value(&below, "track_matte_layer"), None);
    fx.run(
        "layer.set_track_matte",
        json!({"layers": [below], "matte": "luma"}),
    );
    assert_eq!(
        fx.value(&below, "track_matte_layer"),
        Some(Value::PrimRef(above.clone()))
    );
    assert_eq!(fx.value(&above, "enabled"), Some(Value::Bool(false)));
    fx.stage.undo(&fx.author).unwrap();
    fx.stage.undo(&fx.author).unwrap();
    assert_eq!(
        fx.value(&a, "track_matte_layer"),
        Some(Value::PrimRef(b.clone()))
    );
    fx.stage.undo(&fx.author).unwrap();
    assert_eq!(
        fx.value(&a, "track_matte"),
        Some(Value::Enum("luma_inverted".into()))
    );
    // Not itself, not another comp, not an unknown type.
    assert!(
        fx.try_run(
            "layer.set_track_matte",
            json!({"layers": [a], "matte": "alpha", "source": a})
        )
        .is_err()
    );
    let other = fx.comp();
    let c = fx.layer(&other, "solid", json!({}));
    assert!(
        fx.try_run(
            "layer.set_track_matte",
            json!({"layers": [a], "matte": "alpha", "source": c})
        )
        .is_err()
    );
    assert!(
        fx.try_run(
            "layer.set_track_matte",
            json!({"layers": [a], "matte": "bogus"})
        )
        .is_err()
    );
}

#[test]
fn auto_key_starts_a_track_and_preserves_existing_keys() {
    let mut f = Fx::new();
    let comp = f.comp();
    let layer = f.layer(&comp, "solid", json!({}));
    for (time, value) in [(SEC, 40.0), (2 * SEC, 65.0)] {
        f.run("attr.set_many", json!({"auto_key": true, "edits": [{
            "path": layer, "attr": "transform:opacity", "time": time, "value": Value::Float(value)
        }]}));
    }
    let spec = query::attr_spec(&f.stage, &layer, "transform:opacity").unwrap();
    assert_eq!(spec.keyframes[&Time(SEC)].value, Value::Float(40.0));
    assert_eq!(spec.keyframes[&Time(2 * SEC)].value, Value::Float(65.0));
}

/// With OCIO a file is taken for a colour space of the project's configuration; the one the
/// configuration gives it stays unsaid, and another engine forgets the choice.
#[test]
fn interpret_footage_chooses_a_color_space_with_ocio() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("wood.png");
    std::fs::write(&file, b"png").unwrap();
    let mut fx = Fx::new();
    let out = fx.run("item.import", json!({"files": [{"path": file}]}));
    let item = p(out["items"][0].as_str().unwrap());
    let texture = "Utility/Utility - sRGB - Texture";
    let choose = |space: &str| json!({"items": [item], "color_space": space});
    let author = fx.author.clone();
    let refused = |fx: &mut Fx, params| {
        let out = fx
            .reg
            .execute(&mut fx.stage, &author, "footage.interpret", params);
        assert!(out.is_err());
    };
    refused(&mut fx, choose(texture));
    fx.run("project.set_settings", json!({"color_engine": "ocio"}));
    fx.run("footage.interpret", choose(texture));
    let chosen = Some(Value::String(texture.into()));
    assert_eq!(fx.value(&item, "color_space"), chosen);
    refused(&mut fx, choose("Nowhere"));
    // (Its own, after its family as After Effects lists it.)
    for own in ["ACES - ACES2065-1", ""] {
        fx.run("footage.interpret", choose(texture));
        fx.run("footage.interpret", choose(own));
        assert_eq!(fx.value(&item, "color_space"), None, "{own}");
    }
    fx.run("footage.interpret", choose(texture));
    fx.run("project.set_settings", json!({"color_engine": "adobe"}));
    assert_eq!(fx.value(&item, "color_space"), None);
}

#[test]
fn interpret_footage_sets_alpha_rate_aspect_and_loop() {
    let dir = std::env::temp_dir().join(format!("bae-interpret-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let clip = dir.join("clip.mov");
    std::fs::write(&clip, b"clip").unwrap();
    let mut fx = Fx::new();
    let out = fx.run(
        "item.import",
        json!({"files": [{"path": clip, "attrs": {
            "frame_rate": {"type": "frame_rate", "value": [24, 1]}}}]}),
    );
    let item = p(out["items"][0].as_str().unwrap());
    fx.run(
        "footage.interpret",
        json!({"items": [item], "alpha_mode": "premultiplied", "frame_rate": 30.0,
               "pixel_aspect": 2.0, "loop_count": 3}),
    );
    assert_eq!(
        fx.value(&item, "alpha_mode"),
        Some(Value::Enum("premultiplied".into()))
    );
    assert_eq!(
        fx.value(&item, "frame_rate"),
        Some(Value::FrameRate(FrameRate::FPS_30))
    );
    assert_eq!(fx.value(&item, "pixel_aspect"), Some(Value::Float(2.0)));
    assert_eq!(fx.value(&item, "loop"), Some(Value::Int(3)));
    // Back to the file's rate.
    fx.run(
        "footage.interpret",
        json!({"items": [item], "use_file_frame_rate": true}),
    );
    assert_eq!(
        fx.value(&item, "frame_rate"),
        Some(Value::FrameRate(FrameRate::FPS_24))
    );
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn exponential_scale_and_sequence_layers() {
    let mut fx = Fx::new();
    let comp = fx.comp();
    let a = fx.layer(&comp, "solid", json!({}));
    let scale = "transform:scale";
    let vec3 = |v: f64| json!({"type": "vec3", "value": [v, v, 100.0]});
    fx.run(
        "attr.set_animated",
        json!({"path": a, "attr": scale, "animated": true, "time": 0}),
    );
    fx.run(
        "attr.set_at",
        json!({"path": a, "attr": scale, "time": 0, "value": vec3(100.0)}),
    );
    fx.run(
        "attr.set_at",
        json!({"path": a, "attr": scale, "time": SEC, "value": vec3(400.0)}),
    );
    // Exponential Scale: a key per frame, 100 → 400 doubling each half.
    let out = fx.run(
        "key.exponential_scale",
        json!({"keys": [key(&a, scale, SEC), key(&a, scale, 0)]}),
    );
    assert_eq!(out["keys"].as_array().unwrap().len(), 31);
    assert_eq!(fx.keys(&a, scale).len(), 31);
    let spec = query::attr_spec(&fx.stage, &a, scale).unwrap();
    let Value::Vec3(mid) = spec.keyframes[&Time(SEC / 2)].value else {
        panic!("vec3 scale");
    };
    assert!((mid[0] - 200.0).abs() < 1e-6, "{mid:?}");
    assert!(
        spec.keyframes
            .values()
            .all(|k| k.interp_in == Interpolation::Linear || k.interp_out == Interpolation::Linear)
    );
    // Other properties or a single key: refused.
    assert!(
        fx.try_run(
            "key.exponential_scale",
            json!({"keys": [key(&a, scale, 0)]})
        )
        .is_err()
    );

    // Sequence Layers: b then c follow a, overlapping by 1 s with a cross dissolve.
    let b = fx.layer(&comp, "solid", json!({}));
    let c = fx.layer(&comp, "solid", json!({}));
    for l in [&a, &b, &c] {
        fx.run(
            "layer.trim",
            json!({"layers": [l], "in_point": 0, "out_point": 3 * SEC}),
        );
    }
    fx.run(
        "layer.sequence",
        json!({"layers": [a, b, c], "overlap": SEC, "transition": "cross_dissolve"}),
    );
    let span = |fx: &Fx, l: &PrimPath| {
        let t = query::layer_timing(&fx.stage, l);
        (t.in_point.0, t.out_point.0)
    };
    assert_eq!(span(&fx, &a), (0, 3 * SEC));
    assert_eq!(span(&fx, &b), (2 * SEC, 5 * SEC));
    assert_eq!(span(&fx, &c), (4 * SEC, 7 * SEC));
    // b fades in over 2–3 s and out over 4–5 s (its keys are in layer time).
    let opacity = "transform:opacity";
    assert_eq!(fx.keys(&b, opacity), vec![0, SEC, 2 * SEC, 3 * SEC]);
    let spec = query::attr_spec(&fx.stage, &b, opacity).unwrap();
    assert_eq!(spec.keyframes[&Time(0)].value, Value::Float(0.0));
    assert_eq!(spec.keyframes[&Time(3 * SEC)].value, Value::Float(0.0));
    assert_eq!(spec.keyframes[&Time(SEC)].value, Value::Float(100.0));
    // Without a transition nothing is keyed.
    fx.run("layer.sequence", json!({"layers": [c, a], "overlap": 0}));
    assert_eq!(span(&fx, &a), (7 * SEC, 10 * SEC));
    assert_eq!(fx.keys(&a, opacity), vec![2 * SEC, 3 * SEC]);
}

#[test]
fn crop_comp_resizes_and_keeps_the_kept_part_in_place() {
    let mut fx = Fx::new();
    let comp = fx.comp();
    let solid = fx.layer(&comp, "solid", json!({}));
    let world = fx.world_pos(&comp, &solid);
    fx.run(
        "comp.crop",
        json!({"comp": comp, "rect": [100.4, 50.0, 740.0, 410.2]}),
    );
    let info = query::comp_info(&fx.stage, &comp).unwrap();
    // Rounded outward: 100..740 × 50..411.
    assert_eq!((info.width, info.height), (640, 361));
    let moved = fx.world_pos(&comp, &solid);
    assert!((moved.x - (world.x - 100.0)).abs() < 1e-6, "{moved:?}");
    assert!((moved.y - (world.y - 50.0)).abs() < 1e-6, "{moved:?}");
    assert!(
        fx.try_run(
            "comp.crop",
            json!({"comp": comp, "rect": [10.0, 0.0, 10.0, 10.0]})
        )
        .is_err()
    );
}

#[test]
fn remove_unused_consolidate_and_reduce_project() {
    let dir = std::env::temp_dir().join(format!("bae-cleanup-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let clip = dir.join("clip.mov");
    std::fs::write(&clip, b"clip").unwrap();
    let other = dir.join("other.mov");
    std::fs::write(&other, b"other").unwrap();
    let mut fx = Fx::new();
    let import = |fx: &mut Fx, path: &std::path::Path| {
        let out = fx.run("item.import", json!({"files": [{"path": path}]}));
        p(out["items"][0].as_str().unwrap())
    };
    // The same file twice, another file, and a comp using them.
    let a = import(&mut fx, &clip);
    let b = import(&mut fx, &clip);
    let c = import(&mut fx, &other);
    let main = fx.comp();
    let la = fx.layer(&main, "footage", json!({"source": a}));
    let lb = fx.layer(&main, "footage", json!({"source": b}));
    let out = fx.run("item.consolidate", json!({}));
    assert_eq!(out["removed"], 1);
    let src = |fx: &Fx, l: &PrimPath| fx.value(l, "source");
    assert_eq!(src(&fx, &la), Some(Value::PrimRef(a.clone())));
    assert_eq!(src(&fx, &lb), Some(Value::PrimRef(a.clone())));
    assert!(!fx.stage.has_prim(&b));
    // `other.mov` is used by no layer.
    let out = fx.run("item.remove_unused", json!({}));
    assert_eq!(out["removed"], 1);
    assert!(!fx.stage.has_prim(&c) && fx.stage.has_prim(&a));
    // Reduce to another comp: the main comp and its footage go.
    let side = fx.comp();
    let out = fx.run("item.reduce", json!({"items": [side]}));
    assert_eq!(out["removed"], 2);
    assert!(fx.stage.has_prim(&side) && !fx.stage.has_prim(&main) && !fx.stage.has_prim(&a));
    assert!(fx.try_run("item.reduce", json!({"items": []})).is_err());
    let _ = std::fs::remove_dir_all(dir);
}

/// Two layers of one Photoshop or Illustrator file are not the same footage; the same layer
/// twice is.
#[test]
fn consolidating_keeps_the_layers_of_a_file_apart() {
    let dir = std::env::temp_dir().join(format!("bae-consolidate-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    for (name, key) in [("art.psd", "psd:layer"), ("art.ai", "ai:layer")] {
        let file = dir.join(name);
        std::fs::write(&file, b"art").unwrap();
        let mut fx = Fx::new();
        let mut import = |layer: i64| {
            let attrs = json!({ key: Value::Int(layer) });
            let files = json!({"files": [{"path": file, "attrs": attrs}]});
            p(fx.run("item.import", files)["items"][0].as_str().unwrap())
        };
        let (first, second, again) = (import(1), import(2), import(1));
        assert_eq!(fx.run("item.consolidate", json!({}))["removed"], 1);
        let left = [&first, &second, &again].map(|item| fx.stage.has_prim(item));
        assert_eq!(left, [true, true, false], "{name}");
    }
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn locked_markers_cannot_be_moved_edited_or_deleted() {
    let mut fx = Fx::new();
    let comp = fx.comp();
    let layer = fx.layer(&comp, "solid", json!({}));
    let m = p(
        fx.run("marker.add", json!({"owner": layer, "time": SEC}))["path"]
            .as_str()
            .unwrap(),
    );
    fx.run("marker.lock", json!({"owners": [layer], "locked": true}));
    assert!(bae_motion::markers::markers_locked(&fx.stage, &layer));
    assert!(
        fx.try_run("marker.move", json!({"markers": [m], "delta": SEC}))
            .is_err()
    );
    assert!(
        fx.try_run("marker.edit", json!({"path": m, "comment": "x"}))
            .is_err()
    );
    assert!(
        fx.try_run("marker.delete", json!({"markers": [m]}))
            .is_err()
    );
    // Adding stays possible; the comp's own markers are separate.
    fx.run("marker.add", json!({"owner": layer, "time": 2 * SEC}));
    fx.run("marker.add", json!({"owner": comp, "time": SEC}));
    fx.run("marker.lock", json!({"owners": [layer], "locked": false}));
    fx.run("marker.move", json!({"markers": [m], "delta": SEC}));
    assert_eq!(
        bae_motion::markers::marker_time(&fx.stage, &m),
        Time(2 * SEC)
    );
}

#[test]
fn new_item_replaces_footage_and_keeps_its_layers() {
    let dir = std::env::temp_dir().join(format!("bae-replace-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let clip = dir.join("clip.mov");
    std::fs::write(&clip, b"clip").unwrap();
    let mut fx = Fx::new();
    let out = fx.run("item.import", json!({"files": [{"path": clip}]}));
    let old = p(out["items"][0].as_str().unwrap());
    let comp = fx.comp();
    let layer = fx.layer(&comp, "footage", json!({"source": old}));
    let out = fx.run(
        "item.new",
        json!({"kind": "solid", "name": "Backdrop", "width": 640, "height": 360,
               "color": [1.0, 0.0, 0.0, 1.0], "replace": old}),
    );
    let new = p(out["item"].as_str().unwrap());
    assert!(!fx.stage.has_prim(&old));
    assert_eq!(new.parent(), old.parent(), "in the replaced item's folder");
    assert_eq!(fx.value(&layer, "source"), Some(Value::PrimRef(new)));
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn set_proxy_toggle_and_remove() {
    let dir = std::env::temp_dir().join(format!("bae-proxy-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let clip = dir.join("clip.mov");
    let small = dir.join("clip_proxy.mov");
    std::fs::write(&clip, b"clip").unwrap();
    std::fs::write(&small, b"proxy").unwrap();
    let mut fx = Fx::new();
    let out = fx.run("item.import", json!({"files": [{"path": clip}]}));
    let item = p(out["items"][0].as_str().unwrap());
    fx.run(
        "item.set_proxy",
        json!({"items": [item], "file": {"path": small, "attrs": {
            "width": {"type": "int", "value": 960}, "height": {"type": "int", "value": 540}}}}),
    );
    let proxy = bae_motion::proxy::proxy_of(&fx.stage, &item).expect("a proxy");
    assert!(bae_motion::proxy::proxy_enabled(&fx.stage, &item));
    assert_eq!(fx.value(&proxy, "width"), Some(Value::Int(960)));
    // The Project panel's square toggles it.
    fx.run("item.set_proxy_enabled", json!({"items": [item]}));
    assert!(!bae_motion::proxy::proxy_enabled(&fx.stage, &item));
    // Remove Unused Footage leaves proxies alone (they are not items).
    let comp = fx.comp();
    fx.layer(&comp, "footage", json!({"source": item}));
    fx.run("item.remove_unused", json!({}));
    assert!(fx.stage.has_prim(&proxy));
    // Set Proxy ▸ None.
    fx.run("item.set_proxy", json!({"items": [item]}));
    assert!(bae_motion::proxy::proxy_of(&fx.stage, &item).is_none());
    let _ = std::fs::remove_dir_all(dir);
}

/// Essential Graphics: publish a property, group it, comment, rename, give
/// one pre-comp layer its own value; removing the group takes the layer's
/// value with it, and one undo brings both back.
#[test]
fn essential_graphics_list_and_overrides() {
    use bae_anim::LayerSource;
    use bae_model::essential;
    let mut f = Fx::new();
    let inner = f.comp();
    let card = f.layer(&inner, "solid", json!({}));
    let main = f.comp();
    let a = f.layer(&main, "pre_comp", json!({"source": inner}));
    let b = f.layer(&main, "pre_comp", json!({"source": inner}));
    let out = f.run(
        "essential.add",
        json!({"path": card, "attr": "transform:opacity"}),
    );
    let prop = p(out["path"].as_str().unwrap());
    assert_eq!(prop.parent().unwrap(), essential::folder(&inner).unwrap());
    let listed = essential::properties(&f.stage, &inner);
    assert!(listed[0].name.ends_with("Opacity"), "{}", listed[0].name);
    // Once only; only properties of the comp's own layers.
    assert!(
        f.try_run(
            "essential.add",
            json!({"path": card, "attr": "transform:opacity"})
        )
        .is_err()
    );
    assert!(
        f.try_run(
            "essential.add",
            json!({"path": a, "attr": "transform:opacity", "comp": inner})
        )
        .is_err()
    );
    let group = f.run(
        "essential.add_group",
        json!({"comp": inner, "name": "Card"}),
    );
    let group = p(group["path"].as_str().unwrap());
    let moved = f.run(
        "essential.move",
        json!({"path": prop, "parent": group, "index": 0}),
    );
    let moved = p(moved["path"].as_str().unwrap());
    f.run(
        "essential.add_comment",
        json!({"comp": inner, "text": "Edit the card"}),
    );
    f.run(
        "essential.rename",
        json!({"path": moved, "name": "Card Opacity"}),
    );
    let listed = essential::properties(&f.stage, &inner);
    assert_eq!((listed.len(), listed[0].name.as_str()), (1, "Card Opacity"));
    assert_eq!(listed[0].path, moved);
    // Layer a's own value; b shows the comp's.
    let attr = listed[0].override_attr();
    f.run(
        "attr.set_at",
        json!({"path": a, "attr": attr, "time": 0, "value": {"type": "float", "value": 25.0}}),
    );
    let nested = |f: &Fx, i: usize| {
        let e = bae_anim::evaluate_comp(&f.stage, &main, Time::ZERO).unwrap();
        let LayerSource::Comp { nested, .. } = &e.layers[i].source else {
            panic!()
        };
        nested.as_ref().unwrap().layers[0].opacity
    };
    let (ia, ib) = (
        query::comp_layers(&f.stage, &main)
            .iter()
            .position(|l| *l == a)
            .unwrap(),
        query::comp_layers(&f.stage, &main)
            .iter()
            .position(|l| *l == b)
            .unwrap(),
    );
    assert!((nested(&f, ia) - 0.25).abs() < 1e-9);
    assert!((nested(&f, ib) - 1.0).abs() < 1e-9);
    f.run("essential.remove", json!({"paths": [group]}));
    assert!(essential::properties(&f.stage, &inner).is_empty());
    assert!(f.value(&a, &attr).is_none());
    assert!((nested(&f, ia) - 1.0).abs() < 1e-9);
    f.stage.undo(&f.author).unwrap();
    assert_eq!(essential::properties(&f.stage, &inner).len(), 1);
    assert!((nested(&f, ia) - 0.25).abs() < 1e-9);
}

/// Pre-compose ▸ Leave All Attributes on a pre-comp layer: the values it gives
/// the published properties of its comp go inside with the layer showing
/// that comp, with their keys, and the picture stays.
#[test]
fn leaving_attributes_hands_published_values_over() {
    use bae_anim::LayerSource;
    use bae_model::essential;
    let mut f = Fx::new();
    let inner = f.comp();
    let card = f.layer(&inner, "solid", json!({}));
    let main = f.comp();
    let a = f.layer(&main, "pre_comp", json!({"source": inner}));
    f.run("layer.shift_time", json!({"layers": [a], "delta": SEC}));
    let mut attrs = Vec::new();
    for attr in ["transform:opacity", "transform:rotation"] {
        f.run("essential.add", json!({"path": card, "attr": attr}));
        let listed = essential::properties(&f.stage, &inner);
        let added = listed.iter().find(|p| p.attr == attr).unwrap();
        attrs.push(added.override_attr());
    }
    let [opacity, rotation] = &attrs[..] else {
        panic!()
    };
    let value = |v: f64| json!({"type": "float", "value": v});
    f.run(
        "attr.set_animated",
        json!({"path": a, "attr": opacity, "animated": true, "time": 0}),
    );
    f.run(
        "attr.set_at",
        json!({"path": a, "attr": opacity, "time": SEC, "value": value(20.0)}),
    );
    f.run(
        "attr.set_at",
        json!({"path": a, "attr": rotation, "time": 0, "value": value(30.0)}),
    );
    // (Keys are in the layer's time.) The card's opacity as the comp shows it.
    let shown = |f: &Fx, t: i64| {
        let mut comp = bae_anim::evaluate_comp(&f.stage, &main, Time(t)).unwrap();
        loop {
            let layer = comp.layers.swap_remove(0);
            let LayerSource::Comp { nested, .. } = layer.source else {
                return layer.opacity;
            };
            comp = *nested.unwrap();
        }
    };
    let times = [SEC, 3 * SEC / 2, 2 * SEC];
    let before = times.map(|t| shown(&f, t));
    assert!((before[1] - 0.6).abs() < 1e-6, "{before:?}");
    let out = f.run("layer.precompose", json!({"layers": [a], "mode": "leave"}));
    let new = p(out["comp"].as_str().unwrap());
    let inside = query::comp_layers(&f.stage, &new).remove(0);
    assert_eq!(times.map(|t| shown(&f, t)), before);
    assert_eq!(f.value(&inside, rotation), Some(Value::Float(30.0)));
    for attr in &attrs {
        assert!(query::attr_spec(&f.stage, &a, attr).is_none(), "{attr}");
    }
    f.stage.undo(&f.author).unwrap();
    assert_eq!(times.map(|t| shown(&f, t)), before);
    assert_eq!(f.value(&a, rotation), Some(Value::Float(30.0)));
}

/// Deleting what a comp publishes takes the published properties with it, and
/// the values pre-comp layers gave them; the others stay (AE 26.2.1).
#[test]
fn deleted_layers_and_effects_leave_essential_graphics() {
    use bae_model::essential;
    let mut f = Fx::new();
    let (inner, main) = (f.comp(), f.comp());
    let (a, b) = (
        f.layer(&inner, "solid", json!({})),
        f.layer(&inner, "solid", json!({})),
    );
    let on = f.layer(&main, "pre_comp", json!({"source": inner}));
    let fill = b.child("effects").unwrap().child("Fill").unwrap();
    for (path, ty) in [(&fill.parent().unwrap(), "Folder"), (&fill, "Effect")] {
        f.run("prim.create", json!({"path": path, "prim_type": ty}));
    }
    f.run(
        "attr.set",
        json!({"path": fill, "attr": "param:0002", "value": Value::Color([1.0, 0.0, 0.0, 1.0])}),
    );
    for (path, attr, name) in [
        (&a, "transform:opacity", "A"),
        (&b, "transform:opacity", "B"),
        (&fill, "param:0002", "Color"),
    ] {
        f.run(
            "essential.add",
            json!({"path": path, "attr": attr, "name": name}),
        );
    }
    let attrs: Vec<String> = essential::properties(&f.stage, &inner)
        .iter()
        .map(|p| p.override_attr())
        .collect();
    for attr in &attrs[..2] {
        f.run(
            "attr.set",
            json!({"path": on, "attr": attr, "value": Value::Float(30.0)}),
        );
    }
    // The layer showing the comp may be locked.
    f.run(
        "layer.set_attr",
        json!({"layers": [on], "attr": "locked", "value": Value::Bool(true)}),
    );
    let names = |f: &Fx| -> Vec<String> {
        let list = essential::properties(&f.stage, &inner);
        list.into_iter().map(|p| p.name).collect()
    };
    f.run("content.delete", json!({"prims": [fill]}));
    assert_eq!(names(&f), ["A", "B"]);
    f.run("layer.delete", json!({"layers": [b]}));
    assert_eq!(names(&f), ["A"]);
    assert_eq!(f.value(&on, &attrs[0]), Some(Value::Float(30.0)));
    assert_eq!(f.value(&on, &attrs[1]), None);
    // One undo brings back the layer, its property and the value.
    f.stage.undo(&f.author).unwrap();
    assert_eq!(names(&f), ["A", "B"]);
    assert_eq!(f.value(&on, &attrs[1]), Some(Value::Float(30.0)));
}

/// A published property of a shape stays published when the shape is grouped
/// and ungrouped; the group's own goes with the group.
#[test]
fn grouped_shapes_stay_published() {
    use bae_model::essential;
    let mut f = Fx::new();
    let comp = f.comp();
    let shape = f.layer(&comp, "shape", json!({"shape": "rect"}));
    let contents = shape.child("contents").unwrap();
    let first = f.stage.children(&contents)[0].clone();
    let inside = f.stage.children(&first.child("contents").unwrap());
    let fill = inside
        .into_iter()
        .find(|c| f.value(c, "color").is_some())
        .unwrap();
    f.run(
        "essential.add",
        json!({"path": fill, "attr": "color", "name": "Color"}),
    );
    let published = |f: &Fx| -> Vec<(String, bool)> {
        let list = essential::properties(&f.stage, &comp);
        list.into_iter()
            .map(|p| (p.name, f.value(&p.target, &p.attr).is_some()))
            .collect()
    };
    let there = |names: &[&str]| -> Vec<(String, bool)> {
        names.iter().map(|n| ((*n).to_owned(), true)).collect()
    };
    let out = f.run("shape.group", json!({"items": [first]}));
    assert_eq!(published(&f), there(&["Color"]));
    let group = p(out["prims"][0].as_str().unwrap());
    f.run(
        "essential.add",
        json!({"path": group, "attr": "transform:position", "name": "Place"}),
    );
    f.run("shape.ungroup", json!({"groups": [group]}));
    assert_eq!(published(&f), there(&["Color"]));
}

/// Pre-composing a layer publishes its published properties in the new comp
/// too; the pre-comp layer showing it can give them values, and the layers
/// further out still can.
#[test]
fn precomposing_moves_published_properties() {
    use bae_model::essential;
    let mut f = Fx::new();
    let comp = f.comp();
    let (a, b) = (
        f.layer(&comp, "solid", json!({})),
        f.layer(&comp, "solid", json!({})),
    );
    for (path, name) in [(&a, "A"), (&b, "B")] {
        f.run(
            "essential.add",
            json!({"path": path, "attr": "transform:opacity", "name": name}),
        );
    }
    let out = f.run("layer.precompose", json!({"layers": [b], "mode": "move"}));
    let (new, layer) = (
        p(out["comp"].as_str().unwrap()),
        p(out["layer"].as_str().unwrap()),
    );
    let names = |comp: &PrimPath| -> Vec<String> {
        let list = essential::properties(&f.stage, comp);
        list.into_iter().map(|p| p.name).collect()
    };
    // AE 26.2.1: the comp still publishes what is one comp further in now.
    assert_eq!(names(&comp), ["A", "B"]);
    assert_eq!(names(&new), ["B"]);
    let still = &essential::properties(&f.stage, &comp)[1];
    assert!(f.stage.has_prim(&still.target) && still.target.as_str().starts_with(new.as_str()));
    let moved = &essential::properties(&f.stage, &new)[0];
    assert!(f.stage.has_prim(&moved.target) && moved.target.as_str().starts_with(new.as_str()));
    let attr = moved.override_attr();
    f.run(
        "attr.set",
        json!({"path": layer, "attr": attr, "value": Value::Float(25.0)}),
    );
    let e = bae_anim::evaluate_comp(&f.stage, &comp, Time::ZERO).unwrap();
    let shown = e.layers.iter().find(|l| l.path == layer).unwrap();
    let bae_anim::LayerSource::Comp { nested, .. } = &shown.source else {
        panic!("not a comp")
    };
    assert!((nested.as_ref().unwrap().layers[0].opacity - 0.25).abs() < 1e-9);
    // Deleted in there, it is published nowhere.
    let inside = moved.target.clone();
    f.run("layer.delete", json!({"layers": [inside]}));
    assert_eq!(essential::properties(&f.stage, &comp).len(), 1);
}

/// Replaceable media: a layer's source published, one pre-comp layer shows
/// another item, in a comp of the media's size that covers it (AE); what is
/// only shown there counts as used, and the comp cannot end up in itself.
#[test]
fn a_pre_comp_layer_shows_other_media() {
    use bae_anim::LayerSource;
    use bae_model::essential;
    let mut f = Fx::new();
    let comp = |f: &mut Fx, name: &str, w: u32, h: u32| {
        // Red's length and rate are its own.
        let (fps, seconds) = if name == "Red" { (12, 3) } else { (25, 6) };
        let duration = Time::from_seconds(f64::from(seconds));
        let params =
            json!({"name": name, "width": w, "height": h, "fps": fps, "duration": duration});
        p(f.run("comp.create", params)["path"].as_str().unwrap())
    };
    let (red, blue) = (comp(&mut f, "Red", 100, 50), comp(&mut f, "Blue", 60, 60));
    let slot = comp(&mut f, "Slot", 200, 100);
    let clip = f.layer(&slot, "pre_comp", json!({"source": red, "name": "Clip"}));
    let main = comp(&mut f, "Main", 400, 300);
    let other = f.layer(&main, "pre_comp", json!({"source": slot}));
    let plain = f.layer(&main, "pre_comp", json!({"source": slot}));
    // Media is footage and comps, not solids; it is listed under the layer's
    // name.
    let publish = |l: &PrimPath| json!({"path": l, "attr": "source"});
    for kind in ["null", "solid"] {
        let layer = f.layer(&slot, kind, json!({}));
        assert!(f.try_run("essential.add", publish(&layer)).is_err());
    }
    f.run("essential.add", publish(&clip));
    let listed = essential::properties(&f.stage, &slot);
    assert_eq!((listed.len(), listed[0].name.as_str()), (1, "Clip"));
    let attr = listed[0].override_attr();
    let replace = |item: &PrimPath| json!({"layer": other, "attr": attr, "item": item});
    let out = f.run("essential.replace_media", replace(&blue));
    let fitted = p(out["comp"].as_str().unwrap());
    let info = query::comp_info(&f.stage, &fitted).unwrap();
    // Of the media's size, length and rate (AE 26.2.1).
    assert_eq!((info.width, info.height), (100, 50));
    assert_eq!(info.duration, Time::from_seconds(3.0));
    assert_eq!(info.frame_rate.as_f64(), 12.0);
    assert_eq!(info.name, "Clip_Blue");
    let folder = fitted.parent().unwrap();
    assert_eq!(
        query::display_name_of(&f.stage, &folder),
        "Media Replacement Comps"
    );
    let inside = query::comp_layers(&f.stage, &fitted);
    assert_eq!(
        f.value(&inside[0], "source"),
        Some(Value::PrimRef(blue.clone()))
    );
    let Some(Value::Vec3(scale)) = f.value(&inside[0], "transform:scale") else {
        panic!("no scale")
    };
    assert!(
        (scale[0] - 100.0 / 0.6).abs() < 1e-9 && scale[0] == scale[1],
        "{scale:?}"
    );
    assert_eq!(
        bae_motion::essential_media::shown_item(&f.stage, &fitted),
        blue
    );
    // Only that layer shows it.
    let shown = |f: &Fx, layer: &PrimPath| {
        let e = bae_anim::evaluate_comp(&f.stage, &main, Time::ZERO).unwrap();
        let at = query::comp_layers(&f.stage, &main);
        let i = at.iter().position(|l| l == layer).unwrap();
        let LayerSource::Comp { nested, .. } = &e.layers[i].source else {
            panic!("not a comp")
        };
        let nested = nested.as_ref().unwrap();
        let clip = nested.layers.iter().find(|l| l.path == clip).unwrap();
        let LayerSource::Comp { comp, .. } = &clip.source else {
            panic!("not a comp")
        };
        comp.clone()
    };
    assert_eq!(shown(&f, &other), fitted);
    assert_eq!(shown(&f, &plain), red);
    // The same item again makes no second comp.
    let again = f.run("essential.replace_media", replace(&blue));
    assert_eq!(again["comp"], out["comp"]);
    // Reduce Project keeps what only the property shows.
    let gone = bae_motion::cleanup::unused_by(&f.stage, std::slice::from_ref(&main));
    assert!(!gone.contains(&fitted) && !gone.contains(&blue), "{gone:?}");
    // Neither the comp the layer is in nor the one it shows, nor comps
    // holding them; and those cannot take them in later.
    for bad in [&main, &slot] {
        assert!(f.try_run("essential.replace_media", replace(bad)).is_err());
    }
    let choices = bae_motion::essential_media::choices(&f.stage, &other);
    assert!(choices.contains(&blue) && choices.contains(&red) && choices.contains(&fitted));
    assert!(
        !choices.contains(&main) && !choices.contains(&slot),
        "{choices:?}"
    );
    let nest = json!({"comp": blue, "kind": "pre_comp", "source": main});
    assert!(f.try_run("layer.create", nest).is_err());
    let not_media = json!({"layer": other, "attr": "essential:None", "item": blue});
    assert!(f.try_run("essential.replace_media", not_media).is_err());
    // One undo step each; the reset is the generic one.
    f.run("attr.clear", json!({"path": other, "attr": attr}));
    assert_eq!(shown(&f, &other), red);
    let mut g = Fx::new();
    std::mem::swap(&mut f.stage, &mut g.stage);
    g.stage.undo(&g.author).unwrap();
    assert_eq!(shown(&g, &other), fitted);
}

/// Footage only an Essential Property shows is used: Remove Unused Footage
/// leaves it, Consolidate All Footage points the property at the first of
/// two same items.
#[test]
fn replaced_media_counts_as_used_footage() {
    use bae_model::essential;
    let dir = std::env::temp_dir().join(format!("bae-media-used-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let clip = dir.join("clip.mov");
    std::fs::write(&clip, b"clip").unwrap();
    let mut f = Fx::new();
    let import = |f: &mut Fx| {
        let out = f.run("item.import", json!({"files": [{"path": clip}]}));
        p(out["items"][0].as_str().unwrap())
    };
    let (first, second) = (import(&mut f), import(&mut f));
    let (red, slot, main) = (f.comp(), f.comp(), f.comp());
    let clip = f.layer(&slot, "pre_comp", json!({"source": red}));
    let layer = f.layer(&main, "pre_comp", json!({"source": slot}));
    f.run("essential.add", json!({"path": clip, "attr": "source"}));
    let attr = essential::properties(&f.stage, &slot)[0].override_attr();
    // A file can name the footage itself.
    let value = Value::PrimRef(second.clone());
    f.run(
        "attr.set",
        json!({"path": layer, "attr": attr, "value": value}),
    );
    f.run("item.consolidate", json!({}));
    assert!(!f.stage.has_prim(&second));
    assert_eq!(f.value(&layer, &attr), Some(Value::PrimRef(first.clone())));
    let kept = f.run("item.remove_unused", json!({}));
    assert_eq!(kept["removed"], 0);
    f.run("attr.clear", json!({"path": layer, "attr": attr}));
    let gone = f.run("item.remove_unused", json!({}));
    assert_eq!(gone["removed"], 1);
    assert!(!f.stage.has_prim(&first));
    let _ = std::fs::remove_dir_all(dir);
}

/// Layer > Scene Edit Detection's "Apply Detections": markers at the cuts,
/// the layer split there (each piece marked at its start), the pieces
/// pre-composed into a "Scene Edit Detection" folder; one undo step.
#[test]
fn scene_edits_mark_split_and_precompose() {
    let mut fx = Fx::new();
    let comp = fx.comp();
    let solid = fx.layer(&comp, "solid", json!({}));
    let cuts = json!([2 * SEC, 5 * SEC, 30 * SEC]);
    fx.run(
        "layer.apply_scene_edits",
        json!({"layer": solid, "times": cuts, "markers": true}),
    );
    let times: Vec<Time> = bae_motion::markers::markers_of(&fx.stage, &solid)
        .into_iter()
        .map(|(_, t)| t)
        .collect();
    assert_eq!(
        times,
        [Time(2 * SEC), Time(5 * SEC)],
        "the cut past the out point is ignored"
    );
    fx.stage.undo(&fx.author).unwrap();
    let out = fx.run(
        "layer.apply_scene_edits",
        json!({"layer": solid, "times": cuts, "markers": true, "split": true}),
    );
    let pieces: Vec<PrimPath> = out["paths"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| p(v.as_str().unwrap()))
        .collect();
    let spans: Vec<(Time, Time)> = pieces
        .iter()
        .map(|l| {
            let t = query::layer_timing(&fx.stage, l);
            (t.in_point, t.out_point)
        })
        .collect();
    assert_eq!(
        spans,
        [
            (Time(0), Time(2 * SEC)),
            (Time(2 * SEC), Time(5 * SEC)),
            (Time(5 * SEC), Time(10 * SEC)),
        ]
    );
    assert!(bae_motion::markers::markers_of(&fx.stage, &pieces[0]).is_empty());
    assert_eq!(
        bae_motion::markers::markers_of(&fx.stage, &pieces[1]).len(),
        1
    );
    fx.stage.undo(&fx.author).unwrap();
    assert_eq!(query::comp_layers(&fx.stage, &comp), vec![solid.clone()]);
    let out = fx.run(
        "layer.apply_scene_edits",
        json!({"layer": solid, "times": cuts, "split": true, "precomps": true}),
    );
    assert_eq!(out["paths"].as_array().unwrap().len(), 3);
    assert_eq!(query::comps(&fx.stage).len(), 4);
    let layers = query::comp_layers(&fx.stage, &comp);
    assert!(
        layers
            .iter()
            .all(|l| query::layer_kind(&fx.stage, l).as_deref() == Some("pre_comp"))
    );
}

/// Replace Selected Layers with Selected Project Item (AE's Alt-drag onto a
/// layer): the source and kind change, timing and transform stay; a layer
/// named after its source follows the new one, a renamed one does not; a
/// comp cannot go into itself.
#[test]
fn replace_layer_source() {
    let mut fx = Fx::new();
    let comp = fx.comp();
    let other = fx.comp();
    let a = fx.layer(&comp, "solid", json!({}));
    let b = fx.layer(&comp, "solid", json!({}));
    fx.run(
        "attr.set",
        json!({"path": b, "attr": "name", "value": {"type": "string", "value": "Mine"}}),
    );
    fx.run(
        "attr.set",
        json!({"path": a, "attr": "transform:opacity", "value": {"type": "float", "value": 40.0}}),
    );
    fx.run("layer.trim", json!({"layers": [a], "in_point": SEC}));
    let before = query::layer_timing(&fx.stage, &a);
    let out = fx.run(
        "layer.replace_source",
        json!({"layers": [a, b], "source": other}),
    );
    assert_eq!(out["paths"].as_array().unwrap().len(), 2);
    for l in [&a, &b] {
        assert_eq!(
            fx.value(l, "source").as_ref().and_then(Value::as_prim_ref),
            Some(&other)
        );
        assert_eq!(query::layer_kind(&fx.stage, l).as_deref(), Some("pre_comp"));
    }
    assert_eq!(
        query::display_name_of(&fx.stage, &a),
        query::display_name_of(&fx.stage, &other)
    );
    assert_eq!(query::display_name_of(&fx.stage, &b), "Mine");
    assert_eq!(query::layer_timing(&fx.stage, &a), before);
    assert_eq!(
        fx.value(&a, "transform:opacity").and_then(|v| v.as_f64()),
        Some(40.0)
    );
    // The comp that holds the layer cannot be its source.
    let err = fx
        .try_run(
            "layer.replace_source",
            json!({"layers": [a], "source": comp}),
        )
        .unwrap_err();
    assert!(err.contains("itself"), "{err}");
    fx.stage.undo(&fx.author).unwrap();
    assert_eq!(query::layer_kind(&fx.stage, &a).as_deref(), Some("solid"));
}

/// Post-Render Action ▸ Import & Replace Usage (Composition ▸ Pre-render…),
/// as AE 26.2.1 does it: the rendered file becomes a footage item at the
/// Project panel's root and every layer using the rendered comp, in any
/// comp, shows it, a locked one too (it stays locked). A layer longer than
/// the footage ends where the footage ends, its start time kept. One undo
/// step takes it all back.
#[test]
fn import_replace_usage_swaps_every_user_in_one_step() {
    let dir = tempfile::tempdir().unwrap();
    let movie = dir.path().join("A.mov");
    std::fs::write(&movie, b"rendered").unwrap();
    let mut fx = Fx::new();
    let a = fx.comp();
    let (b, c) = (fx.comp(), fx.comp());
    let in_b = fx.layer(&b, "pre_comp", json!({"source": a}));
    let shifted = fx.layer(&b, "pre_comp", json!({"source": a}));
    fx.run(
        "layer.shift_time",
        json!({"layers": [shifted], "delta": SEC / 2}),
    );
    let other = fx.layer(&b, "solid", json!({}));
    let in_c = fx.layer(&c, "pre_comp", json!({"source": a}));
    fx.run(
        "attr.set",
        json!({"path": in_c, "attr": "locked", "value": {"type": "bool", "value": true}}),
    );
    let source = |fx: &Fx, l: &PrimPath| {
        fx.value(l, "source")
            .as_ref()
            .and_then(Value::as_prim_ref)
            .cloned()
    };
    let timing = |fx: &Fx, l: &PrimPath| {
        let t = query::layer_timing(&fx.stage, l);
        (t.start_time.0, t.in_point.0, t.out_point.0)
    };
    let solid = source(&fx, &other);
    let before = [&in_b, &shifted, &in_c].map(|l| timing(&fx, l));
    assert!(before.iter().all(|t| t.2 > 2 * SEC), "{before:?}");
    // The render: one second of the comp (its work area, say).
    let out = fx.run(
        "item.import_replace_usage",
        json!({"file": {"path": movie, "attrs": {
            "width": {"type": "int", "value": 640}, "height": {"type": "int", "value": 360},
            "frame_rate": {"type": "frame_rate", "value": [30, 1]},
            "duration": {"type": "time", "value": SEC}}},
            "item": a}),
    );
    let item = p(out["item"].as_str().unwrap());
    assert!(fx.stage.has_prim(&item));
    assert_eq!(item.parent(), Some(p(query::ASSETS_FOLDER)));
    assert_eq!(query::display_name_of(&fx.stage, &item), "A.mov");
    // Top layer first, comp by comp.
    assert_eq!(out["layers"], json!([shifted, in_b, in_c]));
    for l in [&in_b, &shifted, &in_c] {
        assert_eq!(source(&fx, l), Some(item.clone()));
        assert_eq!(query::layer_kind(&fx.stage, l).as_deref(), Some("footage"));
    }
    assert!(query::is_locked(&fx.stage, &in_c), "stays locked");
    assert_eq!(source(&fx, &other), solid);
    assert_eq!(timing(&fx, &in_b), (0, 0, SEC));
    assert_eq!(timing(&fx, &shifted), (SEC / 2, SEC / 2, SEC / 2 + SEC));
    assert_eq!(timing(&fx, &in_c), (0, 0, SEC));
    let after = [&in_b, &shifted, &in_c].map(|l| (source(&fx, l), timing(&fx, l)));
    // One undo step: the item goes and the layers show the comp again.
    fx.stage.undo(&fx.author).unwrap();
    assert!(!fx.stage.has_prim(&item));
    for l in [&in_b, &shifted, &in_c] {
        assert_eq!(source(&fx, l), Some(a.clone()));
        assert_eq!(query::layer_kind(&fx.stage, l).as_deref(), Some("pre_comp"));
    }
    assert_eq!([&in_b, &shifted, &in_c].map(|l| timing(&fx, l)), before);
    fx.stage.redo(&fx.author).unwrap();
    assert!(fx.stage.has_prim(&item));
    assert_eq!(
        [&in_b, &shifted, &in_c].map(|l| (source(&fx, l), timing(&fx, l))),
        after
    );
    // The item to replace must exist.
    assert!(
        fx.try_run(
            "item.import_replace_usage",
            json!({"file": {"path": movie}, "item": "/comps/nope"}),
        )
        .is_err()
    );
}

#[test]
fn default_numbers_in_one_transaction_follow_renames_and_deletes() {
    let mut fx = Fx::new();
    let comp = fx.comp();
    let reg = &fx.reg;
    let run = |tx: &mut bae_model::Transaction<'_>, id: &str, params: Json| {
        reg.get(id).unwrap().run_json(tx, params).unwrap()
    };
    let null = |tx: &mut bae_model::Transaction<'_>| {
        let out = run(tx, "layer.create", json!({"comp": comp, "kind": "null"}));
        let path = p(out["path"].as_str().unwrap());
        (query::display_name_of(tx.stage(), &path), path)
    };
    let rename = |tx: &mut bae_model::Transaction<'_>, path: &PrimPath, name: &str| {
        run(
            tx,
            "attr.set",
            json!({"path": path, "attr": "name", "value": Value::String(name.into())}),
        );
    };
    let (names, _) = fx
        .stage
        .transact(&fx.author, "nulls", |tx| {
            let (a, _) = null(tx);
            let (b, b_path) = null(tx);
            rename(tx, &b_path, "Null 7");
            let (c, c_path) = null(tx);
            run(tx, "layer.delete", json!({"layers": [c_path]}));
            rename(tx, &b_path, "Guide");
            let (d, _) = null(tx);
            Ok::<_, bae_model::CommandError>([a, b, c, d])
        })
        .unwrap();
    assert_eq!(names, ["Null 1", "Null 2", "Null 8", "Null 2"]);
}

/// A new effect that draws along a mask starts on the mask AE starts it on
/// (Stroke's Path: the layer's first); on a layer with fewer, on none. A
/// layer parameter is left at its start, whatever that is.
#[test]
fn a_path_parameter_starts_on_the_layers_mask() {
    use bae_model::effect::{EffectDef, EffectParamDef, OWN_LAYER, ParamFlags, ParamKind};
    let mut fx = Fx::new();
    let defs = std::sync::Arc::new(bae_app::Registry::<EffectDef>::new());
    let param = |id, kind, default_ref| EffectParamDef {
        id,
        name: format!("Parameter {id}"),
        match_name: None,
        kind,
        default: None,
        flags: ParamFlags {
            default_ref,
            ..ParamFlags::default()
        },
    };
    let def = EffectDef {
        match_name: "Along".into(),
        name: "Along".into(),
        category: String::new(),
        plugin: None,
        params: vec![
            param(1, ParamKind::Path, 1),
            param(2, ParamKind::Path, 2),
            param(3, ParamKind::Path, 0),
            param(4, ParamKind::Layer, OWN_LAYER),
        ],
        thread_safe: true,
        gpu: false,
    };
    defs.register(bae_app::Owner::plugin("test"), "along".to_owned(), def)
        .unwrap();
    bae_motion::effect::register_effect_commands(&mut fx.reg, defs);
    let comp = fx.comp();
    let solid = fx.layer(&comp, "solid", json!({"color": [1.0, 0.0, 0.0, 1.0]}));
    let path = bae_model::BezierPath {
        vertices: vec![[0.0, 0.0], [50.0, 0.0], [50.0, 50.0]],
        in_tangents: vec![[0.0; 2]; 3],
        out_tangents: vec![[0.0; 2]; 3],
        closed: true,
        feather: Vec::new(),
    };
    fx.run(
        "mask.create",
        json!({"layer": solid, "kind": "path", "path": path}),
    );
    let mask = fx.stage.children(&solid.child("masks").unwrap())[0].clone();
    let out = fx.run(
        "effect.apply",
        json!({"layers": [solid], "match_name": "Along"}),
    );
    let effect = p(out["effects"][0].as_str().unwrap());
    let value = |id| fx.value(&effect, &bae_model::effect::param_attr(id));
    assert_eq!(value(1), Some(Value::PrimRef(mask)));
    assert_eq!((value(2), value(3), value(4)), (None, None, None));
}

/// Clips of a sequence have effects as layers do; those only Premiere has bring their parameters.
#[test]
fn effects_go_on_clips() {
    use bae_model::effect::{EffectDef, EffectParamDef, ParamKind};
    let mut fx = Fx::new();
    let defs = std::sync::Arc::new(bae_app::Registry::<EffectDef>::new());
    bae_motion::effect::register_effect_commands(&mut fx.reg, defs);
    for (path, kind) in [
        ("/cut", "Sequence"),
        ("/cut/v1", "Track"),
        ("/cut/v1/clip", "Clip"),
        ("/bin", "Folder"),
    ] {
        fx.run("prim.create", json!({"path": path, "prim_type": kind}));
    }
    let def = EffectDef {
        match_name: "PR.ADBE Clip Name".into(),
        name: "Clip Name".into(),
        category: String::new(),
        plugin: None,
        params: vec![EffectParamDef {
            id: 1,
            name: "Size".into(),
            match_name: None,
            kind: ParamKind::Checkbox,
            default: Some(Value::Bool(false)),
            flags: Default::default(),
        }],
        thread_safe: true,
        gpu: true,
    };
    let apply = |on: &str, def: Option<&EffectDef>| {
        json!({
            "layers": [on], "match_name": "PR.ADBE Clip Name", "definition": def,
            "values": {"param:0001": {"type": "bool", "value": true}},
        })
    };
    let out = fx.run("effect.apply", apply("/cut/v1/clip", Some(&def)));
    let effect = p(out["effects"][0].as_str().unwrap());
    assert_eq!(effect.parent().unwrap(), p("/cut/v1/clip/effects"));
    assert_eq!(fx.value(&effect, "param:0001"), Some(Value::Bool(true)));
    assert!(
        fx.try_run("effect.apply", apply("/cut/v1/clip", None))
            .is_err()
    );
    assert!(
        fx.try_run("effect.apply", apply("/bin", Some(&def)))
            .is_err()
    );
    fx.run(
        "attr.set",
        json!({"path": "/cut/v1", "attr": "locked", "value": {"type": "bool", "value": true}}),
    );
    let locked = fx.try_run("effect.apply", apply("/cut/v1/clip", Some(&def)));
    assert!(locked.unwrap_err().contains("locked"));
}

/// An AE preset's effect the app does not define (a pseudo effect carrying
/// its definition), renamed, with points as fractions of the layer and an
/// expression, plus layer properties: one step, keys from the playhead.
#[test]
fn presets_bring_pseudo_effects_expressions_and_layer_properties() {
    use bae_model::effect::{EffectDef, EffectParamDef, ParamKind};
    let mut fx = Fx::new();
    let defs = std::sync::Arc::new(bae_app::Registry::<EffectDef>::new());
    bae_motion::effect::register_effect_commands(&mut fx.reg, defs.clone());
    let comp = fx.comp();
    let solid = fx.layer(&comp, "solid", json!({"color": [1.0, 0.0, 0.0, 1.0]}));
    let param = |id, name: &str, kind| EffectParamDef {
        id,
        name: name.into(),
        match_name: None,
        kind,
        default: None,
        flags: Default::default(),
    };
    let def = EffectDef {
        match_name: "Pseudo/look".into(),
        name: "Look Controls".into(),
        category: String::new(),
        plugin: None,
        params: vec![
            param(
                1,
                "Mode",
                ParamKind::Popup {
                    options: vec!["A".into(), "B".into()],
                },
            ),
            param(2, "Center", ParamKind::Point),
        ],
        thread_safe: true,
        gpu: false,
    };
    let key = |t: i64, v: f64| json!([Time(t), bae_model::Keyframe::linear(v)]);
    let out = fx.run(
        "effect.apply_preset",
        json!({
            "layers": [solid],
            "time": Time(SEC),
            "effects": [{
                "match_name": "Pseudo/look",
                "name": "Look",
                "definition": def,
                "values": {"param:0001": Value::Int(2), "param:0002": Value::Vec2([960.0, 270.0])},
                "expressions": {"param:0001": "1 + 1"},
            }],
            "properties": [
                {"attr": "transform:opacity", "keys": [key(0, 0.0), key(SEC / 2, 100.0)]},
                {"attr": "transform:rotation", "value": Value::Float(45.0), "expression": "time * 10"},
            ],
        }),
    );
    let effect = p(out["effects"][0].as_str().unwrap());
    assert_eq!(query::display_name_of(&fx.stage, &effect), "Look");
    assert_eq!(fx.value(&effect, "param:0001"), Some(Value::Int(2)));
    assert_eq!(
        fx.value(&effect, "param:0002"),
        Some(Value::Vec2([960.0, 270.0]))
    );
    let spec = query::attr_spec(&fx.stage, &effect, "param:0001").unwrap();
    assert_eq!(spec.expression.as_ref().unwrap().source, "1 + 1");
    // The definition stays with the instance (the app does not know it).
    let kept = fx.value(&effect, bae_model::effect::DEFINITION_ATTR);
    let kept: EffectDef = serde_json::from_str(kept.unwrap().as_str().unwrap()).unwrap();
    assert_eq!(kept.params.len(), 2);
    assert_eq!(fx.keys(&solid, "transform:opacity"), [SEC, SEC + SEC / 2]);
    assert_eq!(
        fx.value(&solid, "transform:rotation"),
        Some(Value::Float(45.0))
    );
    let rotation = query::attr_spec(&fx.stage, &solid, "transform:rotation").unwrap();
    assert_eq!(rotation.expression.as_ref().unwrap().source, "time * 10");
    // One undo step.
    fx.stage.undo(&fx.author).unwrap();
    assert!(bae_motion::effect::effects_of(&fx.stage, &solid).is_empty());
    assert!(fx.keys(&solid, "transform:opacity").is_empty());
    // AE's own effects are the app's to define, never a preset's.
    let err = fx.try_run(
        "effect.apply_preset",
        json!({"layers": [solid], "effects": [{
            "match_name": "ADBE Gaussian Blur 2",
            "definition": EffectDef { match_name: "ADBE Gaussian Blur 2".into(), ..def },
        }]}),
    );
    assert!(err.unwrap_err().contains("unknown effect"));
}

/// An AE preset's contents: a mask (in pixels from the layer's middle) and a
/// text path naming it. On a text layer the path follows the pasted mask; a
/// solid takes the mask around its middle and has no text path.
#[test]
fn preset_contents_paste_into_each_layer_and_references_follow() {
    use bae_model::{BezierPath, PrimSpec, PrimTree, PrimType};
    let mut fx = Fx::new();
    let defs = std::sync::Arc::new(bae_app::Registry::<bae_model::EffectDef>::new());
    bae_motion::effect::register_effect_commands(&mut fx.reg, defs);
    let comp = fx.comp();
    let solid = fx.layer(&comp, "solid", json!({"size": [200, 100]}));
    let text = fx.layer(&comp, "text", json!({"text": "Hi"}));
    let mut spec = PrimSpec::def(PrimType::MASK);
    spec.attrs.insert(
        "name".into(),
        bae_model::AttrSpec::with_value(Value::String("Circle".into())),
    );
    let square = BezierPath {
        vertices: vec![[-30.0, -40.0], [30.0, -40.0], [30.0, 40.0], [-30.0, 40.0]],
        in_tangents: vec![[0.0, 0.0]; 4],
        out_tangents: vec![[5.0, 0.0]; 4],
        closed: true,
        ..Default::default()
    };
    spec.attrs.insert(
        "path".into(),
        bae_model::AttrSpec::with_value(Value::Bezier(square.into())),
    );
    let mask = PrimTree {
        name: "Circle".into(),
        spec,
        children: Vec::new(),
    };
    let preset_mask = p(&format!(
        "{}/masks/Circle",
        bae_interop_ae::aep::PRESET_LAYER
    ));
    fx.run(
        "effect.apply_preset",
        json!({
            "layers": [solid, text],
            "contents": [{"container": "masks", "tree": mask}],
            "properties": [{"attr": "text:path", "value": Value::PrimRef(preset_mask)}],
        }),
    );
    let masks = |l: &PrimPath| fx.stage.children(&l.child("masks").unwrap());
    let [solid_mask] = &masks(&solid)[..] else {
        panic!("{:?}", masks(&solid))
    };
    let corner = |mask: &PrimPath| match fx.value(mask, "path") {
        Some(Value::Bezier(b)) => (b.vertices[2], b.out_tangents[2]),
        other => panic!("{other:?}"),
    };
    assert_eq!(corner(solid_mask), ([130.0, 90.0], [5.0, 0.0]));
    let [text_mask] = &masks(&text)[..] else {
        panic!("{:?}", masks(&text))
    };
    // AE 26.2.1: half a pixel on text and shape layers.
    assert_eq!(corner(text_mask), ([30.5, 40.5], [5.0, 0.0]));
    assert_eq!(
        fx.value(&text, "text:path"),
        Some(Value::PrimRef(text_mask.clone()))
    );
    assert_eq!(fx.value(&solid, "text:path"), None);
}

/// An effect of a preset comes switched off where the preset has it off, with its
/// parameters, and one limited to the preset's mask is limited to the mask each layer gets.
#[test]
fn preset_effects_come_with_their_switch_and_mask() {
    use bae_model::effect::{EffectParamDef, MASK_ATTR, ParamKind, param_attr};
    use bae_model::{PrimSpec, PrimTree, PrimType};
    let mut fx = Fx::new();
    let defs = std::sync::Arc::new(bae_app::Registry::<bae_model::EffectDef>::new());
    let def = bae_model::EffectDef {
        match_name: "ADBE Magnify".into(),
        name: "Magnify".into(),
        category: String::new(),
        plugin: None,
        params: vec![EffectParamDef {
            id: 3,
            name: "Angle".into(),
            match_name: None,
            kind: ParamKind::Angle,
            default: Some(Value::Float(0.0)),
            flags: Default::default(),
        }],
        thread_safe: true,
        gpu: false,
    };
    let owner = bae_app::Owner::plugin("test");
    defs.register(owner, "magnify".to_owned(), def).unwrap();
    bae_motion::effect::register_effect_commands(&mut fx.reg, defs);
    let comp = fx.comp();
    let layers = [(); 2].map(|()| fx.layer(&comp, "solid", json!({"size": [200, 100]})));
    let mask = PrimTree {
        name: "Circle".into(),
        spec: PrimSpec::def(PrimType::MASK),
        children: Vec::new(),
    };
    let preset_mask = p(&format!(
        "{}/masks/Circle",
        bae_interop_ae::aep::PRESET_LAYER
    ));
    let angle = param_attr(3);
    fx.run(
        "effect.apply_preset",
        json!({
            "layers": layers,
            "contents": [{"container": "masks", "tree": mask}],
            "effects": [
                {"match_name": "ADBE Magnify", "values": {MASK_ATTR: Value::PrimRef(preset_mask)}},
                {"match_name": "ADBE Magnify", "disabled": true, "values": {&angle: Value::Float(400.0)}},
            ],
        }),
    );
    for layer in &layers {
        let effects = bae_motion::effect::effects_of(&fx.stage, layer);
        let mask = fx.stage.children(&layer.child("masks").unwrap())[0].clone();
        assert_eq!(fx.value(&effects[0], MASK_ATTR), Some(Value::PrimRef(mask)));
        assert_eq!(fx.value(&effects[1], MASK_ATTR), None);
        assert_eq!(fx.value(&effects[1], &angle), Some(Value::Float(400.0)));
        let on = |e: &PrimPath| fx.value(e, "enabled") != Some(Value::Bool(false));
        assert_eq!([on(&effects[0]), on(&effects[1])], [true, false]);
    }
}

#[test]
fn a_preset_with_text_properties_and_no_layer_goes_on_a_new_text_layer() {
    let mut fx = Fx::new();
    let defs = std::sync::Arc::new(bae_app::Registry::<bae_model::EffectDef>::new());
    bae_motion::effect::register_effect_commands(&mut fx.reg, defs);
    let comp = fx.comp();
    let mut kinds = Vec::new();
    for (attr, value) in [
        ("opacity", Value::Float(50.0)),
        ("text:reverse_path", Value::Bool(true)),
    ] {
        fx.run(
            "effect.apply_preset",
            json!({
                "layers": [],
                "properties": [{"attr": attr, "value": value}],
                "new_layer": {"comp": comp, "name": attr},
            }),
        );
        let layers = query::comp_layers(&fx.stage, &comp);
        kinds.push(query::layer_kind(&fx.stage, &layers[0]).unwrap());
    }
    assert_eq!(kinds, ["solid", "text"]);
}

/// A preset's shapes go into a shape layer that has none yet, and with no
/// layer into a new shape layer; a solid takes none of them (AE 26.2.1,
/// "Bullseye": contents 1 on an empty shape layer, a new shape layer with
/// contents 1 for no selection, nothing on a solid).
#[test]
fn a_presets_shapes_go_into_an_empty_shape_layer_or_a_new_one() {
    use bae_model::{PrimSpec, PrimTree, PrimType};
    let mut fx = Fx::new();
    let defs = std::sync::Arc::new(bae_app::Registry::<bae_model::EffectDef>::new());
    bae_motion::effect::register_effect_commands(&mut fx.reg, defs);
    let comp = fx.comp();
    let group = PrimTree {
        name: "Group_1".into(),
        spec: PrimSpec::def(PrimType::SHAPE_GROUP),
        children: Vec::new(),
    };
    let shape = fx.layer(&comp, "shape", json!({}));
    let solid = fx.layer(&comp, "solid", json!({}));
    let contents = json!([{"container": "contents", "tree": &group}]);
    fx.run(
        "effect.apply_preset",
        json!({"layers": [shape, solid], "contents": contents}),
    );
    fx.run(
        "effect.apply_preset",
        json!({
            "layers": [],
            "contents": contents,
            "new_layer": {"comp": comp, "name": "Bullseye"},
        }),
    );
    let new = query::comp_layers(&fx.stage, &comp)[0].clone();
    assert_eq!(query::layer_kind(&fx.stage, &new).as_deref(), Some("shape"));
    let held = [&shape, &solid, &new].map(|l| {
        let folder = l.child("contents").unwrap();
        fx.stage.children(&folder).len()
    });
    assert_eq!(held, [1, 0, 1]);

    // So does a group copied from another shape layer.
    let copied = fx.stage.children(&new.child("contents").unwrap())[0].clone();
    let [empty, solid] = ["shape", "solid"].map(|kind| fx.layer(&comp, kind, json!({})));
    let into = |l: &PrimPath| bae_motion::content::content_container(&fx.stage, l, &copied);
    assert_eq!(into(&solid), None);
    let parent = into(&empty).unwrap();
    fx.run(
        "content.paste",
        json!({"parent": parent, "items": [{"path": copied, "tree": group}]}),
    );
    assert_eq!(fx.stage.children(&parent).len(), 1);
}

/// A comp may be called "layers", as what holds the layers of a comp is: what
/// is copied in it goes where it goes from any other.
#[test]
fn content_of_a_comp_called_layers_is_pasted_where_it_belongs() {
    let mut fx = Fx::new();
    let out = fx.run(
        "comp.create",
        json!({"name": "layers", "width": 100, "height": 100, "fps": 24, "duration": SEC}),
    );
    let comp = p(out["path"].as_str().unwrap());
    assert_eq!(comp.name(), "layers");
    let [from, to] = [0; 2].map(|_| fx.layer(&comp, "solid", json!({})));
    let shapes = [0; 2].map(|_| fx.layer(&comp, "shape", json!({})));
    let into = |layer: &PrimPath, copied: PrimPath| {
        let into = bae_motion::content::content_container(&fx.stage, layer, &copied);
        into.map(|p| p.to_string())
    };
    for folder in ["masks", "effects"] {
        let copied = from.child(folder).unwrap().child("one").unwrap();
        assert_eq!(into(&to, copied), Some(format!("{to}/{folder}")));
    }
    let group = shapes[0]
        .child("contents")
        .unwrap()
        .child("layers")
        .unwrap();
    let expected = Some(format!("{}/contents", shapes[1]));
    assert_eq!(into(&shapes[1], group.clone()), expected);
    // What is in a group called so too.
    let inside = group.child("layers").unwrap().child("Rect").unwrap();
    assert_eq!(into(&shapes[1], inside), expected);
}

/// Moving a layer in time moves its out point with it, also a layer without
/// an out point of its own (one that ends with its comp), past the comp's end
/// if need be. AE 26.2.1 (`layer.startTime`, 4 s comp): a solid +1 s spans
/// 1–5 s and -1 s spans -1–3 s; a pre-comp layer of a 6 s comp spans 0–6 s
/// and +1 / -1 s give 1–7 / -1–5 s; of a 2 s comp 1–3 / -1–1 s; the layer of
/// a pre-compose (4 s) 1–5 s and, at -1.5 s, -1.5–2.5 s.
#[test]
fn shifting_a_layer_moves_its_out_point_even_without_one_of_its_own() {
    let mut fx = Fx::new();
    let comp = |fx: &mut Fx, secs: i64| {
        let out = fx.run(
            "comp.create",
            json!({"width": 640, "height": 360, "fps": 24, "duration": secs * SEC}),
        );
        p(out["path"].as_str().unwrap())
    };
    let span = |fx: &Fx, l: &PrimPath| {
        let t = query::layer_timing(&fx.stage, l);
        [t.start_time.0, t.in_point.0, t.out_point.0].map(|f| f as f64 / SEC as f64)
    };
    let shift = |fx: &mut Fx, l: &PrimPath, delta: f64| {
        fx.run(
            "layer.shift_time",
            json!({"layers": [l], "delta": (delta * SEC as f64) as i64}),
        );
    };
    let main = comp(&mut fx, 4);
    let solid = fx.layer(&main, "solid", json!({}));
    assert_eq!(fx.value(&solid, "out_point"), None);
    shift(&mut fx, &solid, 1.);
    assert_eq!(span(&fx, &solid), [1., 1., 5.]);
    shift(&mut fx, &solid, -2.);
    assert_eq!(span(&fx, &solid), [-1., -1., 3.]);

    for (secs, plus, minus) in [
        (6, [1., 1., 7.], [-1., -1., 5.]),
        (2, [1., 1., 3.], [-1., -1., 1.]),
    ] {
        let inner = comp(&mut fx, secs);
        let layer = fx.layer(&main, "pre_comp", json!({"source": inner}));
        assert_eq!(span(&fx, &layer), [0., 0., secs as f64]);
        shift(&mut fx, &layer, 1.);
        assert_eq!(span(&fx, &layer), plus, "{secs} s pre-comp");
        shift(&mut fx, &layer, -2.);
        assert_eq!(span(&fx, &layer), minus, "{secs} s pre-comp");
    }

    let moved = fx.layer(&main, "solid", json!({}));
    let out = fx.run(
        "layer.precompose",
        json!({"layers": [moved], "name": "Pre", "mode": "move"}),
    );
    let pre = p(out["layer"].as_str().unwrap());
    assert_eq!(span(&fx, &pre), [0., 0., 4.]);
    shift(&mut fx, &pre, 1.);
    assert_eq!(span(&fx, &pre), [1., 1., 5.]);
    shift(&mut fx, &pre, -2.5);
    assert_eq!(span(&fx, &pre), [-1.5, -1.5, 2.5]);
}

/// A puppet pin is pasted into the other layer's Puppet effect, whatever that
/// is called, and nowhere on a layer that has none. A new Overlap pin brings
/// its part to the front; a pin can rest elsewhere than where it is.
#[test]
fn puppet_pins_go_from_effect_to_effect() {
    let mut fx = Fx::new();
    let comp = fx.comp();
    let [a, b, none] = [0; 3].map(|_| fx.layer(&comp, "solid", json!({"size": [200, 100]})));
    let add = |fx: &mut Fx, layer: &PrimPath, params: Json| {
        let mut all = json!({"layer": layer, "at": [50.0, 40.0]});
        all.as_object_mut()
            .unwrap()
            .extend(params.as_object().unwrap().clone());
        let out = fx.run("puppet.add_pin", all);
        [&out["pin"], &out["effect"]].map(|v| p(v.as_str().unwrap()))
    };
    let [pin, _] = add(&mut fx, &a, json!({"rest": [20.0, 30.0]}));
    let [over, effect] = add(&mut fx, &b, json!({"pin_type": "overlap"}));
    let value =
        |fx: &Fx, p: &PrimPath, attr: &str| query::static_value(&fx.stage.prim(p).unwrap(), attr);
    assert_eq!(value(&fx, &pin, "rest"), Some(Value::Vec2([20.0, 30.0])));
    assert_eq!(
        value(&fx, &pin, "position"),
        Some(Value::Vec2([50.0, 40.0]))
    );
    assert_eq!(value(&fx, &over, "in_front"), Some(Value::Float(50.0)));
    fx.run("prim.rename", json!({"path": effect, "name": "Bones"}));
    let bones = effect.parent().unwrap().child("Bones").unwrap();
    let into = |layer: &PrimPath| bae_motion::content::content_container(&fx.stage, layer, &pin);
    assert_eq!(into(&b), Some(bones));
    assert_eq!(into(&none), None);
}

/// What After Effects 26.2.1 makes of a layer's values when it gets a parent:
/// (parent, child, child under it), each `attribute=numbers`.
#[test]
fn a_new_parent_changes_a_layers_values_as_in_ae() {
    const TILTED: &str = "three_d position=300,200,50 anchor_point=10,20,5 rotation_x=20 \
        rotation_y=30 rotation=40 orientation=10,0,50";
    const CHILD: &str = "position=500,400,0 rotation=10 scale=80,120,100";
    const CHILD_3D: &str = "three_d position=500,400,-30 rotation_x=5 rotation_y=15 rotation=25 \
        orientation=0,20,0 scale=80,120,100";
    let three = |scale: &str| format!("{TILTED} scale={scale}");
    let cases: [(&str, String, &str, &str); 12] = [
        (
            "turned and scaled",
            "position=300,200,0 anchor_point=10,20,0 rotation=30 scale=150,150,100".into(),
            CHILD,
            "position=192.1367,68.8034,0 rotation=-20 scale=53.3333,80,100",
        ),
        (
            "slanting",
            "position=300,200,0 rotation=30 scale=200,50,100".into(),
            "position=500,400,0 rotation=20",
            "rotation=-46.5868 scale=107.1026,93.3684,100",
        ),
        (
            "mirrored",
            "position=300,200,0 rotation=15 scale=-100,100,100".into(),
            CHILD,
            "rotation=5 scale=-80,120,100",
        ),
        (
            "mirrored in y",
            "position=300,200,0 rotation=15 scale=100,-100,100".into(),
            CHILD,
            "rotation=-175 scale=-80,120,100",
        ),
        (
            "squashed flat",
            "position=300,200,0 scale=0,100,100".into(),
            CHILD,
            CHILD,
        ),
        (
            "3D",
            three("150,150,150"),
            CHILD_3D,
            "position=122.0707,-136.8853,40.0307 rotation=25 rotation_x=5 rotation_y=15 \
             orientation=346.4564,359.0639,261.9830 scale=53.3333,80,66.6667",
        ),
        (
            "3D and slanting",
            three("200,50,100"),
            CHILD_3D,
            "position=94.0531,-450.6559,57.5460 rotation=25 \
             orientation=1.8011,3.1841,266.4403 scale=115.3660,67.2221,123.7888",
        ),
        (
            "3D and mirrored",
            three("-100,100,100"),
            CHILD_3D,
            "orientation=166.4564,359.0639,261.9830 scale=-80,-120,-100",
        ),
        (
            "2D in a 3D one",
            three("150,150,150"),
            CHILD,
            "position=197.8443,36.4342,0 rotation=-30 scale=53.3333,80,100",
        ),
        (
            "3D in a 2D one",
            "position=300,200,0 anchor_point=10,20,0 rotation=30 scale=150,150,100".into(),
            CHILD_3D,
            "position=192.1367,68.8034,-20 orientation=10.3141,17.2294,328.4333 \
             scale=53.3333,80,66.6667",
        ),
        (
            "a camera that looks at a point",
            three("150,150,150"),
            "camera position=500,200,-900 point_of_interest=400,300,0",
            "position=-28.7006,-438.0072,-450.6539 \
             point_of_interest=65.8198,-62.1058,16.9494 orientation=0,0,0",
        ),
        (
            "a camera that does not",
            three("150,150,150"),
            "camera one_node position=500,200,-900 rotation_y=12",
            "position=-28.7006,-438.0072,-450.6539 rotation_y=12 \
             orientation=326.6493,1.8534,262.1432",
        ),
    ];
    let mut fx = Fx::new();
    let comp = fx.comp();
    let make = |fx: &mut Fx, what: &str| {
        let kind = match what.starts_with("camera") {
            true => "camera",
            false => "solid",
        };
        let layer = fx.layer(&comp, kind, json!({}));
        for part in what.split_whitespace() {
            let (attr, value) = match part.split_once('=') {
                Some((attr, v)) => {
                    let n: Vec<f64> = v.split(',').map(|n| n.parse().unwrap()).collect();
                    let value = match n[..] {
                        [x, y, z] => Value::Vec3([x, y, z]),
                        _ => Value::Float(n[0]),
                    };
                    (format!("transform:{attr}"), value)
                }
                None if part == "three_d" => (part.to_owned(), Value::Bool(true)),
                None if part == "one_node" => ("auto_orient".to_owned(), Value::Enum("off".into())),
                None => continue,
            };
            fx.run(
                "attr.set",
                json!({"path": layer, "attr": attr, "value": value}),
            );
        }
        layer
    };
    for (name, parent, child, after) in cases {
        let (parent, layer) = (make(&mut fx, &parent), make(&mut fx, child));
        fx.run(
            "layer.set_parent",
            json!({"layers": [layer], "parent": parent}),
        );
        let want = make(&mut fx, after);
        for part in after.split_whitespace().filter(|p| p.contains('=')) {
            let attr = format!("transform:{}", part.split_once('=').unwrap().0);
            let [got, want] = [&layer, &want].map(|l| match fx.value(l, &attr) {
                Some(Value::Vec3(v)) => v,
                Some(Value::Float(v)) => [v, 0.0, 0.0],
                other => panic!("{name}: {attr} is {other:?}"),
            });
            let off = got.iter().zip(want).map(|(a, b)| (a - b).abs());
            assert!(
                off.fold(0.0, f64::max) < 2e-3,
                "{name}: {attr} {got:?}, in AE {want:?}"
            );
        }
    }
}

/// Keyframes: each scale goes by the rotation at its time, X and Y Position by
/// each other (AE 26.2.1).
#[test]
fn a_new_parent_changes_keyframes_as_in_ae() {
    let mut fx = Fx::new();
    let comp = fx.comp();
    let set = |fx: &mut Fx, l: &PrimPath, attr: &str, v: Value| {
        fx.run("attr.set", json!({"path": l, "attr": attr, "value": v}));
    };
    let key = |fx: &mut Fx, l: &PrimPath, attr: &str, t: i64, v: Value| {
        if t == 0 {
            let params = json!({"path": l, "attr": attr, "animated": true, "time": 0});
            fx.run("attr.set_animated", params);
        }
        let params = json!({"path": l, "attr": attr, "time": t * SEC, "value": v});
        fx.run("attr.set_at", params);
    };
    let parent = fx.layer(&comp, "null", json!({}));
    set(
        &mut fx,
        &parent,
        "transform:anchor_point",
        Value::Vec3([0.0; 3]),
    );
    set(
        &mut fx,
        &parent,
        "transform:position",
        Value::Vec3([300.0, 200.0, 0.0]),
    );
    set(&mut fx, &parent, "transform:rotation", Value::Float(30.0));
    set(
        &mut fx,
        &parent,
        "transform:scale",
        Value::Vec3([200.0, 50.0, 100.0]),
    );
    let l = fx.layer(&comp, "solid", json!({}));
    for (t, r, s) in [(0, 20.0, [100.0; 3]), (1, 70.0, [80.0, 120.0, 100.0])] {
        key(&mut fx, &l, "transform:rotation", t, Value::Float(r));
        key(&mut fx, &l, "transform:scale", t, Value::Vec3(s));
    }
    fx.run("layer.set_parent", json!({"layers": [l], "parent": parent}));
    let keys = |fx: &Fx, l: &PrimPath, attr: &str| -> Vec<Vec<f64>> {
        let spec = query::attr_spec(&fx.stage, l, attr).unwrap();
        let values = spec.keyframes.values().map(|k| match &k.value {
            Value::Vec3(v) => v.to_vec(),
            v => vec![v.as_f64().unwrap()],
        });
        values.collect()
    };
    let close = |got: Vec<Vec<f64>>, want: &[&[f64]]| {
        let same = |a: &Vec<f64>, b: &&[f64]| a.iter().zip(*b).all(|(a, b)| (a - b).abs() < 2e-3);
        assert!(
            got.len() == want.len() && got.iter().zip(want).all(|(a, b)| same(a, b)),
            "{got:?}"
        );
    };
    close(
        keys(&fx, &l, "transform:rotation"),
        &[&[-46.5868], &[3.4132]],
    );
    close(
        keys(&fx, &l, "transform:scale"),
        &[&[107.1026, 93.3684, 100.0], &[75.1536, 127.7385, 100.0]],
    );
    // The parent of the first case above; X keyed at 0 and 1 s, Y at 0 and 2 s.
    set(
        &mut fx,
        &parent,
        "transform:anchor_point",
        Value::Vec3([10.0, 20.0, 0.0]),
    );
    set(
        &mut fx,
        &parent,
        "transform:scale",
        Value::Vec3([150.0, 150.0, 100.0]),
    );
    let l = fx.layer(&comp, "solid", json!({}));
    fx.run(
        "transform.separate_dimensions",
        json!({"layers": [l], "separated": true}),
    );
    for (attr, t, v) in [
        ("x", 0, 500.0),
        ("x", 1, 100.0),
        ("y", 0, 400.0),
        ("y", 2, 50.0),
    ] {
        key(
            &mut fx,
            &l,
            &format!("transform:position_{attr}"),
            t,
            Value::Float(v),
        );
    }
    fx.run("layer.set_parent", json!({"layers": [l], "parent": parent}));
    close(
        keys(&fx, &l, "transform:position_x"),
        &[&[192.1367], &[-97.1367]],
    );
    close(
        keys(&fx, &l, "transform:position_y"),
        &[&[68.8034], &[0.0641]],
    );
}

/// 3D turned off: what only a 3D layer has is gone (AE 26.2.1), not kept for
/// the next time.
#[test]
fn a_layer_no_longer_3d_loses_its_depth() {
    let mut fx = Fx::new();
    let comp = fx.comp();
    let l = fx.layer(&comp, "solid", json!({}));
    let switch = |fx: &mut Fx, on: bool| {
        let params = json!({"layers": [l], "attr": "three_d", "value": Value::Bool(on)});
        fx.run("layer.set_attr", params);
    };
    switch(&mut fx, true);
    for (attr, v) in [
        ("transform:position", Value::Vec3([500.0, 400.0, -30.0])),
        ("transform:anchor_point", Value::Vec3([10.0, 20.0, 30.0])),
        ("transform:scale", Value::Vec3([80.0, 120.0, 70.0])),
        ("transform:orientation", Value::Vec3([0.0, 20.0, 0.0])),
        ("transform:rotation_y", Value::Float(15.0)),
        ("transform:rotation", Value::Float(25.0)),
        ("material:ambient", Value::Float(40.0)),
    ] {
        fx.run("attr.set", json!({"path": l, "attr": attr, "value": v}));
    }
    let animated = json!({"path": l, "attr": "transform:rotation_x", "animated": true, "time": 0});
    fx.run("attr.set_animated", animated);
    let key = json!({"path": l, "attr": "transform:rotation_x", "time": SEC, "value": Value::Float(50.0)});
    fx.run("attr.set_at", key);
    switch(&mut fx, false);
    switch(&mut fx, true);
    let vec = |attr: &str| fx.value(&l, attr);
    assert_eq!(
        vec("transform:position"),
        Some(Value::Vec3([500.0, 400.0, 0.0]))
    );
    assert_eq!(
        vec("transform:anchor_point"),
        Some(Value::Vec3([10.0, 20.0, 0.0]))
    );
    assert_eq!(
        vec("transform:scale"),
        Some(Value::Vec3([80.0, 120.0, 100.0]))
    );
    assert_eq!(vec("transform:rotation"), Some(Value::Float(25.0)));
    let view = fx.stage.prim(&l).unwrap();
    for gone in [
        "transform:orientation",
        "transform:rotation_x",
        "transform:rotation_y",
        "material:ambient",
    ] {
        assert!(view.attr(gone).is_none(), "{gone}");
    }
}

/// Null P > solid C > solid G, matte M over C: what each command makes of the
/// links between them, and where the layers are, as in AE 26.2.1.
#[test]
fn copies_and_removals_keep_layers_linked_and_in_place_as_in_ae() {
    struct Chain {
        fx: Fx,
        comp: PrimPath,
        p: PrimPath,
        c: PrimPath,
        g: PrimPath,
    }
    let chain = || {
        let mut fx = Fx::new();
        let comp = fx.comp();
        let [g, m, c, p] = {
            let mut make = |kind: &str| fx.layer(&comp, kind, json!({"size": [200, 100]}));
            let [p, c, m, g] = ["null", "solid", "solid", "solid"].map(&mut make);
            [g, m, c, p]
        };
        let numbers = [
            (&p, [300.0, 200.0, 0.0], 30.0, [150.0, 150.0, 100.0]),
            (&c, [500.0, 400.0, 0.0], 10.0, [80.0, 120.0, 100.0]),
            (&g, [30.0, 40.0, 0.0], 5.0, [100.0; 3]),
        ];
        for (l, position, rotation, scale) in numbers {
            for (attr, v) in [
                ("position", Value::Vec3(position)),
                ("rotation", Value::Float(rotation)),
                ("scale", Value::Vec3(scale)),
            ] {
                let attr = format!("transform:{attr}");
                fx.run("attr.set", json!({"path": l, "attr": attr, "value": v}));
            }
        }
        for (l, parent) in [(&c, &p), (&g, &c)] {
            let params = json!({"layers": [l], "parent": parent, "keep_transform": false});
            fx.run("layer.set_parent", params);
        }
        let matte = json!({"layers": [c], "matte": "alpha", "source": m});
        fx.run("layer.set_track_matte", matte);
        Chain { fx, comp, p, c, g }
    };
    let link = |fx: &Fx, l: &PrimPath, attr: &str| match fx.stage.prim(l).unwrap().value(attr) {
        Some(Value::PrimRef(p)) if fx.stage.has_prim(p) => Some(p.clone()),
        _ => None,
    };
    let world = |fx: &Fx, comp: &PrimPath, l: &PrimPath| {
        let e = bae_anim::evaluate_comp(&fx.stage, comp, Time::ZERO).unwrap();
        e.layer(l).unwrap().world_matrix
    };
    // Where its anchor point is: what a slant cannot move.
    let place = |fx: &Fx, comp: &PrimPath, l: &PrimPath| {
        world(fx, comp, l).transform_point3(DVec3::new(100.0, 50.0, 0.0))
    };
    let paths = |out: &Json| -> Vec<PrimPath> {
        let all = out["paths"].as_array().unwrap().iter();
        all.map(|v| p(v.as_str().unwrap())).collect()
    };

    // Duplicated or split together, copies are linked to copies.
    for (id, extra) in [
        ("layer.duplicate", json!({})),
        ("layer.split", json!({"time": SEC})),
    ] {
        let Chain { mut fx, p, c, .. } = chain();
        let m = link(&fx, &c, "track_matte_layer").unwrap();
        let mut params = json!({"layers": [p, c, m]});
        params
            .as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        let new = paths(&fx.run(id, params));
        assert_eq!(link(&fx, &new[1], "parent").as_ref(), Some(&new[0]), "{id}");
        assert_eq!(
            link(&fx, &new[1], "track_matte_layer").as_ref(),
            Some(&new[2]),
            "{id}"
        );
        assert_eq!(link(&fx, &c, "parent"), Some(p), "{id}");
        // Alone it keeps the original's.
        let mut params = json!({"layers": [c]});
        params
            .as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        if id == "layer.duplicate" {
            let new = paths(&fx.run(id, params));
            assert_eq!(link(&fx, &new[0], "parent"), link(&fx, &c, "parent"));
        }
    }

    // The layer between them deleted: G goes to P, where it was.
    let Chain {
        mut fx,
        comp,
        p,
        c,
        g,
    } = chain();
    let before = place(&fx, &comp, &g);
    fx.run("layer.delete", json!({"layers": [c]}));
    assert_eq!(link(&fx, &g, "parent"), Some(p));
    assert!(place(&fx, &comp, &g).abs_diff_eq(before, 1e-6));

    // Pre-composed alone, C's child gets the new layer.
    let Chain {
        mut fx, comp, c, g, ..
    } = chain();
    let before = place(&fx, &comp, &g);
    let out = fx.run("layer.precompose", json!({"layers": [c], "name": "Pre"}));
    let layer = out["layer"].as_str().map(PrimPath::new).unwrap().unwrap();
    assert_eq!(link(&fx, &g, "parent"), Some(layer));
    assert!(place(&fx, &comp, &g).abs_diff_eq(before, 1e-6));

    // Pasted without its parent, in the same comp or another, C has none and
    // lies where it did.
    let Chain {
        mut fx, comp, p, c, ..
    } = chain();
    let before = world(&fx, &comp, &c);
    let other = fx.comp();
    let copied = bae_motion::copy_layers(&fx.stage, std::slice::from_ref(&c), Time::ZERO);
    for into in [&comp, &other] {
        let new = paths(&fx.run("layer.paste", json!({"comp": into, "layers": copied})));
        assert_eq!(link(&fx, &new[0], "parent"), None);
        assert!(world(&fx, into, &new[0]).abs_diff_eq(before, 1e-6));
        assert_eq!(
            fx.value(&new[0], "transform:rotation"),
            Some(Value::Float(40.0))
        );
    }
    // With it, it keeps to the copy.
    let copied = bae_motion::copy_layers(&fx.stage, &[p, c], Time::ZERO);
    let new = paths(&fx.run("layer.paste", json!({"comp": other, "layers": copied})));
    assert_eq!(link(&fx, &new[1], "parent").as_ref(), Some(&new[0]));
    let position = fx.value(&new[1], "transform:position");
    assert_eq!(position, Some(Value::Vec3([500.0, 400.0, 0.0])));
}

/// Two layers of one name are pasted again after one of their copies was
/// deleted (this failed: the second copy's place was taken), and numbered on.
#[test]
fn layers_of_one_name_are_pasted_again() {
    let paths = |out: &serde_json::Value| -> Vec<PrimPath> {
        serde_json::from_value(out["paths"].clone()).unwrap()
    };
    let mut fx = Fx::new();
    let comp = fx.comp();
    let names = |fx: &Fx, new: &[PrimPath]| -> Vec<String> {
        let name = |l| query::display_name_of(&fx.stage, l);
        new.iter().map(name).collect()
    };
    for (kind, first, second) in [
        ("solid", ["Shot 2", "Shot 3"], ["Shot 2", "Shot 4"]),
        ("null", ["Shot 5", "Shot 6"], ["Shot 5", "Shot 7"]),
    ] {
        let two = [0; 2].map(|_| fx.layer(&comp, kind, json!({})));
        for l in &two {
            let name = json!({"type": "string", "value": "Shot"});
            fx.run(
                "attr.set",
                json!({"path": l, "attr": "name", "value": name}),
            );
        }
        let copied = bae_motion::copy_layers(&fx.stage, &two, Time::ZERO);
        let paste = json!({"comp": comp, "layers": copied});
        let new = paths(&fx.run("layer.paste", paste.clone()));
        assert_eq!(names(&fx, &new), first);
        fx.run("layer.delete", json!({"layers": [new[0]]}));
        let new = paths(&fx.run("layer.paste", paste));
        assert_eq!(names(&fx, &new), second);
    }
    // Still named after their solid, copies keep the name.
    let comp = fx.comp();
    let solid = fx.layer(&comp, "solid", json!({}));
    let mut two = paths(&fx.run("layer.duplicate", json!({"layers": [solid]})));
    two.push(solid);
    let copied = bae_motion::copy_layers(&fx.stage, &two, Time::ZERO);
    let paste = json!({"comp": comp, "layers": copied});
    let new = paths(&fx.run("layer.paste", paste.clone()));
    fx.run("layer.delete", json!({"layers": [new[0]]}));
    let new = paths(&fx.run("layer.paste", paste));
    let name = names(&fx, &two[..1]);
    assert_eq!(names(&fx, &new), [name.clone(), name].concat());
}

/// A circle of parents (left by two people editing at once) is deleted like
/// anything else.
#[test]
fn a_circle_of_parents_can_be_deleted() {
    let mut fx = Fx::new();
    let comp = fx.comp();
    let [a, b, child] = [0; 3].map(|_| fx.layer(&comp, "null", json!({})));
    for (layer, parent) in [(&a, &b), (&b, &a), (&child, &a)] {
        let op = bae_model::Op::SetValue {
            path: layer.clone(),
            attr: "parent".into(),
            value: Some(Value::PrimRef(parent.clone())),
        };
        fx.stage
            .transact(&fx.author, "Parent", |tx| tx.apply(op))
            .unwrap();
    }
    fx.run("layer.delete", json!({"layers": [a, b]}));
    assert!(!fx.stage.has_prim(&a) && !fx.stage.has_prim(&b));
    assert_eq!(fx.value(&child, "parent"), None);
}

/// Liquify pushed at one second, with a keyframe at 0 where nothing was: it goes from
/// one to the other, as in AE. (Without a mesh there the first stayed to the end.)
#[test]
fn liquify_moves_from_where_nothing_was_pushed() {
    let mut fx = Fx::new();
    let defs = std::sync::Arc::new(bae_app::Registry::<bae_model::EffectDef>::new());
    let mesh = bae_model::EffectParamDef {
        id: 14,
        name: "Distortion Mesh".into(),
        match_name: None,
        kind: bae_model::ParamKind::CurvePoints,
        default: Some(Value::FloatList(Vec::new())),
        flags: Default::default(),
    };
    let def = bae_model::EffectDef {
        match_name: "ADBE LIQUIFY".into(),
        name: "Liquify".into(),
        category: String::new(),
        plugin: None,
        params: vec![mesh],
        thread_safe: true,
        gpu: false,
    };
    let owner = bae_app::Owner::plugin("test");
    defs.register(owner, "liquify".to_owned(), def).unwrap();
    bae_motion::effect::register_effect_commands(&mut fx.reg, defs);
    let comp = fx.comp();
    let layer = fx.layer(&comp, "solid", json!({}));
    let made = fx.run(
        "effect.apply",
        json!({"layers": [layer], "match_name": "ADBE LIQUIFY"}),
    );
    let effect = p(made["effects"][0].as_str().unwrap());
    let attr = "param:0014";
    let on = json!({"path": effect, "attr": attr, "animated": true, "time": 0});
    fx.run("attr.set_animated", on);
    let pushed = [2., 1., 8., 0., 0., 4., -6., 0., 2.];
    let push = json!({"path": effect, "attr": attr, "time": SEC, "value": Value::FloatList(pushed.to_vec())});
    fx.run("attr.set_at", push);
    let at = |time| query::sample_attr(&fx.stage, &effect, attr, Time::from_flicks(time));
    let half = [2., 1., 8., 0., 0., 2., -3., 0., 1.];
    assert_eq!(at(SEC / 2), Some(Value::FloatList(half.to_vec())));
    let still = [2., 1., 8., 0., 0., 0., 0., 0., 0.];
    assert_eq!(at(0), Some(Value::FloatList(still.to_vec())));
}

/// Keylight's Screen Balance follows the Screen Colour: 95 for blue, 50 for the
/// others, whatever it was (AE 26.2.1), in the same undo step.
#[test]
fn keylights_balance_follows_its_screen_colour() {
    let mut fx = Fx::new();
    let defs = std::sync::Arc::new(bae_app::Registry::<bae_model::EffectDef>::new());
    for (id, name) in [("keylight", "Keylight 906"), ("other", "Other")] {
        let def = bae_model::EffectDef {
            match_name: name.into(),
            name: name.into(),
            category: String::new(),
            plugin: None,
            params: Vec::new(),
            thread_safe: true,
            gpu: false,
        };
        let owner = bae_app::Owner::plugin("test");
        defs.register(owner, id.to_owned(), def).unwrap();
    }
    bae_motion::effect::register_effect_commands(&mut fx.reg, defs);
    let comp = fx.comp();
    let layer = fx.layer(&comp, "solid", json!({}));
    let start = json!({"param:0006": Value::Float(33.)});
    let preset = json!([
        {"match_name": "Keylight 906", "values": start},
        {"match_name": "Other", "values": start},
    ]);
    let out = fx.run(
        "effect.apply_preset",
        json!({"layers": [layer], "time": 0, "effects": preset}),
    );
    let [keylight, other] = [0, 1].map(|i| p(out["effects"][i].as_str().unwrap()));
    let edit = |path: &PrimPath, color: [f64; 4]| json!({"path": path, "attr": "param:0004", "time": 0, "value": Value::Color(color)});
    let balance = |fx: &Fx, path: &PrimPath| fx.value(path, "param:0006");
    for (color, want) in [
        ([0.3, 0.1, 0.7, 1.], 95.),
        ([0., 1., 1., 1.], 50.),
        ([0., 0., 1., 1.], 95.),
        ([0.2, 0.8, 0.3, 1.], 50.),
    ] {
        fx.run("attr.set_at", edit(&keylight, color));
        assert_eq!(balance(&fx, &keylight), Some(Value::Float(want)));
    }
    fx.run("attr.set_at", edit(&other, [0., 0., 1., 1.]));
    assert_eq!(balance(&fx, &other), Some(Value::Float(33.)));
    // As a drag shows it before it ends, and undone at once.
    let blue = serde_json::from_value(edit(&keylight, [0., 0., 1., 1.])).unwrap();
    let shown = bae_motion::keys::specs_with_edits(&fx.stage, vec![blue], false);
    assert_eq!(shown[1].1, "param:0006");
    assert_eq!(shown[1].2.value, Some(Value::Float(95.)));
    fx.run(
        "attr.set_many",
        json!({"edits": [edit(&keylight, [0., 0., 1., 1.])]}),
    );
    assert_eq!(balance(&fx, &keylight), Some(Value::Float(95.)));
    fx.stage.undo(&fx.author).unwrap();
    assert_eq!(balance(&fx, &keylight), Some(Value::Float(50.)));
}

/// What a plug-in keeps besides its parameters (`state`) goes wherever its
/// effect goes: a copy, another layer, both halves of a split layer, a preset,
/// a saved project. Undo brings it back.
#[test]
fn what_a_plug_in_keeps_goes_with_its_effect() {
    let mut fx = Fx::new();
    let defs = std::sync::Arc::new(bae_app::Registry::<bae_model::EffectDef>::new());
    let def = bae_model::EffectDef {
        match_name: "Plugin/Scene".into(),
        name: "Scene".into(),
        category: String::new(),
        plugin: None,
        params: Vec::new(),
        thread_safe: true,
        gpu: false,
    };
    let owner = bae_app::Owner::plugin("test");
    defs.register(owner, "plugin/scene".to_owned(), def)
        .unwrap();
    bae_motion::effect::register_effect_commands(&mut fx.reg, defs);
    let comp = fx.comp();
    let layer = fx.layer(&comp, "solid", json!({}));
    let other = fx.layer(&comp, "solid", json!({}));
    let state = Value::Bytes((0..=255).collect::<Vec<u8>>().into());
    // As an AE preset brings it.
    let preset = json!([{"match_name": "Plugin/Scene", "values": {"state": state}}]);
    let out = fx.run(
        "effect.apply_preset",
        json!({"layers": [layer], "time": 0, "effects": preset}),
    );
    let effect = p(out["effects"][0].as_str().unwrap());
    let keeps = |fx: &Fx, layer: &PrimPath| -> Vec<Option<Value>> {
        let effects = bae_motion::effect::effects_of(&fx.stage, layer);
        effects.iter().map(|e| fx.value(e, "state")).collect()
    };
    let one = vec![Some(state.clone())];
    assert_eq!(keeps(&fx, &layer), one);

    fx.run("effect.duplicate", json!({"effects": [effect]}));
    assert_eq!(keeps(&fx, &layer), [one.clone(), one.clone()].concat());
    fx.stage.undo(&fx.author).unwrap();

    let sublayer = fx.stage.sublayers().next().unwrap();
    let tree = sublayer.subtree(&effect).unwrap();
    fx.run(
        "effect.paste",
        json!({"layers": [other], "effects": [tree]}),
    );
    assert_eq!(keeps(&fx, &other), one);

    let out = fx.run("layer.duplicate", json!({"layers": [layer]}));
    assert_eq!(keeps(&fx, &p(out["paths"][0].as_str().unwrap())), one);
    let out = fx.run("layer.split", json!({"layers": [layer], "time": 4 * SEC}));
    assert_eq!(keeps(&fx, &p(out["paths"][0].as_str().unwrap())), one);
    assert_eq!(keeps(&fx, &layer), one);

    fx.run(
        "attr.set",
        json!({"path": effect, "attr": "state", "value": {"type": "bytes", "value": "AAA="}}),
    );
    assert_ne!(keeps(&fx, &layer), one);
    fx.stage.undo(&fx.author).unwrap();
    assert_eq!(keeps(&fx, &layer), one);
}

/// Footage without a picture (a WAV) makes an audio layer whoever asks for
/// a footage layer; as footage it would show colour bars.
#[test]
fn footage_with_sound_only_is_an_audio_layer() {
    let dir = tempfile::tempdir().unwrap();
    let mut fx = Fx::new();
    let comp = p(fx.run("comp.create", json!({}))["path"].as_str().unwrap());
    let mut kind = |name: &str, video: bool| {
        let file = dir.path().join(name);
        std::fs::write(&file, name).unwrap();
        let out = fx.run(
            "item.import",
            json!({"files": [{"path": file, "attrs": {
                "has_video": {"type": "bool", "value": video},
                "has_audio": {"type": "bool", "value": true}}}]}),
        );
        let layer = fx.run(
            "layer.create",
            json!({"comp": comp, "kind": "footage", "source": out["items"][0]}),
        );
        fx.value(&p(layer["path"].as_str().unwrap()), "kind")
    };
    assert_eq!(kind("beat.wav", false), Some(Value::Enum("audio".into())));
    assert_eq!(kind("take.mov", true), Some(Value::Enum("footage".into())));
}

/// An AE preset's points and positions are as wide on the screen in a layer or
/// comp of other pixels, a point with an expression a fraction of the layer,
/// and only a 3D layer turns about X (AE 26.2.1).
#[test]
fn applying_a_preset_fits_its_points_to_the_layer() {
    use bae_model::effect::{EffectDef, EffectParamDef, ParamKind};
    let mut fx = Fx::new();
    let defs = std::sync::Arc::new(bae_app::Registry::<EffectDef>::new());
    bae_motion::effect::register_effect_commands(&mut fx.reg, defs.clone());
    let comp = fx.comp();
    let color = json!([1.0, 0.0, 0.0, 1.0]);
    let solid = fx.layer(&comp, "solid", json!({"color": color, "size": [400, 220]}));
    let point = |id| EffectParamDef {
        id,
        name: format!("Point {id}"),
        match_name: None,
        kind: ParamKind::Point,
        default: None,
        flags: Default::default(),
    };
    let def = EffectDef {
        match_name: "Pseudo/points".into(),
        name: "Points".into(),
        category: String::new(),
        plugin: None,
        params: vec![point(1), point(2)],
        thread_safe: true,
        gpu: false,
    };
    let out = fx.run(
        "effect.apply_preset",
        json!({
            "layers": [solid],
            "effects": [{
                "match_name": "Pseudo/points",
                "definition": def,
                "values": {"param:0001": Value::Vec2([360.0, 121.5]), "param:0002": Value::Vec2([0.5, 0.25])},
                "expressions": {"param:0002": "value"},
                "fractions": ["param:0002"],
                "pixel_aspect": 0.9,
            }],
            "properties": [
                {"attr": "transform:position", "value": Value::Vec3([528.0, 130.0, 0.0]), "pixel_aspect": 0.9},
                {"attr": "transform:rotation_x", "value": Value::Float(-90.0)},
                {"attr": "text:per_char_3d", "value": Value::Bool(true)},
            ],
        }),
    );
    let effect = p(out["effects"][0].as_str().unwrap());
    assert_eq!(
        fx.value(&effect, "param:0001"),
        Some(Value::Vec2([324.0, 121.5]))
    );
    assert_eq!(
        fx.value(&effect, "param:0002"),
        Some(Value::Vec2([200.0, 55.0]))
    );
    assert_eq!(
        fx.value(&solid, "transform:position"),
        Some(Value::Vec3([475.2, 130.0, 0.0]))
    );
    assert_eq!(
        fx.value(&solid, "transform:rotation_x"),
        Some(Value::Float(0.0))
    );
    assert_ne!(fx.value(&solid, "three_d"), Some(Value::Bool(true)));
}

/// Saved, opened again and duplicated, twice over: each layer keeps its id (`layer.id` in
/// scripts) and each copy gets the next new one.
#[test]
fn duplicating_in_a_project_opened_again_gives_the_copy_the_new_id() {
    let folder = tempfile::tempdir().unwrap();
    let file = folder.path().join("Film.baez");
    let mut f = Fx::new();
    let comp = f.comp();
    for _ in 0..3 {
        f.layer(&comp, "solid", json!({}));
    }
    let mut ids = f.stage.ae_ids();
    let mut project = bae_model::Project::from_stage(f.stage);
    project.save_as(&file).unwrap();
    for _ in 0..2 {
        f.stage = bae_model::Project::open(&file).unwrap().stage;
        assert_eq!(f.stage.ae_ids(), ids, "after opening");
        for original in query::comp_layers(&f.stage, &comp) {
            let out = f.run("layer.duplicate", json!({"layers": [original]}));
            let copy = p(out["paths"][0].as_str().unwrap());
            let last = ids.values().max().unwrap();
            let mut with_copy = (*ids).clone();
            with_copy.insert(copy, last + 1);
            ids = with_copy.into();
            assert_eq!(f.stage.ae_ids(), ids, "a copy of {original}");
        }
        project = bae_model::Project::from_stage(f.stage);
        project.save_as(&file).unwrap();
        f.stage = Stage::new();
    }
}

/// AE 26.2.1 with the preference Switches Affect Nested Comps on: Enable Motion Blur and Enable
/// Frame Blending are written to every comp in the comp, at any depth, the hidden and locked
/// layers' too, and on through one that has the value already; the comps' own shy switches stay.
#[test]
fn a_comps_switches_reach_the_comps_in_it() {
    let mut f = Fx::new();
    let comps: Vec<PrimPath> = (0..4).map(|_| f.comp()).collect();
    let [outer, middle, inner, other] = [0, 1, 2, 3].map(|i| comps[i].clone());
    let hidden = f.layer(&outer, "pre_comp", json!({"source": middle}));
    f.layer(&middle, "pre_comp", json!({"source": inner}));
    f.layer(&middle, "pre_comp", json!({"source": inner}));
    for (attr, on) in [("enabled", false), ("locked", true)] {
        let value = json!({"type": "bool", "value": on});
        f.run(
            "attr.set",
            json!({"path": hidden, "attr": attr, "value": value}),
        );
    }
    let set = |f: &mut Fx, comp: &PrimPath, switch: &str, on: bool, nested: bool| {
        let params = json!({"comp": comp, "switch": switch, "on": on, "nested": nested});
        f.run("comp.set_switch", params);
    };
    let on = |f: &Fx, attr: &str| -> String {
        let has = |c: &PrimPath| {
            let v = f.stage.prim(c).unwrap().value(attr);
            v.and_then(|v| v.as_bool()).unwrap_or(false)
        };
        comps
            .iter()
            .map(|c| if has(c) { '1' } else { '0' })
            .collect()
    };
    for attr in ["motion_blur", "frame_blending"] {
        set(&mut f, &outer, attr, true, true);
        assert_eq!(on(&f, attr), "1110", "{attr}");
        // One step.
        f.stage.undo(&f.author).unwrap();
        assert_eq!(on(&f, attr), "0000", "{attr}");
        // The middle one has it already.
        set(&mut f, &middle, attr, true, false);
        assert_eq!(on(&f, attr), "0100", "{attr}");
        set(&mut f, &outer, attr, true, true);
        assert_eq!(on(&f, attr), "1110", "{attr}");
        // Nothing to set, nothing set.
        set(&mut f, &inner, attr, false, true);
        let before = f.stage.revision();
        set(&mut f, &outer, attr, true, true);
        assert_eq!(
            (on(&f, attr).as_str(), f.stage.revision()),
            ("1100", before)
        );
        set(&mut f, &outer, attr, false, false);
        assert_eq!(on(&f, attr), "0100", "{attr}: the preference is off");
    }
    set(&mut f, &outer, "hide_shy_layers", true, true);
    assert_eq!(on(&f, "hide_shy_layers"), "1000");
    set(&mut f, &outer, "draft_3d", true, true);
    assert_eq!(on(&f, "draft_3d"), "1000");
    let layer = json!({"comp": hidden, "switch": "motion_blur", "on": true});
    assert!(f.try_run("comp.set_switch", layer).is_err());
    assert_eq!(on(&f, "motion_blur"), "0100", "{other}");
}

/// A working space is one of those BAE has, by its whole name; one an AE project
/// brought is kept when the other settings change.
#[test]
fn a_working_space_is_one_of_those_there_are() {
    let mut f = Fx::new();
    let space = |name: &str| json!({"working_space": name});
    let settings = p(bae_motion::project_settings::PROJECT);
    for name in bae_motion::project_settings::WORKING_SPACES {
        f.run("project.set_settings", space(name));
        assert_eq!(
            f.value(&settings, "working_space"),
            Some(Value::String(name.into()))
        );
    }
    assert!(
        f.try_run("project.set_settings", space("Rec.709 gamma 2.4"))
            .is_err()
    );
    let brought = Value::String("Rec.2100 PQ W203".into());
    let brought = json!({"path": settings, "attr": "working_space", "value": brought});
    f.run("attr.set", brought);
    let all = json!({"working_space": "Rec.2100 PQ W203", "linearize": true});
    f.run("project.set_settings", all);
}

/// A keyframe is set by writing those that change, not all of them. What the attribute
/// becomes is what it does when it is worked out as a whole, whatever its keyframes are:
/// automatic in time or in space, roving, first, last, or there already.
#[test]
fn one_keyframe_set_leaves_what_the_whole_attribute_becomes() {
    use bae_model::{Keyframe, KeyframeFlags, Op};
    let mut random = 7_u64;
    let mut next = |below: u64| {
        random = random
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1);
        (random >> 33) % below
    };
    for name in ["rotation", "position", "scale", "orientation"] {
        let attr = format!("transform:{name}");
        let mut f = Fx::new();
        let comp = f.comp();
        let layer = f.layer(&comp, "solid", json!({}));
        f.run(
            "attr.set_animated",
            json!({"path": layer, "attr": attr, "animated": true, "time": Time(SEC)}),
        );
        for step in 0..400 {
            let time = Time(SEC / 10 * next(60) as i64);
            let value = match name {
                "rotation" => Value::Float(next(100) as f64),
                _ => Value::Vec3([next(100) as f64, next(100) as f64, next(100) as f64]),
            };
            // Now and then one gets options of its own, the others being brought up to
            // date with it.
            if step % 7 == 3 {
                let mut spec = query::attr_spec(&f.stage, &layer, &attr).unwrap().clone();
                let flags = KeyframeFlags {
                    temporal_auto_bezier: next(2) == 0,
                    spatial_auto_bezier: name == "position" && next(2) == 0,
                    roving: name == "position" && step > 200 && next(4) == 0,
                    ..Default::default()
                };
                let key = Keyframe {
                    flags,
                    ..Keyframe::linear(value)
                };
                spec.keyframes.insert(time, key);
                let kind = bae_anim::schema::curve_kind(&attr, &spec);
                spec.keyframes = bae_anim::edit::update_auto_values(&spec.keyframes, kind);
                let (path, attr) = (layer.clone(), attr.clone());
                f.stage
                    .transact(&f.author, "options", |tx| {
                        let spec = Some(spec);
                        tx.apply(Op::SetAttr { path, attr, spec })
                    })
                    .unwrap();
                continue;
            }
            let whole = bae_motion::keys::spec_with_value_at(
                &f.stage,
                &layer,
                &attr,
                time,
                value.clone(),
                false,
            );
            f.run(
                "attr.set_at",
                json!({"path": layer, "attr": attr, "time": time, "value": value}),
            );
            let now = query::attr_spec(&f.stage, &layer, &attr).unwrap();
            assert_eq!(*now, whole, "{attr}, step {step}");
        }
        assert!(
            query::attr_spec(&f.stage, &layer, &attr)
                .unwrap()
                .keyframes
                .len()
                > 40
        );
    }
}
