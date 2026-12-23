mod common;
use bae_model::{ParamKind, Value};
use bae_render::IRect;
use common::*;

#[test]
fn nested_grain_end_markers_and_fractal_disk_ids() {
    let def = builtin("VISINF Grain Implant").def();
    let ids: Vec<_> = def.params.iter().map(|p| p.id).collect();
    assert!(
        ids.windows(8)
            .any(|ids| ids == [32, 33, 34, 115, 111, 122, 5, 6])
    );
    assert!(matches!(def.param(111).unwrap().kind, ParamKind::GroupEnd));
    let def = builtin("ADBE Fractal Noise").def();
    assert_eq!(def.param(31).unwrap().name, "Perspective Offset");
    assert_eq!(def.param(27).unwrap().default, Some(Value::Int(0)));
}

#[test]
fn fractal_loop_seed_and_fractional_octaves() {
    let Some(gpu) = context() else { return };
    let rect = IRect::from_size(64, 40);
    let src = test_image(rect);
    for format in [F32, F16] {
        let render = |angle: f64, cycle: bool, seed: i64, octaves: f64| {
            run(
                &gpu,
                format,
                builtin("ADBE Fractal Noise"),
                vec![
                    (23, Value::Float(angle)),
                    (25, Value::Bool(cycle)),
                    (26, Value::Float(2.)),
                    (27, Value::Int(seed)),
                    (15, Value::Float(octaves)),
                ],
                &src,
                rect,
                1.,
            )
            .data
        };
        let first = render(-90., true, 42, 3.5);
        assert_eq!(first, render(630., true, 42, 3.5));
        assert_ne!(first, render(90., true, 42, 3.5));
        assert_ne!(first, render(-90., true, 43, 3.5));
        assert_ne!(first, render(-90., true, 42, 3.));
        assert_ne!(render(0., false, 0, 6.), render(360., false, 0, 6.));
    }
}

/// Cells smaller than a pixel are worked out by each pixel, coarser ones once
/// for all of them, and a small area asks for so few that they always are: the
/// picture is the same either way, for every type.
#[test]
fn fractal_noise_is_the_same_in_part_as_in_whole() {
    let Some(gpu) = context() else { return };
    let rect = IRect::from_size(256, 160);
    let src = test_image(rect);
    let types = [1, 3, 4, 5, 7, 8, 9, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20];
    for (name, fractal_type, noise) in types
        .iter()
        .flat_map(|t| {
            [
                ("ADBE Fractal Noise", *t, 3),
                ("ADBE AIF Perlin Noise 3D", *t, 2),
            ]
        })
        .chain([1, 2, 4].map(|noise| ("ADBE Fractal Noise", 9, noise)))
    {
        let params = vec![
            (1, Value::Int(fractal_type)),
            (2, Value::Int(noise)),
            (8, Value::Float(33.)),
            (10, Value::Float(1.)),
            (15, Value::Float(3.)),
            // Later octaves are coarser, so all of them count.
            (18, Value::Float(300.)),
        ];
        let render = |roi| run(&gpu, F32, builtin(name), params.clone(), &src, roi, 1.);
        let part = IRect::new(170, 90, 186, 106);
        let what = format!("{name}, type {fractal_type}, noise {noise}");
        assert_close(&render(part), &render(rect), part, 1e-3, &what);
    }
}

