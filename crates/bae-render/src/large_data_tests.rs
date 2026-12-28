//! What large parameters cost in every frame: a Puppet's meshes, a plug-in's own data.

use std::hash::Hasher;
use std::time::Instant;

use bae_model::{FrameRate, Time, Value};

use crate::fixture::SceneBuilder;
use crate::{AnimEvaluator, CompEvaluator};

/// Ten layers with an effect each that has a megabyte of data: `cargo test --release -p
/// bae-render --lib large_data_costs -- --ignored --nocapture`.
#[test]
#[ignore = "a measurement"]
fn large_data_costs() {
    let rate = FrameRate::FPS_30;
    let mut b = SceneBuilder::new();
    let long = Time::from_seconds(4.0);
    let comp = b.comp("main", 1920, 1080, rate, long).unwrap();
    for i in 0..10_u8 {
        let layer =
            (b.solid_layer(&comp, &format!("l{i}"), [1.0; 4], [64, 64], [0.0, 0.0])).unwrap();
        b.prim(&format!("{}/effects", layer.as_str()), "Folder")
            .unwrap();
        let effect = b
            .prim(&format!("{}/effects/data", layer.as_str()), "Effect")
            .unwrap();
        let name = Value::String("test.data".into());
        b.set(&effect, "match_name", name).unwrap();
        b.set(&effect, "enabled", Value::Bool(true)).unwrap();
        let data = Value::Bytes(vec![i; 1 << 20].into());
        b.set(&effect, "param:0001", data).unwrap();
    }
    let stage = b.into_stage();
    let mut eval = AnimEvaluator::new(None);
    let mut times = Vec::new();
    for frame in 0..60 {
        let began = Instant::now();
        let drawn = eval.evaluate(&stage, &comp, rate.frame_to_time(frame));
        let mut h = rustc_hash::FxHasher::default();
        let mut data = 0;
        for effect in drawn.unwrap().layers.iter().flat_map(|l| &l.effects) {
            effect.hash_into(&mut h);
            data += effect.params.len();
        }
        std::hint::black_box(h.finish());
        assert_eq!(data, 10);
        times.push(began.elapsed().as_secs_f64() * 1e3);
    }
    times.sort_by(f64::total_cmp);
    println!(
        "ten megabytes of data: {:.3} ms a frame",
        times[times.len() / 2]
    );
}
