//! In 8 and 16 bpc projects an effect's result holds nothing below black or
//! above white, as in AE, whose pictures are whole numbers there: the next
//! effect does not see what was cut off.
mod common;

use bae_gpu::wgpu::TextureFormat::Rgba32Float;
use bae_model::{PrimPath, Value};
use bae_render::{
    BitDepth, EffectParams, IRect, LayerContent, RenderComp, RenderEffect, RenderLayer,
    RenderRequest, Renderer,
};
use common::*;

/// How far the pixels of `out` are outside what a premultiplied 8 or 16 bpc
/// picture can hold.
fn outside(out: &Pixels) -> f32 {
    out.data.iter().fold(0f32, |worst, c| {
        let a = c[3];
        let over = c[..3].iter().map(|v| (v - a.clamp(0., 1.)).max(-v));
        let off = over.fold((a - 1.).max(-a), f32::max);
        if off.is_nan() {
            f32::INFINITY
        } else {
            worst.max(off)
        }
    })
}

#[test]
fn effects_cut_off_what_8_and_16_bpc_cannot_hold() {
    let Some(gpu) = context() else { return };
    let rect = IRect::from_size(96, 64);
    let input = test_image(rect).map(|c| {
        let a = c[3];
        [c[0].min(a), c[1].min(a), c[2].min(a), a]
    });
    let settings = if software(&gpu) { 1 } else { 12 };
    let effects: Vec<_> = (bae_effects::builtins().iter())
        .filter(|fx| fx.effect().renders_pixels())
        .collect();
    // What the effect before can leave to those that go on without a cut.
    let open = input.map(|c| [2. * c[0], c[1] - 0.4 * c[3], 1.5 * c[2], c[3]]);
    let next = std::sync::atomic::AtomicUsize::new(0);
    let wrong = std::sync::Mutex::new(Vec::new());
    std::thread::scope(|scope| {
        for _ in 0..4 {
            scope.spawn(|| {
                while let Some(fx) =
                    effects.get(next.fetch_add(1, std::sync::atomic::Ordering::Relaxed))
                {
                    let name = fx.info.match_name.as_str();
                    let mut rng = Rng::of(name);
                    let mut worst = (0f32, 0);
                    for k in 0..=settings {
                        let params = if k == 0 {
                            Vec::new()
                        } else {
                            let mut other = values(fx, &mut rng, [96., 64.]);
                            for (_, value) in &mut other {
                                if let bae_model::Value::Int(n) = value {
                                    *n = (*n).min(40);
                                }
                            }
                            other
                        };
                        let inst = instance(name, params);
                        let draw = |input: &Pixels, open_input| {
                            let mut target = bae_effects::Standalone::new(gpu.clone(), Rgba32Float);
                            let image = input.upload(&gpu, Rgba32Float);
                            let p = EffectParams {
                                open_input,
                                ..EffectParams::new(&inst)
                            };
                            // (Some colour profiles are not supported.)
                            let out = fx.render(&mut target, &p, &image, rect).ok()?;
                            target.finish().unwrap();
                            // (The render graph sees to an input handed on.)
                            (out.texture != image.texture).then(|| Pixels::download(&gpu, &out))
                        };
                        let kept = fx.effect().keeps_range().then(|| draw(&open, true));
                        let drawn = [draw(&input, false), kept.flatten()];
                        let off = drawn.iter().flatten().map(outside).fold(0., f32::max);
                        if off > worst.0 {
                            worst = (off, k);
                        }
                    }
                    if worst.0 > 0.5 / 255. {
                        let line = format!("{name}: {} (setting {})", worst.0, worst.1);
                        wrong.lock().unwrap().push(line);
                    }
                }
            });
        }
    });
    let mut wrong = wrong.into_inner().unwrap();
    wrong.sort();
    assert!(wrong.is_empty(), "{}:\n{}", wrong.len(), wrong.join("\n"));
}

/// An 8 bpc level after `effects`, one after the other, on a gray of `level`.
fn after(
    renderer: &mut Renderer,
    depth: BitDepth,
    level: f32,
    effects: &[(&str, &[(u32, f64)])],
) -> f32 {
    let path = |s: &str| PrimPath::new(s).unwrap();
    let mut comp = RenderComp::new(path("/comps/main"), 16, 16);
    let color = [level / 255., level / 255., level / 255., 1.];
    let content = LayerContent::Solid {
        color,
        width: 16,
        height: 16,
    };
    let mut layer = RenderLayer::new(path("/comps/main/layers/a"), content);
    layer.effects = (effects.iter().enumerate())
        .map(|(i, (name, params))| RenderEffect {
            path: path(&format!("/comps/main/layers/a/effects/e{i}")),
            enabled: true,
            effect: (*name).into(),
            params: params
                .iter()
                .map(|(id, v)| (*id, Value::Float(*v)))
                .collect(),
        })
        .collect();
    comp.layers.push(layer);
    let mut request = RenderRequest::full();
    request.depth = depth;
    let frame = renderer.render_frame(&comp, &request).unwrap();
    let gpu = context().unwrap();
    Pixels::download(&gpu, &frame.image).get(8, 8)[0] * 255.
}

/// Levels read off After Effects 26.2.1 (8 and 16 bpc, GPU acceleration on).
#[test]
fn values_above_white_pass_between_the_effects_they_do_in_after_effects() {
    let Some(gpu) = context() else { return };
    let mut renderer = Renderer::new(gpu.clone());
    bae_effects::register(
        &mut bae_model::EffectRegistry::new(),
        renderer.effects_mut(),
    );
    const UP: (&str, &[(u32, f64)]) = ("ADBE Exposure2", &[(3, 1.)]);
    const DOWN: (&str, &[(u32, f64)]) = ("ADBE Exposure2", &[(3, -1.)]);
    const SAME: (&str, &[(u32, f64)]) = ("ADBE Exposure2", &[(3, 0.)]);
    const HALF: (&str, &[(u32, f64)]) = ("ADBE CHANNEL MIXER", &[(1, 50.), (6, 50.), (11, 50.)]);
    const DOUBLE: (&str, &[(u32, f64)]) =
        ("ADBE CHANNEL MIXER", &[(1, 200.), (6, 200.), (11, 200.)]);
    let most = tolerance_scale(&gpu);
    for depth in [BitDepth::Bpc8, BitDepth::Bpc16] {
        for (effects, want) in [
            (&[UP, DOWN][..], 220.),
            (&[UP, HALF], 127.5),
            (&[UP, SAME, HALF], 127.5),
            (&[UP, SAME, DOWN], 220.),
            (&[DOUBLE, DOWN], 191.),
            (&[UP, SAME], 255.),
        ] {
            let got = after(&mut renderer, depth, 220., effects);
            assert!(
                (got - want).abs() <= most,
                "{effects:?} {depth:?}: {got}, not {want}"
            );
        }
    }
    let got = after(&mut renderer, BitDepth::Float32, 220., &[DOUBLE, HALF]);
    assert!((got - 220.).abs() <= most, "32 bpc: {got}");
}
