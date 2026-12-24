//! Registration, geometry and GPU pixel contracts for blur, perspective and stylize effects.
mod common;
use bae_effects::Standalone;
use bae_model::Value;
use bae_render::{EffectParams, IRect};
use common::*;

#[test]
fn catalog_matches_ae_dump() {
    let mn = [
        "ADBE Box Blur2",
        "ADBE Motion Blur",
        "ADBE Radial Blur",
        "ADBE Sharpen",
        "ADBE Unsharp Mask2",
        "ADBE Glo2",
        "ADBE Drop Shadow",
        "ADBE Bevel Alpha",
        "ADBE Find Edges",
        "ADBE Mosaic",
        "ADBE Posterize",
        "ADBE Threshold2",
        "ADBE Threshold",
        "ADBE Emboss",
        "ADBE Color Emboss",
        "ADBE Cartoonify",
        "ADBE Roughen Edges",
        "ADBE Tile",
        "ADBE Strobe",
        "ADBE Radial Shadow",
    ];
    let mut count = 0;
    for fixture in [
        include_str!("../../../docs/reference/ae/effects/blur-and-sharpen.json"),
        include_str!("../../../docs/reference/ae/effects/stylize.json"),
        include_str!("../../../docs/reference/ae/effects/perspective.json"),
        include_str!("../../../docs/reference/ae/effects/obsolete-hidden.json"),
    ] {
        let data: serde_json::Value = serde_json::from_str(fixture).unwrap();
        for e in data["effects"].as_array().unwrap() {
            let name = e["matchName"].as_str().unwrap();
            if !mn.contains(&name) {
                continue;
            }
            count += 1;
            let b = builtin(name);
            assert_eq!(b.info.name_zh, e["displayName"]);
            let props = e["properties"]
                .as_array()
                .unwrap()
                .iter()
                .filter(|p| p["matchName"] != "ADBE Effect Built In Params");
            assert_eq!(b.def().params.len(), props.clone().count());
            for (idx, pr) in props.enumerate() {
                let def = &b.def().params[idx];
                assert_eq!(def.match_name.as_deref(), pr["matchName"].as_str());
                assert_eq!(b.info.param_name_zh(def.id), pr["name"].as_str());
                let expected = &pr["defaultValue"];
                match def.default.as_ref() {
                    Some(Value::Float(v)) => {
                        assert!((v - expected.as_f64().unwrap()).abs() < 0.000001)
                    }
                    Some(Value::Int(v)) => assert_eq!(Some(*v), expected.as_i64()),
                    Some(Value::Bool(v)) => assert_eq!(Some(*v as i64), expected.as_i64()),
                    Some(Value::Vec2(v)) => assert_eq!(
                        serde_json::json!(v),
                        serde_json::json!(
                            expected
                                .as_array()
                                .unwrap()
                                .iter()
                                .map(|n| n.as_f64().unwrap())
                                .collect::<Vec<_>>()
                        )
                    ),
                    Some(Value::Color(v)) => {
                        for (a, b) in v.iter().zip(expected.as_array().unwrap()) {
                            assert_eq!(*a, b.as_f64().unwrap());
                        }
                    }
                    None => assert!(expected.is_null()),
                    other => panic!("unexpected {other:?}"),
                }
                if let bae_model::ParamKind::Slider {
                    valid_min,
                    valid_max,
                    ..
                } = def.kind
                {
                    assert_eq!(valid_min, pr["minValue"].as_f64().unwrap());
                    assert_eq!(valid_max, pr["maxValue"].as_f64().unwrap());
                }
                if let Some(options) = pr["dropdownOptions"].as_array() {
                    let bae_model::ParamKind::Popup { options: labels } = &def.kind else {
                        panic!("{name}: parameter {} is not a popup", def.id);
                    };
                    assert_eq!(labels.len(), options.len());
                    if let Some(zh) = bae_effects::effects::spatial::options_zh(name, def.id) {
                        assert_eq!(serde_json::json!(zh), serde_json::json!(options));
                    } else {
                        let zh: toml::Table = include_str!("../packages/strobe/locales/zh-CN.toml")
                            .parse()
                            .unwrap();
                        let table = zh["effect"]["strobe"]["choices"]
                            [if def.id == 6 { "mode" } else { "operation" }]
                        .as_table()
                        .unwrap();
                        assert_eq!(table.len(), options.len());
                        for (index, expected) in options.iter().enumerate() {
                            assert_eq!(table[&(index + 1).to_string()].as_str(), expected.as_str());
                        }
                    }
                }
            }
        }
    }
    assert_eq!(count, mn.len());
}

