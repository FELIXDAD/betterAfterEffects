//! `paint.add_stroke`: the first stroke adds the Paint effect, strokes keep the
//! brush settings, Write On animates End, and the evaluator sees the strokes.

use bae_model::effect::{EffectDef, EffectParamDef, ParamKind};
use bae_model::{AuthorId, CommandRegistry, PrimPath, PrimType, Stage, Time, Value};
use serde_json::{Value as Json, json};

fn run(reg: &CommandRegistry, stage: &mut Stage, id: &str, params: Json) -> Json {
    let author = AuthorId::new("user:test").unwrap();
    reg.execute(stage, &author, id, params)
        .unwrap_or_else(|e| panic!("{id}: {e}"))
        .output
}

fn p(v: &Json) -> PrimPath {
    PrimPath::new(v.as_str().unwrap()).unwrap()
}

#[test]
fn strokes_go_on_one_paint_effect_and_evaluate() {
    let mut reg = CommandRegistry::with_builtins();
    bae_motion::register_commands(&mut reg);
    let mut stage = Stage::new();
    let comp = p(&run(
        &reg,
        &mut stage,
        "comp.create",
        json!({"width": 640, "height": 360, "fps": 30}),
    )["path"]);
    let layer = p(&run(
        &reg,
        &mut stage,
        "layer.create",
        json!({"comp": comp, "kind": "solid"}),
    )["path"]);
    let sec = Time::from_seconds(1.0);
    let a = run(
        &reg,
        &mut stage,
        "paint.add_stroke",
        json!({"layer": layer, "points": [[10.0, 10.0], [50.0, 20.0]], "time": 0, "color": [1.0, 0.0, 0.0, 1.0], "diameter": 20.0}),
    );
    let b = run(
        &reg,
        &mut stage,
        "paint.add_stroke",
        json!({"layer": layer, "points": [[0.0, 0.0], [5.0, 5.0]], "time": sec.0,
               "duration": "write_on", "draw_time": sec.0}),
    );
    assert_eq!(a["effect"], b["effect"], "one Paint effect");
    let effect = p(&a["effect"]);
    assert_eq!(bae_motion::paint::strokes_of(&stage, &effect).len(), 2);
    let ev = bae_anim::evaluate_comp(&stage, &comp, Time::from_seconds(1.5)).unwrap();
    let fx = &ev.layer(&layer).unwrap().effects[0];
    assert_eq!(fx.match_name, bae_motion::paint::PAINT);
    let (first, second) = (&fx.children[0], &fx.children[1]);
    assert_eq!(first.get("name"), Some(&Value::String("Brush 1".into())));
    assert_eq!(first.get("diameter"), Some(&Value::Float(20.0)));
    assert_eq!(
        first.get("color"),
        Some(&Value::Color([1.0, 0.0, 0.0, 1.0]))
    );
    // Write On: End goes 0 → 100 % over the second it took to draw.
    assert_eq!(second.f64("end"), Some(50.0));
    // One stroke is one undo step: undo removes the second stroke only.
    stage.undo(&AuthorId::new("user:test").unwrap());
    assert_eq!(bae_motion::paint::strokes_of(&stage, &effect).len(), 1);
}

/// How fast a stroke was drawn stays with it: Write On goes by it.
#[test]
fn a_stroke_keeps_how_it_was_drawn() {
    let mut reg = CommandRegistry::with_builtins();
    bae_motion::register_commands(&mut reg);
    let mut stage = Stage::new();
    let comp = p(&run(&reg, &mut stage, "comp.create", json!({}))["path"]);
    let solid = json!({"comp": comp, "kind": "solid"});
    let layer = p(&run(&reg, &mut stage, "layer.create", solid)["path"]);
    let mut timing = |times: Json| {
        let points = [[0.0, 0.0], [10.0, 0.0], [20.0, 0.0]];
        let params = json!({"layer": layer, "points": points, "times": times, "time": 0});
        let out = run(&reg, &mut stage, "paint.add_stroke", params);
        let view = stage.prim(&p(&out["stroke"])).unwrap();
        view.value("timing").cloned()
    };
    let want = vec![0.0, 0.0, 0.75, 1.0, 1.0, 2.0];
    assert_eq!(timing(json!([0.0, 0.3, 0.4])), Some(Value::FloatList(want)));
    // Times of other points are left out.
    assert_eq!(timing(json!([0.0, 0.3])), None);
    assert_eq!(timing(json!([])), None);
}

fn paint_def(m: &str) -> Option<EffectDef> {
    (m == bae_motion::paint::PAINT).then(|| EffectDef {
        match_name: m.into(),
        name: "Paint".into(),
        category: String::new(),
        plugin: None,
        params: vec![EffectParamDef {
            id: 1,
            name: "Paint on Transparent".into(),
            match_name: None,
            kind: ParamKind::Checkbox,
            default: Some(Value::Bool(false)),
            flags: Default::default(),
        }],
        thread_safe: true,
        gpu: true,
    })
}

