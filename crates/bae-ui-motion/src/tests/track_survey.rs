//! Camera tracking on real clips: what is solved and how long it takes.
//!
//! ```text
//! BAE_TRACK_CLIPS=/a.mov,/b.mov BAE_TRACK_OUT=/dir cargo test -p bae-ui-motion \
//!     --lib tests::track_survey -- --exact --ignored --nocapture
//! ```
//!
//! `BAE_TRACK_SETTINGS=shot,angle,method,detailed` (default `1,0,1,0`).
//! Every solution is written to `<BAE_TRACK_OUT>/<clip>.json`, the measured
//! positions to `<clip>.tracks.json`.

use super::Harness;
use super::playback_4k::bench_gpu;
use crate::gpu_preview::{PreviewEffects, PreviewSources};
use bae_app::AppBuilder;
use bae_model::{PrimPath, Value};
use bae_motion::camera_track::{self, Settings};
use bae_ui::{PanelContext, PanelId, PanelRequests};
use serde_json::json;
use std::{path::PathBuf, time::Instant};

#[test]
#[ignore = "needs clips and a hardware adapter"]
fn track_survey() {
    let clips = std::env::var("BAE_TRACK_CLIPS").expect("BAE_TRACK_CLIPS");
    let out = std::env::var_os("BAE_TRACK_OUT").map(PathBuf::from);
    let settings = std::env::var("BAE_TRACK_SETTINGS").unwrap_or_else(|_| "1,0,1,0".into());
    let v: Vec<f64> = settings.split(',').map(|v| v.parse().unwrap()).collect();
    let settings = Settings {
        shot: v[0] as i64,
        angle: v[1],
        method: v[2] as i64,
        detailed: v[3] != 0.,
    };
    let gpu = bench_gpu();
    let cache = crate::tracker::warmed_for_test(&gpu);
    for clip in clips.split(',') {
        let file = PathBuf::from(clip);
        let name = file.file_stem().unwrap().to_string_lossy().into_owned();
        let mut h = Harness::new();
        let mut modules = AppBuilder::new();
        modules.add_module(bae_effects::EffectsModule);
        let mut app = modules.build();
        bae_motion::effect::register_effect_commands(&mut h.reg, app.registry());
        h.resources.insert(PreviewEffects(app.registry()));
        h.resources.insert(PreviewSources(app.registry()));
        h.resources.insert(gpu.clone());
        cache(&mut h.resources);
        let probed = crate::import::probe(&[file], &crate::import::ImportDefaults::default());
        let item = h.run("item.import", json!({"files": probed.files}))["items"][0].clone();
        let made = h.run("comp.create_from_items", json!({"items": [item]}));
        let comp = PrimPath::new(made["comps"][0].as_str().unwrap()).unwrap();
        let layer = bae_motion::query::comp_layers(&h.stage, &comp)[0].clone();
        let fx = h.run(
            "effect.apply",
            json!({"layers": [layer], "match_name": camera_track::MATCH_NAME}),
        );
        let fx = PrimPath::new(fx["effects"][0].as_str().unwrap()).unwrap();
        for (id, value) in [
            (403, Value::Int(settings.shot)),
            (414, Value::Float(settings.angle)),
            (410, Value::Int(settings.method)),
            (36, Value::Bool(settings.detailed)),
        ] {
            h.run(
                "attr.set",
                json!({"path": fx, "attr": format!("param:{id:04}"), "value": value}),
            );
        }
        let id = PanelId::new("tracker");
        let mut requests = PanelRequests::default();
        let cx = PanelContext::new(&id, "T", &h.stage, &h.author, &h.resources, &mut requests);
        let started = Instant::now();
        let (size, frames) =
            crate::tracker::camera::measure_for_test(&cx, &fx, settings.detailed).unwrap();
        let track_ms = started.elapsed().as_secs_f64() * 1e3;
        let count = frames.len();
        let write = |suffix: &str, value: serde_json::Value| {
            if let Some(dir) = &out {
                let file = dir.join(format!("{name}{suffix}.json"));
                std::fs::write(file, serde_json::to_vec(&value).unwrap()).unwrap();
            }
        };
        let raw: Vec<_> = frames
            .iter()
            .map(|f| json!({"time": f.time, "samples": f.samples, "layer_from_comp": f.layer_from_comp}))
            .collect();
        write(".tracks", json!({"size": size, "frames": raw}));
        let started = Instant::now();
        let solved = camera_track::solve(size, frames, settings, || false);
        let solve_ms = started.elapsed().as_secs_f64() * 1e3;
        let speed = count as f64 / track_ms * 1e3;
        print!(
            "{name}: {count} frames, track {track_ms:.0} ms ({speed:.1} fps), solve {solve_ms:.0} ms, "
        );
        let solution = match solved {
            Ok(solution) => solution,
            Err(e) => {
                println!("{e}");
                continue;
            }
        };
        let record = camera_track::Recording::prepare(&h.stage, &fx, &solution).unwrap();
        let record = serde_json::to_value(record).unwrap();
        let started = Instant::now();
        h.run("camera_tracker.record", record);
        let record_ms = started.elapsed().as_secs_f64() * 1e3;
        let started = Instant::now();
        let s = camera_track::attach::solution(&h.stage, &fx).unwrap();
        let read_ms = started.elapsed().as_secs_f64() * 1e3;
        println!(
            "{} points, error {:.3} px, record on the UI thread {record_ms:.0} ms, read {read_ms:.0} ms",
            s.points.len(),
            s.error,
        );
        write("", serde_json::to_value(&s).unwrap());
    }
}