#[test]
fn shadow_bounds_and_shifted_alpha() {
    let rect = IRect::new(-2, 3, 18, 18);
    let params = vec![
        (3, Value::Float(90.)),
        (4, Value::Float(3.)),
        (6, Value::Bool(true)),
        (1, Value::Color([1., 0., 0., 1.])),
    ];
    let fx = builtin("ADBE Drop Shadow");
    let inst = instance(&fx.info.match_name, params.clone());
    let out = fx.effect().output_bounds(&EffectParams::new(&inst), rect);
    assert_eq!(out, IRect::new(1, 3, 21, 18));
    let Some(gpu) = context() else { return };
    let input = test_image(rect);
    let expected = Pixels::new(out, |x, y| {
        let a = input.get(x - 3, y)[3] * 0.5;
        [a, 0., 0., a]
    });
    let got = run(&gpu, F32, fx, params, &input, out, 1.);
    assert_close(&got, &expected, out, 1e-6, "shadow only");
}

/// The shadow of a white picture as AE 26.2.1 draws it (Metal): where it lies and
/// how far it is drawn at angles whose sines are whole or halves, and its edge,
/// pixel by pixel outwards.
#[test]
fn a_shadow_ends_where_ae_s_does() {
    let Some(gpu) = context() else { return };
    let rect = IRect::from_size(40, 30);
    let input = Pixels::new(rect, |_, _| [1.; 4]);
    let fx = builtin("ADBE Drop Shadow");
    let draw = |angle: f64, distance: f64, softness: f64, only: bool| {
        let inst = instance(
            &fx.info.match_name,
            vec![
                (2, Value::Float(255.)),
                (3, Value::Float(angle)),
                (4, Value::Float(distance)),
                (5, Value::Float(softness)),
                (6, Value::Bool(only)),
            ],
        );
        let p = EffectParams {
            float: true,
            ..EffectParams::new(&inst)
        };
        let out = fx.effect().output_bounds(&p, rect);
        let mut target = bae_effects::Standalone::new(gpu.clone(), F32);
        let image = input.upload(&gpu, F32);
        let got = fx.render(&mut target, &p, &image, out).unwrap();
        target.finish().unwrap();
        (out, Pixels::download(&gpu, &got))
    };
    for (angle, distance, at, drawn) in [
        (0., 10., [0, -10], [-1, -10, 0, -10]),
        (30., 10., [4, -8], [4, -9, 5, -8]),
        (90., 10., [10, 0], [10, 0, 10, 0]),
        (135., 2., [1, 1], [1, 1, 2, 2]),
        (150., 2., [0, 1], [0, 1, 1, 2]),
        (270., 75., [-75, 0], [-75, -1, -75, 0]),
        (300., 10., [-8, -5], [-9, -5, -8, -5]),
        (300., 2., [-1, 0], [-2, -1, -1, 0]),
        (360., 10., [0, -10], [0, -10, 1, -10]),
    ] {
        let what = format!("{distance} at {angle}");
        let (out, got) = draw(angle, distance, 0., true);
        let [x0, y0, x1, y1] = drawn;
        assert_eq!(out, IRect::new(x0, y0, 40 + x1, 30 + y1), "{what}");
        let want = Pixels::new(out, |x, y| {
            let in_it = (0..40).contains(&(x - at[0])) && (0..30).contains(&(y - at[1]));
            [0., 0., 0., f32::from(u8::from(in_it))]
        });
        assert_close(&got, &want, out, 1e-6, &what);
    }
    // Under the layer the softness goes around both.
    assert_eq!(draw(135., 6., 8., false).0, IRect::new(-4, -4, 49, 39));
    for (softness, edge) in [
        (0.5, &[0.1839][..]),
        (2., &[0.3270]),
        (3., &[0.3483, 0.1164]),
        (5., &[0.3675, 0.1450, 0.0341]),
        (8., &[0.4091, 0.2436, 0.1204, 0.0469]),
    ] {
        let (_, got) = draw(135., 0., softness, true);
        for d in 0..8 {
            let want = edge.get(d).copied().unwrap_or(0.);
            let there = got.get(40 + d as i32, 15)[3];
            assert!(
                (there - want).abs() < 0.001,
                "{softness}, {d}: {there}, {want}"
            );
        }
    }
}

