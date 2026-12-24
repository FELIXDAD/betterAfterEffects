mod common;
use bae_effects::Standalone;
use bae_model::{ParamKind, Value};
use bae_render::{EffectParams, GpuImage, IRect, RenderEffect};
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

/// The mean and spread, in 8-bit levels, of a channel of a part of a picture.
fn moments(out: &Pixels, part: IRect, channel: usize) -> [f32; 2] {
    let mut sums = [0f64; 2];
    for y in part.y0..part.y1 {
        for x in part.x0..part.x1 {
            let v = f64::from(out.get(x, y)[channel]) * 255.;
            sums = [sums[0] + v, sums[1] + v * v];
        }
    }
    let count = f64::from((part.x1 - part.x0) * (part.y1 - part.y0));
    let mean = sums[0] / count;
    [
        mean as f32,
        (sums[1] / count - mean * mean).max(0.).sqrt() as f32,
    ]
}

/// The points are other ones than AE's; how light they are on average, and how
/// far apart, is the same.
fn assert_moments(got: [f32; 2], ae: [f32; 2], what: &str) {
    let off = [got[0] - ae[0], got[1] - ae[1]].map(f32::abs);
    assert!(
        off[0] < 2. + 0.02 * ae[1] && off[1] < 0.8 + 0.03 * ae[1],
        "{what}: mean and spread {got:?}, AE {ae:?}"
    );
}

#[test]
fn noise_alpha_spreads_as_in_ae() {
    let Some(gpu) = context() else { return };
    let rect = IRect::from_size(320, 256);
    // AE 26.2.1, 64 x 256 pixels of each of these opacities.
    let opacities = [0., 32., 128., 224., 255.];
    let input = Pixels::new(rect, |x, _| {
        let a = opacities[(x / 64) as usize] / 255.;
        [0.7 * a, 0.4 * a, 0.2 * a, a]
    });
    let draw = |name: &str, noise: i64, amount: f64, more: &[(u32, Value)]| {
        let mut params = vec![(1, Value::Int(noise)), (2, Value::Float(amount))];
        params.extend(more.iter().cloned());
        run_depth(&gpu, F16, builtin(name), params, &input, rect, 1., false)
    };
    let ways = |alpha: i64, overflow: i64| [(3, Value::Int(alpha)), (4, Value::Int(overflow))];
    let new = "ADBE Noise Alpha2";
    // Noise, amount, original alpha, overflow: the mean and spread of each opacity.
    type Case = (i64, f64, i64, i64, [[f32; 2]; 5]);
    #[rustfmt::skip]
    let cases: [Case; 15] = [
        (1, 35., 1, 1, [[22.4, 28.8], [40.6, 40.2], [127.1, 51.1], [214., 40.3], [232.6, 28.9]]),
        (1, 35., 2, 1, [[0., 0.], [31.4, 6.5], [127.3, 25.7], [216.4, 36.6], [232.6, 28.9]]),
        (1, 35., 3, 1, [[0., 0.], [2.5, 3.4], [10.7, 14.1], [19.3, 25.1], [22.3, 28.7]]),
        (1, 35., 4, 1, [[0., 0.], [31.4, 6.5], [127.3, 25.5], [223.5, 6.3], [255., 0.]]),
        (1, 100., 1, 2, [[127.1, 73.8], [126.6, 73.9], [126.8, 74.4], [127.7, 74.], [127.7, 73.3]]),
        (1, 100., 1, 3, [[127.9, 73.8], [127., 73.9], [128.1, 74.4], [126.6, 74.], [128., 73.3]]),
        (1, 100., 2, 2, [[0., 0.], [31.3, 18.5], [127., 73.3], [141.1, 68.6], [127.7, 73.3]]),
        (1, 100., 3, 2, [[0., 0.], [15., 9.3], [62.3, 37.], [111., 64.7], [126.8, 73.3]]),
        (1, 35., 3, 3, [[0., 0.], [117.2, 122.5], [125.3, 107.1], [126.2, 92.1], [126.9, 87.6]]),
        (1, 1000., 1, 2, [[128.7, 73.7], [128.3, 73.6], [127.6, 74.3], [127.1, 74.], [126.1, 73.8]]),
        (1, 1000., 1, 3, [[127.8, 73.7], [126.9, 73.6], [127.1, 74.3], [126.5, 74.], [127.1, 73.8]]),
        (2, 100., 1, 1, [[31.8, 50.9], [50.2, 58.5], [127.8, 72.3], [203.7, 59.6], [222.9, 51.]]),
        (4, 100., 1, 1, [[54.5, 73.9], [72.2, 84.5], [128.3, 97.], [182.7, 84.6], [201., 73.8]]),
        (4, 35., 4, 2, [[0., 0.], [31.6, 5.7], [127.7, 22.6], [223.4, 5.5], [255., 0.]]),
        (5, 100., 1, 1, [[27.2, 43.3], [46.6, 52.6], [126.8, 64.7], [209.3, 51.7], [227.4, 43.4]]),
    ];
    for (noise, amount, alpha, overflow, ae) in cases {
        let out = draw(new, noise, amount, &ways(alpha, overflow));
        for (i, ae) in ae.into_iter().enumerate() {
            let part = IRect::new(64 * i as i32, 0, 64 * i as i32 + 64, 256);
            let what = format!(
                "noise {noise} {amount} {alpha} {overflow}, {}",
                opacities[i]
            );
            assert_moments(moments(&out, part, 3), ae, &what);
        }
    }

    // The old effect's amount is a share of 1.
    let old = draw("ADBE Noise Alpha", 1, 0.35, &ways(1, 1));
    assert_eq!(old.data, draw(new, 1, 35., &ways(1, 1)).data);

    // The control moves the animated noise bit by bit and starts over after the
    // cycle; any other control is another picture of the random one.
    let turned = |noise: i64, degrees: f64, cycle: bool| {
        let more = [
            (3, Value::Int(1)),
            (5, Value::Float(degrees)),
            (7, Value::Bool(cycle)),
            (8, Value::Float(2.)),
        ];
        draw(new, noise, 35., &more)
    };
    let (start, small) = (turned(4, 30., true), 1. / 90. * 0.7 + 2e-3);
    assert_close(&turned(4, 31., true), &start, rect, small, "one degree on");
    assert_close(&turned(4, 750., true), &start, rect, 2e-3, "two turns on");
    assert!(max_diff(&turned(4, 750., false), &start, rect).0 > 0.3);
    assert!(max_diff(&turned(1, 31., false), &turned(1, 30., false), rect).0 > 0.5);
}

