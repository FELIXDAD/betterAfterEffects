//! Gaussian Blur and Fast Box Blur on the GPU vs exact CPU references
//! (AE-FX-300, AE-FX-302): separable kernels (Gaussian Blur: AE's measured
//! shape, in linear light), transparent or clamped (Repeat Edge Pixels)
//! addressing, output bounds.

mod common;

use bae_effects::BLURRINESS_TO_SIGMA;
use bae_effects::effects::blur::LINEAR_LIGHT_GAMMA;
use bae_model::Value;
use bae_render::{EffectParams, IRect};
use common::*;

/// Premultiplied `c` with its straight colour raised to `g` (sign kept).
fn regamma(c: [f32; 4], g: f64) -> [f32; 4] {
    if c[3] <= 0.0 {
        return c;
    }
    let a = f64::from(c[3]);
    let f = |v: f32| {
        let s = f64::from(v) / a;
        (s.signum() * s.abs().powf(g) * a) as f32
    };
    [f(c[0]), f(c[1]), f(c[2]), c[3]]
}

/// Exact separable AE Gaussian Blur kernel (taps to 7σ, weights normalised),
/// filtering the straight colour raised to `gamma` (1 = as is). `float`: 32 bpc.
fn gauss_reference(
    input: &Pixels,
    sigma: [f64; 2],
    repeat: bool,
    out: IRect,
    gamma: f64,
    float: bool,
) -> Pixels {
    let kernel = |s: f64| -> Vec<f64> {
        let shape = bae_effects::BlurShape::AeGaussianBlur;
        let half = shape.weights(s, shape.radius(s));
        half.iter()
            .rev()
            .chain(&half[1..])
            .map(|&w| f64::from(w))
            .collect()
    };
    let (kx, ky) = (kernel(sigma[0]), kernel(sigma[1]));
    let (rx, ry) = ((kx.len() / 2) as i32, (ky.len() / 2) as i32);
    let fetch = |x: i32, y: i32| {
        let c = if repeat {
            input.get_clamped(x, y)
        } else {
            input.get(x, y)
        };
        regamma(c, gamma)
    };
    // Horizontal pass over the rows the vertical pass reads.
    let mid_rect = IRect::new(out.x0, out.y0 - ry, out.x1, out.y1 + ry);
    let mid = Pixels::new(mid_rect, |x, y| {
        let mut acc = [0.0f64; 4];
        for (i, w) in kx.iter().enumerate() {
            let c = fetch(x + i as i32 - rx, y);
            for k in 0..4 {
                acc[k] += w * f64::from(c[k]);
            }
        }
        acc.map(|v| v as f32)
    });
    Pixels::new(out, |x, y| {
        let mut acc = [0.0f64; 4];
        for (i, w) in ky.iter().enumerate() {
            let yy = y + i as i32 - ry;
            let yy = if repeat {
                yy.clamp(input.rect.y0, input.rect.y1 - 1)
            } else {
                yy
            };
            let c = mid.get(x, yy);
            for k in 0..4 {
                acc[k] += w * f64::from(c[k]);
            }
        }
        // In linear light the sum stops at black and the result at white, but
        // in 32 bpc (AE 26.2.1).
        let mut c = acc.map(|v| v as f32);
        if gamma == 1.0 || float {
            return regamma(c, 1.0 / gamma);
        }
        for v in &mut c[..3] {
            *v = v.max(0.0);
        }
        let [r, g, b, a] = regamma(c, 1.0 / gamma);
        let a = a.clamp(0.0, 1.0);
        [r.min(a), g.min(a), b.min(a), a]
    })
}

fn sharp_image(rect: IRect) -> Pixels {
    // Hard edges (worst case for the pyramid's interpolation), HDR spots.
    Pixels::new(rect, |x, y| {
        let inside = (x / 16 + y / 16) % 2 == 0;
        let spot = x % 37 == 0 && y % 29 == 0;
        if spot {
            [3.0, 3.0, 3.0, 1.0]
        } else if inside {
            [0.9, 0.4, 0.1, 1.0]
        } else {
            [0.0, 0.1, 0.3, 0.5]
        }
    })
}