/// Not blurred, the shadow of an opaque picture is the blurred one's: whole, a
/// part of it, and alone. It can change from one to the other between frames.
#[test]
fn shadow_of_an_opaque_picture_is_the_blurred_one() {
    let Some(gpu) = context() else { return };
    let rect = IRect::new(-9, 4, 131, 77);
    let test = test_image(rect);
    let input = Pixels::new(rect, |x, y| {
        let [r, g, b, _] = test.get(x, y);
        [r, g, b, 1.]
    });
    let fx = builtin("ADBE Drop Shadow");
    // Whole numbers can end up on either side of a half. (And halves of floats
    // do not hold them exactly.)
    let level = 1.1 / 255.;
    for (softness, distance, only, most) in [
        (0., 7., false, 0.),
        (3., 5., false, 1e-6),
        (40., 12., false, 1e-6),
        (40., 12., true, 1e-6),
        // (A wide blur runs on a smaller image: a quarter of a level off here.)
        (250., 60., false, 1e-3),
        (3000., 100., true, 1e-4),
    ] {
        let inst = instance(
            &fx.info.match_name,
            vec![
                (1, Value::Color([1., 0.5, 0.25, 1.])),
                (2, Value::Float(200.)),
                (3, Value::Float(120.)),
                (4, Value::Float(distance)),
                (5, Value::Float(softness)),
                (6, Value::Bool(only)),
            ],
        );
        for (format, float, most) in [(F32, true, most), (F16, false, level)] {
            let render = |input_opaque: bool, part: Option<IRect>| {
                let p = EffectParams {
                    float,
                    whole: !float,
                    input_opaque,
                    ..EffectParams::new(&inst)
                };
                let all = fx.effect().output_bounds(&p, rect);
                let mut target = Standalone::new(gpu.clone(), format);
                let image = input.upload(&gpu, format);
                let out = fx.render(&mut target, &p, &image, part.unwrap_or(all));
                target.finish().unwrap();
                Pixels::download(&gpu, &out.unwrap())
            };
            let what = format!("softness {softness}, only: {only}, {format:?}");
            let (got, blurred) = (render(true, None), render(false, None));
            assert_eq!(got.rect, blurred.rect, "{what}");
            assert_close(&got, &blurred, got.rect, most, &what);
            let part = IRect::new(100, 20, 150, 90).intersect(&got.rect);
            // (On Windows it is blurred, a part to the last bits.)
            assert_close(&render(true, Some(part)), &got, part, most, &what);
        }
    }
}

#[test]
fn mosaic_averages_premultiplied_rgba_and_posterize_preserves_alpha() {
    let Some(gpu) = context() else { return };
    let rect = IRect::new(-3, 2, 13, 14);
    let input = Pixels::new(rect, |x, _| {
        if x % 2 == 0 {
            [0.; 4]
        } else {
            [0.1, 0.2, 0.4, 0.5]
        }
    });
    for format in [F16, F32] {
        let mosaic = run(
            &gpu,
            format,
            builtin("ADBE Mosaic"),
            vec![(1, Value::Int(2)), (2, Value::Int(1))],
            &input,
            rect,
            1.,
        );
        assert_close(
            &mosaic,
            &Pixels::new(rect, |_, _| [0.05, 0.1, 0.2, 0.25]),
            rect,
            0.001,
            "mosaic average",
        );
        let poster = run(
            &gpu,
            format,
            builtin("ADBE Posterize"),
            vec![(1, Value::Int(3))],
            &input,
            rect,
            1.,
        );
        let expected = Pixels::new(rect, |x, _| {
            if x % 2 == 0 {
                [0.; 4]
            } else {
                [0., 0.25, 0.5, 0.5]
            }
        });
        assert_close(&poster, &expected, rect, 0.001, "posterized straight RGB");
    }
}

