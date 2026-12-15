//! Layered preview cache benchmark: 20 layers at 1080p, each with a Gaussian
//! Blur. Measures the next frame after an edit in the viewer, and playing the
//! whole range again after it (frames kept, time taken).
//!
//! `cargo test --release -p bae-ui-motion --lib layer_cache_bench -- --ignored --nocapture`
//! (`BAE_BENCH_FRAMES`, default 100: the playback range; `BAE_BENCH_MIX=1`:
//! the layers below the top one take turns with Glow, Drop Shadow, Tint and
//! Find Edges at their defaults instead of the blur).

use super::Harness;
use crate::gpu_preview::{GpuPreview, PreviewEffects, PreviewSources};
use crate::playback::PlaybackPreview;
use bae_anim::Evaluator;
use bae_app::AppBuilder;
use bae_gpu::{GpuContext, GpuContextDescriptor, viewport::ViewportTextureRegistry};
use bae_model::{FrameRate, PrimPath, Time, TimeRange};
use serde_json::json;
use std::sync::Arc;
use std::time::{Duration, Instant};

const LAYERS: usize = 20;
const RATE: FrameRate = FrameRate::FPS_30;

struct Scene {
    h: Harness,
    comp: PrimPath,
    layers: Vec<PrimPath>,
    blurs: Vec<serde_json::Value>,
}

fn scene() -> Scene {
    let mut h = Harness::new();
    let mut modules = AppBuilder::new();
    modules.add_module(bae_effects::EffectsModule);
    let mut app = modules.build();
    bae_motion::effect::register_effect_commands(&mut h.reg, app.registry());
    h.resources.insert(PreviewEffects(app.registry()));
    h.resources.insert(PreviewSources(app.registry()));
    let comp = h.run(
        "comp.create",
        json!({"name":"Layers","width":1920,"height":1080,"fps":30}),
    );
    let comp = PrimPath::new(comp["path"].as_str().unwrap()).unwrap();
    let mut layers = Vec::new();
    let mut blurs = Vec::new();
    let mix = std::env::var("BAE_BENCH_MIX").is_ok_and(|v| v == "1");
    for i in 0..LAYERS {
        let hue = i as f64 / LAYERS as f64;
        let layer = h.run(
            "layer.create",
            json!({"comp":comp,"kind":"solid","name":format!("S{i:02}"),
                "color":[hue, 1.0 - hue, 0.5, 1.0],"size":[960, 540],
                "position":[480.0 + (i % 5) as f64 * 240.0, 270.0 + (i / 5) as f64 * 180.0]}),
        );
        let layer = PrimPath::new(layer["path"].as_str().unwrap()).unwrap();
        h.run(
            "attr.set",
            json!({"path":layer,"attr":"transform:opacity","value":{"type":"float","value":60.0}}),
        );
        let others = [
            "ADBE Glo2",
            "ADBE Drop Shadow",
            "ADBE Tint",
            "ADBE Find Edges",
        ];
        let effect = if mix && i + 1 < LAYERS && i % 5 != 0 {
            others[i % 5 - 1]
        } else {
            "ADBE Gaussian Blur 2"
        };
        let fx = h.run(
            "effect.apply",
            json!({"layers":[layer],"match_name":effect}),
        )["effects"][0]
            .clone();
        if effect == "ADBE Gaussian Blur 2" {
            h.run(
                "attr.set",
                json!({"path":fx,"attr":"param:0001","value":{"type":"float","value":30.0}}),
            );
        }
        layers.push(layer);
        blurs.push(fx);
    }
    // layer.create puts each new layer on top: the last one is the top layer.
    Scene {
        h,
        comp,
        layers,
        blurs,
    }
}

fn ms(d: Duration) -> f64 {
    d.as_secs_f64() * 1000.0
}

/// The three edits the benchmark measures, applied the `n`th time.
fn edit(scene: &mut Scene, which: usize, n: usize) {
    let s = scene;
    match which {
        0 => {
            let layer = s.layers[LAYERS / 2].clone();
            s.h.run(
                "attr.set",
                json!({"path":layer,"attr":"transform:opacity",
                    "value":{"type":"float","value":40.0 + n as f64}}),
            );
        }
        1 => {
            s.h.run(
                "layer.create",
                json!({"comp":s.comp,"kind":"null","name":format!("Empty {n}")}),
            );
        }
        _ => {
            let fx = s.blurs[LAYERS - 1].clone();
            s.h.run(
                "attr.set",
                json!({"path":fx,"attr":"param:0001",
                    "value":{"type":"float","value":31.0 + n as f64}}),
            );
        }
    }
}

const EDITS: [&str; 3] = [
    "opacity of one layer",
    "add an empty layer",
    "top layer's blur",
];

#[test]
#[ignore = "layered cache hardware benchmark"]
fn layer_cache_bench() {
    let frames: i64 = std::env::var("BAE_BENCH_FRAMES").map_or(100, |v| v.parse().unwrap());
    let gpu = GpuContext::new_headless(GpuContextDescriptor {
        validation: false,
        allow_software_fallback: false,
        panic_on_uncaptured_error: true,
        ..GpuContextDescriptor::default().with_env()
    })
    .unwrap();
    println!("adapter={}", gpu.adapter_info().name);
    viewer(&gpu);
    check(&gpu, frames);
    playback(&gpu, frames);
}