/// Every type's brightness follows from the spread of the lattice values: a
/// cubic B-spline of uniform values, contrast 1.14 about 0.5. The numbers
/// below are that distribution's own (3 million draws), not renders.
/// Block noise shows one lattice value per cell; cells are read at their centre.
#[test]
fn fractal_noise_means_follow_the_lattice_distribution() {
    let Some(gpu) = context() else { return };
    let rect = IRect::from_size(1280, 800);
    let src = Pixels::new(rect, |_, _| [0.5, 0.5, 0.5, 1.]);
    // (fractal type, scale, complexity, evolution, seed), Block noise.
    let render = |fractal_type: i64, scale: f64, complexity: f64, evolution: f64, seed: i64| {
        run(
            &gpu,
            F32,
            builtin("ADBE Fractal Noise"),
            vec![
                (1, Value::Int(fractal_type)),
                (2, Value::Int(1)),
                (10, Value::Float(scale)),
                (15, Value::Float(complexity)),
                (23, Value::Float(evolution)),
                (27, Value::Int(seed)),
            ],
            &src,
            rect,
            1.,
        )
    };
    // Scale 15: cells of 10 px, 10,240 of them.
    let cells = |fractal_type: i64, evolution: f64| -> Vec<f64> {
        let out = render(fractal_type, 15., 1., evolution, 0);
        (7..800)
            .step_by(10)
            .flat_map(|y| (8..1280).step_by(10).map(move |x| (x, y)))
            .map(|(x, y)| f64::from(out.get(x, y)[0]))
            .collect()
    };
    let mean = |v: &[f64]| v.iter().sum::<f64>() / v.len() as f64;
    for (fractal_type, want) in [(1, 0.5), (3, 0.207), (4, 0.355), (5, 0.504), (11, 0.380)] {
        let got = mean(&cells(fractal_type, 0.));
        assert!(
            (got - want).abs() < 0.012,
            "type {fractal_type}: mean {got:.4}, {want}"
        );
    }
    let still = cells(1, 0.);
    let m = mean(&still);
    let covariance = |a: &[f64], b: &[f64]| {
        a.iter().zip(b).map(|(x, y)| (x - m) * (y - m)).sum::<f64>() / a.len() as f64
    };
    let variance = covariance(&still, &still);
    assert!(
        (variance.sqrt() - 0.2275).abs() < 0.005,
        "spread {:.4}",
        variance.sqrt()
    );
    let outside = still.iter().filter(|v| **v <= 0. || **v >= 1.).count();
    // 0.6 % of the cells: AE clamps the output, not the lattice.
    assert!(
        (20..130).contains(&outside),
        "{outside} cells outside 0 to 1"
    );
    // Turbulent Smooth, two octaves: 1 - (1 - f0)(1 - 0.7 f1), Sub Influence 70.
    let two = (0..4)
        .map(|seed| {
            let out = render(3, 40., 2., 0., seed);
            mean(
                &(0..800 * 1280)
                    .map(|i| f64::from(out.get(i % 1280, i / 1280)[0]))
                    .collect::<Vec<_>>(),
            )
        })
        .sum::<f64>()
        / 4.;
    assert!((two - 0.323).abs() < 0.015, "two octaves: mean {two:.4}");
    // A new value every 90 degrees along the spline.
    for (evolution, want) in [(90., 0.49), (180., 0.05), (360., 0.)] {
        let got = covariance(&still, &cells(1, evolution)) / variance;
        assert!(
            (got - want).abs() < 0.05,
            "{evolution} degrees: correlation {got:.3}, {want}"
        );
    }
}