#[test]
fn all_spatial_filters_render_consistent_tiles() {
    let Some(gpu) = context() else { return };
    let rect = IRect::new(-8, 1, 56, 52);
    let tile = IRect::new(17, 17, 29, 31);
    let input = test_image(rect);
    for (name, params) in [
        ("ADBE Motion Blur", vec![(1, Value::Float(36.))]),
        ("ADBE Radial Blur", vec![(1, Value::Float(20.))]),
        ("ADBE Sharpen", vec![(1, Value::Int(85))]),
        ("ADBE Find Edges", vec![]),
        ("ADBE Bevel Alpha", vec![]),
        (
            "ADBE Unsharp Mask2",
            vec![(1, Value::Float(90.)), (2, Value::Float(10.))],
        ),
        ("ADBE Drop Shadow", vec![(5, Value::Float(35.))]),
        ("ADBE Glo2", vec![(3, Value::Float(30.))]),
        ("ADBE Mosaic", vec![]),
    ] {
        let fx = builtin(name);
        let inst = instance(name, params.clone());
        let p = EffectParams::new(&inst);
        let read = fx.effect().input_roi(&p, tile).intersect(&rect);
        let crop = Pixels::new(read, |x, y| input.get(x, y));
        let full = run_depth(&gpu, F32, fx, params.clone(), &input, rect, 1., false);
        let part = run_depth(&gpu, F32, fx, params, &crop, tile, 1., false);
        // These two read between pixels with the hardware's filter, whose
        // weights have 8 bits on D3D: half a level of 255.
        let tolerance = match name {
            "ADBE Motion Blur" | "ADBE Radial Blur" => 0.002,
            _ => 0.00001,
        };
        assert_close(&part, &full, tile, tolerance, name);
        assert!(
            full.data
                .iter()
                .zip(&input.data)
                .any(|(a, b)| (a[0] - b[0]).abs() > 0.005),
            "{name} did not affect red"
        );
        for px in &part.data {
            assert!(
                px[3] >= 0.
                    && px[3] <= 1.
                    && px[..3].iter().all(|v| *v >= 0. && *v <= px[3] + 1e-6),
                "{name}: {px:?}"
            );
        }
    }
}

#[test]
fn unsharp_retains_hdr_only_in_float_projects() {
    let Some(gpu) = context() else { return };
    let rect = IRect::from_size(32, 8);
    let input = Pixels::new(rect, |x, _| {
        if x >= 16 {
            [1.2, 0.6, 0.2, 0.8]
        } else {
            [0.1, 0.1, 0.1, 0.8]
        }
    });
    let fx = builtin("ADBE Unsharp Mask2");
    for format in [F16, F32] {
        let params = vec![(1, Value::Float(100.)), (2, Value::Float(2.))];
        let hdr = run_depth(&gpu, format, fx, params.clone(), &input, rect, 1., true);
        let bounded = run_depth(&gpu, format, fx, params, &input, rect, 1., false);
        assert!(hdr.get(16, 4)[0] > 1.2);
        assert!((bounded.get(16, 4)[0] - 0.8).abs() < 0.001);
    }
}

/// It does not look for the colours under transparent pixels where there are none.
#[test]
fn unsharp_of_an_opaque_picture_has_the_same_bits() {
    let Some(gpu) = context() else { return };
    let rect = IRect::from_size(96, 40);
    let test = test_image(rect);
    let fx = builtin("ADBE Unsharp Mask2");
    // (Layers drawn over an opaque one can leave the last bit out of a half: that is
    // 255 in 8 bpc.)
    for (format, float, alpha) in [(F16, false, 1.0), (F16, false, 0.9995), (F32, true, 1.0)] {
        let input = Pixels::new(rect, |x, y| {
            let [r, g, b, _] = test.get(x, y);
            [1.3 * r, g, b, alpha]
        });
        for radius in [0.4, 1.0, 5.0, 60.0] {
            let params = vec![(1, Value::Float(150.)), (2, Value::Float(radius))];
            let inst = instance(&fx.info.match_name, params);
            let render = |input_opaque: bool| {
                let p = EffectParams {
                    float,
                    input_opaque,
                    ..EffectParams::new(&inst)
                };
                let mut target = Standalone::new(gpu.clone(), format);
                let image = input.upload(&gpu, format);
                let out = fx.render(&mut target, &p, &image, rect).unwrap();
                target.finish().unwrap();
                Pixels::download(&gpu, &out).data
            };
            let bits = |data: Vec<[f32; 4]>| -> Vec<_> {
                data.iter().map(|p| p.map(f32::to_bits)).collect()
            };
            assert!(
                bits(render(true)) == bits(render(false)),
                "{format:?} {alpha} {radius}"
            );
        }
    }
}

