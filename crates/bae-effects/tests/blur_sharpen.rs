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
fn wide_optics_preserve_focus_and_repeated_edges() {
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
    // As in AE 26.2.1 the depth of the pixel that is drawn decides, not of what is around it:
    // the red beside it does not spread into a pixel in focus.
    assert_close(
        &full,
        &input,
        IRect::new(5, 2, 30, 33),
        0.001,
        "in focus beside a blurred part",
    );
    let blurred = full.get(31, 18);
    assert!(
        blurred[0] < 0.7 && blurred[3] < 0.9,
        "behind the edge {blurred:?}"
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

/// Three boxes over each other along each axis of `dimensions` (1 both, 2 across, 3 down), as
/// AE's old blur is: `reach` pixels to each side, part of a pixel at the ends. The edge pixels
/// go on outside, for each box anew, or nothing does.
fn three_boxes(p: &Pixels, reach: f32, dimensions: i64, repeat: bool) -> Pixels {
    let whole = reach.floor() as i32;
    let part = reach - reach.floor();
    let along = |p: &Pixels, [dx, dy]: [i32; 2]| {
        let rect = p.rect;
        let at = |x: i32, y: i32| {
            if repeat {
                p.get(x.clamp(rect.x0, rect.x1 - 1), y.clamp(rect.y0, rect.y1 - 1))
            } else if x < rect.x0 || y < rect.y0 || x >= rect.x1 || y >= rect.y1 {
                [0.; 4]
            } else {
                p.get(x, y)
            }
        };
        Pixels::new(rect, |x, y| {
            let mut sum = [0.; 4];
            for i in -whole - 1..=whole + 1 {
                let weight = if i.abs() > whole { part } else { 1. };
                let c = at(x + i * dx, y + i * dy);
                sum = std::array::from_fn(|k| sum[k] + weight * c[k]);
            }
            sum.map(|v| v / (2. * reach + 1.))
        })
    };
    let mut out = along(p, [0, 0]);
    for (axis, on) in [([1, 0], dimensions != 3), ([0, 1], dimensions != 2)] {
        for _ in 0..if on { 3 } else { 0 } {
            out = along(&out, axis);
        }
    }
    out
}

/// AE 26.2.1 blurs the alpha first; then each colour, laid over the new alpha.
#[test]
fn channel_blur_lays_each_colour_over_the_blurred_alpha() {
    let Some(gpu) = context() else { return };
    let rect = IRect::new(-5, 7, 49, 44);
    let input = test_image(rect);
    for (dimensions, repeat, radii) in [
        (1, true, [4., 0., 7., 12.]),
        (1, false, [0., 8., 16., 5.]),
        (2, true, [0., 8., 14., 10.]),
        (3, true, [6., 6., 6., 0.]),
    ] {
        let roi = if repeat { rect } else { rect.inflate(3) };
        // (Room for all the blurs around it.)
        let room = if repeat { rect } else { rect.inflate(60) };
        let held = |x: i32, y: i32| {
            let inside = x >= rect.x0 && y >= rect.y0 && x < rect.x1 && y < rect.y1;
            if inside { input.get(x, y) } else { [0.; 4] }
        };
        let source = Pixels::new(room, held);
        let blur = |p: &Pixels, radius: f64| {
            if radius == 0. {
                Pixels::new(p.rect, |x, y| p.get(x, y))
            } else {
                three_boxes(p, (radius / 2.71) as f32, dimensions, repeat)
            }
        };
        let alpha = blur(&source, radii[3]);
        let laid = Pixels::new(room, |x, y| {
            let [r, g, b, _] = unpremultiply(source.get(x, y));
            let a = alpha.get(x, y)[3];
            [r * a, g * a, b * a, a]
        });
        let colors = [0, 1, 2].map(|c| blur(&laid, radii[c]));
        let want = Pixels::new(roi, |x, y| {
            let a = laid.get(x, y)[3];
            let [r, g, b] = [0, 1, 2].map(|c| colors[c].get(x, y)[c]);
            [r, g, b, a]
        });
        let mut params = vec![(5, Value::Bool(repeat)), (6, Value::Int(dimensions))];
        params.extend((1..=4).zip(radii.map(Value::Float)));
        let draw = |params, roi| {
            let blur = builtin("ADBE Channel Blur");
            run(&gpu, F32, blur, params, &input, roi, 1.)
        };
        let out = draw(params.clone(), roi);
        assert_close(&out, &want, roi, 0.002, "three boxes");
        let tile = IRect::new(-1, 13, 22, 30);
        assert_close(&draw(params, tile), &out, tile, 0.002, "channel tile");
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
