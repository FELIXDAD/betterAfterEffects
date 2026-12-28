//! The switches of Essential Sound on a clip: each its own effect, changed in place, and gone
//! with the switch.

use std::sync::Arc;

use bae_app::Registry;
use bae_model::effect::{ParamFlags, ParamKind};
use bae_model::{
    AuthorId, CommandRegistry, EffectDef, EffectParamDef, PrimPath, Stage, Time, Value,
};
use bae_motion::effect::effects_of;
use serde_json::{Value as Json, json};

/// A high pass as After Effects has it, as far as it matters here.
fn high_pass() -> EffectDef {
    let slider = ParamKind::Slider {
        valid_min: 1.0,
        valid_max: 20_000.0,
        slider_min: 1.0,
        slider_max: 20_000.0,
        precision: 2,
        integer: false,
        display: "none".into(),
    };
    let options = vec!["High Pass".into(), "Low Pass".into()];
    let param = |id, name: &str, kind, default| EffectParamDef {
        id,
        name: name.into(),
        match_name: None,
        kind,
        default: Some(default),
        flags: ParamFlags::default(),
    };
    EffectDef {
        match_name: "ADBE Aud HiLo".into(),
        name: "High-Low Pass".into(),
        params: vec![
            param(
                1,
                "Filter Options",
                ParamKind::Popup { options },
                Value::Int(1),
            ),
            param(2, "Cutoff Frequency", slider, Value::Float(2000.0)),
        ],
        category: "Audio".into(),
        plugin: None,
        thread_safe: true,
        gpu: false,
    }
}

#[test]
fn a_switch_of_essential_sound() {
    let defs = Arc::new(Registry::<EffectDef>::default());
    let owner = bae_app::Owner::plugin("test");
    let name = "high_pass".to_owned();
    defs.register(owner, name, high_pass()).unwrap();
    let mut commands = CommandRegistry::with_builtins();
    bae_edit::register_commands(&mut commands).unwrap();
    bae_motion::effect::register_effect_commands(&mut commands, defs);
    let author = AuthorId::new("user:test").unwrap();
    let mut stage = Stage::new();
    let mut run = |stage: &mut Stage, id: &str, params: Json| {
        let done = commands.execute(stage, &author, id, params);
        done.map(|d| d.output).map_err(|e| e.to_string())
    };
    run(
        &mut stage,
        "prim.create",
        json!({"path": "/song", "prim_type": "Asset"}),
    )
    .unwrap();
    for (attr, value) in [
        (
            "duration",
            json!({"type": "time", "value": Time::from_seconds(9.0)}),
        ),
        ("has_audio", json!({"type": "bool", "value": true})),
    ] {
        let params = json!({"path": "/song", "attr": attr, "value": value});
        run(&mut stage, "attr.set", params).unwrap();
    }
    let rate = json!({"num": 25, "den": 1});
    let new = json!({"name": "Cut", "frame_rate": rate});
    let made = run(&mut stage, "sequence.create", new).unwrap();
    let place = json!({
        "source": "/song", "at": 0, "source_in": 0, "source_out": Time::from_seconds(9.0),
        "audio": made["audio_tracks"][0],
    });
    let made = run(&mut stage, "clip.place", place).unwrap();
    let clip = PrimPath::new(made["clips"][0].as_str().unwrap()).unwrap();

    let hz = |stage: &Stage| {
        let all = effects_of(stage, &clip);
        assert_eq!(all.len(), 1);
        let view = stage.prim(&all[0]).unwrap();
        assert_eq!(view.value("param:0001"), Some(&Value::Int(1)));
        view.value("param:0002").unwrap().as_f64().unwrap()
    };
    run(
        &mut stage,
        "clip.sound_part",
        json!({"clips": [clip], "part": "rumble"}),
    )
    .unwrap();
    assert_eq!(hz(&stage), 100.0);
    let more = json!({"clips": [clip], "part": "rumble", "amount": 10.0});
    run(&mut stage, "clip.sound_part", more).unwrap();
    assert_eq!(hz(&stage), 160.0);
    // (What it was stays when nothing is said.)
    run(
        &mut stage,
        "clip.sound_part",
        json!({"clips": [clip], "part": "rumble"}),
    )
    .unwrap();
    assert_eq!(hz(&stage), 160.0);
    let off = json!({"clips": [clip], "part": "rumble", "on": false});
    run(&mut stage, "clip.sound_part", off.clone()).unwrap();
    assert!(effects_of(&stage, &clip).is_empty());
    run(&mut stage, "clip.sound_part", off).unwrap();
    // One the program does not know brings what it is; it goes before those that are there.
    let mut noise = high_pass();
    noise.match_name = "BAE DeNoise".into();
    noise.params.remove(0);
    noise.params[0].id = 1;
    let eq = json!({"clips": [clip], "part": "rumble"});
    run(&mut stage, "clip.sound_part", eq).unwrap();
    let new = json!({"clips": [clip], "part": "noise", "amount": 8.0, "definition": noise});
    run(&mut stage, "clip.sound_part", new).unwrap();
    let names = effects_of(&stage, &clip).into_iter().map(|e| {
        let view = stage.prim(&e).unwrap();
        let name = view.value("match_name").unwrap().as_str().unwrap();
        (
            name.to_owned(),
            view.value("param:0001").unwrap().as_f64().unwrap(),
        )
    });
    let names: Vec<_> = names.collect();
    assert_eq!(names[0], ("BAE DeNoise".to_owned(), 80.0));
    assert_eq!(names[1].0, "ADBE Aud HiLo");
    let wrong = json!({"clips": [clip], "part": "louder"});
    assert!(run(&mut stage, "clip.sound_part", wrong).is_err());
}