#[test]
fn threshold_and_emboss_preserve_premultiplied_alpha() {
    let Some(gpu) = context() else { return };
    let rect = IRect::from_size(8, 4);
    let input = Pixels::new(rect, |x, _| {
        let a = 0.5;
        let v = if x < 4 { 0.125 } else { 0.375 };
        [v, v, v, a]
    });
    for format in [F16, F32] {
        let threshold = run(
            &gpu,
            format,
            builtin("ADBE Threshold2"),
            vec![],
            &input,
            rect,
            1.,
        );
        let expected = Pixels::new(rect, |x, _| {
            let v = if x < 4 { 0. } else { 0.5 };
            [v, v, v, 0.5]
        });
        assert_close(&threshold, &expected, rect, 0.001, "threshold");
        for name in ["ADBE Emboss", "ADBE Color Emboss"] {
            let embossed = run(
                &gpu,
                format,
                builtin(name),
                vec![(1, Value::Float(90.))],
                &input,
                rect,
                1.,
            );
            assert!(embossed.data.iter().all(|pixel| pixel[3] == 0.5));
            assert_ne!(embossed.get(3, 1), embossed.get(1, 1));
            let blended = run(
                &gpu,
                format,
                builtin(name),
                vec![(4, Value::Float(100.))],
                &input,
                rect,
                1.,
            );
            assert_close(&blended, &input, rect, 0.001, "emboss blend");
        }
    }
}

#[test]
fn motion_tile_can_repeat_mirror_and_extend_around_layer_center() {
    let fx = builtin("ADBE Tile");
    let rect = IRect::new(-2, 1, 2, 3);
    let params = vec![(4, Value::Float(300.)), (6, Value::Bool(true))];
    let inst = instance("ADBE Tile", params.clone());
    let out = fx.effect().output_bounds(&EffectParams::new(&inst), rect);
    assert_eq!(out, IRect::new(-6, 1, 6, 3));
    let Some(gpu) = context() else { return };
    let input = Pixels::new(rect, |x, y| [(x + 2) as f32 / 4., y as f32 / 4., 0., 1.]);
    let expected = Pixels::new(out, |x, y| {
        let x = (x + 2).rem_euclid(8);
        input.get(x.min(7 - x) - 2, y)
    });
    let got = run(&gpu, F16, fx, params, &input, out, 1.);
    assert_close(&got, &expected, out, 0.001, "mirrored tiles");
}

#[test]
fn roughen_cycle_and_cartoon_use_the_same_pixels_in_cropped_roi() {
    let Some(gpu) = context() else { return };
    let rect = IRect::new(-10, 0, 80, 70);
    let roi = IRect::new(13, 0, 42, 40);
    let input = Pixels::new(rect, |x, y| {
        if x < 14 || !(6..60).contains(&y) {
            [0.; 4]
        } else {
            [0.2, 0.7, 0.3, 1.]
        }
    });
    // Roughen Edges' noise follows the layer's height, not the crop's.
    let run = |fx: &bae_effects::Builtin, params: Vec<(u32, Value)>, input: &Pixels, roi: IRect| {
        let inst = instance(&fx.info.match_name, params);
        let p = EffectParams {
            layer_bounds: rect,
            ..EffectParams::new(&inst)
        };
        let mut target = bae_effects::Standalone::new(gpu.clone(), F16);
        let image = input.upload(&gpu, F16);
        let out = fx.render(&mut target, &p, &image, roi).unwrap();
        target.finish().unwrap();
        Pixels::download(&gpu, &out)
    };
    for (name, params) in [
        (
            "ADBE Roughen Edges",
            vec![(9, Value::Float(75.)), (12, Value::Bool(true))],
        ),
        ("ADBE Cartoonify", vec![]),
    ] {
        let fx = builtin(name);
        let inst = instance(name, params.clone());
        let read = fx
            .effect()
            .input_roi(&EffectParams::new(&inst), roi)
            .intersect(&rect);
        let cropped = Pixels::new(read, |x, y| input.get(x, y));
        let full = run(fx, params.clone(), &input, rect);
        let tile = run(fx, params.clone(), &cropped, roi);
        assert_close(&full, &tile, roi, 0.002, name);
        if name == "ADBE Roughen Edges" {
            let looped = run(
                fx,
                vec![(9, Value::Float(435.)), (12, Value::Bool(true))],
                &input,
                rect,
            );
            assert_close(&full, &looped, rect, 0.002, "roughen one revolution");
            let later = run(
                fx,
                vec![(9, Value::Float(150.)), (12, Value::Bool(true))],
                &input,
                rect,
            );
            assert!(max_diff(&full, &later, rect).0 > 0.05);
        }
    }
}

