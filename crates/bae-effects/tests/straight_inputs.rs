//! Vector files that are not continuously rasterized (.ai, .pdf) reach effects
//! with straight alpha: an effect draws them as it draws the same picture
//! premultiplied, as everything else arrives.

mod common;

use bae_effects::Standalone;
use bae_render::{EffectParams, IRect, ImageAlpha};
use common::{F16, F32, Pixels, Rng, context, instance, values};

// The shaders are the same everywhere, and one platform is enough.
#[cfg_attr(windows, ignore = "compiles every effect for 25 minutes")]
#[test]
fn every_effect_reads_straight_pictures() {
    let Some(gpu) = context() else { return };
    let rect = IRect::from_size(64, 48);
    let straight = Pixels::new(rect, |x, y| {
        let v = x as f32 / 64.0;
        [
            0.9 * v,
            0.5,
            0.8 - 0.7 * v,
            [1., 0.75, 0.25][y as usize / 16],
        ]
    });
    let premultiplied = straight.map(|[r, g, b, a]| [r * a, g * a, b * a, a]);
    let premultiplied = premultiplied.upload(&gpu, F32);
    let mut straight = straight.upload(&gpu, F32);
    straight.alpha = ImageAlpha::Straight;
    let mut wrong = Vec::new();
    for fx in bae_effects::builtins() {
        if !fx.effect().renders_pixels() {
            continue;
        }
        let mut rng = Rng::of(&fx.info.match_name);
        for _ in 0..2 {
            let inst = instance(&fx.info.match_name, values(fx, &mut rng, [64., 48.]));
            let p = EffectParams {
                layer_bounds: rect,
                ..EffectParams::new(&inst)
            };
            let draw = |input| {
                let mut target = Standalone::new(gpu.clone(), F32);
                let out = fx.render(&mut target, &p, input, rect).ok()?;
                target.finish().unwrap();
                Some((out.alpha, Pixels::download(&gpu, &out)))
            };
            // (Some colour profiles are not supported.)
            let (Some((_, a)), Some((alpha, mut b))) = (draw(&premultiplied), draw(&straight))
            else {
                continue;
            };
            if alpha == ImageAlpha::Straight {
                // Handed back unchanged.
                b = b.map(|[r, g, b, a]| [r * a, g * a, b * a, a]);
            }
            let most = (a.data.iter().zip(&b.data))
                .flat_map(|(a, b)| (0..4).map(move |k| (a[k] - b[k]).abs() / a[k].abs().max(1.)))
                .fold(0f32, f32::max);
            if most > 0.004 {
                wrong.push(format!("{}: {most:.3}", fx.info.match_name));
                break;
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// The renderer leaves out what is under a layer that fills the picture and is
/// opaque after such effects.
#[cfg_attr(windows, ignore = "the shaders are the same everywhere")]
#[test]
fn effects_that_keep_a_picture_opaque_do() {
    let Some(gpu) = context() else { return };
    let rect = IRect::from_size(64, 48);
    let smooth = Pixels::new(rect, |x, y| {
        let (u, v) = (x as f32 / 64.0, y as f32 / 48.0);
        [1.2 * u, v, 1.0 - u * v, 1.0]
    });
    let noise = std::cell::RefCell::new(Rng(7));
    let noise = smooth.map(|_| {
        let mut rng = noise.borrow_mut();
        let mut level = || rng.next() as f32;
        [level(), level(), level(), 1.0]
    });
    // As 8, 16 and 32 bpc keep pictures, and how the result is written there:
    // (format, float, whole, 16 bpc).
    let depths = [
        (F16, false, false, false),
        (F16, false, true, false),
        (F16, false, true, true),
        (F32, true, true, false),
    ];
    let pictures = [&smooth, &noise].map(|p| [F16, F32].map(|f| p.upload(&gpu, f)));
    let (mut kept, mut wrong) = (0, Vec::new());
    for fx in bae_effects::builtins() {
        let mut rng = Rng::of(&fx.info.match_name);
        for [half, full] in &pictures {
            let inst = instance(&fx.info.match_name, values(fx, &mut rng, [64., 48.]));
            if !fx.effect().keeps_opaque(&inst) {
                continue;
            }
            for (format, float, whole, sixteen_bpc) in depths {
                let p = EffectParams {
                    layer_bounds: rect,
                    float,
                    whole,
                    sixteen_bpc,
                    ..EffectParams::new(&inst)
                };
                let picture = if format == F32 { full } else { half };
                let mut target = Standalone::new(gpu.clone(), format);
                // (Some colour profiles are not supported.)
                let Ok(out) = fx.render(&mut target, &p, picture, rect) else {
                    continue;
                };
                target.finish().unwrap();
                kept += 1;
                let out = Pixels::download(&gpu, &out);
                let least = out.data.iter().fold(1f32, |least, p| least.min(p[3]));
                if out.data.iter().any(|p| p[3] != 1.0) {
                    let name = &fx.info.match_name;
                    wrong.push(format!("{name}, {:?}: {least}", p.store()));
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{}:\n{}", wrong.len(), wrong.join("\n"));
    assert!(kept > 80, "{kept}");
}

/// Large images are drawn on Apple's GPUs, not computed: the same bits.
#[test]
fn drawn_effects_have_the_bits_of_computed_ones() {
    let Some(gpu) = context() else { return };
    if !bae_gpu::draws::pays(&gpu) {
        return;
    }
    let rect = IRect::from_size(200, 120);
    let picture = Pixels::new(rect, |x, y| {
        let (u, v) = (x as f32 / 200.0, y as f32 / 120.0);
        let grain = ((x * 7919 + y * 104_729) % 97) as f32 / 97.0;
        let a = [1.0, 0.6, 0.0, grain][(x / 25 + y / 30) as usize % 4];
        [1.3 * u * a, v * a, (0.2 + 0.7 * grain) * a, a]
    });
    // The virtual GPU of GitHub's Macs is up to a step of a half float off in a few
    // pixels of the SkyBox effects.
    let is_virtual = gpu.adapter_info().name.contains("Paravirtual");
    let (mut drawn, mut wrong) = (0, Vec::new());
    for format in [bae_gpu::wgpu::TextureFormat::Rgba16Float, F32] {
        let picture = picture.upload(&gpu, format);
        for fx in bae_effects::builtins() {
            if !fx.effect().renders_pixels() {
                continue;
            }
            let mut rng = Rng::of(&fx.info.match_name);
            for _ in 0..3 {
                let inst = instance(&fx.info.match_name, values(fx, &mut rng, [200., 120.]));
                let p = EffectParams {
                    layer_bounds: rect,
                    float: format == F32,
                    ..EffectParams::new(&inst)
                };
                let draw = |all| {
                    bae_gpu::draws::with_draws(all, || {
                        let mut target = Standalone::new(gpu.clone(), format);
                        let out = fx.render(&mut target, &p, &picture, rect).ok()?;
                        target.finish().unwrap();
                        Some(Pixels::download(&gpu, &out))
                    })
                };
                let ((computed, _), (as_drawn, images)) = (draw(false), draw(true));
                let (Some(a), Some(b), 1..) = (computed, as_drawn, images) else {
                    continue;
                };
                drawn += images;
                let bits = |p: &[f32; 4]| p.map(f32::to_bits);
                let other = (a.data.iter().zip(&b.data)).filter(|(a, b)| bits(a) != bits(b));
                let most = (other.clone())
                    .flat_map(|(a, b)| (0..4).map(move |k| (a[k] - b[k]).abs()))
                    .fold(0f32, f32::max);
                let count = other.count();
                if count > 0 && !(is_virtual && most < 1e-3) {
                    let name = &fx.info.match_name;
                    wrong.push(format!("{name} {format:?}: {count} pixels, {most:e}"));
                }
            }
        }
    }
    println!("{drawn} images drawn");
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    assert!(drawn > 500, "{drawn}");
}
