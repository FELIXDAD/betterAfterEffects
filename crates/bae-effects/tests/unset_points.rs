//! A point nobody set is where its default is on the layer, whatever the layer's size: the
//! definition has it as a share of the layer, or for one of 640 by 360. An effect that takes
//! the number as pixels works around the layer's corner, alike in a part and in the whole.

mod common;

use std::sync::Arc;

use bae_effects::{Builtin, Standalone};
use bae_gpu::GpuContext;
use bae_model::effect::PointDefaultSpace;
use bae_model::{ParamKind, Time, Value};
use bae_render::{EffectParams, GpuImage, IRect};
use common::{F32, Pixels, Rng, builtin, context, instance, software, test_image, values};

/// What the effects are drawn on.
struct Layer {
    gpu: Arc<GpuContext>,
    /// Not of the shape the defaults are for.
    rect: IRect,
    /// The picture; a map layer is as large, and the same.
    image: GpuImage,
}

impl Layer {
    fn new(gpu: &Arc<GpuContext>, width: i32, height: i32) -> Self {
        let rect = IRect::new(0, 0, width, height);
        Self {
            gpu: gpu.clone(),
            rect,
            image: test_image(rect).upload(gpu, F32),
        }
    }

    fn size(&self) -> [f64; 2] {
        self.rect.size().map(f64::from)
    }

    fn pixels(&self) -> impl Iterator<Item = (i32, i32)> + use<> {
        let r = self.rect;
        (r.y0..r.y1).flat_map(move |y| (r.x0..r.x1).map(move |x| (x, y)))
    }

    /// `output` of what `fx` makes of `input`.
    fn draw(
        &self,
        fx: &Builtin,
        params: Vec<(u32, Value)>,
        input: &GpuImage,
        output: IRect,
    ) -> Pixels {
        let instance = instance(&fx.info.match_name, params);
        let params = EffectParams {
            layer_bounds: self.rect,
            time: Time::from_seconds(1.0),
            comp_time: Time::from_seconds(1.0),
            ..EffectParams::new(&instance)
        };
        let mut target = Standalone::new(self.gpu.clone(), F32);
        let layers = fx.effect().layer_dependencies(&params).into_iter();
        let maps = layers.map(|dep| (dep, self.image.clone()));
        target.set_effect_inputs(maps.collect(), Vec::new());
        let out = fx.render(&mut target, &params, input, output);
        let out = out.unwrap_or_else(|e| panic!("{}: {e}", fx.info.match_name));
        target.finish().unwrap();
        Pixels::download(&self.gpu, &out)
    }

    /// How many pixels of the layer differ enough to see.
    fn different(&self, a: &Pixels, b: &Pixels) -> usize {
        let differs = |x, y| {
            let mut pairs = a.get(x, y).into_iter().zip(b.get(x, y));
            pairs.any(|(a, b)| a != b && ((a - b).abs() > 0.02 || (a - b).is_nan()))
        };
        self.pixels().filter(|&(x, y)| differs(x, y)).count()
    }
}

/// The points of `fx` that are somewhere on the layer when nobody set them, and where on one
/// of `size`.
fn relative_points(fx: &Builtin, size: [f64; 2]) -> Vec<(u32, Value)> {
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

/// Controls of `fx` by chance.
fn by_chance(fx: &Builtin, size: [f64; 2]) -> Vec<(u32, Value)> {
    let name = &fx.info.match_name;
    let mut all = values(fx, &mut Rng::of(name), size);
    if name == "APC Wave World" {
        // Its water is worked out on the processor, 90 steps a second: a grid of a thousand
        // columns after some seconds of pre-roll took four minutes here, all other effects
        // together ten seconds.
        for (id, value) in &mut all {
            match (*id, value) {
                (24, Value::Float(seconds)) => *seconds = seconds.min(0.3),
                (26, Value::Float(columns)) => *columns = columns.min(40.0),
                _ => {}
            }
        }
    }
    all
}

/// `part` of three: they run beside each other. Every effect is compared as it comes; with a
/// graphics card also with other controls (without one that takes too long).
fn check(part: usize) {
    let Some(gpu) = context() else { return };
    let slow = software(&gpu);
    let layer = match slow {
        true => Layer::new(&gpu, 105, 80),
        false => Layer::new(&gpu, 210, 160),
    };
    let size = layer.size();
    let (mut wrong, mut checked) = (Vec::new(), 0);
    let with_points = |fx: &&Builtin| !relative_points(fx, size).is_empty();
    for fx in (bae_effects::builtins().iter().filter(with_points))
        .skip(part)
        .step_by(3)
    {
        let points = relative_points(fx, size);
        checked += 1;
        let mut rounds = vec![Vec::new()];
        if !slow {
            rounds.push(by_chance(fx, size));
        }
        for mut unset in rounds {
            unset.retain(|(id, _)| points.iter().all(|(point, _)| point != id));
            let set = [unset.clone(), points.clone()].concat();
            let [unset_draws, set_draws] =
                [unset.clone(), set].map(|p| layer.draw(fx, p, &layer.image, layer.rect));
            let n = layer.different(&unset_draws, &set_draws);
            // (On the edge between two pixels rounding decides.)
            if n as u64 > layer.rect.area() / 560 {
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
    let Some(gpu) = context() else { return };
    let layer = Layer::new(&gpu, 210, 160);
    let fx = builtin("ADBE Radial Blur");
    let input = test_image(layer.rect);
    let middle = Value::Vec2(layer.size().map(|n| n * 0.5));
    // Something small, away from the middle and from the corner.
    let small = IRect::new(130, 40, 146, 52);
    let alone = Pixels::new(layer.rect, |x, y| {
        let there = (small.x0..small.x1).contains(&x) && (small.y0..small.y1).contains(&y);
        [f32::from(u8::from(there)); 4]
    });
    let alone = alone.upload(&gpu, F32);
    // Spin, and zoom.
    for kind in [1, 2] {
        let unset = vec![(1, Value::Float(25.0)), (3, Value::Int(kind))];
        let set = [unset.clone(), vec![(2, middle.clone())]].concat();
        let [whole, around_middle] =
            [unset.clone(), set].map(|p| layer.draw(fx, p, &layer.image, layer.rect));
        assert_eq!(layer.different(&whole, &around_middle), 0, "{kind}");
        let blurred = layer.different(&whole, &input);
        assert!(blurred > 1000, "{kind}: nothing is blurred");
        let instance = instance("ADBE Radial Blur", unset.clone());
        let params = EffectParams {
            layer_bounds: layer.rect,
            input_all: Some(layer.rect),
            ..EffectParams::new(&instance)
        };
        for part in [
            IRect::new(10, 12, 60, 50),
            IRect::new(90, 60, 125, 100),
            IRect::new(150, 110, 210, 160),
        ] {
            let read = fx.effect().required_input(&params, part, layer.rect);
            let crop = Pixels::new(read, |x, y| input.get(x, y)).upload(&gpu, F32);
            let got = layer.draw(fx, unset.clone(), &crop, part);
            common::assert_close(&got, &whole, part, 0.002, &format!("{kind}, {part:?}"));
        }
        let reach = fx.effect().ink_in_room(&params, small, layer.rect);
        let reach = reach.unwrap_or(layer.rect).inflate(1);
        let blurred = layer.draw(fx, unset, &alone, layer.rect);
        for (x, y) in layer.pixels() {
            let inside = reach.contains(&IRect::new(x, y, x + 1, y + 1));
            let there = blurred.get(x, y)[3];
            assert!(
                inside || there < 0.001,
                "{kind}: {there} at {x}, {y}, beyond {reach:?}"
            );
        }
    }
}