fn gauss_case(blurriness: f64, dims: i64, repeat: bool, scale: f64, tol: f32) {
    gauss_cases(blurriness, dims, repeat, scale, [tol, tol.max(4e-3)]);
}

/// `tol`: in 32 bpc and in 16.
fn gauss_cases(blurriness: f64, dims: i64, repeat: bool, scale: f64, tol: [f32; 2]) {
    let Some(gpu) = context() else { return };
    let fx = builtin("ADBE Gaussian Blur 2");
    let in_rect = IRect::new(-20, 10, 300, 230);
    let input = sharp_image(in_rect);
    let params = vec![
        (1, Value::Float(blurriness)),
        (2, Value::Int(dims)),
        (3, Value::Bool(repeat)),
    ];
    let inst = instance(&fx.info.match_name, params.clone());
    let p = EffectParams {
        scale,
        ..EffectParams::new(&inst)
    };
    let bounds = fx.effect().output_bounds(&p, in_rect);
    let s = BLURRINESS_TO_SIGMA * blurriness * scale;
    let sigma = match dims {
        2 => [s, 0.0],
        3 => [0.0, s],
        _ => [s, s],
    };
    let r = sigma.map(|x| {
        if x > 0.0 {
            (3.0 * x + 1e-9).floor() as i32
        } else {
            0
        }
    });
    let expected_bounds = if repeat {
        in_rect
    } else {
        IRect::new(
            in_rect.x0 - r[0],
            in_rect.y0 - r[1],
            in_rect.x1 + r[0],
            in_rect.y1 + r[1],
        )
    };
    assert_eq!(bounds, expected_bounds);
    let soft = tolerance_scale(&gpu);
    for (format, tol) in [(F32, tol[0] * soft), (F16, tol[1] * soft)] {
        let float = format == F32;
        // Nothing above white comes in below 32 bpc.
        let input = if float {
            input.clone()
        } else {
            input.map(|[r, g, b, a]| [r.min(a), g.min(a), b.min(a), a])
        };
        let want = gauss_reference(&input, sigma, repeat, bounds, LINEAR_LIGHT_GAMMA, float);
        let params = params.clone();
        let got = run_depth(&gpu, format, fx, params, &input, bounds, scale, float);
        assert_eq!(got.rect, bounds);
        let (d, (x, y), k) = max_diff(&got, &want, bounds);
        eprintln!(
            "gaussian b={blurriness} dims={dims} repeat={repeat} scale={scale} {format:?}: max diff {d}"
        );
        assert!(
            d <= tol,
            "b={blurriness} dims={dims} repeat={repeat} {format:?}: diff {d} at ({x}, {y}) ch {k}: got {:?} want {:?}",
            got.get(x, y),
            want.get(x, y)
        );
    }
}

#[test]
fn gaussian_direct() {
    // σ < 4: exact separable kernel.
    gauss_case(5.0, 1, false, 1.0, 2e-5);
    gauss_case(13.8, 1, true, 1.0, 2e-5);
    gauss_case(12.0, 2, false, 1.0, 2e-5);
    gauss_case(12.0, 3, true, 1.0, 2e-5);
    gauss_case(0.7, 1, false, 1.0, 2e-5);
}

/// Letters of five by seven pixels, one after another.
fn text(x: i32, y: i32) -> bool {
    const LETTERS: [[u8; 7]; 6] = [
        [14, 17, 17, 31, 17, 17, 17],
        [31, 16, 16, 30, 16, 16, 31],
        [30, 17, 17, 30, 20, 18, 17],
        [15, 16, 16, 14, 1, 1, 30],
        [17, 18, 20, 24, 20, 18, 17],
        [14, 17, 19, 21, 25, 17, 14],
    ];
    let letter = LETTERS[(x / 6 + 2 * (y / 9)) as usize % LETTERS.len()];
    let row = letter.get(y as usize % 9).copied().unwrap_or(0);
    (row << (x % 6)) & 16 != 0
}

