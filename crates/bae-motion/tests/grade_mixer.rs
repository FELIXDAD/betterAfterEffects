//! Exercise the real commands and the saved project, without a UI or a GPU.
use bae_model::{AuthorId, CommandRegistry, EffectDef, PrimPath, Project, Stage, effect::grade};
use bae_motion::effect::{effects_of, register_effect_commands};
use serde_json::{Value, json};
use std::sync::Arc;

fn invoke(
    stage: &mut Stage,
    commands: &CommandRegistry,
    user: &AuthorId,
    id: &str,
    params: Value,
) -> Value {
    commands
        .execute(stage, user, id, params)
        .unwrap_or_else(|e| panic!("{id}: {e}"))
        .output
}

#[test]
fn grade_forks_keep_the_serial_path_undo_and_save() {
    let mut reg = CommandRegistry::with_builtins();
    let defs = Arc::new(bae_app::Registry::new());
    defs.register(
        bae_app::Owner::plugin("test"),
        "grade",
        EffectDef {
            match_name: grade::LUMETRI.into(),
            name: "Grade".into(),
            category: String::new(),
            plugin: None,
            params: vec![],
            thread_safe: true,
            gpu: true,
        },
    )
    .unwrap();
    register_effect_commands(&mut reg, defs);
    let mut stage = Stage::new();
    let user = AuthorId::new("user:test").unwrap();
    let run = |s: &mut Stage, id: &str, p| invoke(s, &reg, &user, id, p);
    let clip = PrimPath::new("/clip").unwrap();
    run(
        &mut stage,
        "prim.create",
        json!({"path":clip,"prim_type":"Clip"}),
    );
    let add = |s: &mut Stage| {
        run(
            s,
            "effect.apply",
            json!({"layers":[clip],"match_name":grade::LUMETRI}),
        )
    };
    add(&mut stage);
    add(&mut stage);
    let trunk = effects_of(&stage, &clip);
    let fork = |s: &mut Stage, node: &PrimPath| {
        run(
            s,
            "grade.mix",
            json!({"clip":clip,"node":node,"action":"add","mode":"parallel"}),
        )
    };
    fork(&mut stage, &trunk[0]);
    let first = grade::branches(&stage, &trunk[0]).unwrap().1[0].clone();
    fork(&mut stage, &first);
    assert_eq!(grade::branches(&stage, &trunk[0]).unwrap().1.len(), 2);
    assert_eq!(effects_of(&stage, &clip), trunk);
    let mix = grade::mixer(&trunk[0]).unwrap();
    for (index, mode) in grade::MODES.iter().enumerate() {
        run(
            &mut stage,
            "grade.mix",
            json!({"clip":clip,"node":first,"action":"mode","mode":mode}),
        );
        assert_eq!(grade::mode(&stage, &mix), Some(index));
    }
    run(
        &mut stage,
        "effect.set_enabled",
        json!({"effects":[first],"enabled":false}),
    );
    run(&mut stage, "grade.reset", json!({"clip":clip,"node":first}));
    assert_eq!(
        stage
            .prim(&first)
            .unwrap()
            .value("enabled")
            .unwrap()
            .as_bool(),
        Some(true)
    );
    let nodes = grade::nodes(&stage, &clip);
    run(&mut stage, "grade.reset", json!({"clip":clip}));
    assert_eq!(grade::nodes(&stage, &clip), trunk[..1]);
    stage.undo(&user).unwrap();
    assert_eq!(grade::nodes(&stage, &clip), nodes);
    assert_eq!(grade::mode(&stage, &mix), Some(5));
    let dir = tempfile::tempdir().unwrap();
    let path = std::env::var_os("GRADE_TEST_WRITE")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| dir.path().join("fork.bae"));
    run(
        &mut stage,
        "grade.layout",
        json!({"clip":clip,"node":first,"offset":[1.0,12.0]}),
    );
    run(
        &mut stage,
        "grade.layout",
        json!({"clip":clip,"node":first}),
    );
    assert_eq!(grade::output(&stage, &clip), Some(first.clone()));
    run(
        &mut stage,
        "grade.layout",
        json!({"clip":clip,"node":trunk[0]}),
    );
    assert_eq!(grade::output(&stage, &clip), Some(trunk[0].clone()));
    stage.undo(&user).unwrap();
    assert_eq!(grade::output(&stage, &clip), Some(first.clone()));
    run(&mut stage, "effect.remove", json!({"effects":[first]}));
    assert!(grade::output(&stage, &clip).is_none());
    fork(&mut stage, &trunk[0]);
    assert!(grade::output(&stage, &clip).is_none());
    stage.undo(&user).unwrap();
    stage.undo(&user).unwrap();
    assert_eq!(grade::output(&stage, &clip), Some(first.clone()));
    let mut project = Project::from_stage(stage);
    project.save_as(&path).unwrap();
    let read = std::env::var_os("GRADE_TEST_READ")
        .map(std::path::PathBuf::from)
        .unwrap_or(path);
    let mut after = Project::open(read).unwrap().stage;
    assert_eq!(grade::nodes(&after, &clip), nodes);
    assert_eq!(effects_of(&after, &clip), trunk);
    assert_eq!(grade::mode(&after, &mix), Some(5));
    run(&mut after, "effect.remove", json!({"effects":[trunk[0]]}));
    assert!(!after.has_prim(&mix));
    assert_eq!(grade::nodes(&after, &clip), trunk[1..]);
}
