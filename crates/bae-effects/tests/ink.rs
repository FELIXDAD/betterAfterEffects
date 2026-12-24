//! Effects that draw a shape or text from just its own pixels
//! (`Effect::ink_output`) draw exactly what they draw from the whole
//! composition-sized surface, whatever their controls say.

mod common;

use bae_effects::{Builtin, Standalone};
use bae_model::{Time, Value};
use bae_render::effect::{LayerKind, ParameterSample};
use bae_render::{EffectParams, IRect};
use common::{F32, Pixels, Rng, context, instance, tolerance_scale, values};

/// The composition, and the picture's rectangle in it (render pixels).
const COMP: IRect = IRect::new(0, 0, 200, 140);
const INK: IRect = IRect::new(71, 43, 128, 90);

/// A soft-edged, coloured picture inside [`INK`].
fn picture(rect: IRect) -> Pixels {
    Pixels::new(rect, picture_at)
}

fn picture_at(x: i32, y: i32) -> [f32; 4] {
    let (dx, dy) = (f64::from(x) + 0.5 - 99.3, f64::from(y) + 0.5 - 66.2);
    let edge = 22.0 - (dx * dx * 0.7 + dy * dy).sqrt();
    let a = (edge.clamp(-0.5, 0.5) + 0.5) as f32;
    if !(INK.x0..INK.x1).contains(&x) || !(INK.y0..INK.y1).contains(&y) || a <= 0.0 {
        return [0.0; 4];
    }
    let a = if (x / 7 + y / 5) % 4 == 0 { a * 0.6 } else { a };
    let c = [
        (x % 19) as f32 / 18.0,
        (y % 13) as f32 / 12.0,
        ((x + 2 * y) % 23) as f32 / 22.0,
    ];
    [c[0] * a, c[1] * a, c[2] * a, a]
}

/// Draws `picture` (only its part in `input`) on the composition.
fn draw(
    gpu: &std::sync::Arc<bae_gpu::GpuContext>,
    fx: &Builtin,
    params: &EffectParams<'_>,
    picture: &dyn Fn(IRect) -> Pixels,
    input: IRect,
    output: IRect,
) -> Pixels {
    try_draw(gpu, fx, params, picture, input, output).unwrap()
}

/// [`draw`], or why it cannot be (a colour profile BAE does not read).
fn try_draw(
    gpu: &std::sync::Arc<bae_gpu::GpuContext>,
    fx: &Builtin,
    params: &EffectParams<'_>,
    picture: &dyn Fn(IRect) -> Pixels,
    input: IRect,
    output: IRect,
) -> Result<Pixels, bae_render::RenderError> {
    let effect = fx.effect();
    let out = if effect.full_surface() {
        output
    } else {
        output.intersect(&COMP)
    };
    let nothing = || Pixels::new(IRect::EMPTY, |_, _| [0.0; 4]);
    if out.is_empty() {
        return Ok(nothing());
    }
    let needed = effect.required_input(params, out, input);
    if needed.is_empty() {
        return Ok(nothing());
    }
    // Images are placed in full-resolution pixels.
    let size = (1.0 / params.scale) as i32;
    let times = |r: IRect| IRect::new(r.x0 * size, r.y0 * size, r.x1 * size, r.y1 * size);
    let texels = |r: IRect| IRect::new(r.x0 / size, r.y0 / size, r.x1 / size, r.y1 / size);
    let mut image = picture(needed).upload(gpu, F32);
    image.rect = times(needed);
    image.pixel_scale = f64::from(size);
    let mut target = Standalone::new(gpu.clone(), F32);
    // A map layer (Displacement Map) covers the composition.
    let mut map = common::test_image(COMP).upload(gpu, F32);
    map.rect = times(COMP);
    map.pixel_scale = f64::from(size);
    let layers = effect.layer_dependencies(params).into_iter();
    target.set_effect_inputs(layers.map(|dep| (dep, map.clone())).collect(), Vec::new());
    let mut image = fx.render(&mut target, params, &image, out)?;
    target.finish().unwrap();
    image.rect = texels(image.rect);
    let got = Pixels::download(gpu, &image);
    // Only the requested region is defined.
    Ok(Pixels::new(got.rect.intersect(&out), |x, y| got.get(x, y)))
}

