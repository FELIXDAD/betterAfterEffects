//! Prints every built-in effect definition as JSON, to compare the Effect
//! Controls with AE's property trees (tools/ae/reference/compare_effect_controls.py):
//!
//! ```sh
//! cargo run -p bae-effects --example effect_defs > /private/tmp/bae-effect-defs.json
//! ```

fn main() {
    let defs: Vec<_> = bae_effects::builtins()
        .iter()
        .map(|b| {
            serde_json::json!({
                "category": b.info.category,
                "name_zh": b.info.name_zh,
                "obsolete": b.info.obsolete,
                "param_names_zh": b.info.param_names_zh,
                "param_options_zh": b.info.param_options_zh,
                "def": b.def(),
            })
        })
        .collect();
    println!("{}", serde_json::to_string_pretty(&defs).unwrap());
}
