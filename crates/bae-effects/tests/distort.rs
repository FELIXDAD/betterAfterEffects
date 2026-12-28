//! AE disk IDs and plugin controls, projective bounds, sampling and tile invariance.
mod common;
use bae_model::{ParamKind, Value};
use bae_render::{EffectParams, IRect};
use common::*;

#[test]
fn definitions_follow_the_ae26_dump() {
    let json: serde_json::Value = serde_json::from_str(include_str!(
        "../../../docs/reference/ae/effects/distort.json"
    ))
    .unwrap();
    for effect in [
        "Geometry2",
        "Turbulent Displace",
        "Wave Warp",
        "Bulge",
        "Twirl",
        "Polar Coordinates",
        "Corner Pin",
        "Offset",
        "Mirror",
        "Spherize",
        "Ripple",
        "Optics Compensation",
    ] {
        let fx = builtin(&format!("ADBE {effect}"));
        let name = &fx.def().match_name;
        let e = json["effects"]
            .as_array()
            .unwrap()
            .iter()
            .find(|e| e["matchName"] == name.as_str())
            .unwrap();
        assert_eq!(e["displayName"], fx.info.name_zh);
        let list: Vec<_> = e["properties"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|r| r["matchName"] != "ADBE Effect Built In Params")
            .collect();
        assert_eq!(list.len(), fx.def().params.len());
        for (p, r) in fx.def().params.iter().zip(list) {
            assert_eq!(p.match_name.as_deref(), r["matchName"].as_str());
            assert_eq!(fx.info.param_name_zh(p.id), r["name"].as_str());
            let v = &r["defaultValue"];
            match &p.default {
                Some(Value::Vec2(a)) => {
                    assert_eq!(*a, [v[0].as_f64().unwrap(), v[1].as_f64().unwrap()])
                }
                Some(Value::Float(x)) => assert_eq!(Some(*x), v.as_f64()),
                Some(Value::Int(x)) => assert_eq!(Some(*x), v.as_i64()),
                Some(Value::Bool(x)) => assert_eq!(i64::from(*x), v.as_i64().unwrap()),
                None => assert!(v.is_null()),
                other => panic!("{other:?}"),
            }
            match &p.kind {
                ParamKind::Slider {
                    valid_min,
                    valid_max,
                    ..
                } => {
                    assert_eq!(Some(*valid_min), r["minValue"].as_f64());
                    assert_eq!(Some(*valid_max), r["maxValue"].as_f64());
                }
                ParamKind::Popup { options } => {
                    let zh = bae_effects::effects::distort::options_zh(name, p.id).unwrap();
                    assert_eq!(zh.len(), options.len());
                    assert_eq!(serde_json::json!(zh), r["dropdownOptions"]);
                }
                _ => {}
            }
        }
    }
}

#[test]
fn translated_corners_and_transform_bounds() {
    let r = IRect::from_size(64, 32);
    for (fx, params) in [
        ("ADBE Geometry2", vec![(2, Value::Vec2([30., 20.]))]),
        (
            "ADBE Corner Pin",
            vec![
                (1, Value::Vec2([-2., 4.])),
                (2, Value::Vec2([62., 4.])),
                (3, Value::Vec2([-2., 36.])),
                (4, Value::Vec2([62., 36.])),
            ],
        ),
    ] {
        let effect = instance(fx, params);
        assert_eq!(
            builtin(fx)
                .effect()
                .output_bounds(&EffectParams::new(&effect), r),
            IRect::new(-2, 4, 62, 36)
        );
    }
}

