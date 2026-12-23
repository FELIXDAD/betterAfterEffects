//! Reduced preview resolutions: images are placed in full-resolution pixels,
//! the region an effect is asked for in render pixels.

mod common;

use bae_effects::Standalone;
use bae_render::{EffectParams, IRect};
use common::{F32, Pixels, Rng, context, instance, values};
use std::sync::{
    Mutex,
    atomic::{AtomicUsize, Ordering},
};

/// An effect written for full resolution gave a quarter of the layer (Turbulent
/// Displace, later Levels and Hue/Saturation), and the rest of it was missing.
#[test]
fn every_effect_covers_the_layer_at_half_resolution() {
    let Some(gpu) = context() else { return };
    let half = IRect::from_size(100, 74);
    let layer = IRect::from_size(200, 148);
    let source = Pixels::new(half, |x, _| {
        let v = x as f32 / 100.0;
        [0.9 * v, 0.8 * v, 0.3, 1.]
    });
    let mut image = source.upload(&gpu, F32);
    image.rect = layer;
    image.pixel_scale = 2.;
    let effects: Vec<_> = (bae_effects::builtins().iter())
        .filter(|fx| fx.effect().renders_pixels())
        .collect();
    let settings = if common::software(&gpu) { 1 } else { 3 };
    let next = AtomicUsize::new(0);
    let wrong = Mutex::new(Vec::new());
    // Most of the time goes into compiling shaders, one per thread.
    std::thread::scope(|scope| {
        for _ in 0..4 {
            scope.spawn(|| {
                while let Some(fx) = effects.get(next.fetch_add(1, Ordering::Relaxed)) {
                    let effect = fx.effect();
                    let mut rng = Rng::of(&fx.info.match_name);
                    for _ in 0..settings {
                        let inst =
                            instance(&fx.info.match_name, values(fx, &mut rng, [200., 148.]));
                        let p = EffectParams {
                            layer_bounds: layer,
                            scale: 0.5,
                            ..EffectParams::new(&inst)
                        };
                        let roi = effect.output_bounds(&p, half).intersect(&half);
                        let mut target = Standalone::new(gpu.clone(), F32);
                        // (Some colour profiles are not supported.)
                        let Ok(out) = fx.render(&mut target, &p, &image, roi) else {
                            continue;
                        };
                        target.finish().unwrap();
                        let asked = IRect::new(2 * roi.x0, 2 * roi.y0, 2 * roi.x1, 2 * roi.y1);
                        if !out.rect.contains(&asked) {
                            wrong.lock().unwrap().push(format!(
                                "{}: {:?} of {asked:?}, {:?}",
                                fx.info.match_name, out.rect, inst.params
                            ));
                            break;
                        }
                    }
                }
            });
        }
    });
    let wrong = wrong.into_inner().unwrap();
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}
