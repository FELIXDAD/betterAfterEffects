//! Local only.
use bae_app::Registry;
use bae_model::{AuthorId, EffectDef, Stage};
use bae_script::{RUN_SCRIPT, RunScript};
use serde_json::json;
use std::sync::Arc;
#[test]
fn zz_dbg() {
    let Ok(src) = std::env::var("ZZ_SRC") else {
        return;
    };
    let defs = Arc::new(Registry::<EffectDef>::new());
    let mut reg = bae_script::standard_commands(defs.clone());
    reg.register(RunScript::standalone(defs)).unwrap();
    let author = AuthorId::new("user:test").unwrap();
    let mut stage = Stage::new();
    let out = reg
        .execute(&mut stage, &author, RUN_SCRIPT, json!({"source": src}))
        .unwrap()
        .output;
    println!("OUT {out}");
}