#[test]
fn mirror_trims_grown_bounds_without_clipping_reflected_texels() {
    let bounds = IRect::from_size(3840, 2160);
    let available = bounds.inflate(1080);
    let roi = IRect::new(480, 0, 4320, 2160);
    let mirror = builtin("ADBE Mirror").effect();
    for angle in [0., 90., -30., 135.] {
        let instance = instance(
            "ADBE Mirror",
            vec![(1, Value::Vec2([1600.25, 750.5])), (2, Value::Float(angle))],
        );
        let params = EffectParams {
            layer_bounds: bounds,
            ..EffectParams::new(&instance)
        };
        let required = mirror.required_input(&params, roi, available);
        assert!(required.area() < available.area());
        let (s, c) = angle.to_radians().sin_cos();
        for x in (roi.x0..roi.x1).step_by(37) {
            for y in (roi.y0..roi.y1).step_by(29) {
                let d = ((x as f64 - 1600.25) * c + (y as f64 - 750.5) * s).max(0.);
                let i = (x as f64 - 2. * d * c).floor() as i32;
                let j = (y as f64 - 2. * d * s).floor() as i32;
                let taps = IRect::new(i, j, i + 2, j + 2).intersect(&available);
                assert!(required.contains(&taps), "{angle} at {x}, {y}");
            }
        }
    }
}

#[test]
fn wrap_reflection_and_hdr_opacity() {
    let Some(gpu) = context() else { return };
    let r = IRect::from_size(32, 16);
    let input = test_image(r);
    for format in [F16, F32] {
        for (name, params) in [
            ("ADBE Offset", vec![(1, Value::Vec2([20., 10.]))]),
            ("ADBE Mirror", vec![(1, Value::Vec2([16., 8.]))]),
            ("ADBE Geometry2", vec![(8, Value::Float(50.))]),
            ("ADBE Corner Pin", vec![]),
        ] {
            let result = run(&gpu, format, builtin(name), params, &input, r, 1.);
            let want = Pixels::new(r, |x, y| match name {
                "ADBE Offset" => input.get((x - 4).rem_euclid(32), (y - 2).rem_euclid(16)),
                "ADBE Mirror" => input.get(x.min(32 - x), y),
                "ADBE Geometry2" => input.get(x, y).map(|c| 0.5 * c),
                _ => input.get(x, y),
            });
            assert_close(&result, &want, r, 0.001, name);
        }
    }
}

#[test]
fn warps_sample_the_same_source_for_tiles() {
    let Some(gpu) = context() else { return };
    let r = IRect::new(-5, 3, 59, 35);
    let tile = IRect::new(17, 8, 29, 21);
    let input = test_image(r);
    for fx in bae_effects::builtins()
        .iter()
        .filter(|f| f.def().category == "Distort")
    {
        let params = match fx.info.name.as_str() {
            "Twirl" | "Optics Compensation" | "Ripple" | "Spherize" => vec![(1, Value::Float(32.))],
            "Polar Coordinates" => vec![(1, Value::Float(1.))],
            _ => vec![],
        };
        let full = run(&gpu, F32, fx, params.clone(), &input, r, 0.5);
        let part = run(&gpu, F32, fx, params, &input, tile, 0.5);
        assert_close(&part, &full, tile, 0.0001, &fx.info.name);
    }
}

#[test]
fn turbulence_locks_motion_to_the_selected_axis_and_cycles() {
    let Some(gpu) = context() else { return };
    let fx = builtin("ADBE Turbulent Displace");
    let r = IRect::from_size(96, 64);
    let input = Pixels::new(r, |x, y| [x as f32 / 96., y as f32 / 64., 0., 1.]);
    let render = |mode, turn, seed| {
        run(
            &gpu,
            F32,
            fx,
            vec![
                (1, Value::Int(mode)),
                (2, Value::Float(16.)),
                (3, Value::Float(20.)),
                (6, Value::Float(turn)),
                (8, Value::Bool(true)),
                (9, Value::Int(2)),
                (10, Value::Int(seed)),
                (12, Value::Int(1)),
            ],
            &input,
            r,
            1.,
        )
    };
    for (mode, unchanged) in [(9, 0), (10, 1)] {
        let a = render(mode, 0., 0);
        let middle = render(mode, 360., 0);
        let looped = render(mode, 720., 0);
        let seeded = render(mode, 0., 7);
        let inner = IRect::new(16, 16, 80, 48);
        for y in inner.y0..inner.y1 {
            for x in inner.x0..inner.x1 {
                assert!((a.get(x, y)[unchanged] - input.get(x, y)[unchanged]).abs() < 1e-5);
            }
        }
        assert!(max_diff(&a, &middle, inner).0 > 0.01);
        assert!(max_diff(&a, &seeded, inner).0 > 0.01);
        assert_close(&a, &looped, inner, 1e-5, "cycle evolution");
    }
}