/// Roughen Edges as measured in AE 26.2.1: over an even alpha b, what it
/// gives is b(0.5 + g(b + n - 0.5)) with g = 1 + Sharpness × Scale / 10; the
/// noise n follows the layer's height and is strongest at b = 0.5.
#[test]
fn roughen_edges_follow_the_measured_curve() {
    let Some(gpu) = context() else { return };
    let rect = IRect::new(0, 0, 160, 120);
    let inner = IRect::new(40, 40, 120, 80);
    let fx = builtin("ADBE Roughen Edges");
    let alphas = |b: f32, sharpness: f64, scale: f64, influence: f64| -> Vec<f32> {
        let input = Pixels::new(rect, |_, _| [b; 4]);
        let params = vec![
            (3, Value::Float(sharpness)),
            (4, Value::Float(influence)),
            (5, Value::Float(scale)),
            (8, Value::Float(1.)),
        ];
        let got = run(&gpu, F16, fx, params, &input, rect, 1.);
        let mut out = Vec::new();
        for y in inner.y0..inner.y1 {
            out.extend((inner.x0..inner.x1).map(|x| got.get(x, y)[3]));
        }
        out
    };
    for (b, sharpness, scale, want) in [
        (0.517, 0.3, 100., 0.2929),
        (0.567, 0.6, 100., 0.5494),
        (0.317, 0., 100., 0.1005),
        (0.7, 1., 22., 0.798),
        (0.467, 1.5, 100., 0.),
        (0.617, 1., 100., 1.),
    ] {
        for a in alphas(b, sharpness, scale, 0.) {
            // Two passes in half floats, times the slope.
            assert!(
                (a - want).abs() < 0.008,
                "{b} {sharpness} {scale}: {a}, AE {want}"
            );
        }
    }
    // The noise's deviation at 0 Sharpness: 0.0845 at b = 0.5, 0.049 at 0.187.
    for (b, want) in [(0.5, 0.0845), (0.187, 0.0514)] {
        let noise: Vec<f32> = alphas(b, 0., 10., 1.).iter().map(|a| a / b - b).collect();
        let n = noise.len() as f32;
        let mean = noise.iter().sum::<f32>() / n;
        let deviation = (noise.iter().map(|v| (v - mean).powi(2)).sum::<f32>() / n).sqrt();
        assert!(mean.abs() < 0.01, "mean {mean}");
        assert!(
            (deviation / want - 1.).abs() < 0.1,
            "{b}: {deviation}, AE {want}"
        );
    }
}

#[test]
fn strobe_respects_layer_time_and_scales_premultiplied_pixels() {
    let Some(gpu) = context() else { return };
    let rect = IRect::from_size(4, 4);
    let input = Pixels::new(rect, |_, _| [0.125, 0.25, 0.375, 0.5]);
    let image = input.upload(&gpu, F32);
    let fx = builtin("ADBE Strobe");
    let inst = instance(
        "ADBE Strobe",
        vec![(2, Value::Float(25.)), (6, Value::Int(2))],
    );
    let mut target = bae_effects::Standalone::new(gpu.clone(), F32);
    for (time, factor) in [(0., 0.25), (0.499, 0.25), (0.5, 1.), (1.1, 0.25)] {
        let params = EffectParams {
            time: bae_model::Time::from_seconds(time),
            ..EffectParams::new(&inst)
        };
        let output = fx.render(&mut target, &params, &image, rect).unwrap();
        target.finish().unwrap();
        let got = Pixels::download(&gpu, &output);
        let want = input.map(|c| c.map(|v| v * factor));
        assert_close(&got, &want, rect, 0.004, "strobe phase");
    }

    let random = instance(
        "ADBE Strobe",
        vec![
            (3, Value::Float(0.25)),
            (5, Value::Float(100.)),
            (6, Value::Int(2)),
        ],
    );
    let mut count = 0;
    for frame in 0..30 {
        let params = EffectParams {
            time: bae_model::FrameRate::FPS_30.frame_to_time(frame),
            ..EffectParams::new(&random)
        };
        let output = fx.render(&mut target, &params, &image, rect).unwrap();
        target.finish().unwrap();
        count += usize::from(Pixels::download(&gpu, &output).get(0, 0)[3] == 0.0);
    }
    assert!(
        (1..30).contains(&count),
        "phase jitter should vary between frames"
    );
}

