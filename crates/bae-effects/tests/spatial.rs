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

/// Cut and Photocopy without the noise, over even alphas (from 0 up, 0.05 apart) and across
/// an edge (from 40 pixels before it on, every second), as read in AE 26.2.1. Spiky's edge
/// is Roughen's then, and Rusty has no pits.
#[test]
fn rough_edge_types_without_noise_are_after_effects() {
    let Some(gpu) = context() else { return };
    let fx = builtin("ADBE Roughen Edges");
    let alphas = |kind: i64, border: f64, sharpness: f64, input: &Pixels| {
        let params = vec![
            (1, Value::Int(kind)),
            (2, Value::Float(border)),
            (3, Value::Float(sharpness)),
            (4, Value::Float(0.)),
            (10, common::color([0., 0., 1., 1.])),
        ];
        run(&gpu, F32, fx, params, input, input.rect, 1.)
    };
    let even = Pixels::new(IRect::from_size(420, 40), |x, _| {
        let a = (x / 20) as f32 * 0.05;
        [0.8 * a, 0.4 * a, 0.2 * a, a]
    });
    let edge = Pixels::new(IRect::from_size(400, 200), |x, _| match x {
        200.. => [0.8, 0.4, 0.2, 1.],
        _ => [0.; 4],
    });
    #[rustfmt::skip]
    let cases: [(i64, f64, bool, &[f32]); 6] = [
        (3, 1., true, &[0., 0., 0., 0., 0., 0., 0., 0., 0., 0.0225, 0.25, 0.5225, 0.84, 1., 1., 1., 1., 1., 1., 1., 1.]),
        (3, 0., true, &[0., 0., 0., 0., 0., 0., 0., 0.0175, 0.08, 0.1575, 0.25, 0.3575, 0.48, 0.6175, 0.77, 0.9375, 1., 1., 1., 1., 1.]),
        (7, 1., true, &[0., 0.05, 0.1, 0.15, 0.2, 0.2466, 0.2772, 0.3015, 0.3196, 0.3314, 0.337, 0.3363, 0.3294, 0.3162, 0.2968, 0.2711, 0.2392, 0.201, 0.1566, 0.1059, 0.049]),
        (7, 0., true, &[0., 0.0495, 0.0939, 0.1334, 0.1678, 0.1973, 0.2218, 0.2412, 0.2557, 0.2651, 0.2696, 0.2691, 0.2635, 0.253, 0.2375, 0.2169, 0.1914, 0.1608, 0.1253, 0.0848, 0.0392]),
        (3, 0., false, &[0., 0., 0., 0., 0., 0., 0., 0., 0., 0., 0., 0., 0., 0., 0., 0., 0., 0., 0., 0., 0.5486, 0.7419, 0.9303, 1., 1., 1., 1., 1., 1., 1., 1., 1., 1., 1., 1., 1., 1., 1., 1., 1., 1., 1., 1., 1., 1., 1., 1., 1., 1., 1.]),
        (7, 0., false, &[0., 0., 0., 0., 0., 0., 0., 0., 0., 0., 0., 0., 0., 0., 0., 0., 0., 0., 0., 0., 1., 0.8831, 0.7613, 0.6447, 0.5358, 0.4369, 0.3503, 0.277, 0.2163, 0.1669, 0.1277, 0.0974, 0.075, 0.0593, 0.049, 0.0431, 0.0402, 0.0393, 0.0392, 0.0392, 0.0392, 0.0392, 0.0392, 0.0392, 0.0392, 0.0392, 0.0392, 0.0392, 0.0392, 0.0392]),
    ];
    for (kind, sharpness, of_even, want) in cases {
        let got = match of_even {
            true => alphas(kind, 0.5, sharpness, &even),
            false => alphas(kind, 30., sharpness, &edge),
        };
        for (i, want) in want.iter().enumerate() {
            let i = i as i32;
            let [x, y] = if of_even {
                [20 * i + 10, 20]
            } else {
                [160 + 2 * i, 100]
            };
            // (Photocopy across an edge: AE's blur is a little wider than Roughen's.)
            let tolerance = if of_even { 0.002 } else { 0.025 };
            let a = got.get(x, y)[3];
            assert!(
                (a - want).abs() < tolerance,
                "{kind} {sharpness} at {i}: {a}, AE {want}"
            );
        }
    }
    let [rough, spiky] = [1, 4].map(|kind| alphas(kind, 30., 1., &edge));
    assert_close(&spiky, &rough, edge.rect, 0.0005, "Spiky");
    assert_close(
        &alphas(5, 30., 1., &edge),
        &edge,
        edge.rect,
        0.0005,
        "Rusty",
    );
    // Photocopy Color: the ink over the edge's colour.
    let copy = alphas(8, 0.5, 1., &even);
    let [r, _, b, a] = copy.get(410, 20);
    assert!(
        (r - 0.0392).abs() < 0.002 && (b - 0.961).abs() < 0.002 && a == 1.,
        "{r} {b} {a}"
    );
}