/// How much a blurred picture flickers as it moves by a pixel, in levels of 255: next to
/// nothing in all pixels but one in a thousand, and nowhere more than two at half the
/// size, or three at less of it. (Beside highlights eight times as bright as white more.)
#[test]
fn a_gaussian_moves_with_the_picture() {
    let Some(gpu) = context() else { return };
    let fx = builtin("ADBE Gaussian Blur 2");
    let rect = IRect::new(0, 0, 260, 220);
    let content = IRect::new(80, 80, 180, 140);
    let mut noise = vec![0.0f32; 100 * 60];
    let mut seed = 7u32;
    for v in &mut noise {
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        *v = (seed >> 16) as f32 / 65536.0;
    }
    let random = |x: i32, y: i32| noise[((y - 80) * 100 + x - 80) as usize];
    type Picture<'a> = &'a dyn Fn(i32, i32) -> f32;
    let pictures: [(&str, Picture<'_>); 4] = [
        ("lines", &|x, y| {
            let line = x % 23 == 5 || y % 17 == 3 || (x - 2 * y).rem_euclid(61) < 2;
            f32::from(u8::from(line))
        }),
        ("text", &|x, y| f32::from(u8::from(text(x, y)))),
        ("noise", &|x, y| random(x, y)),
        ("highlights", &|x, y| match random(x, y) > 0.998 {
            true => 8.0,
            false => 0.0,
        }),
    ];
    let soft = tolerance_scale(&gpu);
    let mut wrong = Vec::new();
    for (name, picture) in pictures {
        let float = MOVED.iter().map(|b| (F32, *b));
        let half = MOVED.iter().step_by(3).map(|b| (F16, *b));
        for (format, blurriness) in float.chain(half) {
            let float = format == F32;
            let moved = [[0, 0], [1, 0], [0, 1], [1, 1]].map(|[dx, dy]| {
                let input = Pixels::new(rect, |x, y| {
                    let (x, y) = (x - dx, y - dy);
                    let inside = content.contains(&IRect::new(x, y, x + 1, y + 1));
                    let v = if inside { picture(x, y) } else { 0.0 };
                    let v = if float { v } else { v.min(1.0) };
                    [v, v, v, 1.0]
                });
                let params = vec![(1, Value::Float(blurriness))];
                let out = run_depth(&gpu, format, fx, params, &input, rect, 1.0, float);
                move |x: i32, y: i32| out.get(x + dx, y + dy)[1].clamp(0.0, 1.0) * 255.0
            });
            let mut swings: Vec<f32> = (0..rect.y1 - 1)
                .flat_map(|y| (0..rect.x1 - 1).map(move |x| (x, y)))
                .map(|(x, y)| {
                    let all = moved.each_ref().map(|out| out(x, y));
                    let most = all.iter().copied().fold(f32::MIN, f32::max);
                    most - all.iter().copied().fold(f32::MAX, f32::min)
                })
                .collect();
            swings.sort_by(f32::total_cmp);
            let most = swings[swings.len() - 1];
            let nearly = swings[swings.len() - 1 - swings.len() / 1000];
            let line = format!("{name} {blurriness} {format:?}: {nearly:.2}, at most {most:.2}");
            eprintln!("{line}");
            let [near, far] = match blurriness < 20.85 {
                true => [0.5, 2.0],
                false if float && name == "highlights" => [1.0, 6.5],
                false => [0.5, 3.0],
            };
            if nearly > near * soft || most > far * soft {
                wrong.push(line);
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// The Blurrinesses it is moved at: at half the size, at a quarter and an eighth.
const MOVED: [f64; 12] = [
    14.0, 14.4, 15.7, 17.0, 20.8, 20.9, 23.0, 25.0, 34.6, 41.7, 56.0, 80.0,
];

#[test]
fn gaussian_half() {
    // σ from 4 to 6: at half size. In 32 bpc there are colours below black, and little
    // light is a large part of the way from there to there.
    let tol = [0.06, 0.016];
    gauss_cases(14.0, 1, false, 1.0, tol);
    gauss_cases(16.0, 2, true, 1.0, tol);
    gauss_cases(16.0, 3, false, 1.0, tol);
    gauss_cases(20.0, 1, true, 1.0, tol);
    gauss_cases(20.0, 1, false, 1.0, tol);
}

#[test]
fn gaussian_pyramid() {
    // σ ≥ 6: downsample / blur / upsample. Values up to 3.0 (HDR spots); the
    // bound is relative to that range. Linear light (2.4) magnifies the
    // pyramid's small linear error in dark tones when converting back.
    gauss_case(21.0, 1, false, 1.0, 0.016);
    gauss_case(25.0, 1, true, 1.0, 0.016);
    gauss_case(30.0, 1, false, 1.0, 0.016);
    gauss_case(60.0, 1, true, 1.0, 0.016);
    gauss_case(100.0, 2, false, 1.0, 0.016);
    gauss_case(150.0, 1, false, 1.0, 0.016);
}

#[test]
fn gaussian_half_resolution() {
    // Blurriness is scaled by the downsample factor.
    gauss_case(26.0, 1, false, 0.5, 2e-5);
    gauss_case(100.0, 1, true, 0.5, 0.016);
}

#[test]
fn a_tile_is_the_same_as_in_the_whole() {
    // A sub-rect render equals the same pixels of a full render (the pyramid
    // grid is anchored, ROI → input_roi covers every read).
    let Some(gpu) = context() else { return };
    let in_rect = IRect::new(0, 0, 320, 240);
    let input = sharp_image(in_rect);
    let gaussian = [10.0, 15.0, 45.0, 120.0].map(|b| {
        let params = vec![(1, Value::Float(b)), (3, Value::Bool(false))];
        ("ADBE Gaussian Blur 2", params)
    });
    let boxes = [(12.0, false), (33.0, false), (33.0, true), (90.0, true)].map(|(r, repeat)| {
        let params = vec![
            (1, Value::Float(r)),
            (2, Value::Int(3)),
            (4, Value::Bool(repeat)),
        ];
        ("ADBE Box Blur2", params)
    });
    for (name, params) in gaussian.into_iter().chain(boxes) {
        let fx = builtin(name);
        let inst = instance(&fx.info.match_name, params.clone());
        let p = EffectParams {
            scale: 1.0,
            ..EffectParams::new(&inst)
        };
        let effect = fx.effect();
        let bounds = effect.output_bounds(&p, in_rect);
        let full = run(&gpu, F32, fx, params.clone(), &input, bounds, 1.0);
        let roi = IRect::new(37, 61, 151, 133);
        let need = effect.input_roi(&p, roi).intersect(&in_rect);
        let cropped = Pixels::new(need, |x, y| input.get(x, y));
        let tile = run(&gpu, F32, fx, params.clone(), &cropped, roi, 1.0);
        assert_close(&tile, &full, roi, 1e-5, &format!("{name} {params:?}"));
    }
}

#[test]
fn wide_blurs_are_the_same_as_with_the_surroundings_drawn() {
    // The levels of a wide blur hold the picture and no more: what is outside
    // is its edge pixels again, or nothing, as if it were there.
    let Some(gpu) = context() else { return };
    let fx = builtin("ADBE Gaussian Blur 2");
    let rect = IRect::new(-13, 21, 88, 76);
    let input = sharp_image(rect);
    for (blurriness, dims) in [
        (15.0, 1),
        (15.0, 2),
        (40.0, 1),
        (170.0, 1),
        (170.0, 2),
        (170.0, 3),
        (400.0, 1),
    ] {
        // As far as the kernel goes, and the blocks of the level at its end.
        let reach = (9.0 * BLURRINESS_TO_SIGMA * blurriness) as i32;
        for repeat in [true, false] {
            let around = Pixels::new(rect.inflate(reach), |x, y| match repeat {
                true => input.get_clamped(x, y),
                false => input.get(x, y),
            });
            let params = vec![
                (1, Value::Float(blurriness)),
                (2, Value::Int(dims)),
                (3, Value::Bool(repeat)),
            ];
            let inst = instance(&fx.info.match_name, params.clone());
            let out = fx.effect().output_bounds(&EffectParams::new(&inst), rect);
            let got = run(&gpu, F32, fx, params.clone(), &input, out, 1.0);
            let want = run(&gpu, F32, fx, params.clone(), &around, out, 1.0);
            assert_close(&got, &want, out, 2e-5, &format!("{params:?}"));
        }
    }
}

/// Fast Box Blur reference: per pass box of width 2r+1, fractional outer taps;
/// transparent addressing on an unbounded plane, or clamp to the input rect
/// for every pass.
fn box_reference(input: &Pixels, r: [f64; 2], iterations: u32, repeat: bool, out: IRect) -> Pixels {
    let reach: [i32; 2] = r.map(|x| iterations as i32 * x.ceil() as i32);
    let mut cur = input.clone();
    let canvas = if repeat {
        input.rect
    } else {
        IRect::new(
            input.rect.x0 - reach[0],
            input.rect.y0 - reach[1],
            input.rect.x1 + reach[0],
            input.rect.y1 + reach[1],
        )
    };
    // One iteration with Repeat Edge Pixels averages only the samples inside.
    let inside = repeat && iterations == 1;
    for _ in 0..iterations {
        for (axis, &ra) in r.iter().enumerate() {
            if ra <= 0.0 {
                continue;
            }
            let ri = ra.floor() as i32;
            let frac = ra - f64::from(ri);
            let src = cur.clone();
            cur = Pixels::new(canvas, |x, y| {
                let mut acc = [0.0f64; 4];
                let mut weight = 0.0;
                for k in -(ri + 1)..=(ri + 1) {
                    let w = if k.abs() <= ri { 1.0 } else { frac };
                    if w == 0.0 {
                        continue;
                    }
                    let (sx, sy) = if axis == 0 { (x + k, y) } else { (x, y + k) };
                    let c = if inside {
                        let r = src.rect;
                        if sx < r.x0 || sy < r.y0 || sx >= r.x1 || sy >= r.y1 {
                            continue;
                        }
                        src.get(sx, sy)
                    } else if repeat {
                        src.get_clamped(sx, sy)
                    } else {
                        src.get(sx, sy)
                    };
                    weight += w;
                    for ch in 0..4 {
                        acc[ch] += w * f64::from(c[ch]);
                    }
                }
                let norm = if inside {
                    weight
                } else {
                    f64::from(2 * ri + 1) + 2.0 * frac
                };
                acc.map(|v| (v / norm) as f32)
            });
        }
    }
    Pixels::new(out, |x, y| cur.get(x, y))
}

#[test]
fn fast_box_blur() {
    let Some(gpu) = context() else { return };
    let fx = builtin("ADBE Box Blur2");
    for (radius, iterations, dims, repeat) in [
        (4.0, 1, 1, false),
        (3.5, 3, 1, false),
        (6.0, 2, 2, true),
        (2.25, 3, 3, false),
        (20.0, 1, 1, true),
        // All iterations in one pass, some, and at a smaller level.
        (0.7, 3, 1, true),
        (3.5, 3, 1, true),
        (14.0, 3, 1, true),
        (8.0, 3, 1, false),
        (10.0, 3, 1, true),
        (18.4, 3, 1, true),
        (18.4, 3, 1, false),
        (22.6, 3, 2, false),
        (30.5, 5, 1, true),
        (40.0, 3, 1, true),
        (40.0, 3, 1, false),
        (110.0, 3, 1, true),
        (2.0, 9, 1, true),
        (25.0, 3, 1, true),
        (33.0, 2, 3, true),
        (52.5, 5, 1, true),
        (70.0, 2, 2, false),
        (130.0, 4, 1, false),
        // A source of a pixel or two.
        (50.0, 3, 1, true),
        (50.0, 3, 1, false),
    ] {
        let in_rect = if radius == 50.0 {
            IRect::new(7, 2, 8, 4)
        } else {
            IRect::new(5, -7, 140, 100)
        };
        let input = sharp_image(in_rect);
        let params = vec![
            (1, Value::Float(radius)),
            (2, Value::Int(iterations)),
            (3, Value::Int(dims)),
            (4, Value::Bool(repeat)),
        ];
        let inst = instance(&fx.info.match_name, params.clone());
        let p = EffectParams {
            scale: 1.0,
            ..EffectParams::new(&inst)
        };
        let bounds = fx.effect().output_bounds(&p, in_rect);
        let r = match dims {
            2 => [radius, 0.0],
            3 => [0.0, radius],
            _ => [radius, radius],
        };
        let want = box_reference(&input, r, iterations as u32, repeat, bounds);
        let got = run(&gpu, F32, fx, params, &input, bounds, 1.0);
        assert_eq!(got.rect, bounds);
        assert_close(
            &got,
            &want,
            bounds,
            // (The spots are 3 times white.)
            match (iterations > 1 && radius >= 8.0, repeat && radius < 12.0) {
                (false, _) => 1e-4,
                // At a smaller level: two levels of 255 beside repeated edges, where the
                // boxes are the smallest there.
                (true, true) => 0.007,
                (true, false) => 0.003,
            },
            &format!("box r={radius} n={iterations} dims={dims} repeat={repeat}"),
        );
    }
}

/// With Repeat Edge Pixels only what is on the layer is blurred, also where an effect before
/// it went past the layer's edges (AE 26.2.1).
#[test]
fn fast_box_blur_that_repeats_the_edges_leaves_out_what_is_beside_the_layer() {
    let Some(gpu) = context() else { return };
    let layer = IRect::from_size(60, 40);
    let inside = test_image(layer);
    let glow = Pixels::new(IRect::new(-20, -20, 80, 60), |x, y| {
        if (0..60).contains(&x) && (0..40).contains(&y) {
            inside.get(x, y)
        } else {
            [1.; 4]
        }
    });
    let inst = instance(
        "ADBE Box Blur2",
        vec![(1, Value::Float(6.)), (4, Value::Bool(true))],
    );
    let params = EffectParams {
        layer_bounds: layer,
        float: true,
        ..EffectParams::new(&inst)
    };
    let fx = builtin("ADBE Box Blur2");
    assert_eq!(fx.effect().output_bounds(&params, glow.rect), layer);
    let draw = |image: &Pixels| {
        let mut target = bae_effects::Standalone::new(gpu.clone(), F32);
        let image = image.upload(&gpu, F32);
        let out = fx.render(&mut target, &params, &image, layer).unwrap();
        target.finish().unwrap();
        Pixels::download(&gpu, &out)
    };
    assert_close(
        &draw(&glow),
        &draw(&inside),
        layer,
        1e-5,
        "beside the layer",
    );
}

#[test]
fn zero_blur_is_identity() {
    let Some(gpu) = context() else { return };
    let rect = IRect::new(0, 0, 40, 30);
    let input = sharp_image(rect);
    for name in ["ADBE Gaussian Blur 2", "ADBE Box Blur2"] {
        let got = run(
            &gpu,
            F32,
            builtin(name),
            vec![(1, Value::Float(0.0))],
            &input,
            rect,
            1.0,
        );
        assert_close(&got, &input, rect, 0.0, name);
    }
}
