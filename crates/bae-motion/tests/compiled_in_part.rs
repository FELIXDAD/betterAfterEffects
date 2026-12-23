//! A comp whose layers come, go, move and change is compiled again in part
//! only; it evaluates as one compiled from nothing.

use bae_anim::Evaluator;
use bae_model::{AuthorId, CommandRegistry, PrimPath, Stage, Time};
use serde_json::{Value as Json, json};

#[test]
fn a_comp_compiled_in_part_is_as_one_compiled_whole() {
    let mut reg = CommandRegistry::with_builtins();
    bae_motion::register_commands(&mut reg);
    for seed in 1..=60u64 {
        let mut rng = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
        let mut roll = |n: usize| {
            rng ^= rng << 13;
            rng ^= rng >> 7;
            rng ^= rng << 17;
            (rng >> 11) as usize % n
        };
        let mut stage = Stage::new();
        let me = AuthorId::new("user:a").unwrap();
        let film = json!({"width": 64, "height": 36, "fps": 30, "duration": 705_600_000i64, "name": "Film"});
        // (Somebody else's: undo leaves the comp.)
        let first = AuthorId::new("user:first").unwrap();
        let made = reg.execute(&mut stage, &first, "comp.create", film);
        let comp: PrimPath = serde_json::from_value(made.unwrap().output["path"].clone()).unwrap();
        let mut kept = Evaluator::default();
        let mut seen = stage.revision();
        let _ = stage.changes_since(seen);
        let mut log: Vec<String> = Vec::new();
        for step in 0..60 {
            let layers = bae_motion::query::comp_layers(&stage, &comp);
            let mut any = |n: usize| match layers.len() {
                0 => PrimPath::root(),
                len => layers[(roll(len) + n) % len].clone(),
            };
            let (one, two) = (any(0), any(1));
            let kind = ["null", "solid", "shape", "camera", "light"][roll(5)];
            let create = json!({"comp": comp, "kind": kind, "name": format!("L{}", roll(5))});
            let (id, p): (&str, Json) = match roll(if layers.len() < 4 { 4 } else { 17 }) {
                0..=3 => ("layer.create", create),
                4 => ("layer.duplicate", json!({"layers": [one, two]})),
                5 | 6 => ("layer.delete", json!({"layers": [one]})),
                7 | 8 => (
                    "layer.reorder",
                    json!({"layers": [one], "index": roll(layers.len())}),
                ),
                9 | 10 => ("layer.set_parent", json!({"layers": [one], "parent": two})),
                11 | 12 => (
                    "layer.set_track_matte",
                    json!({"layers": [one], "matte": "alpha", "source": two}),
                ),
                13 => (
                    "prim.rename",
                    json!({"path": one, "name": format!("N{}", roll(9))}),
                ),
                14 => ("prim.delete", json!({"path": one})),
                15 => {
                    let source = [
                        "index * 3",
                        "value + 2",
                        "wiggle(2, 9)",
                        "thisComp.numLayers",
                    ][roll(4)];
                    (
                        "attr.set_expression",
                        json!({"path": one, "attr": "transform:opacity", "source": source}),
                    )
                }
                _ => (
                    "attr.set",
                    json!({"path": one, "attr": "transform:opacity", "value": {"type": "float", "value": roll(100) as f64}}),
                ),
            };
            match roll(6) {
                0 => {
                    log.push("undo".into());
                    stage.undo(&me);
                }
                1 => {
                    log.push("redo".into());
                    stage.redo(&me);
                }
                _ => {
                    log.push(format!("{id} {p}"));
                    let _ = reg.execute(&mut stage, &me, id, p);
                }
            }
            for event in stage.changes_since(seen).unwrap() {
                kept.invalidate(event);
            }
            seen = stage.revision();
            // (Several steps may pass between two frames.)
            if roll(3) == 0 {
                continue;
            }
            let at = Time::ZERO;
            let in_part = kept.evaluate_comp_shared(&stage, &comp, at).unwrap();
            let whole = Evaluator::default().evaluate_comp(&stage, &comp, at);
            assert!(
                *in_part == whole.unwrap(),
                "seed {seed}, step {step}:\n{}",
                log.join("\n")
            );
        }
    }
}
