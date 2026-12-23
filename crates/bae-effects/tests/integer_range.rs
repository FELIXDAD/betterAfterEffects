//! In 8 and 16 bpc projects an effect's result holds nothing below black or
//! above white, and nothing between two levels, as in AE, whose pictures are
//! whole numbers there: the next effect does not see what was cut off.
mod common;

use bae_gpu::wgpu::TextureFormat::Rgba32Float;
use bae_model::{PrimPath, Value};
use bae_render::{
    BitDepth, EffectParams, IRect, LayerContent, RenderComp, RenderEffect, RenderLayer,
    RenderRequest, Renderer, Store,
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

/// How far the straight colour and alpha of `out` are from 8 bpc levels.
fn between_levels(out: &Pixels) -> f32 {
    let off = |level: f32| (level - level.round()).abs();
    (out.data.iter().filter(|c| c[3] > 0.)).fold(0f32, |worst, c| {
        let worst = worst.max(off(c[3] * 255.));
        (c[..3].iter()).fold(worst, |worst, v| worst.max(off(v / c[3] * 255.)))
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
    let settings = if software(&gpu) { 1 } else { 2 };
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
                    let mut fraction = 0f32;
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
                        let draw = |input: &Pixels, before| {
                            let mut target = bae_effects::Standalone::new(gpu.clone(), Rgba32Float);
                            let image = input.upload(&gpu, Rgba32Float);
                            let p = EffectParams {
                                input: before,
                                whole: true,
                                ..EffectParams::new(&inst)
                            };
                            // (Some colour profiles are not supported.)
                            let out = fx.render(&mut target, &p, &image, rect).ok()?;
                            target.finish().unwrap();
                            // (The render graph sees to an input handed on.)
                            (out.texture != image.texture).then(|| Pixels::download(&gpu, &out))
                        };
                        let kept = fx.effect().range().takes.then(|| draw(&open, Store::All));
                        let drawn = [draw(&input, Store::Whole8), kept.flatten()];
                        let off = drawn.iter().flatten().map(outside).fold(0., f32::max);
                        if off > worst.0 {
                            worst = (off, k);
                        }
                        let off = drawn.iter().flatten().map(between_levels);
                        fraction = off.fold(fraction, f32::max);
                    }
                    // (Layer styles are drawn after a layer's effects.)
                    if fraction > 0.02 && name != "bae.effects/layer-styles" {
                        let line = format!("{name}: {fraction} between two levels");
                        wrong.lock().unwrap().push(line);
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

type Applied<'a> = (&'a str, &'a [(u32, f64)]);

fn path(s: &str) -> PrimPath {
    PrimPath::new(s).unwrap()
}

/// `content` with `effects`, one after the other, alone in a composition.
fn comp(content: LayerContent, effects: &[Applied<'_>]) -> RenderComp {
    let mut comp = RenderComp::new(path("/comps/main"), 16, 16);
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
    comp
}

fn gray(level: f32) -> LayerContent {
    LayerContent::Solid {
        color: [level / 255., level / 255., level / 255., 1.],
        width: 16,
        height: 16,
    }
}

/// The 8 bpc level in the middle of `comp`.
fn shown(renderer: &mut Renderer, depth: BitDepth, comp: &RenderComp) -> f32 {
    let mut request = RenderRequest::full();
    request.depth = depth;
    let frame = renderer.render_frame(comp, &request).unwrap();
    let gpu = context().unwrap();
    Pixels::download(&gpu, &frame.image).get(8, 8)[0] * 255.
}

fn renderer(gpu: &std::sync::Arc<bae_gpu::GpuContext>) -> Renderer {
    let mut renderer = Renderer::new(gpu.clone());
    bae_effects::register(
        &mut bae_model::EffectRegistry::new(),
        renderer.effects_mut(),
    );
    renderer
}

const UP: Applied<'_> = ("ADBE Exposure2", &[(3, 1.)]);
const DOWN: Applied<'_> = ("ADBE Exposure2", &[(3, -1.)]);

/// Levels read off After Effects 26.2.1 (8 and 16 bpc, GPU acceleration on).
#[test]
fn values_above_white_pass_between_the_effects_they_do_in_after_effects() {
    let Some(gpu) = context() else { return };
    let mut renderer = renderer(&gpu);
    const SAME: Applied<'_> = ("ADBE Exposure2", &[(3, 0.)]);
    const HALF: Applied<'_> = ("ADBE CHANNEL MIXER", &[(1, 50.), (6, 50.), (11, 50.)]);
    const DOUBLE: Applied<'_> = ("ADBE CHANNEL MIXER", &[(1, 200.), (6, 200.), (11, 200.)]);
    // Clipping off, which 8 and 16 bpc do not mind.
    const LEVELS: Applied<'_> = ("ADBE Easy Levels2", &[(7, 0.5), (8, 2.), (9, 2.)]);
    const BOX: Applied<'_> = ("ADBE Box Blur2", &[(1, 2.), (4, 1.)]);
    const GAUSS: Applied<'_> = ("ADBE Gaussian Blur 2", &[(1, 2.), (3, 1.)]);
    const GLOW: Applied<'_> = ("ADBE Glo2", &[(4, 0.)]);
    let most = tolerance_scale(&gpu);
    for depth in [BitDepth::Bpc8, BitDepth::Bpc16] {
        for (effects, want) in [
            (&[UP, DOWN][..], 220.),
            (&[UP, HALF], 127.5),
            (&[UP, SAME, HALF], 127.5),
            (&[UP, SAME, DOWN], 220.),
            (&[DOUBLE, DOWN], 191.),
            (&[UP, SAME], 255.),
            // Takes them, but cuts its own.
            (&[UP, LEVELS], 146.8),
            (&[UP, GAUSS, DOWN], 191.),
            (&[UP, BOX, LEVELS], 146.8),
            (&[UP, BOX, DOWN], 220.),
            // On the GPU as well, but takes none.
            (&[UP, GLOW, LEVELS], 127.5),
        ] {
            let got = shown(&mut renderer, depth, &comp(gray(220.), effects));
            assert!(
                (got - want).abs() <= most,
                "{effects:?} {depth:?}: {got}, not {want}"
            );
        }
    }
    // Posterize counts its steps on above white and, toward black, below it.
    const STEPS: Applied<'_> = ("ADBE Posterize", &[(1, 32.)]);
    const LESS: Applied<'_> = ("ADBE Exposure2", &[(4, -0.25)]);
    const MORE: Applied<'_> = ("ADBE Exposure2", &[(4, 0.25)]);
    for (level, effects, want) in [
        (220., &[UP, STEPS, DOWN], 222.),
        (20., &[LESS, STEPS, MORE], 42.),
    ] {
        let got = shown(&mut renderer, BitDepth::Bpc8, &comp(gray(level), effects));
        assert!((got - want).abs() <= most, "{effects:?}: {got}, not {want}");
    }
    let got = comp(gray(220.), &[DOUBLE, HALF]);
    let got = shown(&mut renderer, BitDepth::Float32, &got);
    assert!((got - 220.).abs() <= most, "32 bpc: {got}");
}

/// Whether a level is a whole number between two effects, in After Effects
/// 26.2.1 (8 bpc; a 64th of it, times 64).
#[test]
fn levels_are_rounded_where_after_effects_rounds_them() {
    let Some(gpu) = context() else { return };
    let mut renderer = renderer(&gpu);
    const SMALL: Applied<'_> = ("ADBE Easy Levels2", &[(7, 1. / 64.)]);
    const BIG: Applied<'_> = ("ADBE Easy Levels2", &[(4, 1. / 64.)]);
    const MIX: Applied<'_> = ("ADBE CHANNEL MIXER", &[]);
    // (The newer Exposure draws for it, which passes everything on.)
    const OLD: Applied<'_> = ("ADBE Exposure", &[]);
    let most = tolerance_scale(&gpu);
    let mut draw = |depth, comp: &RenderComp, want: f32, what: &str| {
        let got = shown(&mut renderer, depth, comp);
        assert!((got - want).abs() <= most, "{what}: {got}, not {want}");
    };
    let straight = comp(gray(51.), &[SMALL, BIG]);
    draw(BitDepth::Bpc8, &straight, 51., "both on the GPU");
    let between = comp(gray(51.), &[SMALL, MIX, BIG]);
    draw(BitDepth::Bpc8, &between, 64., "one between that is not");
    // Half a level is a whole one.
    for (level, whole) in [(31., 0.), (32., 64.), (95., 64.), (96., 128.), (160., 192.)] {
        let half = comp(gray(level), &[SMALL, MIX, BIG]);
        draw(BitDepth::Bpc8, &half, whole, "half a level");
    }
    let old = comp(gray(51.), &[SMALL, OLD, BIG]);
    draw(BitDepth::Bpc8, &old, 64., "an obsolete one between");
    // Nothing to blur: the picture goes on as it is, but whole.
    const STILL: Applied<'_> = ("ADBE Gaussian Blur 2", &[(1, 0.)]);
    const DARKER: Applied<'_> = ("ADBE CHANNEL MIXER", &[(1, 60.), (6, 60.), (11, 60.)]);
    let still = comp(gray(51.), &[SMALL, STILL, DARKER, BIG]);
    draw(BitDepth::Bpc8, &still, 64., "one between that does nothing");
    draw(BitDepth::Bpc16, &between, 50.75, "the same in 16 bpc");
    draw(BitDepth::Float32, &between, 51., "the same in 32 bpc");
    let inside = std::sync::Arc::new(comp(gray(51.), &[SMALL]));
    let outside = comp(LayerContent::Comp(inside), &[BIG]);
    draw(BitDepth::Bpc8, &outside, 64., "a composition between");
    // Project Settings > Mercury Software Only.
    let mut software = straight;
    software.software = true;
    draw(BitDepth::Bpc8, &software, 64., "without GPU acceleration");
    let mut software = comp(gray(255.), &[UP, DOWN]);
    draw(BitDepth::Bpc8, &software, 255., "above white, on the GPU");
    software.software = true;
    draw(BitDepth::Bpc8, &software, 191., "above white, without it");
}
