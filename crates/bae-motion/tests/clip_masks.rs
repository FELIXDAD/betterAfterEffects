//! Masks on clips of a sequence: on all of the clip, or on one of its effects.

use bae_anim::Evaluator;
use bae_model::effect::MASK_ATTR;
use bae_model::{AuthorId, CommandRegistry, PrimPath, Stage, Time, Value};
use serde_json::{Value as Json, json};

#[test]
fn a_clip_has_masks() {
    let mut commands = CommandRegistry::with_builtins();
    bae_edit::register_commands(&mut commands).unwrap();
    bae_motion::register_commands(&mut commands);
    bae_motion::effect::register_effect_commands(&mut commands, Default::default());
    let author = AuthorId::new("user:test").unwrap();
    let mut stage = Stage::new();
    let run = |stage: &mut Stage, id: &str, params: Json| {
        let done = commands.execute(stage, &author, id, params);
        done.map(|d| d.output).map_err(|e| e.to_string())
    };
    let long = Time::from_seconds(5.0);
    run(
        &mut stage,
        "prim.create",
        json!({"path": "/film", "prim_type": "Asset"}),
    )
    .unwrap();
    for (attr, value) in [
        ("duration", json!({"type": "time", "value": long})),
        ("width", json!({"type": "int", "value": 640})),
        ("height", json!({"type": "int", "value": 360})),
    ] {
        let params = json!({"path": "/film", "attr": attr, "value": value});
        run(&mut stage, "attr.set", params).unwrap();
    }
    let rate = json!({"num": 25, "den": 1});
    let new = json!({"name": "Cut", "frame_rate": rate});
    let made = run(&mut stage, "sequence.create", new).unwrap();
    let place = json!({
        "source": "/film", "at": 0, "source_in": 0, "source_out": long,
        "video": made["video_tracks"][0],
    });
    let clip = run(&mut stage, "clip.place", place).unwrap()["clips"][0].clone();
    let sequence = PrimPath::new(made["sequence"].as_str().unwrap()).unwrap();
    let definition = json!({
        "match_name": "Own Blur", "name": "Own Blur", "params": [],
    });
    let blur = json!({"layers": [clip], "match_name": "Own Blur", "definition": definition});
    let effect = run(&mut stage, "effect.apply", blur).unwrap()["effects"][0].clone();

    let mask = |effect: Option<&Json>| {
        json!({
            "layer": clip, "effect": effect, "kind": "ellipse",
            "position": [320.0, 180.0], "size": [100.0, 100.0],
        })
    };
    let first = run(&mut stage, "mask.create", mask(None)).unwrap()["mask"].clone();
    let second = run(&mut stage, "mask.create", mask(Some(&effect))).unwrap()["mask"].clone();
    let own = PrimPath::new(effect.as_str().unwrap()).unwrap();
    let limits = stage.prim(&own).unwrap().value(MASK_ATTR).cloned();
    let second = PrimPath::new(second.as_str().unwrap()).unwrap();
    assert_eq!(limits, Some(Value::PrimRef(second.clone())));

    let now = Evaluator::new().evaluate_comp(&stage, &sequence, Time::ZERO);
    let now = now.unwrap();
    let layer = &now.layers[0];
    let masks: Vec<String> = layer.masks.iter().map(|m| m.path.to_string()).collect();
    assert!(
        masks.iter().any(|m| Some(m.as_str()) == first.as_str()),
        "{masks:?}"
    );
    assert!(layer.masks_last);
    let of_effect = layer.effects[0].mask.as_ref();
    assert!(of_effect.is_some(), "the effect is not limited");

    // What is no effect of the clip gets none, and a clip on a locked track neither.
    let wrong = json!("/film");
    assert!(run(&mut stage, "mask.create", mask(Some(&wrong))).is_err());
    let lock = json!({"track": made["video_tracks"][0], "locked": true});
    run(&mut stage, "track.set", lock).unwrap();
    assert!(run(&mut stage, "mask.create", mask(None)).is_err());
}
