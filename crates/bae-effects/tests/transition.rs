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
    let alpha = |x| (out.get(x, 0)[3] * 255.).round() as i32;
    assert_eq!([alpha(128), alpha(128 + 8)], [143, 112]);
    // The others are a little off, as AE counts slats in steps of 1/65536 per
    // pixel (below): two levels here, at the ends.
    for x in (8..248).step_by(20) {
        assert!((alpha(x) - 143).abs() <= 2, "edge at {x}: {}", alpha(x));
        let whole = alpha(x) + alpha(x + 8);
        assert!((whole - 255).abs() <= 1, "edge at {x}: {whole}");
    }
}

/// Venetian Blinds in AE 26.2.1 (`saveFrameToPng`, 8 bpc, a white solid): the
/// slats drift from the width asked for, and slanted edges cover what they
/// cover of each pixel.
#[test]
fn slats_drift_and_slant_as_in_after_effects() {
    let Some(gpu) = context() else { return };
    let row = |completion: f64, direction: f64, width: f64, y: i32, from: std::ops::Range<i32>| {
        let rect = IRect::from_size(600, 300);
        let white = Pixels::new(rect, |_, _| [1.; 4]);
        let out = run(
            &gpu,
            F32,
            builtin("ADBE Venetian Blinds"),
            vec![
                (1, Value::Float(completion)),
                (2, Value::Float(direction)),
                (3, Value::Float(width)),
            ],
            &white,
            rect,
            1.,
        );
        let alpha = |x| (out.get(x, y)[3] * 255.).round() as i32;
        from.map(alpha).collect::<Vec<_>>()
    };
    // Completion, direction, width, row, the first pixel, what AE has.
    type Scene = (f64, f64, f64, i32, i32, &'static [i32]);
    let scenes: &[Scene] = &[
        (
            90.,
            0.,
            80.,
            30,
            52,
            &[128, 255, 255, 255, 255, 255, 255, 255, 128, 0],
        ),
        (
            90.,
            0.,
            80.,
            30,
            532,
            &[97, 255, 255, 255, 255, 255, 255, 255, 158, 0],
        ),
        (90., 0., 40., 30, 574, &[0, 0, 96, 255, 255, 255, 160, 0]),
        (97., 0., 30., 150, 27, &[0, 0, 71, 158, 0, 0]),
        (97., 0., 30., 150, 567, &[0, 0, 101, 129, 0, 0]),
        (98., 40., 53., 150, 21, &[0, 155, 193, 4, 0]),
        (98., 40., 53., 150, 297, &[0, 6, 197, 150, 0]),
        (98., 40., 53., 150, 574, &[0, 22, 228, 104, 0]),
        (
            50.,
            40.,
            10.5,
            150,
            292,
            &[0, 73, 252, 255, 255, 255, 255, 255, 147, 0],
        ),
    ];
    for &(completion, direction, width, y, x, ae) in scenes {
        let has = row(completion, direction, width, y, x..x + ae.len() as i32);
        let near = has.iter().zip(ae).all(|(a, b)| (a - b).abs() <= 6);
        assert!(
            near,
            "{completion} % {direction}° {width} px at {x}: {has:?}, AE {ae:?}"
        );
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

/// Card Wipe's order and direction as in AE 26.2.1: how far each card of 8 x 5 has
/// turned (0 to 1) at half its Completion, by how much of its place is left.
#[test]
fn cards_turn_by_their_place_in_the_order() {
    let Some(gpu) = context() else { return };
    let r = IRect::from_size(400, 220);
    let input = Pixels::new(r, |_, y| [y as f32 / 219., 0., 0., 1.]);
    let wipe = |params: &[(u32, Value)]| {
        let f = Value::Float;
        let mut all = vec![
            (2, f(50.)),
            (4, f(50.)),
            (8, Value::Int(1)),
            (10, f(5.)),
            (12, f(8.)),
            // Far away, seen by a long lens, unlit.
            (38, f(8.)),
            (40, f(280.)),
            (56, f(0.)),
            (66, f(1.)),
            (68, f(0.)),
            (70, f(0.)),
        ];
        for (id, value) in params {
            all.retain(|(i, _)| i != id);
            all.push((*id, value.clone()));
        }
        run(&gpu, F32, builtin("APC CardWipeCam"), all, &input, r, 1.)
    };
    let left = |out: &Pixels, column: i32, row: i32| {
        let rows = 44 * row..44 * (row + 1);
        rows.map(|y| out.get(50 * column + 25, y)[3]).sum::<f32>() / 44.
    };
    for (order, turned) in [
        (1, [(3, 0.571), (5, 0.287), (0, 1.), (7, 0.)]),
        (2, [(4, 0.571), (2, 0.287), (7, 1.), (0, 0.)]),
        (5, [(0, 0.817), (2, 0.637), (5, 0.363), (7, 0.183)]),
        (8, [(0, 0.183), (2, 0.363), (5, 0.637), (7, 0.817)]),
    ] {
        let out = wipe(&[(20, Value::Int(order))]);
        for (column, turned) in turned {
            let want = (turned * std::f32::consts::PI).cos().abs();
            let c = left(&out, column, 2);
            assert!(
                (c - want).abs() < 0.03,
                "{order}, column {column}: {c}, AE {want}"
            );
        }
    }
    // Turning forward, the upper half goes away from the viewer.
    let near = [(38, Value::Float(2.)), (40, Value::Float(70.))];
    let one = [
        (2, Value::Float(30.)),
        (4, Value::Float(100.)),
        (10, Value::Float(1.)),
        (12, Value::Float(1.)),
    ];
    let out = wipe(&[&near[..], &one].concat());
    let width = |y: i32| (0..400).filter(|&x| out.get(x, y)[3] > 0.5).count();
    assert!((width(65) as i32 - 370).abs() <= 1, "{}, AE 370", width(65));
    assert!((width(95) as i32 - 390).abs() <= 1, "{}, AE 390", width(95));
    // As many columns as rows when they are linked.
    let out = wipe(&[
        (8, Value::Int(2)),
        (10, Value::Float(4.)),
        (2, Value::Float(0.)),
        (14, Value::Float(0.5)),
    ]);
    let gaps = (1..400).filter(|&x| (out.get(x, 27)[3] > 0.5) != (out.get(x - 1, 27)[3] > 0.5));
    assert_eq!(gaps.count(), 8);
}

/// How far Card Wipe's cards jitter in AE 26.2.1: each its own way, by up to half a card, and
/// in depth by up to a quarter of the layer's two sides' mean times a card's part of both.
#[test]
fn cards_jitter_as_far_as_in_after_effects() {
    let Some(gpu) = context() else { return };
    let (w, h) = (640_i32, 360_i32);
    let r = IRect::new(0, 0, w, h);
    let map = Pixels::new(r, |x, y| [x as f32 / 1024., y as f32 / 1024., 0., 1.]);
    for (rows, columns, id, amount, most) in [
        (12, 16, 74, 0.5, 0.25 * 40.),
        (12, 16, 78, 0.5, 0.25 * 30.),
        (6, 8, 82, 3., 1.5 * 250. * (1. / 6. + 1. / 8.)),
        (12, 2, 82, 3., 1.5 * 250. * (1. / 12. + 1. / 2.)),
    ] {
        let f = Value::Float;
        let params = vec![
            (2, f(0.)),
            (8, Value::Int(1)),
            (10, f(rows as f64)),
            (12, f(columns as f64)),
            (56, f(0.)),
            (66, f(1.)),
            (68, f(0.)),
            (70, f(0.)),
            (id, f(amount)),
        ];
        let out = run(&gpu, F32, builtin("APC CardWipeCam"), params, &map, r, 1.);
        // Of each card: where its pixels are along one side, and where they come from.
        let mut cards = vec![Vec::new(); (rows * columns) as usize];
        for (x, y) in (0..h).flat_map(|y| (0..w).map(move |x| (x, y))) {
            let [u, v, _, a] = out.get(x, y);
            let (u, v) = (f64::from(u) * 1024., f64::from(v) * 1024.);
            if a > 0.999 {
                let card = (v as i32 * rows / h) * columns + u as i32 * columns / w;
                let pair = if id == 78 { (y, v) } else { (x, u) };
                cards[card as usize].push((f64::from(pair.0), pair.1));
            }
        }
        let shifts: Vec<f64> = (cards.iter().filter(|c| c.len() > 60))
            .map(|c| {
                let n = c.len() as f64;
                let mean = c
                    .iter()
                    .fold((0., 0.), |m, p| (m.0 + p.0 / n, m.1 + p.1 / n));
                if id != 82 {
                    return mean.0 - mean.1;
                }
                let sum = |g: fn(f64, f64) -> f64| -> f64 {
                    c.iter().map(|p| g(p.0 - mean.0, p.1 - mean.1)).sum()
                };
                // (The camera is two widths of the layer away.)
                (1. - sum(|x, u| x * u) / sum(|x, _| x * x)) * 2. * f64::from(w)
            })
            .collect();
        let far = shifts.iter().fold(0., |m: f64, s| m.max(s.abs()));
        let usual = (shifts.iter().map(|s| s * s).sum::<f64>() / shifts.len() as f64).sqrt();
        let what = format!("{id} of {rows} x {columns}: usually {usual}, at most {far}, {most}");
        assert!(shifts.len() as i32 > rows * columns * 3 / 4, "{what}");
        assert!(far <= most * 1.02 + 0.5 && far > most * 0.6, "{what}");
        // Of a sine at any point times any size: 1 / sqrt(6) (AE: 0.37 to 0.42 of 192).
        assert!((0.28..0.55).contains(&(usual / most)), "{what}");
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

/// CC Glass Wipe as AE 26.2.1: what is bright in the gradient goes first, the border
/// is soft, both layers are seen through it displaced, and it shines where it
/// faces the upper left.
#[test]
fn glass_refracts_between_two_distinct_layers() {
    use bae_effects::Standalone;
    use bae_model::PrimPath;
    use bae_render::{EffectParams, effect::LayerDependency};
    let Some(gpu) = context() else { return };
    let r = IRect::from_size(256, 200);
    let glass = |first: &Pixels, second: &Pixels, gradient: &Pixels, amount: f64| {
        let [reveal, control] =
            ["b", "c"].map(|l| PrimPath::new(&format!("/comps/main/layers/{l}")).unwrap());
        let inst = instance(
            "CC Glass Wipe",
            vec![
                (1, Value::Float(50.)),
                (2, Value::PrimRef(reveal.clone())),
                (3, Value::PrimRef(control.clone())),
                (5, Value::Float(amount)),
            ],
        );
        let p = EffectParams {
            layer_bounds: r,
            ..EffectParams::new(&inst)
        };
        let mut target = Standalone::new(gpu.clone(), F32);
        target.set_effect_inputs(
            [(reveal, second), (control, gradient)]
                .map(|(layer, image)| {
                    let dependency = LayerDependency::source(layer, p.comp_time);
                    (dependency, image.upload(&gpu, F32))
                })
                .to_vec(),
            vec![],
        );
        let fx = builtin("CC Glass Wipe");
        let out = fx.render(&mut target, &p, &first.upload(&gpu, F32), r);
        let out = out.unwrap();
        target.finish().unwrap();
        Pixels::download(&gpu, &out)
    };
    let red = Pixels::new(r, |_, _| [1., 0., 0., 1.]);
    let green = Pixels::new(r, |_, _| [0., 1., 0., 1.]);
    let ramp = Pixels::new(r, |x, _| {
        [x as f32 / 255., x as f32 / 255., x as f32 / 255., 1.]
    });
    let out = glass(&red, &green, &ramp, 0.);
    for (x, want) in [
        (100, 1.),
        (118, 0.881),
        (128, 0.476),
        (140, 0.053),
        (150, 0.),
    ] {
        let c = out.get(x, 100);
        assert!(
            (c[0] - want).abs() < 0.01 && (c[0] + c[1] - 1.).abs() < 0.001,
            "{x}: {c:?}, AE {want}"
        );
    }
    let coordinates = Pixels::new(r, |x, y| [x as f32 / 255., y as f32 / 255., 0.5, 1.]);
    let out = glass(&coordinates, &coordinates, &ramp, 25.);
    for (x, dx) in [(60, 0.), (120, -7.8), (128, -10.5), (200, 0.)] {
        let c = out.get(x, 100).map(|c| c * 255.);
        assert!(
            (c[0] - x as f32 - dx).abs() < 0.8 && (c[1] - 100.).abs() < 0.5,
            "{x}: {c:?}, AE {dx}"
        );
    }
    let grey = Pixels::new(r, |_, _| [0.5, 0.5, 0.5, 1.]);
    let bump = Pixels::new(r, |x, y| {
        let d = ((x - 128).pow(2) + (y - 100).pow(2)) as f32;
        let v = (60. + 130. * (-d / 4050.).exp()).floor() / 255.;
        [v, v, v, 1.]
    });
    let out = glass(&grey, &grey, &bump, 25.);
    assert!(out.get(101, 72)[0] > 0.85 && out.get(155, 128)[0] < 0.51);
}

/// CC Twister as AE 26.2.1: which rows have turned how far, about which line, and how
/// each side is shaded.
#[test]
fn twister_turns_from_one_end_of_its_axis_to_the_other() {
    use bae_effects::Standalone;
    use bae_model::PrimPath;
    use bae_render::{EffectParams, effect::LayerDependency};
    let Some(gpu) = context() else { return };
    let r = IRect::from_size(400, 220);
    let places =
        |blue: f32| Pixels::new(r, move |x, y| [x as f32 / 399., y as f32 / 219., blue, 1.]);
    let (first, second) = (places(0.), places(1.));
    let grey = Pixels::new(r, |_, _| [0.5, 0.5, 0.5, 1.]);
    let twist = |first: &Pixels, second: &Pixels, params: &[(u32, Value)]| {
        let layer = PrimPath::new("/comps/main/layers/b").unwrap();
        let mut all = vec![(1, Value::PrimRef(layer.clone()))];
        all.extend_from_slice(params);
        let inst = instance("CC Twister", all);
        let p = EffectParams {
            layer_bounds: r,
            ..EffectParams::new(&inst)
        };
        let mut target = Standalone::new(gpu.clone(), F32);
        let dependency = LayerDependency::source(layer, p.comp_time);
        target.set_effect_inputs(vec![(dependency, second.upload(&gpu, F32))], vec![]);
        let fx = builtin("CC Twister");
        let out = fx.render(&mut target, &p, &first.upload(&gpu, F32), r);
        let out = out.unwrap();
        target.finish().unwrap();
        Pixels::download(&gpu, &out)
    };
    let center = |x: f64, y: f64| (4, Value::Vec2([x, y]));
    let set = |t: f64, shading: bool, axis: f64| {
        [
            (2, Value::Float(t)),
            (3, Value::Bool(shading)),
            (5, Value::Float(axis)),
        ]
    };
    let gone = [0.; 4];
    for (params, c, want) in [
        (
            set(0.3, false, 0.),
            center(200., 110.),
            [
                ((50, 40), [31.9, 46.6, 0., 255.]),
                ((260, 150), [188.4, 174.7, 0., 255.]),
                ((120, 150), [47.1, 174.7, 0., 255.]),
                ((200, 205), [127.8, 238.7, 255., 255.]),
            ],
        ),
        (
            set(0.3, false, 45.),
            center(200., 110.),
            [
                ((60, 180), gone),
                ((120, 150), [68.3, 159.4, 0., 255.]),
                ((300, 60), [191.7, 69.9, 0., 255.]),
                ((150, 190), [103.3, 234.8, 0., 255.]),
            ],
        ),
        (
            set(0.3, false, 0.),
            center(100., 60.),
            [
                ((100, 150), [63.9, 174.7, 0., 255.]),
                ((200, 150), [164.9, 174.7, 0., 255.]),
                ((60, 150), [23.5, 174.7, 0., 255.]),
                ((90, 210), [26.4, 244.5, 255., 255.]),
            ],
        ),
    ] {
        let out = twist(&first, &second, &[&params[..], &[c]].concat());
        for ((x, y), want) in want {
            let c = out.get(x, y).map(|v| v * 255.);
            let near = c.iter().zip(want).all(|(a, b)| (a - b).abs() < 0.8);
            assert!(near, "{params:?} at {x}, {y}: {c:?}, AE {want:?}");
        }
    }
    for (axis, c, want) in [
        (
            0.,
            center(200., 110.),
            [
                ((130, 70), 66.),
                ((270, 70), 148.),
                ((130, 150), 107.),
                ((270, 150), 189.),
            ],
        ),
        (
            45.,
            center(200., 110.),
            [
                ((150, 110), 112.1),
                ((250, 110), 142.9),
                ((200, 60), 0.),
                ((200, 160), 0.),
            ],
        ),
        (
            0.,
            center(100., 60.),
            [
                ((80, 70), 109.9),
                ((200, 70), 156.8),
                ((80, 150), 121.6),
                ((200, 150), 215.4),
            ],
        ),
    ] {
        let out = twist(&grey, &grey, &[&set(0.5, true, axis)[..], &[c]].concat());
        for ((x, y), want) in want {
            let c = out.get(x, y)[0] * 255.;
            assert!((c - want).abs() < 0.6, "{axis} at {x}, {y}: {c}, AE {want}");
        }
    }
}

/// CC Image Wipe as AE 26.2.1 (of 255): what is dark in the gradient goes first, by
/// its Property and after its Blur.
#[test]
fn an_image_wipe_goes_by_the_gradient() {
    use bae_effects::Standalone;
    use bae_model::PrimPath;
    use bae_render::{EffectParams, effect::LayerDependency};
    let Some(gpu) = context() else { return };
    let r = IRect::from_size(256, 8);
    let grey = |v: f32| [v, v, v, 1.];
    let ramp = Pixels::new(r, |x, _| grey(x as f32 / 255.));
    let step = Pixels::new(r, |x, _| grey(f32::from(x >= 128)));
    // Eight pixels of each.
    let colors = [
        [65, 157, 7],
        [131, 13, 52],
        [0, 242, 131],
        [131, 59, 229],
        [196, 20, 157],
        [0, 248, 26],
    ];
    let colors = Pixels::new(r, |x, _| {
        let [r, g, b] = colors[(x as usize / 8).min(5)].map(|c| c as f32 / 255.);
        [r, g, b, 1.]
    });
    let white = Pixels::new(r, |_, _| [1.; 4]);
    let check = |gradient: &Pixels, params: &[(u32, Value)], want: &[(i32, f32)]| {
        let layer = PrimPath::new("/comps/main/layers/b").unwrap();
        let mut all = vec![(5, Value::PrimRef(layer.clone()))];
        all.extend_from_slice(params);
        let inst = instance("CC Image Wipe", all);
        let p = EffectParams {
            layer_bounds: r,
            ..EffectParams::new(&inst)
        };
        let mut target = Standalone::new(gpu.clone(), F32);
        let dependency = LayerDependency::source(layer, p.comp_time);
        target.set_effect_inputs(vec![(dependency, gradient.upload(&gpu, F32))], vec![]);
        let fx = builtin("CC Image Wipe");
        let out = fx.render(&mut target, &p, &white.upload(&gpu, F32), r);
        let out = out.unwrap();
        target.finish().unwrap();
        let out = Pixels::download(&gpu, &out);
        for &(x, want) in want {
            let c = out.get(x, 4);
            assert!(
                (c[3] * 255. - want).abs() < 0.4 && c[0] == c[3],
                "{params:?} at {x}: {c:?}, AE {want}"
            );
        }
    };
    let f = Value::Float;
    let wipe = |completion: f64, softness: f64| [(1, f(completion)), (2, f(softness))];
    check(&ramp, &wipe(0.25, 0.), &[(40, 0.), (70, 255.)]);
    let soft = wipe(0.25, 0.3);
    let want = [(0, 0.), (40, 111.7), (64, 191.4), (90, 255.)];
    check(&ramp, &soft, &want);
    // Auto Softness changes nothing.
    let auto = [&soft[..], &[(3, Value::Bool(true))]].concat();
    check(&ramp, &auto, &want);
    check(&ramp, &wipe(0.5, 0.1), &[(128, 131.2), (130, 151.)]);
    check(&ramp, &wipe(0.9, 1.), &[(200, 0.), (240, 36.), (255, 50.9)]);
    let inverse = [&soft[..], &[(7, Value::Bool(true))]].concat();
    let want = [(160, 255.), (200, 161.6), (240, 28.7)];
    check(&ramp, &inverse, &want);
    for (property, want) in [
        (1, [64.9, 130.9, 0., 130.9, 195.8, 0.]),
        (4, [254.7; 6]),
        (5, [104., 55.3, 149.8, 109., 96.2, 135.6]),
        (6, [76.3, 65.3, 124.2, 139.5, 124.2, 91.2]),
        (7, [68.5, 240.7, 107.9, 187.8, 221.7, 89.4]),
        (8, [149.8, 117.9, 241.7, 169.8, 175.8, 247.7]),
    ] {
        let params = [&wipe(0.5, 1.)[..], &[(6, Value::Int(property))]].concat();
        let want: Vec<_> = (0..6).map(|i| (8 * i + 4, want[i as usize])).collect();
        check(&colors, &params, &want);
    }
    for (blur, want) in [
        (1., [(126, 0.), (127, 63.7), (128, 191.1), (129, 254.7)]),
        (5., [(124, 14.1), (126, 66.8), (128, 148.6), (131, 240.6)]),
        (25., [(110, 7.4), (120, 59.1), (128, 132.3), (135, 195.6)]),
    ] {
        let params = [&wipe(0.5, 1.)[..], &[(4, f(blur))]].concat();
        check(&step, &params, &want);
    }
    // Luminance and Lightness count transparency as dark, the others do not.
    let thin = Pixels::new(r, |_, _| [0.2, 0.1, 0., 0.25]);
    for (property, want) in [
        (1, 203.7),
        (2, 101.9),
        (4, 63.7),
        (5, 29.),
        (6, 25.5),
        (8, 203.7),
    ] {
        let params = [&wipe(0.5, 1.)[..], &[(6, Value::Int(property))]].concat();
        check(&thin, &params, &[(100, want)]);
    }
    // Another size is stretched: larger by lines between the pixels, smaller by means,
    // before the blur.
    let small = Pixels::new(IRect::from_size(128, 4), |x, _| grey(f32::from(x >= 64)));
    let at = wipe(0.5, 1.);
    check(
        &small,
        &at,
        &[(126, 0.), (127, 63.7), (128, 191.1), (129, 254.7)],
    );
    let large = Pixels::new(IRect::from_size(384, 12), |x, _| grey(f32::from(x >= 193)));
    check(&large, &at, &[(127, 0.), (128, 84.9), (129, 254.7)]);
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
    // Feathered it ends where the feather does, or 0.03 of a level of 255 past it: a wide
    // feather is made at a smaller level.
    let mut params = params(-300., 90.);
    for (feather, gone) in [(4., false), (400., false), (600., true)] {
        params.push((7, Value::Float(feather)));
        let Some(out) = iris(params.clone(), rect, rect, 1.) else {
            return;
        };
        assert_eq!(out.data.iter().any(|p| p[3] > 0.03), gone, "{feather}");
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

/// What stays of a white 300 x 200 layer, at these pixels.
fn stays(name: &str, params: &[(u32, Value)], want: &[(i32, i32, f32)]) {
    let Some(gpu) = context() else { return };
    let r = IRect::from_size(300, 200);
    let white = Pixels::new(r, |_, _| [1.; 4]);
    let out = run(&gpu, F32, builtin(name), params.to_vec(), &white, r, 1.);
    for &(x, y, want) in want {
        let c = out.get(x, y);
        assert!(
            (c[3] - want).abs() < 0.03 && c[0] == c[3],
            "{name} {params:?} at {x}, {y}: {c:?}, AE {want}"
        );
    }
}

/// CC Grid Wipe as AE 26.2.1 draws it: a front goes out from the center, and the
/// grid's lines grow behind it. (Where they cross it is a little off at the edge.)
#[test]
fn grid_wipe_grows_the_lines_of_its_grid() {
    let grid = |completion: f64, shape: i64, more: &[(u32, Value)]| {
        let mut params = vec![(1, Value::Float(completion)), (6, Value::Int(shape))];
        params.extend_from_slice(more);
        params
    };
    let name = "CC Grid Wipe";
    stays(
        name,
        &grid(0.4, 1, &[]),
        &[
            (185, 82, 0.48),
            (130, 107, 0.82),
            (201, 120, 0.17),
            (223, 153, 0.),
            (184, 189, 0.),
            (279, 42, 1.),
            (287, 23, 1.),
        ],
    );
    stays(
        name,
        &grid(0.5, 2, &[]),
        &[
            (132, 17, 0.43),
            (42, 5, 0.36),
            (87, 146, 0.57),
            (190, 140, 0.),
            (133, 76, 0.),
            (291, 12, 1.),
            (19, 41, 1.),
        ],
    );
    stays(
        name,
        &grid(
            0.4,
            3,
            &[(2, Value::Vec2([60., 130.])), (3, Value::Float(20.))],
        ),
        &[
            (228, 197, 0.69),
            (228, 125, 0.5),
            (219, 88, 0.7),
            (66, 176, 0.),
            (189, 51, 0.),
            (257, 19, 1.),
            (195, 58, 1.),
        ],
    );
    stays(
        name,
        &grid(0.4, 2, &[(7, Value::Bool(true))]),
        &[
            (195, 37, 0.59),
            (5, 137, 0.48),
            (234, 168, 0.56),
            (299, 60, 0.),
            (22, 74, 0.),
            (101, 47, 1.),
            (267, 40, 1.),
        ],
    );
}

/// CC Jaws as AE 26.2.1 draws it: Height and Width are of the layer's width.
#[test]
fn jaws_open_along_their_teeth() {
    let jaws = |shape: i64, more: &[(u32, Value)]| {
        let mut params = vec![(1, Value::Float(0.3)), (6, Value::Int(shape))];
        params.extend_from_slice(more);
        params
    };
    let name = "CC Jaws";
    stays(
        name,
        &jaws(1, &[]),
        &[
            (88, 122, 0.7),
            (60, 80, 0.7),
            (202, 128, 0.7),
            (255, 74, 0.),
            (297, 136, 0.),
            (260, 143, 1.),
            (223, 155, 1.),
        ],
    );
    let high = (4, Value::Float(0.3));
    stays(
        name,
        &jaws(1, &[high.clone(), (3, Value::Float(30.))]),
        &[
            (242, 103, 0.33),
            (35, 57, 0.35),
            (252, 40, 0.66),
            (231, 94, 0.),
            (198, 168, 0.),
            (299, 65, 1.),
            (146, 16, 1.),
        ],
    );
    // The other shapes' edges are a little off AE's: inside and outside only.
    stays(
        name,
        &jaws(2, std::slice::from_ref(&high)),
        &[(196, 83, 0.), (85, 15, 0.), (181, 193, 1.), (193, 47, 1.)],
    );
    stays(
        name,
        &jaws(3, &[]),
        &[(36, 85, 0.), (292, 92, 0.), (88, 125, 1.), (276, 63, 1.)],
    );
    stays(
        name,
        &jaws(4, &[high, (2, Value::Vec2([60., 130.]))]),
        &[(16, 93, 0.), (134, 125, 0.), (176, 49, 1.), (232, 83, 1.)],
    );
}

/// Where the wipes that warp read, on a picture of its own coordinates.
fn reads(name: &str, params: &[(u32, Value)], want: &[(i32, i32, Option<[f32; 2]>)]) {
    let Some(gpu) = context() else { return };
    let r = IRect::from_size(256, 200);
    let input = Pixels::new(r, |x, y| [x as f32 / 255., y as f32 / 255., 0.5, 1.]);
    let out = run(&gpu, F32, builtin(name), params.to_vec(), &input, r, 1.);
    for &(x, y, want) in want {
        let c = out.get(x, y);
        let Some([u, v]) = want else {
            assert_eq!(c, [0.; 4], "{name} {params:?} at {x}, {y}");
            continue;
        };
        assert!(
            (c[0] * 255. - u).abs() < 0.6 && (c[1] * 255. - v).abs() < 0.6 && c[3] > 0.99,
            "{name} {params:?} at {x}, {y}: {:?}, not {u}, {v}",
            c.map(|c| c * 255.)
        );
    }
}

/// CC Radial ScaleWipe as AE 26.2.1: the layer comes out of the hole's edge and is
/// in place a third of its radius on; in reverse it goes back in there.
#[test]
fn radial_scalewipe_pulls_the_layer_through_its_edge() {
    let wipe = |reverse| [(1, Value::Float(0.5)), (3, Value::Bool(reverse))];
    let name = "CC Radial ScaleWipe";
    reads(
        name,
        &wipe(false),
        &[
            (220, 100, Some([186.9, 100.])),
            (60, 40, Some([88.8, 65.4])),
            (200, 160, Some([179.7, 143.1])),
            (30, 150, Some([30., 150.])),
            (245, 100, Some([245., 100.])),
            (128, 185, Some([128., 121.4])),
            (128, 20, None),
            (150, 120, None),
        ],
    );
    reads(
        name,
        &wipe(true),
        &[
            (220, 100, Some([205.2, 100.])),
            (60, 40, Some([68.3, 47.4])),
            (200, 160, Some([184.1, 146.8])),
            (150, 120, Some([150., 120.])),
            (128, 20, Some([128., 20.])),
            (30, 150, None),
            (245, 100, None),
        ],
    );
}

/// CC WarpoMatic moves both layers along the slope of their brightness, a hundred
/// times Warp Amount and more as it goes on (AE 26.2.1). Here both are the same,
/// and only the first is seen yet.
#[test]
fn warpomatic_flows_along_the_slope_of_brightness() {
    // 0.352 is how far a smooth step is at 40 %.
    let far = 0.352 * 100. * 25. * 2. / 765.;
    for (reactor, direction, [dx, dy]) in [
        (1, 1, [far, far]),
        (1, 2, [-far, -far]),
        (1, 3, [-far, far]),
        (3, 1, [0., 0.]),
        (4, 1, [0., 0.]),
    ] {
        let params = [
            (1, Value::Float(40.)),
            (3, Value::Int(reactor)),
            (4, Value::Float(5.)),
            (6, Value::Int(direction)),
            (7, Value::Float(1.)),
        ];
        let at = |x: i32, y: i32| (x, y, Some([x as f32 + dx, y as f32 + dy]));
        reads(
            "CC WarpoMatic",
            &params,
            &[at(128, 100), at(60, 40), at(200, 160)],
        );
    }
}