/// The largest difference over the composition (infinities can be equal).
fn difference(a: &Pixels, b: &Pixels) -> f32 {
    let mut worst = 0.0f32;
    for y in COMP.y0..COMP.y1 {
        for x in COMP.x0..COMP.x1 {
            for (a, b) in a.get(x, y).into_iter().zip(b.get(x, y)) {
                if a != b {
                    let off = (a - b).abs();
                    worst = if off.is_nan() {
                        f32::INFINITY
                    } else {
                        worst.max(off)
                    };
                }
            }
        }
    }
    worst
}

#[test]
fn an_input_cropped_to_the_ink_draws_the_same() {
    check(0);
}

#[test]
fn an_input_cropped_to_the_ink_draws_the_same_2() {
    check(1);
}

#[test]
fn an_input_cropped_to_the_ink_draws_the_same_3() {
    check(2);
}

/// A blur that repeats the edges of its input draws the same from where that has anything,
/// in the middle and at an edge; a box blur, whose every iteration repeats the edges of the
/// one before, only where nothing gets to them.
#[test]
fn what_repeats_the_edges_draws_the_same_from_a_part() {
    let Some(gpu) = context() else { return };
    let hair = 0.125 / 255.0 * tolerance_scale(&gpu);
    // (Cut by the left and the upper edge.)
    let [dx, dy] = [INK.x0 + 9, INK.y0 + 11];
    let at_edge = |r: IRect| Pixels::new(r, |x, y| picture_at(x + dx, y + dy));
    let edge = IRect::new(0, 0, INK.x1 - dx, INK.y1 - dy);
    let (mut wrong, mut parts) = (Vec::new(), [0; 2]);
    for (name, repeat, most) in [
        // (In linear light: near black the last bit is 256 times as much. A processor that
        // draws reads the smaller image of a wide blur a hair beside where a GPU does.)
        (
            "ADBE Gaussian Blur 2",
            3,
            if common::software(&gpu) {
                1e-3
            } else {
                hair / 4.0
            },
        ),
        // (Half a level of 8 bits: a wide one runs on a smaller image, whose pixels are not the
        // same ones when its input is cropped.)
        ("ADBE Box Blur2", 4, hair.max(0.5 / 255.0)),
    ] {
        for (size, way) in [(1.5, 1), (4.0, 2), (9.0, 3), (13.7, 1), (60.0, 1)] {
            for scale in [1.0, 0.5] {
                // (Dimensions: the Gaussian's second control, the box blur's third.)
                let mut controls = vec![(1, Value::Float(size)), (repeat, Value::Bool(true))];
                controls.push((repeat - 1, Value::Int(way)));
                let instance = instance(name, controls);
                let large = |n: i32| (f64::from(n) / scale) as u32;
                let params = EffectParams {
                    scale,
                    layer_bounds: IRect::from_size(large(COMP.x1), large(COMP.y1)),
                    input_all: Some(COMP),
                    ..EffectParams::new(&instance)
                };
                let fx = common::builtin(name);
                for (i, ink) in [INK, edge].into_iter().enumerate() {
                    let Some(to) = fx.effect().ink_in_room(&params, ink, COMP) else {
                        continue;
                    };
                    parts[i] += 1;
                    let draw = |input, output| match i {
                        0 => draw(&gpu, fx, &params, &picture, input, output),
                        _ => draw(&gpu, fx, &params, &at_edge, input, output),
                    };
                    let want = draw(COMP, COMP);
                    let input = ink.inflate(1).intersect(&COMP);
                    for output in [to, COMP] {
                        let off = difference(&draw(input, output), &want);
                        if off > most {
                            wrong.push(format!("{name} {size} at {scale}, {ink:?}: {off}"));
                        }
                    }
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    assert!(parts[0] > 13 && parts[1] == 10, "{parts:?}");
}

#[test]
fn a_part_is_that_part_of_the_whole() {
    check_parts(0);
}

#[test]
fn a_part_is_that_part_of_the_whole_2() {
    check_parts(1);
}

#[test]
fn a_part_is_that_part_of_the_whole_3() {
    check_parts(2);
}

/// The tilings of CC RepeTile that turn tiles, and its blended borders, read other pixels
/// of the layer within the layer too. (By chance alone [`check_parts`] may miss them.)
#[test]
fn a_part_of_turned_tiles_and_blended_borders_is_that_of_the_whole() {
    let Some(gpu) = context() else { return };
    let photo = common::test_image(COMP);
    let photo = |r: IRect| Pixels::new(r, |x, y| photo.get(x, y));
    let name = "CC RepeTile";
    // Tiles that turn are 140 pixels large: this lies in the second one.
    let second = IRect::new(150, 10, 190, 50);
    let mut cases: Vec<_> = [6, 7, 8, 9, 10, 13, 14, 15]
        .map(|tiling| (tiling, 0.0, second))
        .into();
    // At the layer's left edge, and before that of the second tile.
    cases.push((1, 0.6, IRect::new(0, 50, 28, 80)));
    cases.push((7, 0.6, IRect::new(121, 60, 139, 80)));
    let mut wrong = Vec::new();
    for (tiling, blend, asked) in cases {
        let values = vec![(5, Value::Int(tiling)), (6, Value::Float(blend))];
        let instance = instance(name, values);
        let params = EffectParams {
            layer_bounds: COMP,
            ..EffectParams::new(&instance)
        };
        let fx = common::builtin(name);
        let draw = |output| draw(&gpu, fx, &params, &photo, COMP, output);
        let (whole, part) = (draw(COMP), draw(asked));
        assert_eq!(part.rect, asked);
        let whole = Pixels::new(asked, |x, y| whole.get(x, y));
        let bits = |p: &Pixels| -> Vec<_> { p.data.iter().map(|p| p.map(f32::to_bits)).collect() };
        if bits(&whole) != bits(&part) {
            wrong.push((tiling, blend));
        }
    }
    assert!(wrong.is_empty(), "tiling, Blend Borders: {wrong:?}");
}

/// CC Glass moves the picture far, past the layer's right and lower edge, where it folds
/// back: a part at the edge is that of the whole. (By chance alone [`check_parts`] misses
/// it.)
#[test]
fn a_part_of_folded_glass_is_that_of_the_whole() {
    let Some(gpu) = context() else { return };
    let photo = common::test_image(COMP);
    let photo = |r: IRect| Pixels::new(r, |x, y| photo.get(x, y));
    let name = "CC Glass";
    for asked in [
        IRect::new(COMP.x1 - 12, 40, COMP.x1, 52),
        IRect::new(40, COMP.y1 - 12, 52, COMP.y1),
    ] {
        let values = vec![
            // Blue is noise: as steep as it gets, 30 pixels all the way.
            (3, Value::Int(3)),
            (4, Value::Float(0.0)),
            (5, Value::Float(60.0)),
            (6, Value::Float(50.0)),
        ];
        let instance = instance(name, values);
        let params = EffectParams {
            layer_bounds: COMP,
            ..EffectParams::new(&instance)
        };
        let fx = common::builtin(name);
        let draw = |output| draw(&gpu, fx, &params, &photo, COMP, output);
        let (whole, part) = (draw(COMP), draw(asked));
        assert_eq!(part.rect, asked);
        let whole = Pixels::new(asked, |x, y| whole.get(x, y));
        let bits = |p: &Pixels| -> Vec<_> { p.data.iter().map(|p| p.map(f32::to_bits)).collect() };
        assert!(bits(&whole) == bits(&part), "{asked:?}");
    }
}

/// What says so ([`bae_render::Effect::same_in_parts`]) draws a part of its picture the
/// same to the last bit as it draws that part of the whole, or, if it says that
/// ([`bae_render::Effect::near_in_parts`]), within an eighth of a level of 8 bits: every
/// third from the one at `first`. (A processor that draws reads between the texels of a
/// blur's smaller image at places as fine as its floats are, which are a hair off in one of
/// another size, and an emboss makes more of that. GPUs do so in 256ths.)
fn check_parts(first: usize) {
    let Some(gpu) = context() else { return };
    let photo = common::test_image(COMP);
    let photo = |r: IRect| Pixels::new(r, |x, y| photo.get(x, y));
    let (mut wrong, mut checked) = (Vec::new(), 0);
    for fx in bae_effects::builtins().iter().skip(first).step_by(3) {
        let effect = fx.effect();
        let near = effect.near_in_parts();
        if !effect.renders_pixels() || !effect.same_in_parts() && !near {
            continue;
        }
        let name = &fx.info.match_name;
        let mut rng = Rng::of(name);
        let rounds = match std::env::var("BAE_ROUNDS") {
            Ok(rounds) => rounds.parse().unwrap(),
            Err(_) if common::software(&gpu) => 2,
            Err(_) => 6,
        };
        let mut drawn = 0;
        for round in 0..rounds {
            let scale = if round % 3 == 2 { 0.5 } else { 1.0 };
            let layer = IRect::from_size(
                (f64::from(COMP.x1) / scale) as u32,
                (f64::from(COMP.y1) / scale) as u32,
            );
            let size = [layer.x1.into(), layer.y1.into()];
            let instance = instance(name, values(fx, &mut rng, size));
            let time = Time::from_seconds(rng.within(0.0, 3.0));
            let params = EffectParams {
                scale,
                layer_bounds: layer,
                input_all: Some(COMP),
                time,
                comp_time: time,
                ..EffectParams::new(&instance)
            };
            if !effect.parameter_times(&params).is_empty() {
                wrong.push(format!("{name} reads other times"));
                break;
            }
            let mut side = |of: i32| {
                let from = rng.within(0.0, f64::from(of) * 0.7) as i32;
                (from, from + rng.within(1.0, f64::from(of - from)) as i32)
            };
            let ((x0, x1), (y0, y1)) = (side(COMP.x1), side(COMP.y1));
            let asked = IRect::new(x0, y0, x1, y1);
            let draw = |output| try_draw(&gpu, fx, &params, &photo, COMP, output);
            let (Ok(whole), Ok(part)) = (draw(COMP), draw(asked)) else {
                continue;
            };
            drawn += 1;
            let at = (y0..y1).flat_map(|y| (x0..x1).map(move |x| (x, y)));
            let near = if near {
                0.125 / 255.0 * tolerance_scale(&gpu)
            } else {
                0.0
            };
            // (Half a level of 8 bits.)
            let hair = if common::software(&gpu) {
                near.max(2e-3)
            } else {
                near
            };
            let off = |(x, y): (i32, i32)| {
                let pairs = whole.get(x, y).into_iter().zip(part.get(x, y));
                pairs
                    .filter(|(a, b)| a.to_bits() != b.to_bits())
                    .map(|(a, b)| {
                        Some((a - b).abs())
                            .filter(|d| !d.is_nan())
                            .unwrap_or(f32::MAX)
                    })
                    .fold(0.0, f32::max)
            };
            let worst = at.max_by(|a, b| off(*a).total_cmp(&off(*b)));
            if let Some((x, y)) = worst.filter(|at| off(*at) > hair) {
                wrong.push(format!(
                    "{name} at ({x}, {y}): {:?} in the whole, {:?} in {asked:?}; {:?} at {scale}",
                    whole.get(x, y),
                    part.get(x, y),
                    instance.params
                ));
            }
        }
        if drawn == 0 && wrong.last().is_none_or(|w: &String| !w.starts_with(name)) {
            wrong.push(format!("{name} was never drawn"));
        }
        checked += 1;
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    assert!(checked > 60, "{checked}");
}

/// Every third built-in effect from the one at `first`.
fn check(first: usize) {
    let Some(gpu) = context() else { return };
    let tolerance = tolerance_scale(&gpu) / 1024.0;
    let software = tolerance_scale(&gpu) > 1.0;
    let mut wrong = Vec::new();
    let mut checked = std::collections::BTreeSet::new();
    for fx in bae_effects::builtins().iter().skip(first).step_by(3) {
        let name = &fx.info.match_name;
        let effect = fx.effect();
        if !effect.renders_pixels() {
            continue;
        }
        // Its half-size copies start at the picture's corner.
        let tolerance = match name.as_str() {
            "ADBE Gaussian Blur 2" => tolerance.max(2.0 / 255.0),
            // Transparent pixels lend it colours from inside the picture: past
            // the edge of a cropped one, those of the edge. At the amounts a
            // layer is sharpened by less than half a level; at 250 % up to 3.
            "ADBE Unsharp Mask2" => tolerance.max(1.0 / 255.0),
            _ => tolerance,
        };
        let mut rng = Rng::of(name);
        // What moves the picture has more to get wrong. A software GPU takes
        // over ten minutes for as many as a real one draws in half a minute.
        let rounds = match (fx.info.category == "Distort", software) {
            (true, false) => 30,
            (false, false) | (true, true) => 6,
            (false, true) => 3,
        };
        for round in 0..rounds {
            let scale = if round % 3 == 2 { 0.5 } else { 1.0 };
            let layer = IRect::from_size(
                (f64::from(COMP.x1) / scale) as u32,
                (f64::from(COMP.y1) / scale) as u32,
            );
            let size = [layer.x1.into(), layer.y1.into()];
            let mut controls = values(fx, &mut rng, size);
            // Median reads its whole window again and again at every pixel:
            // with a wide one a software GPU was at it for 23 minutes.
            if software && name == "ADBE PS Median" {
                for (_, value) in &mut controls {
                    if let Value::Int(radius) = value {
                        *radius = 1 + *radius % 6;
                    }
                }
            }
            let instance = instance(name, controls);
            let time = Time::from_seconds(rng.within(0.0, 3.0));
            let params = EffectParams {
                scale,
                layer_bounds: layer,
                layer_kind: LayerKind::Text,
                input_all: Some(COMP),
                time,
                comp_time: time,
                ..EffectParams::new(&instance)
            };
            let samples = effect.parameter_times(&params).into_iter().map(|time| {
                let mut values = values(fx, &mut rng, size);
                values.retain(|(id, _)| effect.parameter_ids().contains(id));
                ParameterSample { time, values }
            });
            let mut samples: Vec<_> = samples.collect();
            samples.sort_by_key(|s| s.time);
            let params = EffectParams {
                parameter_samples: &samples,
                ..params
            };
            // (One that repeats the edges of its input gets a transparent pixel around.)
            let (told, mut ink) = (effect.ink_output(&params, INK), INK);
            let Some(tight) = told.or_else(|| {
                ink = INK.inflate(1);
                effect.ink_in_room(&params, INK, COMP)
            }) else {
                continue;
            };
            checked.insert(name.as_str());
            let whole = effect.output_bounds(&params, COMP);
            let tight = tight.intersect(&whole);
            let draw = |picture: &dyn Fn(IRect) -> Pixels, input, output| {
                draw(&gpu, fx, &params, picture, input, output)
            };
            let want = draw(&picture, COMP, whole);
            let blank = |r| Pixels::new(r, |_, _| [0.0; 4]);
            for (what, off) in [
                ("cropped", difference(&draw(&picture, ink, tight), &want)),
                // Asked for more than it draws, the rest is transparent.
                (
                    "and drawn whole",
                    difference(&draw(&picture, ink, whole), &want),
                ),
                (
                    "without a picture",
                    difference(&draw(&blank, COMP, whole), &blank(COMP)),
                ),
            ] {
                if off > tolerance {
                    wrong.push(format!(
                        "{name} {what}: off by {off}, {:?} at {scale}",
                        instance.params
                    ));
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    // Colour and noise effects, the blurs, Drop Shadow, Glow...
    assert!(checked.len() > 20, "{checked:?}");
}
