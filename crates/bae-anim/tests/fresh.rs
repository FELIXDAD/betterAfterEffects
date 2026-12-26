//! The stress tests' comparison ([`bae_anim::fresh`]) finds an evaluator that
//! was not told of an edit, and nothing where it was.
#![cfg(debug_assertions)]

use bae_anim::Evaluator;
use bae_model::{AuthorId, CommandRegistry, PrimPath, Stage, Time};
use serde_json::json;

#[test]
fn an_evaluator_that_missed_an_edit_is_found() {
    let mut stage = Stage::new();
    let reg = CommandRegistry::with_builtins();
    let author = AuthorId::new("user:test").unwrap();
    let run = |stage: &mut Stage, id: &str, params| {
        reg.execute(stage, &author, id, params).unwrap();
    };
    for (path, ty) in [
        ("/c", "Comp"),
        ("/c/layers", "Folder"),
        ("/c/layers/l", "Layer"),
    ] {
        run(
            &mut stage,
            "prim.create",
            json!({"path": path, "prim_type": ty}),
        );
    }
    let set = |v: f64| {
        json!({"path": "/c/layers/l", "attr": "transform:opacity",
            "value": {"type": "float", "value": v}})
    };
    run(&mut stage, "attr.set", set(10.0));
    let comp = PrimPath::new("/c").unwrap();
    bae_anim::fresh::EVERY.store(1, std::sync::atomic::Ordering::Relaxed);
    let mut eval = Evaluator::new();
    eval.evaluate_comp_shared(&stage, &comp, Time::ZERO)
        .unwrap();
    assert_eq!(bae_anim::fresh::take(), Vec::<String>::new());
    run(&mut stage, "attr.set", set(60.0));
    // (Its owner did not pass the event on.)
    eval.evaluate_comp_shared(&stage, &comp, Time::ZERO)
        .unwrap();
    let wrong = bae_anim::fresh::take();
    assert_eq!(wrong.len(), 1, "{wrong:?}");
    assert!(wrong[0].contains("opacity: 60.0"), "{wrong:?}");
}
