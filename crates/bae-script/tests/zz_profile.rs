//! Local only: loops one script for profiling (not committed).
use bae_app::Registry;
use bae_model::{AuthorId, EffectDef, Stage};
use bae_script::{RUN_SCRIPT, RunScript};
use serde_json::json;
use std::sync::Arc;

#[test]
#[ignore]
fn zz_profile_loop() {
    let Ok(src) = std::env::var("ZZ_SRC") else {
        return;
    };
    let reps: usize = std::env::var("ZZ_REPS").map_or(200, |s| s.parse().unwrap());
    let defs = Arc::new(Registry::<EffectDef>::new());
    let mut reg = bae_script::standard_commands(defs.clone());
    reg.register(RunScript::standalone(defs)).unwrap();
    let author = AuthorId::new("user:test").unwrap();
    let mut best = std::time::Duration::MAX;
    for _ in 0..reps {
        let mut stage = Stage::new();
        let t = std::time::Instant::now();
        let out = reg
            .execute(&mut stage, &author, RUN_SCRIPT, json!({"source": src}))
            .unwrap()
            .output;
        best = best.min(t.elapsed());
        assert!(out["error"].is_null(), "{out}");
    }
    println!("best {best:?}");
}

#[test]
#[ignore]
fn zz_bare_engine() {
    let Ok(src) = std::env::var("ZZ_SRC") else {
        return;
    };
    let mut e = bae_extendscript::Engine::new();
    let mut best = std::time::Duration::MAX;
    for _ in 0..30 {
        let t = std::time::Instant::now();
        e.run(&src, "bench").unwrap();
        best = best.min(t.elapsed());
    }
    println!("bare best {best:?}");
}
