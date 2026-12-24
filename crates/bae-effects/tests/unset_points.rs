//! A point nobody set is where its default is on the layer, whatever the layer's size: the
//! definition has it as a share of the layer, or for one of 640 by 360. An effect that takes
//! the number as pixels works around the layer's corner, alike in a part and in the whole.

mod common;

use bae_effects::{Builtin, Standalone};
use bae_model::effect::PointDefaultSpace;
use bae_model::{ParamKind, Time, Value};
use bae_render::{EffectParams, IRect};
use common::{F32, Pixels, Rng, builtin, context, instance, test_image, values};

/// Not of the shape the defaults are for.
const LAYER: IRect = IRect {
    x0: 0,
    y0: 0,
    x1: 210,
    y1: 160,
};

/// The points of `fx` that are somewhere on the layer when nobody set them, and where.
fn relative_points(fx: &Builtin) -> Vec<(u32, Value)> {
    let size = LAYER.size().map(f64::from);
    let place = |p: &bae_model::EffectParamDef| {
        let space = p.flags.point_default_space();
        let point = matches!(p.kind, ParamKind::Point | ParamKind::Point3d);
        if !point || space == PointDefaultSpace::Pixels {
            return None;
        }
        let at = match p.default.as_ref()? {
            Value::Vec2(xy) => Value::Vec2(space.layer_pixels(*xy, size)),
            Value::Vec3([x, y, z]) if space == PointDefaultSpace::LayerFraction => {
                let [x, y] = space.layer_pixels([*x, *y], size);
                Value::Vec3([x, y, z * size[1]])
            }
            _ => return None,
        };
        Some((p.id, at))
    };
    fx.def().params.iter().filter_map(place).collect()
}

fn draw(fx: &Builtin, params: Vec<(u32, Value)>, input: &Pixels, output: IRect) -> Pixels {
    let gpu = context().unwrap();
    let instance = instance(&fx.info.match_name, params);
    let params = EffectParams {
        layer_bounds: LAYER,
        time: Time::from_seconds(1.0),
        comp_time: Time::from_seconds(1.0),
        ..EffectParams::new(&instance)
    };
    let mut target = Standalone::new(gpu.clone(), F32);
    // A map layer is as large as the layer.
    let map = test_image(LAYER).upload(&gpu, F32);
    let layers = fx.effect().layer_dependencies(&params).into_iter();
    target.set_effect_inputs(layers.map(|dep| (dep, map.clone())).collect(), Vec::new());
    let image = input.upload(&gpu, F32);
    let out = fx.render(&mut target, &params, &image, output);
    let out = out.unwrap_or_else(|e| panic!("{}: {e}", fx.info.match_name));
    target.finish().unwrap();
    Pixels::download(&gpu, &out)
}

/// How many pixels of the layer differ enough to see.
fn different(a: &Pixels, b: &Pixels) -> usize {
    let differs = |x, y| {
        let mut pairs = a.get(x, y).into_iter().zip(b.get(x, y));
        pairs.any(|(a, b)| a != b && ((a - b).abs() > 0.02 || (a - b).is_nan()))
    };
    let all = (LAYER.y0..LAYER.y1).flat_map(|y| (LAYER.x0..LAYER.x1).map(move |x| (x, y)));
    all.filter(|&(x, y)| differs(x, y)).count()
}

/// `part` of three: they run beside each other.
fn check(part: usize) {
    if context().is_none() {
        return;
    }
    let input = test_image(LAYER);
    let (mut wrong, mut checked) = (Vec::new(), 0);
    let with_points = |fx: &&Builtin| !relative_points(fx).is_empty();
    for fx in (bae_effects::builtins().iter().filter(with_points))
        .skip(part)
        .step_by(3)
    {
        let points = relative_points(fx);
        let mut rng = Rng::of(&fx.info.match_name);
        checked += 1;
        for round in 0..3 {
            // First as it comes, then with other controls, but for these points.
            let mut unset = match round {
                0 => Vec::new(),
                _ => values(fx, &mut rng, LAYER.size().map(f64::from)),
            };
            unset.retain(|(id, _)| points.iter().all(|(point, _)| point != id));
            let set = [unset.clone(), points.clone()].concat();
            let n = different(
                &draw(fx, unset.clone(), &input, LAYER),
                &draw(fx, set, &input, LAYER),
            );
            // (On the edge between two pixels rounding decides.)
            if n > 60 {
                wrong.push(format!("{}: {n} pixels, {unset:?}", fx.info.match_name));
                break;
            }
        }
    }
    assert!(checked > 12, "only {checked} effects have such points");
    assert!(
        wrong.is_empty(),
        "{} of {checked}:\n{}",
        wrong.len(),
        wrong.join("\n")
    );
}

#[test]
fn an_unset_point_is_where_its_default_is_on_the_layer() {
    check(0);
}

#[test]
fn an_unset_point_is_where_its_default_is_on_the_layer_2() {
    check(1);
}

#[test]
fn an_unset_point_is_where_its_default_is_on_the_layer_3() {
    check(2);
}

/// Radial Blur, whose Center nobody set: a part is that part of the whole, both go around
/// the middle of the layer, and what it says it reaches is all it reaches.
#[test]
fn an_unset_center_of_radial_blur_is_the_middle_in_parts_too() {
    if context().is_none() {
        return;
    }
    let fx = builtin("ADBE Radial Blur");
    let input = test_image(LAYER);
    let middle = Value::Vec2(LAYER.size().map(|n| f64::from(n) * 0.5));
    // Something small, away from the middle and from the corner.
    let small = IRect::new(130, 40, 146, 52);
    let alone = Pixels::new(LAYER, |x, y| {
        let there = (small.x0..small.x1).contains(&x) && (small.y0..small.y1).contains(&y);
        [f32::from(u8::from(there)); 4]
    });
    // Spin, and zoom.
    for kind in [1, 2] {
        let unset = vec![(1, Value::Float(25.0)), (3, Value::Int(kind))];
        let set = [unset.clone(), vec![(2, middle.clone())]].concat();
        let whole = draw(fx, unset.clone(), &input, LAYER);
        assert_eq!(
            different(&whole, &draw(fx, set, &input, LAYER)),
            0,
            "{kind}"
        );
        assert!(
            different(&whole, &input) > 1000,
            "{kind}: nothing is blurred"
        );
        let instance = instance("ADBE Radial Blur", unset.clone());
        let params = EffectParams {
            layer_bounds: LAYER,
            input_all: Some(LAYER),
            ..EffectParams::new(&instance)
        };
        for part in [
            IRect::new(10, 12, 60, 50),
            IRect::new(90, 60, 125, 100),
            IRect::new(150, 110, 210, 160),
        ] {
            let read = fx.effect().required_input(&params, part, LAYER);
            let crop = Pixels::new(read, |x, y| input.get(x, y));
            let got = draw(fx, unset.clone(), &crop, part);
            common::assert_close(&got, &whole, part, 0.002, &format!("{kind}, {part:?}"));
        }
        let reach = fx.effect().ink_in_room(&params, small, LAYER);
        let reach = reach.unwrap_or(LAYER).inflate(1);
        let blurred = draw(fx, unset, &alone, LAYER);
        let beyond = (LAYER.y0..LAYER.y1).flat_map(|y| (LAYER.x0..LAYER.x1).map(move |x| (x, y)));
        for (x, y) in beyond {
            let inside = reach.contains(&IRect::new(x, y, x + 1, y + 1));
            let there = blurred.get(x, y)[3];
            assert!(
                inside || there < 0.001,
                "{kind}: {there} at {x}, {y}, beyond {reach:?}"
            );
        }
    }
}