#[test]
fn collapsed_transform_has_zero_coverage_and_integer_output_is_premultiplied() {
    let Some(gpu) = context() else { return };
    let r = IRect::from_size(9, 7);
    let fx = builtin("ADBE Geometry2");
    let input = Pixels::new(r, |_, _| [1.5, 0.25, 0.1, 0.5]);
    let zero = run(&gpu, F32, fx, vec![(3, Value::Float(0.))], &input, r, 1.);
    assert_close(&zero, &Pixels::new(r, |_, _| [0.; 4]), r, 0., "zero scale");
    for fmt in [F32, F16] {
        let bounded = run_depth(&gpu, fmt, fx, vec![], &input, r, 1., false);
        let hdr = run_depth(&gpu, fmt, fx, vec![], &input, r, 1., true);
        assert_eq!(bounded.get(4, 3)[0], 0.5);
        assert_eq!(hdr.get(4, 3)[0], 1.5);
    }
}

#[test]
fn calibrated_warps_filter_premultiplied_color_and_alpha_together() {
    let Some(gpu) = context() else { return };
    let rect = IRect::from_size(32, 24);
    let input = Pixels::new(rect, |x, _| {
        let alpha = if x < 16 { 0. } else { 0.5 };
        [2. * alpha, 0.25 * alpha, 0., alpha]
    });
    for (name, params) in [
        ("ADBE Twirl", vec![(1, Value::Float(100.))]),
        (
            "ADBE Bulge",
            vec![(4, Value::Float(2.)), (6, Value::Int(2))],
        ),
        ("ADBE Ripple", vec![(1, Value::Float(80.))]),
        ("ADBE Optics Compensation", vec![(1, Value::Float(100.))]),
    ] {
        for (format, hdr) in [(F16, false), (F16, true), (F32, true)] {
            let out = run_depth(
                &gpu,
                format,
                builtin(name),
                params.clone(),
                &input,
                rect,
                1.,
                hdr,
            );
            let mut mixed = false;
            for y in rect.y0..rect.y1 {
                for x in rect.x0..rect.x1 {
                    let [red, green, _, alpha] = out.get(x, y);
                    mixed |= alpha > 0.001 && alpha < 0.499;
                    let gain = if hdr { 2. } else { 1. };
                    assert!((red - gain * alpha).abs() < 0.001, "{name} red at {x},{y}");
                    assert!(
                        (green - 0.25 * alpha).abs() < 0.001,
                        "{name} green at {x},{y}"
                    );
                }
            }
            assert!(mixed, "{name} did not sample the alpha edge");
        }
    }
}

#[test]
fn editable_mesh_translates_pixels_and_other_warps_dispatch() {
    let Some(gpu) = context() else {
        return;
    };
    let rect = IRect::from_size(32, 16);
    let pixels = test_image(rect);
    let mut grid = vec![2, 2];
    for _ in 0..4 {
        grid.extend(0.125f32.to_le_bytes());
        grid.extend(0f32.to_le_bytes());
    }
    {
        let (name, id) = ("ADBE MESH WARP", 4);
        let out = run(
            &gpu,
            F32,
            builtin(name),
            vec![(id, Value::Bytes(grid.clone().into()))],
            &pixels,
            rect,
            1.,
        );
        let expected = pixels.get(12, 8);
        for (got, want) in out.get(16, 8).into_iter().zip(expected) {
            assert!((got - want).abs() < 0.02, "{name}: {got} vs {want}");
        }
    }
    for name in ["CC Power Pin", "CC Tiler", "ADBE BEZMESH", "ADBE Upscale"] {
        let out = run(&gpu, F32, builtin(name), vec![], &pixels, rect, 1.);
        for (got, want) in out.get(16, 8).into_iter().zip(pixels.get(16, 8)) {
            assert!((got - want).abs() < 0.001, "{name}");
        }
    }
}

