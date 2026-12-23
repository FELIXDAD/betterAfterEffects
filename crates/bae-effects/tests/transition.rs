mod common;
use bae_model::Value;
use bae_render::IRect;
use common::*;

#[test]
fn all_wipes_have_exact_endpoints() {
    let Some(gpu) = context() else { return };
    let r = IRect::from_size(32, 32);
    let src = test_image(r);
    for (name, end) in [
        ("ADBE Linear Wipe", 100.),
        ("ADBE Radial Wipe", 100.),
        ("ADBE Block Dissolve", 100.),
        ("ADBE Venetian Blinds", 100.),
        ("ADBE Gradient Wipe", 1.),
    ] {
        for completion in [0., end] {
            let result = run(
                &gpu,
                F32,
                builtin(name),
                vec![(1, Value::Float(completion))],
                &src,
                r,
                1.,
            );
            if completion == 0. {
                assert_eq!(result.data, src.data);
            } else {
                assert!(result.data.iter().all(|&px| px == [0.; 4]), "{name}");
            }
        }
    }
}

#[test]
fn blinds_repeat_the_same_edge_coverage_on_both_sides_of_the_center() {
    let Some(gpu) = context() else { return };
    let rect = IRect::from_size(256, 8);
    let white = Pixels::new(rect, |_, _| [1.; 4]);
    let out = run(
        &gpu,
        F32,
        builtin("ADBE Venetian Blinds"),
        vec![(1, Value::Float(40.)), (3, Value::Float(20.))],
        &white,
        rect,
        1.,
    );
    // At 40% completion, the two edges of each opening are eight pixels
    // apart. The middle pair in the AE reference has alpha 143 and 112.
    let alpha = |x| (out.get(x, 0)[3] * 255.).round() as u8;
    for x in (8..248).step_by(20) {
        assert_eq!([alpha(x), alpha(x + 8)], [143, 112], "edge at {x}");
    }
}

#[test]
fn layer_and_mask_controls_are_enabled() {
    for id in [3, 4] {
        assert!(
            !builtin("ADBE Gradient Wipe")
                .def()
                .param(id)
                .unwrap()
                .flags
                .disabled
        );
    }
}

#[test]
fn gradient_wipe_thresholds_follow_project_depth() {
    use bae_effects::Standalone;
    use bae_render::EffectParams;
    let Some(gpu) = context() else { return };
    let r = IRect::from_size(3, 2);
    let input = Pixels::new(r, |_, _| [0.499, 0.499, 0.499, 1.0]);
    let fx = builtin("ADBE Gradient Wipe");
    let inst = instance(&fx.info.match_name, vec![(1, Value::Float(0.5))]);
    let image = input.upload(&gpu, F32);
    for (sixteen_bpc, float, expected) in
        [(false, false, 0.5), (true, false, 0.0), (false, true, 0.0)]
    {
        let p = EffectParams {
            sixteen_bpc,
            float,
            ..EffectParams::new(&inst)
        };
        let mut target = Standalone::new(gpu.clone(), F32);
        let out = fx.render(&mut target, &p, &image, r).unwrap();
        target.finish().unwrap();
        assert_eq!(Pixels::download(&gpu, &out).get(0, 0)[3], expected);
    }
}

#[test]
fn card_camera_projects_the_grid_and_flips_to_the_back_layer() {
    use bae_effects::Standalone;
    use bae_model::PrimPath;
    use bae_render::{EffectParams, RenderEffect, effect::LayerDependency};
    let Some(gpu) = context() else { return };
    let rect = IRect::from_size(40, 24);
    let mut a = test_image(rect);
    a.data.fill([1., 0., 0., 1.]);
    let mut b = test_image(rect);
    b.data.fill([0., 0., 1., 1.]);
    let raw = a.upload(&gpu, F32);
    let layer = PrimPath::new("/comp/back").unwrap();
    for (progress, expected) in [(0., [1., 0., 0., 1.]), (100., [0., 0., 1., 1.])] {
        let instance = RenderEffect {
            path: PrimPath::new("/comp/front/effects/wipe").unwrap(),
            effect: "APC CardWipeCam".into(),
            enabled: true,
            params: vec![
                (2, Value::Float(progress)),
                (6, Value::PrimRef(layer.clone())),
                (8, Value::Int(1)),
                (10, Value::Float(3.)),
                (12, Value::Float(5.)),
                (56, Value::Float(0.)),
                (66, Value::Float(1.)),
            ],
        };
        let params = EffectParams::new(&instance);
        let mut target = Standalone::new(gpu.clone(), F32);
        target.set_effect_inputs(
            vec![(
                LayerDependency::source(layer.clone(), params.comp_time),
                b.upload(&gpu, F32),
            )],
            vec![],
        );
        let output = builtin("APC CardWipeCam")
            .render(&mut target, &params, &raw, rect)
            .unwrap();
        target.submit();
        let got = Pixels::download(&gpu, &output);
        assert_eq!(got.get(14, 11), expected);
    }
}

