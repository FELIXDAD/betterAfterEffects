mod common;
use bae_model::Value;
use bae_render::{EffectParams, IRect};
use common::*;

#[test]
fn optics_render_an_offset_tile_and_channel_blur_preserves_other_channels() {
    let Some(gpu) = context() else { return };
    let rect = IRect::new(2, 3, 26, 25);
    let roi = IRect::new(4, 5, 22, 20);
    let input = Pixels::new(rect, |x, _| {
        if x < 12 {
            [0.8, 0.2, 0.1, 1.]
        } else {
            [0.1, 0.7, 0.2, 1.]
        }
    });
    let out = run(
        &gpu,
        F16,
        builtin("ADBE Channel Blur"),
        vec![(1, Value::Float(12.))],
        &input,
        roi,
        1.,
    );
    assert!(out.get(11, 10)[0] < 0.78);
    assert!((out.get(11, 10)[1] - 0.2).abs() < 0.001);
    for (name, id, amount) in [
        ("ADBE Camera Lens Blur", 1, 8.),
        ("ADBE Bilateral", 1, 3.),
        ("ADBE Smart Blur", 1, 3.),
        ("CC Radial Blur", 2, 30.),
        ("CC Radial Fast Blur", 2, 30.),
        ("CS CrossBlur", 1, 4.),
        ("CC Vector Blur", 2, 20.),
    ] {
        let out = run(
            &gpu,
            F16,
            builtin(name),
            vec![(id, Value::Float(amount))],
            &input,
            roi,
            1.,
        );
        assert!(out.get(10, 10).iter().all(|v| v.is_finite()), "{name}");
    }
}

#[test]
fn lens_map_at_the_focal_distance_keeps_detail() {
    let Some(gpu) = context() else { return };
    let rect = IRect::from_size(24, 24);
    let input = Pixels::new(rect, |x, _| {
        if x == 12 {
            [1., 1., 1., 1.]
        } else {
            [0., 0., 0., 1.]
        }
    });
    let fx = builtin("ADBE Camera Lens Blur");
    let inst = instance(
        &fx.info.match_name,
        vec![(
            10,
            Value::PrimRef(bae_model::PrimPath::new("/Comp/Depth").unwrap()),
        )],
    );
    let p = EffectParams::new(&inst);
    let dep = fx.effect().layer_dependencies(&p).remove(0);
    let image = input.upload(&gpu, F16);
    let mut target = bae_effects::Standalone::new(gpu.clone(), F16);
    for (depth, focused) in [(0., true), (1., false)] {
        let map = Pixels::new(rect, |_, _| [depth, depth, depth, 1.]);
        target.set_effect_inputs(vec![(dep.clone(), map.upload(&gpu, F16))], vec![]);
        let out = fx.render(&mut target, &p, &image, rect).unwrap();
        target.submit();
        let result = Pixels::download(&gpu, &out);
        if focused {
            assert_close(&result, &input, rect, 0.001, "in-focus depth");
        } else {
            assert!(result.get(12, 12)[0] < 0.8);
            assert!(result.get(11, 12)[0] > 0.01);
        }
    }
}

#[test]
fn wide_optics_preserve_focus_foreground_scatter_and_repeated_edges() {
    let Some(gpu) = context() else { return };
    let rect = IRect::new(-5, -3, 60, 40);
    let tile = IRect::new(13, 7, 41, 32);
    let input = Pixels::new(rect, |x, _| {
        if x >= 30 {
            [1., 0., 0., 1.]
        } else if x == 0 {
            [0., 0.25, 0., 0.5]
        } else {
            [0., 0., 0., 0.5]
        }
    });
    let depth = Pixels::new(rect, |x, _| {
        let d = f32::from(x >= 30);
        [d, d, d, 1.]
    });
    let fx = builtin("ADBE Camera Lens Blur");
    let inst = instance(
        &fx.info.match_name,
        vec![
            (1, Value::Float(20.)),
            (21, Value::Bool(true)),
            (
                10,
                Value::PrimRef(bae_model::PrimPath::new("/Comp/Depth").unwrap()),
            ),
        ],
    );
    let p = EffectParams {
        layer_bounds: rect,
        float: true,
        ..EffectParams::new(&inst)
    };
    let mut target = bae_effects::Standalone::new(gpu.clone(), F16);
    target.set_effect_inputs(
        vec![(
            fx.effect().layer_dependencies(&p).remove(0),
            depth.upload(&gpu, F16),
        )],
        vec![],
    );
    let image = input.upload(&gpu, F16);
    let mut render = |roi| {
        let out = fx.render(&mut target, &p, &image, roi).unwrap();
        target.finish().unwrap();
        Pixels::download(&gpu, &out)
    };
    let full = render(rect);
    assert_close(
        &full,
        &input,
        IRect::new(-4, 2, 5, 33),
        0.001,
        "focused line",
    );
    let spill = full.get(29, 18);
    assert!(
        spill[0] > 0.05 && spill[3] > 0.51,
        "foreground scatter {spill:?}"
    );
    assert_close(&render(tile), &full, tile, 0.001, "depth tile");

    let flat = Pixels::new(rect, |_, _| [0.75, 0.375, 0., 0.75]);
    for name in ["ADBE Camera Lens Blur", "ADBE Bilateral", "ADBE Smart Blur"] {
        let mut params = vec![(1, Value::Float(24.))];
        if name == "ADBE Camera Lens Blur" {
            params.push((21, Value::Bool(true)));
        }
        let out = run(&gpu, F16, builtin(name), params, &flat, rect, 1.);
        assert_close(&out, &flat, rect, 0.001, name);
    }
}

