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

/// The point tracker on a real clip: `BAE_TRACK_CLIPS=/a.mov`,
/// `BAE_TRACK_POINTS=x,y;x,y` tracked four at a time, `BAE_TRACK_SEARCH=60`,
/// `BAE_TRACK_FEATURE=20`. Writes the centers per frame to
/// `<BAE_TRACK_OUT>/<clip>.points.json`.
#[test]
#[ignore = "needs clips and a hardware adapter"]
fn point_survey() {
    let clip = PathBuf::from(std::env::var("BAE_TRACK_CLIPS").expect("BAE_TRACK_CLIPS"));
    let out = PathBuf::from(std::env::var("BAE_TRACK_OUT").expect("BAE_TRACK_OUT"));
    let name = clip.file_stem().unwrap().to_string_lossy().into_owned();
    let points: Vec<Vec<f64>> = std::env::var("BAE_TRACK_POINTS")
        .expect("BAE_TRACK_POINTS")
        .split(';')
        .map(|p| p.split(',').map(|v| v.parse().unwrap()).collect())
        .collect();
    let size = |name, usual| std::env::var(name).map_or(usual, |v| v.parse::<f64>().unwrap());
    let (search, feature) = (
        size("BAE_TRACK_SEARCH", 40.),
        size("BAE_TRACK_FEATURE", 20.),
    );
    let gpu = bench_gpu();
    let cache = crate::tracker::warmed_for_test(&gpu);
    let mut h = Harness::new();
    let mut modules = AppBuilder::new();
    modules.add_module(bae_effects::EffectsModule);
    let mut app = modules.build();
    h.resources.insert(PreviewEffects(app.registry()));
    h.resources.insert(PreviewSources(app.registry()));
    h.resources.insert(gpu);
    cache(&mut h.resources);
    let probed = crate::import::probe(&[clip], &crate::import::ImportDefaults::default());
    let item = h.run("item.import", json!({"files": probed.files}))["items"][0].clone();
    let made = h.run("comp.create_from_items", json!({"items": [item]}));
    let comp = PrimPath::new(made["comps"][0].as_str().unwrap()).unwrap();
    let layer = bae_motion::query::comp_layers(&h.stage, &comp)[0].clone();
    let mut rows = Vec::new();
    let mut best = Vec::new();
    for points in points.chunks(4) {
        let made = json!({"layer": layer, "center": points[0]});
        let track = h.run("tracker.create", made);
        let track = PrimPath::new(track.as_str().unwrap()).unwrap();
        let kind = ["perspective", "transform"][usize::from(points.len() == 1)];
        let four = json!({"track_type": Value::Enum(kind.into())});
        h.run(
            "tracker.configure",
            json!({"tracker": track, "values": four}),
        );
        for (i, at) in points.iter().enumerate() {
            let point = track.child(&format!("point_{}", i + 1)).unwrap();
            for (attr, value) in [
                ("feature_center", [at[0], at[1]]),
                ("feature_size", [feature; 2]),
                ("search_size", [search; 2]),
            ] {
                let value = Value::Vec2(value);
                h.run(
                    "attr.set",
                    json!({"path": point, "attr": attr, "value": value}),
                );
            }
        }
        let id = PanelId::new("tracker");
        let mut requests = PanelRequests::default();
        let cx = PanelContext::new(&id, "T", &h.stage, &h.author, &h.resources, &mut requests);
        let mut frames = Vec::new();
        let runs = (0..3).map(|_| {
            let started = Instant::now();
            frames = crate::tracker::track_for_test(&cx, &track);
            frames.len() as f64 / started.elapsed().as_secs_f64()
        });
        best.push(runs.fold(0., f64::max));
        let found = json!({"tracker": track, "frames": frames});
        let started = Instant::now();
        h.run("tracker.record", found);
        println!(
            "{} frames kept in {:.1} ms",
            frames.len(),
            started.elapsed().as_secs_f64() * 1e3
        );
        for i in 0..points.len() {
            let keys = |read: &dyn Fn(&bae_motion::tracker::Sample) -> serde_json::Value| {
                let keys = frames.iter().enumerate();
                keys.map(|(n, f)| json!([n, read(&f.points[i])]))
                    .collect::<Vec<_>>()
            };
            rows.push(json!({
                "name": format!("Track Point {}", rows.len() + 1),
                "ADBE MTracker Pt Feature Center": keys(&|p| json!(p.center)),
                "ADBE MTracker Pt Confidence": keys(&|p| json!(p.confidence)),
            }));
        }
    }
    best.sort_by(f64::total_cmp);
    println!("{name}: {:.0} fps", best[best.len() / 2]);
    let file = out.join(format!("{name}.points.json"));
    std::fs::write(file, serde_json::to_vec(&rows).unwrap()).unwrap();
}