#[test]
fn noise_hls_spreads_as_in_ae() {
    let Some(gpu) = context() else { return };
    let rect = IRect::from_size(512, 192);
    // AE 26.2.1, 128 x 192 pixels of each of the first three of these colours.
    let colors = [
        [128., 128., 128.],
        [200., 100., 50.],
        [40., 120., 220.],
        [30., 30., 30.],
    ];
    let input = Pixels::new(rect, |x, _| {
        let [r, g, b] = colors[(x / 128) as usize].map(|v: f32| v / 255.);
        [r, g, b, 1.]
    });
    let draw = |name: &str, params: Vec<(u32, Value)>, scale: f64| {
        run_depth(&gpu, F16, builtin(name), params, &input, rect, scale, false)
    };
    let new = "ADBE Noise HLS2";
    // Noise, the slider and its amount, the grain's size: each colour's means
    // and spreads of red, green and blue.
    type Case = (i64, u32, f64, f64, [[f32; 6]; 3]);
    #[rustfmt::skip]
    let cases: [Case; 10] = [
        (1, 2, 35., 1., [[128., 128., 128., 0., 0., 0.], [173.1, 116.4, 86.7, 44.7, 65.7, 54.5], [78.9, 125.8, 184.2, 62., 79.9, 57.7]]),
        (2, 2, 100., 1., [[128., 128., 128., 0., 0., 0.], [149.8, 119.5, 103.7, 62.5, 64.2, 63.3], [101.7, 126.8, 159., 75.6, 77.2, 75.5]]),
        (1, 3, 35., 1., [[127., 127., 127., 41.8, 41.8, 41.8], [179.7, 106.1, 69.2, 45.3, 41.7, 42.8], [63.5, 122.1, 195.6, 46.7, 42.5, 43.9]]),
        (2, 3, 35., 1., [[127.5, 127.5, 127.5, 24.3, 24.3, 24.3], [189.8, 102.9, 59.4, 27.2, 24.4, 25.3], [51.2, 120.9, 208., 28.1, 24.5, 25.3]]),
        (3, 3, 35., 0.5, [[127., 127., 127., 22., 22., 22.], [190.1, 102.6, 58.8, 24.5, 21.8, 22.1], [50.9, 120.7, 208.2, 25.2, 22.3, 22.5]]),
        (3, 3, 35., 1., [[126.9, 126.9, 126.9, 18.9, 18.9, 18.9], [191.7, 102.1, 57.2, 21.3, 18.6, 18.9], [48.7, 120.5, 210.3, 21.7, 19., 19.1]]),
        (3, 3, 35., 2., [[126.8, 126.8, 126.8, 14.4, 14.4, 14.4], [193.9, 101.4, 55., 16.6, 14.3, 14.3], [46., 120.2, 213.1, 16.7, 14.3, 14.1]]),
        (3, 3, 35., 4., [[126.6, 126.6, 126.6, 10.3, 10.3, 10.3], [196., 100.7, 52.9, 12., 9.9, 9.8], [43.4, 119.9, 215.6, 11.6, 9.8, 9.5]]),
        (1, 4, 35., 1., [[136.6, 118.9, 118.9, 11.7, 12.1, 12.1], [199.7, 99.5, 49.2, 20.7, 6.9, 20.7], [39.7, 119.5, 219.4, 20.4, 2.3, 20.4]]),
        (2, 4, 100., 1., [[140.9, 114.6, 114.6, 20.4, 20.7, 20.7], [198.3, 99.9, 50.7, 31.1, 10.4, 31.1], [42.5, 119.9, 216.7, 28.9, 3.2, 29.1]]),
    ];
    for (noise, slider, amount, size, ae) in cases {
        let params = vec![
            (1, Value::Int(noise)),
            (slider, Value::Float(amount)),
            (5, Value::Float(size)),
        ];
        let out = draw(new, params.clone(), 1.);
        for (i, ae) in ae.into_iter().enumerate() {
            let part = IRect::new(128 * i as i32, 0, 128 * i as i32 + 128, 192);
            for channel in 0..3 {
                let what = format!("noise {noise} {slider} {amount} {size}, {i} {channel}");
                let ae = [ae[channel], ae[channel + 3]];
                assert_moments(moments(&out, part, channel), ae, &what);
            }
        }
        // The old effects' amounts are shares of 1.
        for (old, new) in [
            ("ADBE Noise HLS", new),
            ("ADBE Noise HLS Auto", "ADBE Noise HLS Auto2"),
        ] {
            let mut share = params.clone();
            share[1].1 = Value::Float(amount / 100.);
            let new = draw(new, params.clone(), 1.);
            assert_close(&draw(old, share, 1.), &new, rect, 1e-3, old);
        }
    }

    // How alike neighbours 1 to 4 pixels apart are: a grain is as large in the
    // picture whatever resolution it is drawn at.
    let grain = |size: f64, scale: f64| {
        let params = [
            (1, Value::Int(3)),
            (3, Value::Float(35.)),
            (5, Value::Float(size)),
        ];
        let out = draw(new, params.to_vec(), scale);
        let [mean, spread] = moments(&out, IRect::new(0, 0, 128, 192), 0).map(|v| v / 255.);
        [1, 2, 3, 4].map(|away| {
            let sum: f32 = (0..192)
                .flat_map(|y| (0..128 - away).map(move |x| (x, y)))
                .map(|(x, y)| (out.get(x, y)[0] - mean) * (out.get(x + away, y)[0] - mean))
                .sum();
            sum / (192 * (128 - away)) as f32 / (spread * spread)
        })
    };
    for (size, scale, ae) in [
        (1., 1., [0.669, 0.17, 0., 0.]),
        (4., 1., [0.938, 0.802, 0.62, 0.433]),
        (4., 0.25, [0.675, 0.17, 0., 0.]),
    ] {
        let got = grain(size, scale);
        let near = got.iter().zip(ae).all(|(a, b)| (a - b).abs() < 0.08);
        assert!(near, "{size} at {scale}: {got:?}, AE {ae:?}");
    }
}