#[test]
fn split_can_open_each_side_independently() {
    let Some(gpu) = context() else { return };
    let r = IRect::from_size(64, 32);
    let input = Pixels::new(r, |_, _| [1.0; 4]);
    // Split 1 opens the side below a line from left to right, as in AE.
    for (name, second, upper) in [("CC Split", 50.0, 0.0), ("CC Split 2", 0.0, 1.0)] {
        let mut params = vec![(3, Value::Float(50.0))];
        if name == "CC Split 2" {
            params.push((4, Value::Float(second)));
        }
        let img = run(&gpu, F32, builtin(name), params, &input, r, 1.0);
        assert_eq!(img.get(32, 14)[3], upper);
        assert_eq!(img.get(32, 18)[3], 0.0);
    }
}

/// Magnify in AE 26.2.1: the feather goes in and out of the edge, and in Normal the
/// layer shows through what is transparent in the lens.
#[test]
fn magnify_feathers_both_ways_and_goes_over_the_layer() {
    let Some(gpu) = context() else { return };
    let rect = IRect::from_size(400, 300);
    let white = Pixels::new(rect, |_, _| [1.; 4]);
    let draw = |center, more: &[(u32, Value)]| {
        let mut params = vec![
            (1, Value::Vec2(center)),
            (2, Value::Float(100.)),
            (3, Value::Float(200.)),
        ];
        params.extend(more.iter().cloned());
        run(&gpu, F32, builtin("ADBE Magnify"), params, &white, rect, 1.)
    };
    // Blending Mode None: the lens alone.
    let lens = draw([200., 150.], &[(4, Value::Float(40.)), (12, Value::Int(1))]);
    for (from, want) in [
        (60, 254.),
        (75, 228.),
        (90, 171.),
        (100, 125.),
        (115, 58.),
        (130, 11.),
        (140, 0.),
    ] {
        let got = 255. * lens.get(199 - from, 150)[3];
        assert!((got - want).abs() < 2., "{from}: {got}, AE {want}");
    }
    // The lens reaches the corner, but shows what is beside the layer.
    let over = draw([450., 340.], &[]);
    assert_eq!(over.get(399, 299), [1.; 4]);
}

/// How far these push a layer of 800 x 450 past its left, top, right and bottom edge in
/// AE 26.2.1 (less than 0: they stop short of it).
#[test]
fn distortions_reach_past_the_layer_as_far_as_in_after_effects() {
    let Some(gpu) = context() else { return };
    let rect = IRect::from_size(800, 450);
    let white = Pixels::new(rect, |_, _| [1.; 4]);
    let f = |id, v| (id, Value::Float(v));
    let at = |id, x, y| (id, Value::Vec2([x, y]));
    let bulge = [f(1, 600.), f(2, 400.), f(4, 1.)];
    let pinned = [&bulge[..], &[(7, Value::Bool(true))]].concat();
    for (name, params, want) in [
        ("ADBE Bulge", bulge.to_vec(), [77, 60, 78, 60]),
        ("ADBE Bulge", pinned, [0; 4]),
        (
            "ADBE Spherize",
            vec![f(1, 300.), at(2, 700., 225.)],
            [0, 32, 43, 32],
        ),
        ("ADBE Ripple", vec![f(1, 80.), f(6, 60.)], [6, 12, 6, 11]),
        ("CC Lens", vec![f(2, 60.), f(3, 80.)], [-125, 50, -124, 51]),
        (
            "CC Smear",
            vec![at(1, 400., 200.), at(2, 900., 300.)],
            [0, 0, 152, 0],
        ),
        ("CC Slant", vec![f(1, 60.)], [0, 0, 271, 0]),
        ("CC Slant", vec![f(1, -35.)], [158, 0, 0, 0]),
        ("CC Bender", vec![f(1, 80.)], [0, 0, 368, 0]),
    ] {
        let fx = builtin(name);
        let inst = instance(name, params.clone());
        let p = EffectParams {
            layer_bounds: rect,
            ..EffectParams::new(&inst)
        };
        let b = fx.effect().output_bounds(&p, rect);
        let out = run(&gpu, F32, fx, params, &white, b, 1.);
        let mut seen = [i32::MAX, i32::MAX, i32::MIN, i32::MIN];
        for (x, y) in (b.y0..b.y1).flat_map(|y| (b.x0..b.x1).map(move |x| (x, y))) {
            if out.get(x, y)[3] > 0.002 {
                let [x0, y0, x1, y1] = seen;
                seen = [x0.min(x), y0.min(y), x1.max(x), y1.max(y)];
            }
        }
        let got = [-seen[0], -seen[1], seen[2] - 799, seen[3] - 449];
        let near = got.iter().zip(want).all(|(g, w)| (g - w).abs() <= 1);
        assert!(near, "{name}: {got:?}, AE {want:?}");
    }
}

