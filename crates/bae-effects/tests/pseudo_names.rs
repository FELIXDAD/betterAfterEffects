//! Expressions name a pseudo effect's parameters (AE's controls a script or a preset brings along)
//! wherever a comp is evaluated: there is no window here that would have looked at the project
//! first. Its own test binary: the effect definitions are registered process-wide.

use std::sync::Arc;

use bae_app::Registry;
use bae_effects::registries::{EffectRegistries, publish};
use bae_model::effect::{DEFINITION_ATTR, EffectParamDef, ParamKind};
use bae_model::{AuthorId, CommandRegistry, EffectDef, PrimPath, Stage, Time, Value};
use serde_json::json;

const SWAY: &str = "Pseudo/test/Sway";

fn slider(id: u32, name: &str, start: f64) -> EffectParamDef {
    EffectParamDef {
        id,
        name: name.into(),
        match_name: Some(format!("{SWAY}-{id:04}")),
        kind: ParamKind::Slider {
            valid_min: -1000.0,
            valid_max: 1000.0,
            slider_min: 0.0,
            slider_max: 100.0,
            precision: 2,
            integer: false,
            display: "none".into(),
        },
        default: Some(Value::Float(start)),
        flags: Default::default(),
    }
}

#[test]
fn a_pseudo_effect_is_known_by_the_definition_it_brings() {
    let defs = Arc::new(Registry::<EffectDef>::new());
    publish(EffectRegistries {
        defs: defs.clone(),
        infos: Arc::new(Registry::new()),
    });
    let own = EffectDef {
        match_name: SWAY.into(),
        name: "Sway".into(),
        category: String::new(),
        plugin: None,
        params: vec![slider(1, "Sway distance", 200.0), slider(2, "Speed", 7.0)],
        thread_safe: true,
        gpu: false,
    };
    let (reg, author) = (
        CommandRegistry::with_builtins(),
        AuthorId::new("user:test").unwrap(),
    );
    let mut stage = Stage::new();
    let mut run = |id: &str, params: serde_json::Value| {
        reg.execute(&mut stage, &author, id, params).unwrap();
    };
    let layer = "/comps/main/layers/a";
    let effect = format!("{layer}/effects/sway");
    for (path, ty) in [
        ("/comps", "Folder"),
        ("/comps/main", "Comp"),
        ("/comps/main/layers", "Folder"),
        (layer, "Layer"),
        ("/comps/main/layers/a/effects", "Folder"),
        (&effect, "Effect"),
    ] {
        run("prim.create", json!({"path": path, "prim_type": ty}));
    }
    let word = |s: &str| Value::String(s.to_owned());
    for (path, attr, value) in [
        (layer, "kind", Value::Enum("null".into())),
        (&*effect, "match_name", word(SWAY)),
        (&*effect, "name", word("Sway")),
        (
            &*effect,
            DEFINITION_ATTR,
            word(&serde_json::to_string(&own).unwrap()),
        ),
        // (The speed is left at its start, which only the definition tells.)
        (&*effect, "param:0001", Value::Float(30.0)),
    ] {
        run(
            "attr.set",
            json!({"path": path, "attr": attr, "value": value}),
        );
    }
    let source = r#"effect("Sway")("Sway distance") + effect("Sway")("Speed") + effect("Sway")(2)"#;
    run(
        "attr.set_expression",
        json!({"path": layer, "attr": "transform:rotation", "source": source}),
    );
    let main = PrimPath::new("/comps/main").unwrap();
    let comp = bae_anim::evaluate_comp(&stage, &main, Time::ZERO).unwrap();
    assert!(comp.errors.is_empty(), "{:?}", comp.errors);
    assert_eq!(comp.layers[0].transform.rotation.z, 44.0);
    assert!(defs.contains(SWAY));
}