/// Strokes painted in BAE come back from the `.aep` it writes: every kind
/// (a Clone Stamp of another layer, another time, both Erasers) and a pen's
/// pressure. `BAE_PAINT_AEP_OUT` keeps the file for After Effects to open.
#[test]
fn strokes_round_trip_through_an_aep() {
    let registry = || {
        let mut reg = CommandRegistry::with_builtins();
        bae_motion::register_commands(&mut reg);
        bae_interop_ae::register_commands(&mut reg, std::sync::Arc::new(paint_def)).unwrap();
        reg
    };
    let reg = registry();
    let mut stage = Stage::new();
    let comp = run(
        &reg,
        &mut stage,
        "comp.create",
        json!({"name": "Strokes", "width": 320, "height": 240, "fps": 24}),
    )["path"]
        .clone();
    let mut solid = |color: [f64; 4]| {
        let params = json!({"comp": comp, "kind": "solid", "color": color});
        run(&reg, &mut stage, "layer.create", params)["path"].clone()
    };
    let source = solid([0.0, 0.6, 0.2, 1.0]);
    let layer = solid([0.2, 0.4, 0.8, 1.0]);
    let sec = |s: f64| Time::from_seconds(s).0;
    let mut stroke = |y: f64, more: Json| {
        let mut params = json!({
            "layer": layer, "points": [[40.0, y], [160.0, y + 20.0], [280.0, y]], "time": 0,
            "diameter": 24.0, "hardness": 100.0, "color": [1.0, 0.5, 0.0, 1.0],
        });
        let more = more.as_object().unwrap().clone();
        params.as_object_mut().unwrap().extend(more);
        run(&reg, &mut stage, "paint.add_stroke", params)["stroke"].clone()
    };
    let pen = stroke(30.0, json!({"mode": "screen", "opacity": 80.0}));
    stroke(
        90.0,
        json!({"tool": "clone", "clone_source": source, "clone_offset": [10.0, 20.0],
               "clone_time_shift": sec(0.5)}),
    );
    stroke(
        130.0,
        json!({"tool": "clone", "clone_lock_time": true, "clone_time": sec(1.0)}),
    );
    stroke(170.0, json!({"tool": "eraser"}));
    let hidden = stroke(40.0, json!({"tool": "eraser", "erase": "paint"}));
    run(
        &reg,
        &mut stage,
        "attr.set",
        json!({"path": hidden, "attr": "enabled", "value": Value::Bool(false)}),
    );
    let pressure = Value::FloatList(vec![0.0, 0.25, 0.5, 1.0, 1.0, 0.5]);
    run(
        &reg,
        &mut stage,
        "attr.set",
        json!({"path": pen, "attr": "pressure:diameter", "value": pressure}),
    );
    let doc = bae_interop_ae::export::export(&stage, &Default::default());
    let unsupported = &doc.report.unsupported;
    assert!(unsupported.is_empty(), "{unsupported:?}");
    let bytes = bae_interop_ae::aep::encode(&doc, &paint_def).unwrap();
    if let Some(out) = std::env::var_os("BAE_PAINT_AEP_OUT") {
        std::fs::write(out, &bytes).unwrap();
    }
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("strokes.aep");
    std::fs::write(&file, bytes).unwrap();
    let mut back = Stage::new();
    run(&registry(), &mut back, "ae.import", json!({"file": file}));

    let strokes = |stage: &Stage| -> Vec<PrimPath> {
        let is_stroke = |p: &PrimPath| {
            let view = stage.prim(p);
            view.is_some_and(|v| v.is_a(&PrimType::PAINT_STROKE))
        };
        stage.traverse().into_iter().filter(is_stroke).collect()
    };
    let (ours, theirs) = (strokes(&stage), strokes(&back));
    assert_eq!((ours.len(), theirs.len()), (5, 5));
    let schema = bae_model::schema::prim_schema(&PrimType::PAINT_STROKE).unwrap();
    for (a, b) in ours.iter().zip(&theirs) {
        // Unset is the default.
        let read = |stage: &Stage, p: &PrimPath, attr: &str| {
            let set = stage.prim(p).unwrap().value(attr).cloned();
            let default = schema
                .attrs
                .iter()
                .find(|d| d.name == attr)
                .unwrap()
                .default;
            set.or_else(|| default.to_value())
        };
        let token = |attr: &str| match read(&stage, a, attr) {
            Some(Value::Enum(t)) => t,
            _ => String::new(),
        };
        let tool = token("tool");
        let locked = read(&stage, a, "clone:lock_time") == Some(Value::Bool(true));
        for def in schema.attrs {
            let (want, got) = (read(&stage, a, def.name), read(&back, b, def.name));
            // What a tool does not use is not kept.
            let unused = match def.name {
                "timing" => true,
                "clone:time" => tool != "clone" || !locked,
                n if n.starts_with("clone:") => tool != "clone",
                "mode" | "color" => tool == "eraser",
                "erase" => tool != "eraser",
                _ => false,
            };
            if unused {
                continue;
            }
            match (&want, &got) {
                // The import has a folder of its own.
                (Some(Value::PrimRef(x)), Some(Value::PrimRef(y))) => {
                    assert_eq!(x.name(), y.name(), "{a}");
                }
                // This layer, by its name (AE has no other way to say so).
                (None, Some(Value::PrimRef(y))) if def.name == "clone:source" => {
                    let layer = b.parent().and_then(|p| p.parent()?.parent());
                    assert_eq!(Some(y), layer.as_ref(), "{b}");
                }
                (Some(Value::Bezier(x)), Some(Value::Bezier(y))) => {
                    assert_eq!(x.vertices.len(), y.vertices.len(), "{a}");
                    for (p, q) in x.vertices.iter().zip(&y.vertices) {
                        assert!((p[0] - q[0]).hypot(p[1] - q[1]) < 1e-3, "{a}: {p:?} {q:?}");
                    }
                }
                (Some(Value::Vec2(x)), Some(Value::Vec2(y))) => {
                    assert!((x[0] - y[0]).hypot(x[1] - y[1]) < 1e-9, "{a}: {x:?} {y:?}");
                }
                _ => assert_eq!(want, got, "{a}: {}", def.name),
            }
        }
    }
}