/// Checking whether an edit changed the frames of the whole range: each
/// evaluated and its content key planned, nothing drawn.
fn check(gpu: &Arc<GpuContext>, frames: i64) {
    let s = scene();
    let mut engine = crate::gpu_preview::RenderEngine::new(gpu.clone(), 0);
    let eval = |engine: &mut crate::gpu_preview::RenderEngine, f: i64| {
        let rc = bae_render::CompEvaluator::evaluate(
            &mut engine.anim,
            &s.h.stage,
            &s.comp,
            RATE.frame_to_time(f),
        )
        .unwrap();
        engine.content_key(&s.h.stage, &rc, [1; 2])
    };
    eval(&mut engine, 0);
    let start = Instant::now();
    let mut evaluation = Duration::ZERO;
    for f in 0..frames {
        let t = Instant::now();
        let rc = bae_render::CompEvaluator::evaluate(
            &mut engine.anim,
            &s.h.stage,
            &s.comp,
            RATE.frame_to_time(f),
        )
        .unwrap();
        evaluation += t.elapsed();
        assert!(engine.content_key(&s.h.stage, &rc, [1; 2]).is_some());
    }
    let total = start.elapsed();
    println!(
        "check: {frames} frames {:.2} ms (evaluation {:.2} ms, planning keys {:.2} ms)",
        ms(total),
        ms(evaluation),
        ms(total - evaluation)
    );
}

/// The viewer's next frame after each edit (evaluation, render and the GPU
/// finishing it).
fn viewer(gpu: &Arc<GpuContext>) {
    let mut s = scene();
    let registry = Arc::new(ViewportTextureRegistry::new());
    let mut preview = GpuPreview::with(gpu.clone(), registry.clone());
    registry.set_display_handle(preview.viewport(), Some(1));
    let mut eval = Evaluator::new();
    let mut frame = |s: &Scene, eval: &mut Evaluator, time: Time| {
        let start = Instant::now();
        let comp = eval.evaluate_comp(&s.h.stage, &s.comp, time).unwrap();
        preview
            .frame(&s.h.resources, &s.h.stage, &comp, [1; 2], None, false)
            .expect("published preview");
        gpu.wait_idle().unwrap();
        start.elapsed()
    };
    // Warm-up: pipelines, pool.
    for f in 0..3 {
        frame(&s, &mut eval, RATE.frame_to_time(f));
    }
    let mut cold = Vec::new();
    for f in 10..15 {
        cold.push(ms(frame(&s, &mut eval, RATE.frame_to_time(f))));
    }
    cold.sort_by(f64::total_cmp);
    println!("viewer: frame at a new time {:.2} ms", cold[2]);
    let time = RATE.frame_to_time(20);
    frame(&s, &mut eval, time);
    for (which, name) in EDITS.iter().enumerate() {
        let mut times = Vec::new();
        for n in 0..5 {
            let revision = s.h.stage.revision();
            edit(&mut s, which, n);
            // What the app's evaluator hears of the edit.
            for event in s.h.stage.changes_since(revision).unwrap() {
                eval.invalidate(event);
            }
            times.push(ms(frame(&s, &mut eval, time)));
        }
        times.sort_by(f64::total_cmp);
        println!("viewer: after \"{name}\": next frame {:.2} ms", times[2]);
    }
}

/// Plays `frames` frames through, then after each edit: how many frames are
/// still cached, and how long playing them all through again takes.
fn playback(gpu: &Arc<GpuContext>, frames: i64) {
    let mut s = scene();
    let registry = Arc::new(ViewportTextureRegistry::new());
    let mut worker = PlaybackPreview::new(gpu.clone(), registry.clone());
    let range = TimeRange::new(Time::ZERO, RATE.frame_to_time(frames));
    let get = |worker: &mut PlaybackPreview, s: &Scene, frame: i64| {
        let time = RATE.frame_to_time(frame);
        let deadline = Instant::now() + Duration::from_secs(120);
        loop {
            for e in registry.snapshot() {
                if e.texture.is_some() {
                    registry.set_display_handle(e.id, Some(e.id.raw()));
                }
            }
            if let Some((_, actual, _)) = worker.poll(
                &s.h.stage,
                &s.h.resources,
                &s.comp,
                time,
                RATE,
                range,
                false,
                0,
                [1; 2],
                true,
                &s.h.ctx,
            ) && actual == time
            {
                return;
            }
            assert!(Instant::now() < deadline, "frame {frame} never came");
            std::thread::sleep(Duration::from_micros(200));
        }
    };
    let play = |worker: &mut PlaybackPreview, s: &Scene| {
        let start = Instant::now();
        for f in 0..frames {
            get(worker, s, f);
        }
        start.elapsed()
    };
    let in_ram = |worker: &PlaybackPreview| {
        (0..frames)
            .filter(|f| worker.saved_in_ram(RATE.frame_to_time(*f)))
            .count()
    };
    let settle = |worker: &PlaybackPreview| {
        let deadline = Instant::now() + Duration::from_secs(60);
        while in_ram(worker) < frames as usize && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(5));
        }
    };
    let first = play(&mut worker, &s);
    worker.stop();
    settle(&worker);
    println!(
        "playback: first pass {frames} frames {:.0} ms ({} in RAM)",
        ms(first),
        in_ram(&worker)
    );
    for (which, name) in EDITS.iter().enumerate() {
        edit(&mut s, which, 0);
        // The edit reaches the cache on the next poll.
        let kept_before = worker.kept_frames();
        get(&mut worker, &s, 0);
        worker.stop();
        let listed = worker.cached_in_ram();
        let took = play(&mut worker, &s);
        worker.stop();
        settle(&worker);
        println!(
            "playback: after \"{name}\": green bar {listed}/{frames} right after, {} shown again without drawing, playing all {frames} {:.0} ms",
            worker.kept_frames() - kept_before,
            ms(took)
        );
    }
}