#[test]
fn cc_wipes_have_exact_source_and_reveal_endpoints() {
    let Some(gpu) = context() else { return };
    let r = IRect::from_size(32, 16);
    let image = test_image(r);
    let clear = Pixels::new(r, |_, _| [0.; 4]);
    for (name, id, end, want) in [
        ("CC Jaws", 1, 1., &clear),
        ("CS LineSweep", 1, 100., &clear),
        ("CC Twister", 2, 1., &image),
        ("CC Glass Wipe", 1, 100., &image),
        ("CC WarpoMatic", 1, 100., &image),
    ] {
        for (v, expected) in [(0., &image), (end, want)] {
            let result = run(
                &gpu,
                F32,
                builtin(name),
                vec![(id, Value::Float(v))],
                &image,
                r,
                1.,
            );
            assert_close(&result, expected, r, 0.0001, &format!("{name} at {v}"));
        }
    }
}

#[test]
fn glass_refracts_between_two_distinct_layers() {
    use bae_effects::Standalone;
    use bae_model::PrimPath;
    use bae_render::{EffectParams, effect::LayerDependency};
    let Some(gpu) = context() else { return };
    let r = IRect::from_size(8, 8);
    let first = Pixels::new(r, |_, _| [1., 0., 0., 1.]).upload(&gpu, F32);
    let second = Pixels::new(r, |_, _| [0., 1., 0., 1.]).upload(&gpu, F32);
    let gradient = Pixels::new(r, |_, _| [0.5, 0.5, 0.5, 1.]).upload(&gpu, F32);
    let reveal = PrimPath::new("/comps/main/layers/b").unwrap();
    let control = PrimPath::new("/comps/main/layers/c").unwrap();
    let inst = instance(
        "CC Glass Wipe",
        vec![
            (1, Value::Float(50.)),
            (2, Value::PrimRef(reveal.clone())),
            (3, Value::PrimRef(control.clone())),
        ],
    );
    let p = EffectParams {
        layer_bounds: r,
        ..EffectParams::new(&inst)
    };
    let mut target = Standalone::new(gpu.clone(), F32);
    target.set_effect_inputs(
        vec![
            (LayerDependency::source(reveal, p.comp_time), second),
            (LayerDependency::source(control, p.comp_time), gradient),
        ],
        vec![],
    );
    let out = builtin("CC Glass Wipe")
        .render(&mut target, &p, &first, r)
        .unwrap();
    target.finish().unwrap();
    let pixel = Pixels::download(&gpu, &out).get(4, 4);
    assert!(
        (pixel[0] - 0.5).abs() < 0.01 && (pixel[1] - 0.5).abs() < 0.01,
        "{pixel:?}"
    );
}

#[test]
fn line_sweep_default_direction_sweeps_left_to_right() {
    let Some(gpu) = context() else { return };
    let r = IRect::from_size(64, 64);
    let input = Pixels::new(r, |_, _| [1., 1., 1., 1.]);
    // AE 26.2.1: the default 180° hides from the left; at slant 99 the lines
    // line up, so 40 % hides the left 0.4 of the layer.
    let out = run(
        &gpu,
        F32,
        builtin("CS LineSweep"),
        vec![(1, Value::Float(40.)), (4, Value::Float(99.))],
        &input,
        r,
        1.,
    );
    assert_eq!(out.get(4, 32)[3], 0., "left");
    assert_eq!(out.get(60, 32)[3], 1., "right");
}

/// Iris Wipe on white, how much of 255 is gone.
fn iris(params: Vec<(u32, Value)>, rect: IRect, roi: IRect, scale: f64) -> Option<Pixels> {
    let gpu = context()?;
    let white = Pixels::new(rect, |_, _| [1.; 4]);
    let out = run(
        &gpu,
        F32,
        builtin("ADBE IRIS_WIPE"),
        params,
        &white,
        roi,
        scale,
    );
    Some(out.map(|p| {
        assert_eq!(p[0], p[3]);
        [255. * (1. - p[3]); 4]
    }))
}