/// Turbulent Noise is gradient noise on a lattice of Scale: 0.5 at each of its
/// points when Evolution is a whole turn, and as spread as AE 26.2.1's on this
/// frame (0.079, and by type below; the pattern is another).
#[test]
fn turbulent_noise_is_gradient_noise() {
    let Some(gpu) = context() else { return };
    let rect = IRect::from_size(960, 540);
    let src = Pixels::new(rect, |_, _| [0.5, 0.5, 0.5, 1.]);
    let render = |fractal_type: i64, evolution: f64| {
        let params = vec![
            (1, Value::Int(fractal_type)),
            (15, Value::Float(1.)),
            (20, Value::Float(evolution)),
        ];
        let effect = builtin("ADBE AIF Perlin Noise 3D");
        run(&gpu, F32, effect, params, &src, rect, 1.)
    };
    let statistics = |image: &Pixels| {
        let n = image.data.len() as f64;
        let mean = image.data.iter().map(|p| f64::from(p[0])).sum::<f64>() / n;
        let square = image
            .data
            .iter()
            .map(|p| f64::from(p[0]).powi(2))
            .sum::<f64>()
            / n;
        (mean, (square - mean * mean).sqrt())
    };
    for (evolution, still) in [(0., true), (720., true), (180., false)] {
        let image = render(8, evolution);
        let off = |(x, y)| (image.get(80 + 100 * x, 70 + 100 * y)[0] - 0.5).abs();
        let most = (0..9)
            .flat_map(|x| (0..5).map(move |y| (x, y)))
            .map(off)
            .fold(0., f32::max);
        assert_eq!(most < 0.006, still, "{evolution} degrees: {most}");
    }
    for (fractal_type, mean, spread) in [
        (1, 0.505, 0.079),
        (3, 0.039, 0.050),
        (4, 0.094, 0.109),
        (5, 0.258, 0.168),
        (11, 0.159, 0.118),
    ] {
        let got = statistics(&render(fractal_type, 0.));
        assert!(
            (got.0 - mean).abs() < 0.03 && (got.1 - spread).abs() < 0.02,
            "type {fractal_type}: {got:?}, AE {mean} {spread}"
        );
    }
}

/// Contrast, then Invert, then Brightness, and Threads as bright as Sub
/// Influence says (AE 26.2.1, pixel by pixel on renders of one seed).
#[test]
fn invert_comes_after_contrast_and_before_brightness() {
    let Some(gpu) = context() else { return };
    let rect = IRect::from_size(200, 120);
    let src = Pixels::new(rect, |_, _| [0.5, 0.5, 0.5, 1.]);
    let render = |name: &str, fractal_type, invert, contrast, brightness, influence| {
        let params = vec![
            (1, Value::Int(fractal_type)),
            (3, Value::Bool(invert)),
            (4, Value::Float(contrast)),
            (5, Value::Float(brightness)),
            (10, Value::Float(60.)),
            (15, Value::Float(1.)),
            (17, Value::Float(influence)),
        ];
        run(&gpu, F32, builtin(name), params, &src, rect, 1.)
    };
    let same = |a: &Pixels, b: &Pixels, of: &dyn Fn(f32) -> f32, what: &str| {
        for (a, b) in a.data.iter().zip(&b.data) {
            assert!((of(a[0]) - b[0]).abs() < 1e-3, "{what}: {} {}", a[0], b[0]);
        }
    };
    for name in ["ADBE Fractal Noise", "ADBE AIF Perlin Noise 3D"] {
        // Contrast is about 0.5, 0, 1 and 0.
        for (fractal_type, pivot) in [(1, 0.5), (3, 0.), (12, 1.), (20, 0.)] {
            let what = format!("{name}, type {fractal_type}");
            let render = |i, c, b| render(name, fractal_type, i, c, b, 70.);
            let plain = render(false, 100., 0.);
            let strong = render(false, 250., 0.);
            let inverted = render(true, 250., 0.);
            same(&plain, &strong, &|v| (v - pivot) * 2.5 + pivot, &what);
            same(&strong, &inverted, &|v| 1. - v, &what);
            same(&inverted, &render(true, 250., 30.), &|v| v + 0.3, &what);
        }
        let threads = |influence| render(name, 20, false, 100., 0., influence);
        same(&threads(70.), &threads(35.), &|v| v * 0.5, name);
    }
}