/// The mask tracker (Position, Scale & Rotation) on a real clip:
/// `BAE_TRACK_CLIPS=/a.mov`, `BAE_TRACK_MASK=left,top,right,bottom`, from the
/// frame `BAE_TRACK_FROM` on to both ends. Writes the corners per frame to
/// `<BAE_TRACK_OUT>/<clip>.mask.json`.
#[test]
#[ignore = "needs clips and a hardware adapter"]
fn mask_survey() {
    let clip = PathBuf::from(std::env::var("BAE_TRACK_CLIPS").expect("BAE_TRACK_CLIPS"));
    let out = PathBuf::from(std::env::var("BAE_TRACK_OUT").expect("BAE_TRACK_OUT"));
    let corners = std::env::var("BAE_TRACK_MASK").expect("BAE_TRACK_MASK");
    let c: Vec<f64> = corners.split(',').map(|v| v.parse().unwrap()).collect();
    let from = std::env::var("BAE_TRACK_FROM").map_or(0, |v| v.parse::<i64>().unwrap());
    let name = clip.file_stem().unwrap().to_string_lossy().into_owned();
    let gpu = bench_gpu();
    let cache = crate::tracker::warmed_for_test(&gpu);
    let mut h = Harness::new();
    let mut modules = AppBuilder::new();
    modules.add_module(bae_effects::EffectsModule);
    let mut app = modules.build();
    h.resources.insert(PreviewEffects(app.registry()));
    h.resources.insert(PreviewSources(app.registry()));
    h.resources.insert(gpu);
    cache(&mut h.resources);
    let probed = crate::import::probe(&[clip], &crate::import::ImportDefaults::default());
    let item = h.run("item.import", json!({"files": probed.files}))["items"][0].clone();
    let made = h.run("comp.create_from_items", json!({"items": [item]}));
    let comp = PrimPath::new(made["comps"][0].as_str().unwrap()).unwrap();
    let info = bae_motion::query::comp_info(&h.stage, &comp).unwrap();
    let layer = bae_motion::query::comp_layers(&h.stage, &comp)[0].clone();
    let mask = h.run(
        "mask.create",
        json!({"layer": layer, "kind": "rect", "position": [(c[0] + c[2]) / 2., (c[1] + c[3]) / 2.],
            "size": [c[2] - c[0], c[3] - c[1]]}),
    );
    let mask = PrimPath::new(mask["mask"].as_str().unwrap()).unwrap();
    let time = bae_model::Time(info.frame_duration().0 * from);
    let Some(Value::Bezier(path)) =
        bae_motion::query::sample_attr(&h.stage, &mask, "path", bae_model::Time::ZERO)
    else {
        panic!("mask path");
    };
    let id = PanelId::new("tracker");
    let mut requests = PanelRequests::default();
    let cx = PanelContext::new(&id, "T", &h.stage, &h.author, &h.resources, &mut requests);
    let started = Instant::now();
    let last = info.duration.0 / info.frame_duration().0 - 1;
    let ways = [(-1, from > 0), (1, from < last)]
        .into_iter()
        .filter(|w| w.1);
    let found: Vec<_> = ways
        .flat_map(|(step, _)| crate::tracker::mask_for_test(&cx, (&mask, &path), time, step))
        .collect();
    let took = started.elapsed().as_secs_f64();
    println!("{name}: {} frames in {took:.2} s", found.len());
    let rows: Vec<_> = found
        .iter()
        .map(|(t, paths)| json!([t.0 / info.frame_duration().0, paths[0].1.vertices]))
        .collect();
    let file = out.join(format!("{name}.mask.json"));
    std::fs::write(file, serde_json::to_vec(&rows).unwrap()).unwrap();
}