/// Premultiplied pixels with their straight colour raised to `g` (signed).
fn regamma(p: &Pixels, g: f32) -> Pixels {
    Pixels::new(p.rect, |x, y| {
        let c = p.get(x, y);
        if c[3] <= 0. {
            return c;
        }
        let f = |v: f32| (v / c[3]).signum() * (v / c[3]).abs().powf(g) * c[3];
        [f(c[0]), f(c[1]), f(c[2]), c[3]]
    })
}

#[test]
fn channel_blur_matches_independent_gaussians_with_partial_coverage() {
    let Some(gpu) = context() else { return };
    let rect = IRect::new(-5, 7, 49, 44);
    let input = test_image(rect);
    for (dimensions, repeat, radii) in [
        (1, true, [2., 0., 7., 12.]),
        (1, false, [0., 8., 32., 80.]),
        (2, true, [0., 8., 32., 80.]),
        (3, true, [0., 8., 32., 80.]),
    ] {
        let roi = if repeat { rect } else { rect.inflate(3) };
        let gaussians = radii.map(|r| {
            if r == 0. {
                input.clone()
            } else {
                let gaussian = builtin("ADBE Gaussian Blur 2");
                let instance = instance(
                    &gaussian.info.match_name,
                    vec![
                        (1, Value::Float(r)),
                        (2, Value::Int(dimensions)),
                        (3, Value::Bool(repeat)),
                    ],
                );
                // Gaussian Blur filters straight colour raised to 2.4, the
                // channel effect the numbers as they are: the curve is undone
                // around the reference.
                let p = EffectParams {
                    float: true,
                    ..EffectParams::new(&instance)
                };
                let mut target = bae_effects::Standalone::new(gpu.clone(), F32);
                let encoded = regamma(&input, 1. / 2.4);
                let result = gaussian
                    .render(&mut target, &p, &encoded.upload(&gpu, F32), roi)
                    .unwrap();
                target.finish().unwrap();
                regamma(&Pixels::download(&gpu, &result), 2.4)
            }
        });
        let want = Pixels::new(roi, |x, y| {
            let alpha = gaussians[3].get(x, y)[3];
            let [r, g, b] = [0, 1, 2].map(|c| unpremultiply(gaussians[c].get(x, y))[c] * alpha);
            [r, g, b, alpha]
        });
        let mut params = vec![(5, Value::Bool(repeat)), (6, Value::Int(dimensions))];
        params.extend((1..=4).zip(radii.map(Value::Float)));
        let out = run(
            &gpu,
            F32,
            builtin("ADBE Channel Blur"),
            params.clone(),
            &input,
            roi,
            1.,
        );
        // (Wide ones are made at smaller levels of averages here, not there.)
        let near = if radii.contains(&80.) { 0.006 } else { 0.0001 };
        assert_close(&out, &want, roi, near, "per-channel Gaussian");
        let tile = IRect::new(-1, 13, 22, 30);
        let part = run(
            &gpu,
            F32,
            builtin("ADBE Channel Blur"),
            params,
            &input,
            tile,
            1.,
        );
        assert_close(&part, &out, tile, 0.0001, "channel tile");
    }

    // A reduced-density source can start between native-grid coordinates. An
    // untouched colour ramp must keep its phase when another channel blurs.
    let source = Pixels::new(IRect::from_size(16, 12), |x, _| {
        [x as f32 / 16., 0.3, 0., 1.]
    });
    let mut image = source.upload(&gpu, F32);
    image.rect = IRect::new(-5, 3, 27, 27);
    image.pixel_scale = 2.;
    let roi = IRect::new(0, 8, 20, 22);
    let inst = instance("ADBE Channel Blur", vec![(2, Value::Float(8.))]);
    let p = EffectParams {
        layer_bounds: image.rect,
        float: true,
        ..EffectParams::new(&inst)
    };
    let mut target = bae_effects::Standalone::new(gpu.clone(), F32);
    let out = builtin("ADBE Channel Blur")
        .render(&mut target, &p, &image, roi)
        .unwrap();
    target.finish().unwrap();
    let want = Pixels::new(roi, |x, _| {
        [((x as f32 + 5.5) * 0.5 - 0.5) / 16., 0.3, 0., 1.]
    });
    assert_close(
        &Pixels::download(&gpu, &out),
        &want,
        roi,
        0.0001,
        "footage grid phase",
    );
}