/// Add Grain with a mask layer: the grain fades by Amount times the mask, and
/// Amount does nothing without a mask or a colour to match (AE 26.2.1).
#[test]
fn add_grain_fades_by_its_mask_layer() {
    let Some(gpu) = context() else { return };
    let rect = IRect::from_size(48, 24);
    let gray = Pixels::new(rect, |_, _| [0.5, 0.5, 0.5, 1.]);
    let bands = Pixels::new(rect, |x, _| {
        let v = [0., 0.5, 1.][(x / 16) as usize];
        [v, v, v, 1.]
    });
    let fx = builtin("VISINF Grain Implant");
    let render = |mask: bool, amount: f64| {
        let layer = bae_model::PrimPath::new("/Comp/Mask").unwrap();
        let mut values = vec![
            (21, Value::Int(3)),
            (8, Value::Float(4.)),
            (53, Value::Float(amount)),
            (57, Value::Int(1)),
        ];
        if mask {
            values.push((60, Value::PrimRef(layer)));
        }
        let inst = instance(&fx.info.match_name, values);
        let p = bae_render::EffectParams::new(&inst);
        let deps = fx.effect().layer_dependencies(&p);
        // Without an Amount the mask is not even rendered.
        assert_eq!(deps.len(), usize::from(mask && amount > 0.));
        let mut target = bae_effects::Standalone::new(gpu.clone(), F16);
        let images = deps.into_iter().map(|d| (d, bands.upload(&gpu, F16)));
        target.set_effect_inputs(images.collect(), vec![]);
        let result = fx.render(&mut target, &p, &gray.upload(&gpu, F16), rect);
        let result = result.unwrap();
        target.finish().unwrap();
        Pixels::download(&gpu, &result)
    };
    let full = render(false, 0.);
    assert!(max_diff(&full, &gray, rect).0 > 0.05);
    assert_eq!(full.data, render(false, 100.).data);
    assert_eq!(full.data, render(true, 0.).data);
    for amount in [100., 40.] {
        let masked = render(true, amount);
        for (x, y) in (0..24).flat_map(|y| (0..48).map(move |x| (x, y))) {
            let keep = 1. - amount as f32 * 0.01 * [0., 0.5, 1.][(x / 16) as usize];
            let expected = 0.5 + keep * (full.get(x, y)[0] - 0.5);
            assert!((masked.get(x, y)[0] - expected).abs() < 1e-3, "{x} {y}");
        }
    }
}

#[test]
fn noise_variants_share_the_hls_phase_and_legacy_median() {
    let Some(gpu) = context() else { return };
    let rect = IRect::new(0, 0, 12, 12);
    let input = Pixels::new(rect, |x, y| {
        let z = if (x + y) % 2 == 0 { 0.25 } else { 0.75 };
        [z, z, z, 1.]
    });
    let values = vec![(3, Value::Float(35.))];
    let fixed = run(
        &gpu,
        F16,
        builtin("ADBE Noise HLS2"),
        values.clone(),
        &input,
        rect,
        1.,
    );
    let automatic = run(
        &gpu,
        F16,
        builtin("ADBE Noise HLS Auto2"),
        values,
        &input,
        rect,
        1.,
    );
    assert_close(&fixed, &automatic, rect, 0.001, "shared HLS phase");
    assert_ne!(fixed.get(2, 2), input.get(2, 2));
    for name in [
        "ADBE AIF Perlin Noise 3D",
        "ADBE Median",
        "ADBE Noise Alpha2",
        "VISINF Grain Removal",
    ] {
        let out = run(&gpu, F16, builtin(name), vec![], &input, rect, 1.);
        assert!(out.get(2, 2).iter().all(|v| v.is_finite()), "{name}");
    }
}

