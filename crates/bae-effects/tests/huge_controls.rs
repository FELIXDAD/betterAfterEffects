//! What an effect works with is as large as the picture and what is asked for of it, not as
//! its controls say: a Radius of 32,000 made Minimax ask for images of 40,000 by 40,000
//! pixels, and the computer ran out of memory.

mod common;

use bae_effects::{Builtin, Standalone};
use bae_model::{ParamKind, Value};
use bae_render::{EffectParams, IRect};
use common::{F32, Pixels, Rng, builtin, context, instance, max_diff, test_image};

const LAYER: IRect = IRect::new(0, 0, 96, 64);
/// What is asked for: the layer and something around it.
const ASKED: IRect = IRect::new(-24, -16, 120, 80);
/// An image may have so many times the pixels of both (the levels of a wide blur and what
/// they read around are some times that, of so small a picture).
const TIMES: u64 = 16;

/// Every slider of `fx` at its highest value (`least`: its lowest), and the other controls as
/// they come, or by chance.
fn at_the_end(fx: &Builtin, mut chance: Option<&mut Rng>, least: bool) -> Vec<(u32, Value)> {
    let value = |p: &bae_model::EffectParamDef| {
        if let ParamKind::Slider {
            valid_min,
            valid_max,
            integer,
            ..
        } = &p.kind
        {
            let v = if least { *valid_min } else { *valid_max };
            let value = match integer {
                true => Value::Int(v as i64),
                false => Value::Float(v),
            };
            return Some((p.id, value));
        }
        let rng = chance.as_deref_mut()?;
        let value = match &p.kind {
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

/// Texels of the largest image and of all, or what went wrong: also one of more than `most`.
fn drawn(fx: &Builtin, params: Vec<(u32, Value)>, most: u64) -> Result<[u64; 2], String> {
    let gpu = context().unwrap();
    let instance = instance(&fx.info.match_name, params);
    let params = EffectParams {
        layer_bounds: LAYER,
        ..EffectParams::new(&instance)
    };
    let mut target = Standalone::new(gpu.clone(), F32);
    target.most = most;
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

/// Those that must be among the effects looked at, whatever the others are.
const NAMED: &[&str] = &[
    "ADBE Box Blur2",
    "ADBE Channel Blur",
    "ADBE Drop Shadow",
    "ADBE Gaussian Blur 2",
    "ADBE Glo2",
    "ADBE Minimax",
    "ADBE Motion Blur",
    "ADBE Radial Shadow",
    "ADBE Simple Choker",
];

/// The effects that draw past the layer with their controls so: shadows, glows, blurs, what
/// grows or spreads. (Not those that simulate: their controls say how many things there are.)
fn check(part: usize) {
    if context().is_none() {
        return;
    }
    let (mut wrong, mut checked) = (Vec::new(), 0);
    let effects = bae_effects::builtins().iter().filter(|fx| {
        let left_out = ["Simulation", "Obsolete", "Expression Controls", "Audio"];
        !left_out.contains(&fx.info.category.as_str()) || fx.info.match_name.starts_with("ADBE PSL")
    });
    for fx in effects.skip(part).step_by(3) {
        let name = &fx.info.match_name;
        let mut rng = Rng::of(name);
        let (mut most, mut times) = ([0u64; 2], 0);
        // (Many grow with some of their switches only: a blur does not that repeats the
        // edges.)
        for n in 0..64 {
            let least = n % 2 == 1;
            let params = at_the_end(fx, (n > 1).then_some(&mut rng), least);
            let instance = instance(name, params.clone());
            let grown = EffectParams {
                layer_bounds: LAYER,
                ..EffectParams::new(&instance)
            };
            let bounds = fx.effect().output_bounds(&grown, LAYER);
            if LAYER.contains(&bounds) {
                continue;
            }
            times += 1;
            match drawn(fx, params.clone(), TIMES * (LAYER.area() + ASKED.area())) {
                Ok(got) => most = [0, 1].map(|i| most[i].max(got[i])),
                Err(e) => wrong.push(format!("{name}: {e}\n    {params:?}")),
            }
            if times == 4 {
                break;
            }
        }
        if times > 0 {
            checked += 1;
            let of = most.map(|n| n as f64 / (LAYER.area() + ASKED.area()) as f64);
            eprintln!("{name}: largest {:.1} times, all {:.1} times", of[0], of[1]);
        } else if NAMED.contains(&name.as_str()) {
            wrong.push(format!("{name}: was not looked at"));
        }
    }
    assert!(checked > 0);
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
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

/// Every layer style alone, its numbers at their highest and at their lowest, and then all of
/// them, with the shadows as far away as they go to either side. (Their Size ends at 250: they
/// may have so much more around, twice.)
#[test]
fn layer_styles_take_no_more_room_than_they_need() {
    use bae_model::layer_styles::{Control, GROUPS, Group, RENDER_ID};
    if context().is_none() {
        return;
    }
    let fx = builtin(RENDER_ID);
    let limit = 2 * ASKED.inflate(600).area();
    let controls = |group: &Group, least: bool, choice: i64| {
        let mut params = vec![(group.enabled, Value::Bool(true))];
        params.extend(group.fields.iter().filter_map(|f| {
            let value = match f.kind {
                Control::Number(_, lo, hi) => Value::Float(if least { lo } else { hi }),
                Control::Menu(_, names) => Value::Int(choice.min(names.len() as i64)),
                _ => return None,
            };
            Some((f.id, value))
        }));
        params
    };
    let mut wrong = Vec::new();
    let mut look = |name: &str, all: &[Vec<(u32, Value)>]| {
        let mut most = [0u64; 2];
        for (n, params) in all.iter().enumerate() {
            match drawn(fx, params.clone(), limit) {
                Ok(got) => most = [0, 1].map(|i| most[i].max(got[i])),
                Err(e) => wrong.push(format!("{name}, {n}: {e}")),
            }
        }
        let of = most.map(|n| n as f64 / (LAYER.area() + ASKED.area()) as f64);
        eprintln!("{name}: largest {:.1} times, all {:.1} times", of[0], of[1]);
    };
    for group in GROUPS {
        // (The menus: the technique, the style of a bevel, where a stroke lies.)
        let all = [(false, 1), (false, 2), (false, 3), (false, 5), (true, 1)];
        let all = all.map(|(least, choice)| controls(group, least, choice));
        look(group.name, &all);
    }
    let mut all = Vec::new();
    for (choice, spread) in [(1, 0.0), (1, 40.0), (2, 100.0)] {
        for distance in [0.0, 60.0, 400.0, 3_000.0, 30_000.0] {
            let mut params: Vec<_> = GROUPS
                .iter()
                .flat_map(|group| controls(group, false, choice))
                .collect();
            for (id, value) in [
                (105, 0.0),
                (205, 180.0),
                (106, distance),
                (206, distance),
                (107, spread),
                (207, spread),
                (309, spread),
            ] {
                params.retain(|p| p.0 != id);
                params.push((id, Value::Float(value)));
            }
            all.push(params);
        }
    }
    look("All layer styles", &all);
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// A drop shadow far away is the one at the layer, moved; and the other styles look the same
/// whether it is there or not: each measures and blurs where it reads.
#[test]
fn a_shadow_far_away_is_the_same_moved() {
    use bae_model::layer_styles::RENDER_ID;
    let Some(gpu) = context() else { return };
    let fx = builtin(RENDER_ID);
    let map = test_image(LAYER).upload(&gpu, F32);
    let draw = |params: &[&[(u32, Value)]], asked: IRect| {
        let instance = instance(RENDER_ID, params.concat());
        let params = EffectParams {
            layer_bounds: LAYER,
            ..EffectParams::new(&instance)
        };
        let mut target = Standalone::new(gpu.clone(), F32);
        let out = fx.render(&mut target, &params, &map, asked).unwrap();
        target.finish().unwrap();
        assert_eq!(out.rect, asked);
        let mut pixels = Pixels::download(&gpu, &out);
        pixels.rect = ASKED;
        (pixels, target.texels)
    };
    let float = Value::Float;
    let (mut wrong, mut compared) = (Vec::new(), 0);
    let mut same = |a: &Pixels, b: &Pixels, how: &str| {
        let (most, at, _) = max_diff(a, b, ASKED);
        compared += 1;
        if most.is_nan() || most > 1e-6 {
            wrong.push(format!("{how}: {most:e} at {at:?}"));
        }
    };
    for (size, spread) in [
        (12.0, 0.0),
        (12.0, 40.0),
        (12.0, 100.0),
        (60.0, 0.0),
        (60.0, 40.0),
    ] {
        let shadow = |angle: f64, distance: f64| {
            vec![
                (100, Value::Bool(true)),
                (103, float(100.0)),
                (105, float(angle)),
                (106, float(distance)),
                (107, float(spread)),
                (108, float(size)),
                (110, Value::Bool(false)),
            ]
        };
        // (Of the layer nothing shows but what it casts.)
        let clear = [(3, float(0.0))];
        let near = draw(&[&shadow(0.0, 0.0), &clear], ASKED).0;
        let there = near.data.iter().filter(|p| p[3] > 0.3).count();
        assert!(there > 500, "size {size}, spread {spread}: {there}");
        // An inner shadow the other way and a glow, both grown, the glow soft and precise.
        let others = |technique: i64| {
            vec![
                (200, Value::Bool(true)),
                (205, float(180.0)),
                (207, float(40.0)),
                (208, float(size)),
                (300, Value::Bool(true)),
                (308, Value::Int(technique)),
                (309, float(spread)),
                (310, float(size)),
            ]
        };
        let alone = [1, 2].map(|technique| draw(&[&others(technique)], ASKED));
        for (angle, side) in [(0.0, -1), (180.0, 1)] {
            for distance in [32, 704, 20_000] {
                let how =
                    format!("size {size}, spread {spread}, angle {angle}, distance {distance}");
                let shadow = shadow(angle, f64::from(distance));
                let x = side * distance;
                let away = IRect::new(ASKED.x0 + x, ASKED.y0, ASKED.x1 + x, ASKED.y1);
                let (far, room) = draw(&[&shadow, &clear], away);
                same(&far, &near, &how);
                if distance < 700 {
                    continue;
                }
                for (technique, (alone, room_alone)) in [1, 2].into_iter().zip(&alone) {
                    let how = format!("{how}, with a glow of technique {technique}");
                    let others = others(technique);
                    let (both, room_both) = draw(&[&others, &shadow], ASKED);
                    same(&both, alone, &how);
                    // (A little more than each alone: all are drawn where any of them is.)
                    let most = 2 * (room + room_alone);
                    assert!(room_both <= most, "{how}: {room_both} of {most}");
                    let (both, _) = draw(&[&others, &shadow, &clear], away);
                    same(&both, &far, &format!("{how}, where the shadow is"));
                }
            }
        }
    }
    assert!(
        wrong.is_empty(),
        "{} of {compared}:\n{}",
        wrong.len(),
        wrong.join("\n")
    );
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
                let [largest, all] = drawn(fx, params, u64::MAX).unwrap();
                let most = LAYER.area() + ASKED.area();
                let how = format!("operation {operation}, {repeat}, {radius}");
                let times = [largest, all].map(|n| n as f64 / most as f64);
                eprintln!(
                    "{how}: largest {:.1} times, all {:.1} times",
                    times[0], times[1]
                );
                // (A maximum and then a minimum is the one that takes 2.0 and 12.4.)
                assert!(times[0] <= 3.0 && times[1] <= 14.0, "{how}: {times:?}");
            }
        }
    }
}
