//! What an effect works with is as large as the picture and what is asked for of it, not as
//! its controls say: a Radius of 32,000 made Minimax ask for images of 40,000 by 40,000
//! pixels, and the computer ran out of memory.

mod common;

use std::time::Instant;

use bae_effects::{Builtin, Standalone};
use bae_model::{ParamKind, Value};
use bae_render::{EffectParams, IRect};
use common::{F32, Rng, builtin, context, instance, test_image};

const LAYER: IRect = IRect::new(0, 0, 96, 64);
/// What is asked for: the layer and something around it.
const ASKED: IRect = IRect::new(-24, -16, 120, 80);
/// An image may have so many times the pixels of both (the levels of a wide blur and what
/// they read around are some times that, of so small a picture).
const TIMES: u64 = 16;

/// Every slider of `fx` at its highest value (`least`: its lowest), and the other controls by
/// chance.
fn at_the_end(fx: &Builtin, rng: &mut Rng, least: bool) -> Vec<(u32, Value)> {
    let value = |p: &bae_model::EffectParamDef| {
        let value = match &p.kind {
            ParamKind::Slider {
                valid_min,
                valid_max,
                integer,
                ..
            } => {
                let v = if least { *valid_min } else { *valid_max };
                match integer {
                    true => Value::Int(v as i64),
                    false => Value::Float(v),
                }
            }
            ParamKind::Angle => Value::Float(rng.within(-180.0, 180.0)),
            ParamKind::Checkbox => Value::Bool(rng.next() < 0.5),
            ParamKind::Popup { options } => {
                Value::Int(1 + (rng.next() * options.len() as f64) as i64)
            }
            _ => return None,
        };
        Some((p.id, value))
    };
    fx.def().params.iter().filter_map(value).collect()
}

/// Texels of the largest image and of all, or what went wrong.
fn drawn(fx: &Builtin, params: Vec<(u32, Value)>) -> Result<[u64; 2], String> {
    let gpu = context().unwrap();
    let instance = instance(&fx.info.match_name, params);
    let params = EffectParams {
        layer_bounds: LAYER,
        ..EffectParams::new(&instance)
    };
    let mut target = Standalone::new(gpu.clone(), F32);
    target.most = TIMES * (LAYER.area() + ASKED.area());
    let map = test_image(LAYER).upload(&gpu, F32);
    let layers = fx.effect().layer_dependencies(&params).into_iter();
    target.set_effect_inputs(layers.map(|dep| (dep, map.clone())).collect(), Vec::new());
    let out = fx.render(&mut target, &params, &map, ASKED);
    let finished = target.finish();
    match out {
        Ok(_) => finished.map_err(|e| e.to_string())?,
        Err(e) => return Err(e.to_string()),
    }
    Ok([target.largest, target.texels])
}

/// The effects that draw past the layer with their controls so: shadows, glows, blurs, what
/// grows or spreads. (Not those that simulate: their controls say how many things there are.)
fn check(part: usize) {
    if context().is_none() {
        return;
    }
    let (mut wrong, mut checked) = (Vec::new(), 0);
    let effects = bae_effects::builtins().iter().filter(|fx| {
        !matches!(
            fx.info.category.as_str(),
            "Simulation" | "Obsolete" | "Expression Controls" | "Audio"
        )
    });
    for fx in effects.skip(part).step_by(3) {
        let name = &fx.info.match_name;
        let mut rng = Rng::of(name);
        for least in [false, true] {
            let params = at_the_end(fx, &mut rng, least);
            let instance = instance(name, params.clone());
            let grown = EffectParams {
                layer_bounds: LAYER,
                ..EffectParams::new(&instance)
            };
            let bounds = fx.effect().output_bounds(&grown, LAYER);
            if LAYER.contains(&bounds) {
                continue;
            }
            checked += 1;
            let start = Instant::now();
            let what = format!(
                "{name}, controls at their {}",
                if least { "least" } else { "most" }
            );
            match drawn(fx, params.clone()) {
                Ok([largest, all]) => eprintln!(
                    "{what}: largest {largest}, all {all}, {:.1?}",
                    start.elapsed()
                ),
                Err(e) => wrong.push(format!("{what}: {e}\n    {params:?}")),
            }
        }
    }
    assert!(checked > 0);
    assert!(
        wrong.is_empty(),
        "{} of {checked}:\n{}",
        wrong.len(),
        wrong.join("\n")
    );
}

#[test]
fn what_grows_past_the_layer_takes_no_more_room_than_it_needs() {
    check(0);
}

#[test]
fn what_grows_past_the_layer_takes_no_more_room_than_it_needs_2() {
    check(1);
}

#[test]
fn what_grows_past_the_layer_takes_no_more_room_than_it_needs_3() {
    check(2);
}

/// Minimax with the largest Radius there is, every operation and channel.
#[test]
fn a_radius_of_32000_takes_a_few_times_the_picture() {
    if context().is_none() {
        return;
    }
    let fx = builtin("ADBE Minimax");
    for operation in 1..=4 {
        for repeat in [false, true] {
            for radius in [300.0, 32_000.0, 1e30] {
                let params = vec![
                    (1, Value::Int(operation)),
                    (2, Value::Float(radius)),
                    (3, Value::Int(2)),
                    (5, Value::Bool(repeat)),
                ];
                let [largest, all] = drawn(fx, params).unwrap();
                let most = LAYER.area() + ASKED.area();
                let how = format!("operation {operation}, {repeat}, {radius}");
                let times = [largest, all].map(|n| n as f64 / most as f64);
                eprintln!(
                    "{how}: largest {:.1} times, all {:.1} times",
                    times[0], times[1]
                );
                // (A maximum and then a minimum is the one that takes 2.0 and 8.5.)
                assert!(times[0] <= 3.0 && times[1] <= 10.0, "{how}: {times:?}");
            }
        }
    }
}