/// A square with the default settings as in AE 26.2.1: it shows what lies downhill, so
/// its edges come in, further on the right and below than on the left and above; the
/// middle is flat and lit from the front.
#[test]
fn blobbylize_draws_a_square_in_from_its_edges() {
    let Some(gpu) = context() else { return };
    let rect = IRect::from_size(48, 48);
    let square = |x: i32, y: i32| (12..36).contains(&x) && (12..36).contains(&y);
    let input = Pixels::new(rect, |x, y| {
        if square(x, y) {
            [0.8, 0.6, 0.2, 1.]
        } else {
            [0.; 4]
        }
    });
    let out = run(
        &gpu,
        F32,
        builtin("CC Blobbylize"),
        vec![],
        &input,
        rect,
        1.,
    );
    for at in [4, 14, 32, 40] {
        assert_eq!(out.get(at, 24)[3], 0., "{at}");
        assert_eq!(out.get(24, at)[3], 0., "{at}");
    }
    for at in 17..30 {
        assert!(out.get(at, 24)[3] > 0.99, "{at}: {:?}", out.get(at, 24));
        assert!(out.get(24, at)[3] > 0.99, "{at}: {:?}", out.get(24, at));
    }
    let middle = out.get(24, 24).map(|c| 255. * c);
    for (c, want) in middle.into_iter().zip([199.1, 149.4, 49.8, 255.]) {
        assert!((c - want).abs() < 3., "{middle:?}");
    }
}

#[test]
fn blobbylize_requests_scene_data_only_for_comp_lights() {
    let fx = builtin("CC Blobbylize");
    for (using, expected) in [(1, false), (2, true)] {
        let instance = instance("CC Blobbylize", vec![(22, Value::Int(using))]);
        assert_eq!(
            fx.effect()
                .uses_scene(&bae_render::EffectParams::new(&instance)),
            expected
        );
    }
}

/// CC Ripple Pulse asks for the Pulse Level at 256 delays over Time Span and
/// ripples from that history; a static level has none and leaves the image.
#[test]
fn ripple_pulse_reads_the_level_history_it_asks_for() {
    use bae_model::Time;
    use bae_render::effect::ParameterSample;
    let Some(gpu) = context() else { return };
    let fx = builtin("CC Ripple Pulse");
    let rect = IRect::from_size(64, 64);
    let input = test_image(rect);
    let inst = instance(
        "CC Ripple Pulse",
        vec![
            (1, Value::Vec2([32., 32.])),
            (3, Value::Float(1.)),
            (4, Value::Float(800.)),
        ],
    );
    let base = EffectParams {
        time: Time::from_seconds(2.),
        ..EffectParams::new(&inst)
    };
    let times = fx.effect().parameter_times(&base);
    assert_eq!(times.len(), 256);
    assert_eq!(
        (times[0], times[255]),
        (Time::from_seconds(2.), Time::from_seconds(1.))
    );
    assert_eq!(fx.effect().parameter_ids(), &[2]);
    let render = |samples: &[ParameterSample]| {
        let p = EffectParams {
            parameter_samples: samples,
            ..base
        };
        let mut target = bae_effects::Standalone::new(gpu.clone(), F32);
        let image = input.upload(&gpu, F32);
        let out = fx.render(&mut target, &p, &image, rect).unwrap();
        target.finish().unwrap();
        Pixels::download(&gpu, &out)
    };
    // A pulse that rose over the last second.
    let history: Vec<_> = times
        .iter()
        .enumerate()
        .map(|(i, &time)| ParameterSample {
            time,
            values: vec![(2, Value::Float(100. * (255 - i) as f64 / 255.))],
        })
        .collect();
    assert_ne!(render(&history).data, input.data, "the history ripples");
    assert_eq!(render(&[]).data, input.data, "a static level does not");
}

