//! The effects whose kernels go without wgpu's loop counters
//! (src/finite_loops.rs) are done in a moment whatever numbers they get: none
//! that is not a number, no infinity and nothing huge, in the parameters or in
//! the picture, keeps a shader going.
mod common;

use bae_effects::Builtin;
use bae_gpu::draws;
use bae_gpu::wgpu::TextureFormat::Rgba32Float;
use bae_model::Value;
use bae_render::{EffectParams, IRect};
use common::*;
use std::io::Write as _;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

/// At least one effect for every kernel on the list.
const EFFECTS: [&str; 16] = [
    // Blurs: the taps, the pyramid and the boxes.
    "ADBE Gaussian Blur 2",
    "ADBE Box Blur2",
    "ADBE Glo2",
    "ADBE Drop Shadow",
    "ADBE Channel Blur",
    "ADBE Camera Lens Blur",
    "ADBE Bilateral",
    // Morphology.
    "ADBE Simple Choker",
    "ADBE Minimax",
    // The spatial kernels and the lines of `spread`.
    "ADBE Motion Blur",
    "ADBE Matte Choker",
    "ADBE Cartoonify",
    "ADBE Unsharp Mask2",
    // Areas of the source.
    "CC Mr. Smoothie",
    "ADBE Geometry2",
    "ADBE Wave Warp",
];

const BAD: [(&str, f64); 4] = [
    ("NaN", f64::NAN),
    ("+inf", f64::INFINITY),
    ("-inf", f64::NEG_INFINITY),
    ("huge", 1e30),
];

/// Every number of `fx` that a project can hold as `v`.
fn bad_params(fx: &Builtin, v: f64) -> Vec<(u32, Value)> {
    let of = |value: &Value| match value {
        Value::Float(_) => Some(Value::Float(v)),
        // (Whole numbers cannot be NaN or infinite.)
        Value::Int(_) if v == 1e30 => Some(Value::Int(i64::MAX)),
        Value::Vec2(_) => Some(Value::Vec2([v; 2])),
        Value::Vec3(_) => Some(Value::Vec3([v; 3])),
        Value::Color(_) => Some(Value::Color([v; 4])),
        _ => None,
    };
    let mut rng = Rng::of(&fx.info.match_name);
    let values = values(fx, &mut rng, [96., 64.]);
    values
        .iter()
        .filter_map(|(id, value)| Some((*id, of(value)?)))
        .collect()
}

#[test]
fn no_number_keeps_an_effect_going() {
    let Some(gpu) = context() else { return };
    let limit = Duration::from_secs(if software(&gpu) { 60 } else { 5 });
    let rect = IRect::from_size(96, 64);
    let good = test_image(rect);
    let effects = EFFECTS.map(|name| bae_effects::get(name).unwrap());
    let next = AtomicUsize::new(0);
    let running = Mutex::new(Vec::<(String, Instant)>::new());
    let slow = Mutex::new(Vec::<String>::new());
    let left = AtomicUsize::new(3);
    std::thread::scope(|scope| {
        // Says which effect it is when one does not come back at all.
        scope.spawn(|| {
            while left.load(Ordering::Relaxed) > 0 {
                std::thread::sleep(Duration::from_millis(200));
                for (what, since) in running.lock().unwrap().iter() {
                    if since.elapsed() > 4 * limit {
                        // (Not `eprintln!`: the harness keeps that to itself.)
                        let _ = writeln!(std::io::stderr(), "{what} does not end");
                        std::process::exit(1);
                    }
                }
            }
        });
        for _ in 0..3 {
            scope.spawn(|| {
                while let Some(fx) = effects.get(next.fetch_add(1, Ordering::Relaxed)) {
                    let name = fx.info.match_name.as_str();
                    let test = |all: bool| {
                        let render = |what: String, params: Vec<(u32, Value)>, input: &Pixels| {
                            let inst = instance(name, params);
                            let start = Instant::now();
                            running.lock().unwrap().push((what.clone(), start));
                            let mut target = bae_effects::Standalone::new(gpu.clone(), Rgba32Float);
                            let image = input.upload(&gpu, Rgba32Float);
                            let p = EffectParams {
                                float: true,
                                ..EffectParams::new(&inst)
                            };
                            // (What becomes of the picture is free.)
                            let done = catch_unwind(AssertUnwindSafe(|| {
                                let _ = fx.render(&mut target, &p, &image, rect);
                                let _ = target.finish();
                            }));
                            gpu.wait_idle().unwrap();
                            running.lock().unwrap().retain(|(w, _)| *w != what);
                            let took = start.elapsed();
                            if done.is_err() {
                                slow.lock().unwrap().push(format!("{what}: panicked"));
                            } else if took > limit {
                                slow.lock().unwrap().push(format!("{what}: {took:.1?}"));
                            }
                        };
                        // Pipelines are built here, which is not counted.
                        let mut target = bae_effects::Standalone::new(gpu.clone(), Rgba32Float);
                        let inst = instance(name, Vec::new());
                        let image = good.upload(&gpu, Rgba32Float);
                        let _ = fx.render(&mut target, &EffectParams::new(&inst), &image, rect);
                        let _ = target.finish();
                        gpu.wait_idle().unwrap();
                        for (label, v) in BAD {
                            render(
                                format!("{name}, drawn {all}, parameters {label}"),
                                bad_params(fx, v),
                                &good,
                            );
                            let input = good.map(|_| [v as f32; 4]);
                            let mut rng = Rng::of(name);
                            let params = values(fx, &mut rng, [96., 64.]);
                            render(
                                format!("{name}, drawn {all}, picture {label}"),
                                params,
                                &input,
                            );
                        }
                    };
                    // Computed, and drawn where that is done.
                    for all in [false, true] {
                        if !all || draws::pays(&gpu) {
                            draws::with_draws(all, || test(all));
                        }
                    }
                }
                left.fetch_sub(1, Ordering::Relaxed);
            });
        }
    });
    assert!(!gpu.is_lost(), "the device was lost");
    let slow = slow.into_inner().unwrap();
    assert!(
        slow.is_empty(),
        "too long, or not at all:\n{}",
        slow.join("\n")
    );
}