/// Without Clip Result Values the noise does not wrap around in 8 and 16 bpc
/// (AE 26.2.1: the picture is the same as with it), that of the old Noise does;
/// 32 bpc keeps what is past black and white.
#[test]
fn noise_ends_at_black_and_white() {
    let Some(gpu) = context() else { return };
    let rect = IRect::from_size(64, 64);
    let input = Pixels::new(rect, |x, _| {
        let v = if x < 32 { 0. } else { 1. };
        [v, v, v, 1.]
    });
    let draw = |name: &str, clip: bool, float: bool| {
        let params = vec![(1, Value::Float(20.)), (3, Value::Bool(clip))];
        run_depth(&gpu, F16, builtin(name), params, &input, rect, 1., float)
    };
    let clipped = draw("ADBE Noise2", true, false);
    assert_ne!(clipped.data, input.data);
    let got = draw("ADBE Noise2", false, false);
    assert_close(&got, &clipped, rect, 1e-3, "no clipping");
    // The most and the least that is left of black and of white.
    let ends = |out: &Pixels| {
        let of = |x: i32| (0..64).map(move |y| (x, y));
        let red = |(x, y)| out.get(x, y)[0];
        let most = (0..32).flat_map(of).map(red).fold(f32::MIN, f32::max);
        let least = (32..64).flat_map(of).map(red).fold(f32::MAX, f32::min);
        (most, least)
    };
    for out in [&clipped, &draw("ADBE Noise", true, false)] {
        let (most, least) = ends(out);
        assert!(most < 0.11 && least > 0.89, "{most} {least}");
    }
    let (most, least) = ends(&draw("ADBE Noise", false, false));
    assert!(most > 0.9 && least < 0.1, "{most} {least}");
    let open = draw("ADBE Noise2", false, true);
    let past = |at: f32, sign: f32| open.data.iter().any(|c| (c[0] - at) * sign > 0.05);
    assert!(past(0., -1.) && past(1., 1.));
}

#[test]
fn remove_grain_preserves_channels_and_filters_the_blend_mask() {
    let Some(gpu) = context() else { return };
    let rect = IRect::from_size(12, 12);
    let input = Pixels::new(rect, |x, y| {
        let red = if (x + y) % 2 == 0 { 0.25 } else { 0.75 };
        [red, 0.5, 0.125, 1.]
    });
    let fx = builtin("VISINF Grain Removal");
    // Disable texture reinjection so constant channels must stay constant.
    let denoised = run(
        &gpu,
        F16,
        fx,
        vec![(62, Value::Float(0.))],
        &input,
        rect,
        1.,
    );
    let [red, green, blue, alpha] = denoised.get(2, 2);
    assert!(red > 0.25 && red < 0.5, "filtered red: {red}");
    assert_eq!(alpha, 1.);
    for (actual, expected) in [(green, 0.5), (blue, 0.125)] {
        assert!(
            (actual - expected).abs() <= expected * half::f16::EPSILON.to_f32(),
            "expected {expected}, got {actual}"
        );
    }
    for (radius, expected) in [(0., 1.), (1., 0.5)] {
        let mask = run(
            &gpu,
            F16,
            fx,
            vec![
                (15, Value::Int(3)),
                (8, Value::Float(100.)),
                (23, Value::Int(7)),
                (9, Value::Color([0.25, 0., 0., 1.])),
                (68, Value::Float(radius)),
            ],
            &input,
            rect,
            1.,
        );
        assert_eq!(mask.get(2, 2), [expected, expected, expected, 1.]);
    }
}

#[test]
fn match_grain_uses_the_selected_reference_on_the_gpu() {
    let Some(gpu) = context() else { return };
    let rect = IRect::from_size(20, 20);
    let flat = Pixels::new(rect, |_, _| [0.5, 0.5, 0.5, 1.]);
    let noise = Pixels::new(rect, |x, y| {
        let n = if (x + y) % 2 == 0 { 0.6 } else { 0.4 };
        [n, n, n, 1.]
    });
    let fx = builtin("VISINF Grain Duplication");
    let layer = bae_model::PrimPath::new("/Comp/Reference").unwrap();
    let inst = instance(
        &fx.info.match_name,
        vec![(13, Value::PrimRef(layer)), (2, Value::Int(5))],
    );
    let p = bae_render::EffectParams::new(&inst);
    let dep = fx.effect().layer_dependencies(&p).remove(0);
    let mut target = bae_effects::Standalone::new(gpu.clone(), F16);
    target.set_effect_inputs(vec![(dep, noise.upload(&gpu, F16))], vec![]);
    let result = fx
        .render(&mut target, &p, &flat.upload(&gpu, F16), rect)
        .unwrap();
    target.finish().unwrap();
    let out = Pixels::download(&gpu, &result);
    assert!(max_diff(&out, &flat, rect).0 > 0.02);
}