#[test]
fn measured_translation_cancels_camera_pan_in_every_warp_method() {
    let Some(gpu) = context() else {
        return;
    };
    let r = IRect::from_size(32, 24);
    let input = Pixels::new(r, |x, y| [x as f32 / 32., y as f32 / 24., 0., 1.]);
    let expected = Pixels::new(r, |x, y| input.get(x + 3, y - 2));
    for method in 1..=4 {
        let image = run(
            &gpu,
            F32,
            builtin("ADBE SubspaceStabilizer"),
            vec![
                (19, Value::Int(2)),
                (22, Value::Int(1)),
                (28, Value::Int(method)),
                (
                    bae_model::effect::stabilizer::MOTION,
                    Value::FloatList([3., -2.].repeat(9)),
                ),
            ],
            &input,
            r,
            1.,
        );
        assert_close(
            &image,
            &expected,
            IRect::new(2, 3, 27, 22),
            0.0001,
            "inverse camera motion",
        );
    }
}

#[test]
fn rolling_shutter_reverses_readout_for_opposite_scan_directions() {
    let Some(gpu) = context() else {
        return;
    };
    let rect = IRect::from_size(96, 80);
    let current = test_image(rect);
    let previous = Pixels::new(rect, |x, y| current.get_clamped(x + 3, y));
    let fx = builtin("ADBE Rolling Shutter");
    let corrected = |direction| {
        let inst = instance(
            &fx.info.match_name,
            vec![
                (1, Value::Float(100.)),
                (2, Value::Int(direction)),
                (4, Value::Int(2)),
                (6, Value::Float(100.)),
            ],
        );
        let mut p = EffectParams::new(&inst);
        p.layer_bounds = rect;
        p.comp_time = p.time_step;
        p.time = p.comp_time;
        let dep = fx.effect().layer_dependencies(&p).remove(0);
        let mut target = bae_effects::Standalone::new(gpu.clone(), F32);
        target.set_effect_inputs(vec![(dep, previous.upload(&gpu, F32))], vec![]);
        let out = fx
            .render(&mut target, &p, &current.upload(&gpu, F32), rect)
            .unwrap();
        target.finish().unwrap();
        Pixels::download(&gpu, &out)
    };
    let top_down = corrected(1);
    let bottom_up = corrected(2);
    let mut forward = 0.;
    let mut reverse = 0.;
    for y in 8..24 {
        for x in 12..84 {
            let want = current.get(x - 1, y)[2];
            forward += (top_down.get(x, y)[2] - want).abs();
            reverse += (bottom_up.get(x, y)[2] - want).abs();
        }
    }
    assert!(forward < reverse, "forward {forward}, reverse {reverse}");
}