/// Iris Points counts the outer and the inner corners, half each, so that the 6
/// it starts with is a triangle, and an odd one is as the number below it
/// (AE 26.2.1; with an inner radius in the middle of the sides nothing changes).
#[test]
fn an_iris_has_half_as_many_corners_as_points() {
    let rect = IRect::from_size(200, 180);
    let center = (1, Value::Vec2([100., 90.]));
    let area = |points: f64, inner: Option<f64>| {
        let mut params = vec![
            center.clone(),
            (2, Value::Float(points)),
            (3, Value::Float(80.)),
        ];
        if let Some(inner) = inner {
            params.extend([(4, Value::Bool(true)), (5, Value::Float(inner))]);
        }
        let out = iris(params, rect, rect, 1.)?;
        Some(out.data.iter().map(|p| f64::from(p[3])).sum::<f64>() / 255.)
    };
    // The area of k corners at `outer` with k at `inner` between them.
    let star =
        |k: f64, outer: f64, inner: f64| k * outer * inner * (std::f64::consts::PI / k).sin();
    let regular = |k: f64| star(k, 80., 80. * (std::f64::consts::PI / k).cos());
    for (points, inner, want) in [
        (6., None, regular(3.)),
        (7., None, regular(3.)),
        (8., None, regular(4.)),
        (32., None, regular(16.)),
        (6., Some(40.), regular(3.)),
        (10., Some(40.), star(5., 80., 40.)),
        (8., Some(0.), 0.),
    ] {
        let Some(got) = area(points, inner) else {
            return;
        };
        let near = (got - want).abs() < 0.0005 * want.max(1.) + 0.01;
        assert!(near, "{points} points, {inner:?}: {got}, not {want}");
    }
    // Its top is up, and no part of it is bound to the layer.
    let params = |x: f64, y: f64| vec![(1, Value::Vec2([x, y])), (3, Value::Float(80.))];
    let Some(out) = iris(params(100., 90.), rect, rect, 1.) else {
        return;
    };
    assert_eq!(out.get(100, 129)[3], 255.);
    assert_eq!(out.get(100, 130)[3], 0.);
    assert!(out.get(100, 12)[3] > 200. && out.get(60, 40)[3] == 0.);
    let Some(out) = iris(params(-20., 90.), rect, rect, 1.) else {
        return;
    };
    assert_eq!(out.get(0, 100)[3], 255.);
    // Feathered it ends where the feather does.
    let mut params = params(-300., 90.);
    for (feather, gone) in [(4., false), (400., false), (600., true)] {
        params.push((7, Value::Float(feather)));
        let Some(out) = iris(params.clone(), rect, rect, 1.) else {
            return;
        };
        assert_eq!(out.data.iter().any(|p| p[3] > 0.), gone, "{feather}");
        params.pop();
    }
}

/// Feather beside a straight edge: AE 26.2.1's numbers, and up to 1.5 of 255
/// more from Feather 6 on, where AE's mask loses that by rounding down. Up to 5.5
/// it is one curve, above another. It is the same whatever part of the picture
/// is drawn.
#[test]
fn an_iris_is_feathered_as_ae_does() {
    let rect = IRect::from_size(300, 300);
    let square = |feather: f64| {
        vec![
            (1, Value::Vec2([150., 150.])),
            (2, Value::Float(8.)),
            (3, Value::Float(100. * std::f64::consts::SQRT_2)),
            (6, Value::Float(45.)),
            (7, Value::Float(feather)),
        ]
    };
    for (feather, want) in [
        (1., &[46., 0.][..]),
        (2., &[64., 0.]),
        (3., &[78., 13., 0.]),
        (5., &[92., 35., 6., 0.]),
        (6., &[98., 46., 16., 3., 0.]),
        (20., &[116., 94., 73., 54., 38., 26., 16.5, 9.5, 5., 2.5]),
        (50., &[122.5, 113., 103., 93.5, 84.5, 75.5, 67., 58.5]),
    ] {
        let Some(out) = iris(square(feather), rect, rect, 1.) else {
            return;
        };
        for (i, want) in want.iter().enumerate() {
            let x = 250 + i as i32;
            let got = out.get(x, 150)[3];
            assert!(
                (got - want).abs() < 1.,
                "feather {feather} at {i}: {got}, AE {want}"
            );
            assert!((out.get(150, x)[3] - got).abs() < 0.02);
            let inside = out.get(499 - x, 150)[3];
            assert!((inside + got - 255.).abs() < 0.02, "{inside} {got}");
        }
        let roi = IRect::new(240, 100, 280, 160);
        let Some(part) = iris(square(feather), rect, roi, 1.) else {
            return;
        };
        for x in 240..280 {
            assert!(
                (part.get(x, 120)[3] - out.get(x, 120)[3]).abs() < 0.05,
                "at {x}"
            );
        }
    }
}