#[test]
fn radial_shadow_resize_preserves_projection_outside_the_layer() {
    let rect = IRect::from_size(10, 10);
    let ray = IRect::new(16, 5, 17, 6);
    let fx = builtin("ADBE Radial Shadow");
    let mut params = vec![
        (3, Value::Vec2([1., 1.])),
        (4, Value::Float(50.)),
        (8, Value::Bool(true)),
    ];
    let inst = instance("ADBE Radial Shadow", params.clone());
    assert_eq!(
        fx.effect().output_bounds(&EffectParams::new(&inst), rect),
        rect
    );
    params.push((9, Value::Bool(true)));
    let inst = instance("ADBE Radial Shadow", params.clone());
    assert!(
        fx.effect()
            .output_bounds(&EffectParams::new(&inst), rect)
            .contains(&ray)
    );
    let Some(gpu) = context() else { return };
    let input = Pixels::new(rect, |_, _| [0.25, 0.5, 0.75, 1.]);
    let got = run(&gpu, F32, fx, params, &input, ray, 1.);
    let shadow = Pixels::new(ray, |_, _| [0., 0., 0., 127. / 255.]);
    assert_close(&got, &shadow, ray, 0.001, "projected outside source bounds");
}

/// Blurs that read the picture between its pixels: the same at both depths,
/// wherever the layer and the part asked for are, and past the layer's edges.
#[test]
fn sampled_blurs_are_the_same_in_part_as_in_whole() {
    let Some(gpu) = context() else { return };
    let rect = IRect::new(-47, 23, 270, 212);
    let input = Pixels::new(rect, |x, y| {
        let a = if (x + y) & 1 == 0 { 1. } else { 0. };
        [a, if x > 0 { a } else { 0. }, 0., a]
    });
    let (f, i) = (Value::Float, Value::Int);
    let center = Value::Vec2([28.5, 94.5]);
    for (name, params, part) in [
        (
            "ADBE Radial Blur",
            vec![(1, f(200.)), (2, center.clone()), (3, i(1)), (4, i(1))],
            [3, 5],
        ),
        (
            "ADBE Radial Blur",
            vec![(1, f(6.)), (2, center.clone()), (3, i(1)), (4, i(2))],
            [3, 5],
        ),
        (
            "ADBE Radial Blur",
            vec![(1, f(124.)), (2, center.clone()), (3, i(2)), (4, i(2))],
            [3, 5],
        ),
        (
            "CC Radial Blur",
            vec![(1, i(2)), (2, f(60.)), (3, f(100.)), (4, center.clone())],
            [3, 5],
        ),
        (
            "CC Radial Blur",
            vec![(1, i(7)), (2, f(-90.)), (3, f(60.)), (4, center)],
            [3, 5],
        ),
        (
            "ADBE Motion Blur",
            vec![(1, f(35.)), (2, f(12.))],
            [-20, -20],
        ),
        (
            "CS CrossBlur",
            vec![(1, f(9.)), (2, f(4.)), (4, Value::Bool(true))],
            [3, 5],
        ),
    ] {
        let part = IRect::new(
            rect.x0 + part[0],
            rect.y0 + part[1],
            rect.x1 - 9,
            rect.y1 - 6,
        );
        let whole = IRect::new(rect.x0 - 20, rect.y0 - 20, rect.x1, rect.y1);
        let render = |format, roi| {
            run_depth(
                &gpu,
                format,
                builtin(name),
                params.clone(),
                &input,
                roi,
                1.,
                false,
            )
        };
        let full = render(F32, whole);
        let what = format!("{name} {params:?}");
        assert_close(&render(F16, part), &full, part, 2. / 255., &what);
    }
}