/// Near an edge Roughen Edges lets the colours run into each other: the green of red with a
/// band of white along its edge (10 pixels from x = 100 on), as read in AE 26.2.1, opaque and
/// half as much. Of the other types only Roughen Color and Spiky do.
#[test]
fn rough_edges_blur_the_colors_near_them() {
    let Some(gpu) = context() else { return };
    let fx = builtin("ADBE Roughen Edges");
    let greens = |kind: i64, alpha: f32| {
        let input = Pixels::new(IRect::from_size(400, 120), |x, _| match x {
            110.. => [alpha, 0., 0., alpha],
            100.. => [alpha; 4],
            _ => [0.; 4],
        });
        let params = vec![
            (1, Value::Int(kind)),
            (2, Value::Float(37.)),
            (4, Value::Float(0.)),
            (10, common::color([0., 0., 0., 1.])),
        ];
        let got = run(&gpu, F32, fx, params, &input, input.rect, 1.);
        move |x: i32| {
            let [_, green, _, alpha] = got.get(x, 60);
            green / alpha
        }
    };
    let opaque = [
        (99, 0.5091),
        (100, 0.7524),
        (105, 0.788),
        (109, 0.8281),
        (110, 0.0778),
        (115, 0.0358),
        (120, 0.0136),
        (130, 0.0008),
    ];
    type At = (i32, f32);
    #[rustfmt::skip]
    let cases: [(i64, f32, &[At]); 5] = [
        (1, 1., &opaque),
        (4, 1., &opaque),
        // (Black is the edge's colour: where the edge is, and less and less of it inwards.)
        (2, 1., &[(100, 0.), (103, 0.), (104, 0.0855), (105, 0.2638), (106, 0.4539), (107, 0.6551), (108, 0.8175), (109, 0.828), (110, 0.0778), (115, 0.0358)]),
        (1, 0.5, &[(120, 0.1343), (130, 0.0498)]),
        (3, 1., &[(101, 1.), (109, 1.), (110, 0.), (120, 0.)]),
    ];
    for (kind, alpha, want) in cases {
        let green = greens(kind, alpha);
        // (The edge's colour goes within four pixels.)
        let near = if kind == 2 { 0.008 } else { 0.004 };
        for (x, want) in want {
            let got = green(*x);
            assert!(
                (got - want).abs() < near,
                "{kind} {alpha} at {x}: {got}, AE {want}"
            );
        }
    }
}

/// Roughen Edges grows an edge outwards as far as its input goes: over all of a composition
/// or footage, and in the box of a shape or text (AE 26.2.1).
#[test]
fn rough_edges_grow_within_the_input() {
    let Some(gpu) = context() else { return };
    let fx = builtin("ADBE Roughen Edges");
    let params = vec![
        (2, Value::Float(20.)),
        (3, Value::Float(0.3)),
        (4, Value::Float(0.)),
    ];
    let at = |rect: IRect| {
        let input = Pixels::new(rect, |x, y| {
            let on = (60..140).contains(&x) && (10..70).contains(&y);
            if on { [0.8, 0.4, 0.2, 1.] } else { [0.; 4] }
        });
        run(
            &gpu,
            F32,
            fx,
            params.clone(),
            &input,
            IRect::from_size(160, 80),
            1.,
        )
    };
    let all = at(IRect::from_size(160, 80));
    for (x, want) in [
        (56, 0.),
        (57, 0.0116),
        (58, 0.0928),
        (59, 0.1929),
        (60, 0.3116),
        (62, 0.5986),
        (65, 1.),
    ] {
        let a = all.get(x, 40)[3];
        assert!((a - want).abs() < 0.004, "{x}: {a}, AE {want}");
    }
    let own = at(IRect::new(60, 10, 140, 70));
    assert_eq!(own.rect, IRect::new(60, 10, 140, 70));
    assert!((own.get(60, 40)[3] - 0.3116).abs() < 0.004);
    assert!(fx.effect().gets_only_ink());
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
}

/// Strobe Light as AE 26.2.1 has it, 25 frames a second: the strobe is on until Strobe
/// Duration before the end of each period, and Random Strobe Probability is how likely a
/// frame is the other way round.
#[test]
fn strobe_is_on_for_the_rest_of_the_period() {
    let Some(gpu) = context() else { return };
    let rect = IRect::from_size(2, 2);
    let image = Pixels::new(rect, |_, _| [1.; 4]).upload(&gpu, F32);
    let fx = builtin("ADBE Strobe");
    let mut target = bae_effects::Standalone::new(gpu.clone(), F32);
    let mut frames = |duration: f64, period: f64, probability: f64, count: i64| -> String {
        let params = vec![
            (1, common::color([1., 0., 0., 1.])),
            (3, Value::Float(duration)),
            (4, Value::Float(period)),
            (5, Value::Float(probability)),
        ];
        let inst = instance("ADBE Strobe", params);
        let mut out = String::new();
        for frame in 0..count {
            let params = EffectParams {
                time: bae_model::FrameRate::new(25, 1).frame_to_time(frame),
                ..EffectParams::new(&inst)
            };
            let output = fx.render(&mut target, &params, &image, rect).unwrap();
            target.finish().unwrap();
            let green = Pixels::download(&gpu, &output).get(0, 0)[1];
            out.push(if green > 0.5 { '1' } else { '0' });
        }
        out
    };
    // (What AE does with a frame right at the change depends on the last bit.)
    for (duration, period, want) in [
        (
            0.1,
            1.,
            "000000000000000000000001100000000000000000000000110000000000",
        ),
        (
            0.5,
            1.,
            "000000000000011111111111100000000000001111111111110000000000",
        ),
        (
            0.3,
            2.,
            "000000000000000000000000000000000000000000011111110000000000",
        ),
        (
            1.,
            1.,
            "111111111111111111111111111111111111111111111111111111111111",
        ),
    ] {
        assert_eq!(
            frames(duration, period, 0., 60),
            want,
            "{duration} of {period}"
        );
    }
    assert_eq!(
        frames(0.1, 1., 100., 60),
        "111111111111111111111110011111111111111111111111001111111111"
    );
    let turned = |probability: f64, frames: String| {
        let share = frames.matches('1').count() as f64 / 400.;
        assert!(
            (share - probability / 100.).abs() < 0.08,
            "{probability}: {share}"
        );
    };
    turned(20., frames(0., 1., 20., 400));
    turned(60., frames(0., 1., 60., 400));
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