#[test]
fn smart_blur_edge_only_keeps_full_resolution_edges_at_wide_radii() {
    let Some(gpu) = context() else { return };
    let rect = IRect::from_size(40, 32);
    let input = Pixels::new(rect, |x, y| {
        if x == 17 || y == 9 {
            [0.9, 0.2, 0.1, 1.]
        } else {
            [0.1, 0.3, 0.6, 1.]
        }
    });
    let edges = |radius: f64| {
        let params = vec![(1, Value::Float(radius)), (3, Value::Int(2))];
        run(
            &gpu,
            F16,
            builtin("ADBE Smart Blur"),
            params,
            &input,
            rect,
            1.,
        )
    };
    assert_close(&edges(24.), &edges(15.), rect, 0.001, "edge only");
}

/// CC Cross Blur over 48 x 32 pixels, each of its own color, the lower half half there:
/// what its plug-in draws in AE 26.2.1, premultiplied, 8 bits. (Mode, Radius X and Y,
/// Repeat Edge Pixels.)
#[test]
fn cross_blur_lays_one_blur_over_the_other_as_in_ae() {
    let Some(gpu) = context() else { return };
    let rect = IRect::from_size(48, 32);
    let input = Pixels::new(rect, |x, y| {
        let alpha = if y < 16 { 1. } else { 128. / 255. };
        let [r, g, b] = [x * 5 % 256, y * 7 % 256, (x + y) * 3 % 256].map(|v| v as f32 / 255.);
        [r * alpha, g * alpha, b * alpha, alpha]
    });
    let points = [(5, 4), (24, 9), (40, 15), (24, 16), (11, 27)];
    #[rustfmt::skip]
    let cases = [
        (1, 12., 5., true, [[26, 28, 28, 255], [120, 63, 99, 255], [179, 92, 147, 229], [73, 66, 72, 155], [28, 95, 57, 128]]),
        (1, 12., 0., true, [[26, 28, 28, 255], [120, 63, 99, 255], [200, 105, 165, 255], [60, 56, 60, 128], [28, 95, 57, 128]]),
        (2, 6., 4., true, [[50, 56, 54, 255], [240, 126, 198, 255], [255, 185, 255, 255], [145, 133, 144, 218], [55, 190, 114, 192]]),
        (3, 0., 9., true, [[48, 55, 52, 255], [182, 109, 158, 255], [233, 150, 209, 255], [127, 115, 125, 220], [52, 154, 102, 192]]),
        (4, 0., 9., true, [[2, 3, 3, 255], [58, 16, 39, 255], [167, 55, 118, 255], [80, 70, 79, 220], [31, 129, 69, 192]]),
        (5, 14., 0., false, [[32, 28, 31, 255], [120, 63, 99, 255], [200, 105, 165, 255], [90, 84, 90, 192], [42, 142, 86, 191]]),
        (6, 5., 8., false, [[25, 28, 27, 255], [120, 62, 99, 255], [200, 100, 163, 255], [104, 91, 101, 220], [40, 135, 82, 185]]),
    ];
    for (mode, x, y, repeat, want) in cases {
        let params = vec![
            (1, Value::Float(x)),
            (2, Value::Float(y)),
            (3, Value::Int(mode)),
            (4, Value::Bool(repeat)),
        ];
        let fx = builtin("CS CrossBlur");
        let got = run_depth(&gpu, F32, fx, params, &input, rect, 1., false);
        for ((px, py), want) in points.into_iter().zip(want) {
            let c = got.get(px, py).map(|v| v * 255.);
            assert!(
                c.iter().zip(want).all(|(a, b)| (a - b as f32).abs() < 2.1),
                "mode {mode}, {x} x {y}, at {px}, {py}: {c:?}, AE {want:?}"
            );
        }
    }
}

/// A blur of 30000 pixels spreads its layer over sixty thousand. An effect that has to see
/// all of that gets the layer without it, instead of taking tens of gigabytes.
#[test]
fn a_picture_without_room_leaves_the_effect_out() {
    use bae_render::{LayerContent, RenderComp, RenderLayer, RenderRequest, Renderer};
    let Some(gpu) = context() else { return };
    let mut renderer = Renderer::new(gpu.clone());
    bae_effects::register(
        &mut bae_model::EffectRegistry::new(),
        renderer.effects_mut(),
    );
    let main = bae_model::PrimPath::new("/comps/room").unwrap();
    let mut comp = RenderComp::new(main.clone(), 64, 64);
    let solid = LayerContent::Solid {
        color: [1.0, 0.5, 0.2, 1.0],
        width: 64,
        height: 64,
    };
    let mut layer = RenderLayer::new(main.child("a").unwrap(), solid);
    let wide = vec![(1, Value::Float(30000.0)), (3, Value::Bool(false))];
    layer.effects = vec![
        instance("ADBE Gaussian Blur 2", wide),
        instance("ADBE AutoContrast", Vec::new()),
    ];
    comp.layers = vec![layer];
    let request = RenderRequest {
        purpose: bae_render::RenderPurpose::Final,
        ..RenderRequest::full()
    };
    let frame = renderer.render_frame(&comp, &request).unwrap();
    let left_out: Vec<_> = (frame.effect_failures.iter())
        .map(|f| f.effect.as_str())
        .collect();
    assert_eq!(left_out, ["Gaussian Blur"]);
}