/// Without Clip Result Values the noise does not wrap around in 8 and 16 bpc
/// (AE 26.2.1: the picture is the same as with it), that of the old Noise does;
/// 32 bpc keeps what is past black and white.
/// A blur before it makes the picture larger than the layer: the grain is as
/// strong out there, and the same when only a part is drawn.
#[test]
fn grain_goes_on_where_a_blur_spreads() {
    let Some(gpu) = context() else { return };
    let rect = IRect::from_size(128, 512);
    let image = Pixels::new(rect, |_, _| [0.5, 0.4, 0.3, 1.]).upload(&gpu, F16);
    let blur = instance(
        "ADBE Gaussian Blur 2",
        vec![(1, Value::Float(60.)), (3, Value::Bool(false))],
    );
    let grain = instance(
        "ADBE Noise HLS2",
        vec![
            (1, Value::Int(3)),
            (3, Value::Float(35.)),
            (5, Value::Float(4.)),
        ],
    );
    let draw = |roi: IRect| {
        let mut target = Standalone::new(gpu.clone(), F16);
        let mut draw = |effect: &RenderEffect, input: &GpuImage, roi: IRect| {
            let p = EffectParams {
                layer_bounds: rect,
                float: false,
                ..EffectParams::new(effect)
            };
            builtin(&effect.effect)
                .render(&mut target, &p, input, roi)
                .unwrap()
        };
        let blurred = draw(&blur, &image, roi.inflate(8));
        let out = draw(&grain, &blurred, roi);
        target.finish().unwrap();
        Pixels::download(&gpu, &out)
    };
    let whole = draw(rect.inflate(60));
    let straight = Pixels::new(rect.inflate(60), |x, y| unpremultiply(whole.get(x, y)));
    let inside = moments(&straight, IRect::new(56, 40, 72, 472), 0);
    let outside = moments(&straight, IRect::new(136, 40, 152, 472), 0);
    assert!(inside[1] > 8., "{inside:?}");
    let apart = [0, 1].map(|i| (inside[i] - outside[i]).abs());
    assert!(
        apart[0] < 3. && apart[1] < 0.15 * inside[1],
        "inside the layer {inside:?}, past its edge {outside:?}"
    );
    let part = IRect::new(120, 200, 160, 260);
    assert_close(&draw(part), &whole, part, 1e-3, "a part");
}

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