/// Transform's motion blur as measured in AE 26.2.1: 16 samples at
/// open + duration·k/16, its own shutter opening at the frame.
#[test]
fn transform_blurs_over_its_own_shutter() {
    use bae_gpu::wgpu::TextureFormat::Rgba16Float;
    use bae_render::effect::ParameterSample;
    let Some(gpu) = context() else { return };
    let fx = builtin("ADBE Geometry2");
    let r = IRect::from_size(64, 1);
    let input = Pixels::new(r, |x, _| if x == 10 { [1.; 4] } else { [0.; 4] });
    let inst = instance(
        "ADBE Geometry2",
        vec![
            (1, Value::Vec2([32., 0.5])),
            (2, Value::Vec2([32., 0.5])),
            (9, Value::Bool(false)),
            (10, Value::Float(180.)),
        ],
    );
    let p = EffectParams::new(&inst);
    let times = fx.effect().parameter_times(&p);
    let frame = p.time_step.as_seconds();
    assert_eq!(times.len(), 16);
    assert!((times[15].as_seconds() - frame / 2.).abs() < 1e-9);
    // 30 px per frame: 15 px over the half-frame shutter.
    let samples: Vec<_> = times
        .iter()
        .map(|&time| ParameterSample {
            time,
            values: vec![(2, Value::Vec2([32. + 30. * time.as_seconds() / frame, 0.5]))],
        })
        .collect();
    let p = EffectParams {
        parameter_samples: &samples,
        ..p
    };
    let bounds = fx.effect().output_bounds(&p, r);
    assert_eq!((bounds.x0, bounds.x1), (0, 79));
    let mut target = bae_effects::Standalone::new(gpu.clone(), Rgba16Float);
    let image = input.upload(&gpu, Rgba16Float);
    let out = fx.render(&mut target, &p, &image, bounds).unwrap();
    target.finish().unwrap();
    let out = Pixels::download(&gpu, &out);
    let a = |x| out.get(x, 0)[3];
    assert_eq!((a(9), a(26)), (0., 0.));
    // Samples 15/16 px apart, the first 15/16 px in: AE's 1, 17, 17, … (/256).
    let row: Vec<_> = (10..26).map(|x| (a(x) * 256.).round()).collect();
    assert_eq!(row[0], 1.);
    assert!(row[1..].iter().all(|&v| v == 17.), "{row:?}");
}

#[test]
fn transform_uses_the_comp_shutter_only_on_a_blurred_layer() {
    let fx = builtin("ADBE Geometry2").effect();
    let inst = instance("ADBE Geometry2", vec![]);
    let p = EffectParams::new(&inst);
    assert!(fx.parameter_times(&p).is_empty());
    let p = EffectParams {
        motion_blur: true,
        ..p
    };
    // Comp 180° at −90°: a quarter frame either side.
    let times = fx.parameter_times(&p);
    let frame = p.time_step.as_seconds();
    assert!((times[0].as_seconds() + frame / 4. - frame / 32.).abs() < 1e-9);
    assert!((times[15].as_seconds() - frame / 4.).abs() < 1e-9);
}

/// A map brighter than white, as an EXR has in a project of 32 bits, moves
/// pixels as far as white does, and one below black as far as black (AE 26.2.1).
#[test]
fn a_displacement_map_of_floats_moves_no_further_than_set() {
    let Some(gpu) = context() else { return };
    let rect = IRect::from_size(64, 8);
    let input = Pixels::new(rect, |x, _| [x as f32 / 64.0, 0.0, 0.0, 1.0]);
    let fx = builtin("ADBE Displacement Map");
    let map_layer = bae_model::PrimPath::new("/Comp/Map").unwrap();
    let inst = instance(
        &fx.info.match_name,
        vec![
            (1, Value::PrimRef(map_layer)),
            (3, Value::Float(10.0)),
            (5, Value::Float(0.0)),
        ],
    );
    let p = EffectParams {
        float: true,
        ..EffectParams::new(&inst)
    };
    let dep = fx.effect().layer_dependencies(&p).remove(0);
    let mut target = bae_effects::Standalone::new(gpu.clone(), F32);
    let mut moved = |level: f32| {
        let map = Pixels::new(rect, |_, _| [level, level, level, 1.0]);
        target.set_effect_inputs(vec![(dep.clone(), map.upload(&gpu, F32))], vec![]);
        let image = input.upload(&gpu, F32);
        let out = fx.render(&mut target, &p, &image, rect).unwrap();
        target.submit();
        Pixels::download(&gpu, &out).get(32, 4)[0]
    };
    let (black, white) = (moved(0.0), moved(1.0));
    assert!(
        (white - black - 20.0 / 64.0).abs() < 1e-3,
        "{black} {white}"
    );
    assert_eq!((moved(-0.1), moved(60.0)), (black, white));
}
