//! GPU pixel and parameter checks for Color Correction and Utility.
mod common;
use bae_gpu::wgpu::TextureFormat::Rgba32Float;
use bae_model::{ParamKind, Value};
use bae_render::IRect;
use common::*;

#[test]
fn ae_disk_ids_and_nested_groups() {
    let selective = builtin("ADBE SelectiveColor").def();
    assert_eq!(selective.params.len(), 62);
    assert!((2..=6).all(|id| selective.param(id).unwrap().flags.cannot_time_vary));
    assert_eq!(selective.param(62).unwrap().kind, ParamKind::GroupEnd);
    let wheel = builtin("APC Colorama").def();
    assert_eq!(wheel.params[0].id, 3);
    assert!(wheel.param(10).unwrap().flags.cannot_time_vary);
    assert_eq!(wheel.param(12).unwrap().kind, ParamKind::ArbitraryData);
    assert_eq!(wheel.param(38).unwrap().default, Some(Value::Float(1.)));
    assert_eq!(builtin("ADBE Apply Color LUT2").info.category, "Utility");
}

#[test]
fn embedded_luts_use_the_same_transform_as_bae_color() {
    let Some(gpu) = context() else { return };
    let rect = IRect::new(-2, 7, 35, 27);
    let input = test_image(rect);
    let fixtures =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../bae-color/tests/data/ocio");
    for name in ["curve1d.cube", "shaper3d.cube", "gamma.spi1d", "look.spi3d"] {
        let bytes = bae_color::lutfile::embed(&fixtures.join(name)).unwrap();
        assert_eq!(bae_color::lutfile::embedded_name(&bytes), Some(name));
        let transform = bae_color::lutfile::from_embedded(&bytes).unwrap();
        let expected = input.map(|mut c| {
            transform.apply_premultiplied(std::slice::from_mut(&mut c));
            c
        });
        for identity in ["ADBE Apply Color LUT2", "ADBE Apply Color LUT"] {
            let got = run(
                &gpu,
                Rgba32Float,
                builtin(identity),
                vec![(1, Value::Bytes(bytes.clone().into()))],
                &input,
                rect,
                1.,
            );
            assert_close(&got, &expected, rect, 0.0001, name);
        }
    }
}

#[test]
fn lumetri_input_and_creative_look_use_straight_color_in_order() {
    let Some(gpu) = context() else { return };
    let rect = IRect::new(-2, 7, 35, 27);
    let input = test_image(rect);
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../bae-color/tests/data/ocio");
    let assets = ["curve1d.cube", "look.spi3d"]
        .map(|name| bae_color::lutfile::embed(&dir.join(name)).unwrap());
    let [first, look] = assets
        .each_ref()
        .map(|b| bae_color::lutfile::from_embedded(b).unwrap());
    let expected = input.map(|mut pixel| {
        first.apply_premultiplied(std::slice::from_mut(&mut pixel));
        let mut graded = pixel;
        look.apply_premultiplied(std::slice::from_mut(&mut graded));
        std::array::from_fn(|i| pixel[i] + 0.35 * (graded[i] - pixel[i]))
    });
    let [first, look] = assets;
    let params = vec![
        (127, Value::Int(2)),
        (25, Value::Int(2)),
        (125, Value::Bytes(first.clone().into())),
        (126, Value::Bytes(look.clone().into())),
        (26, Value::Float(35.)),
    ];
    let got = run(
        &gpu,
        Rgba32Float,
        builtin("ADBE Lumetri"),
        params,
        &input,
        rect,
        1.,
    );
    assert_close(
        &got,
        &expected,
        rect,
        0.0001,
        "Lumetri LUT order and intensity",
    );
    // A retained asset cannot silently substitute for a named vendor preset or None.
    for choice in [1, 5, 69] {
        let got = run(
            &gpu,
            Rgba32Float,
            builtin("ADBE Lumetri"),
            vec![
                (128, Value::Int(choice)),
                (126, Value::Bytes(look.clone().into())),
                (5, Value::Int(1)),
                (125, Value::Bytes(first.clone().into())),
            ],
            &input,
            rect,
            1.,
        );
        assert_close(&got, &input, rect, 0., "unavailable LUT bypass");
    }
}

#[test]
fn lumetri_hdr_white_separates_diffuse_and_specular_and_scales_rgb_curves() {
    let Some(gpu) = context() else { return };
    let rect = IRect::from_size(2, 1);
    let input = Pixels::new(rect, |x, _| {
        let energy: f32 = if x == 0 { 0.5 } else { 2. };
        let level = energy.powf(1. / 2.4);
        [level, level, level, 1.]
    });
    let render = |values| {
        run_depth(
            &gpu,
            F32,
            builtin("ADBE Lumetri"),
            values,
            &input,
            rect,
            1.,
            true,
        )
    };
    let hdr = (62, Value::Bool(true));
    let boost = (64, Value::Float(100.));
    let boosted = render(vec![hdr.clone(), boost.clone()]);
    assert!((boosted.get(0, 0)[0] - input.get(0, 0)[0]).abs() < 0.0001);
    assert!((boosted.get(1, 0)[0] - 3_f32.powf(1. / 2.4)).abs() < 0.0001);
    let raised_white = render(vec![hdr.clone(), boost.clone(), (63, Value::Float(400.))]);
    assert_close(
        &raised_white,
        &input,
        rect,
        0.0001,
        "diffuse white above source",
    );
    assert_close(&render(vec![boost]), &input, rect, 0.0001, "HDR switch off");

    let identity_red = (39, Value::FloatList(vec![1., 0., 0., 1., 1., 1.]));
    let sdr_range = render(vec![hdr.clone(), identity_red.clone()]);
    let hdr_range = render(vec![hdr.clone(), identity_red, (65, Value::Float(400.))]);
    assert!((sdr_range.get(1, 0)[0] - 1.).abs() < 0.001);
    assert_close(&hdr_range, &input, rect, 0.001, "HDR RGB curve domain");

    let lift = (1013, Value::Float(60.));
    let normal = render(vec![hdr.clone(), lift.clone()]);
    let white4 = render(vec![hdr, lift, (66, Value::Float(400.))]);
    let white = 4_f32.powf(1. / 2.4);
    for x in 0..2 {
        let c = input.get(x, 0)[0];
        assert!((normal.get(x, 0)[0] - (c + 0.15 * (1. - c))).abs() < 0.0001);
        assert!((white4.get(x, 0)[0] - (c + 0.15 * (white - c))).abs() < 0.0001);
    }
}

#[test]
fn lumetri_sampled_white_uses_editable_sliders_and_preserves_alpha() {
    let Some(gpu) = context() else { return };
    let rect = IRect::from_size(2, 2);
    let sample = [0.6, 0.4, 0.2, 1.];
    let input = Pixels::new(rect, |_, _| [0.3, 0.2, 0.1, 0.5]);
    let [temp, tint] = bae_effects::lumetri_white_balance_settings(sample).unwrap();
    let params = vec![(7, Value::Float(temp)), (8, Value::Float(tint))];
    let render = |values| run(&gpu, F32, builtin("ADBE Lumetri"), values, &input, rect, 1.);
    let output = render(params.clone());
    let [r, g, b, a] = output.get(0, 0);
    assert!((r - g).abs() < 0.0001 && (g - b).abs() < 0.0001);
    assert_eq!(a, 0.5);
    let mut imported = params;
    imported.push((94, Value::Color(sample)));
    assert_close(
        &render(imported),
        &output,
        rect,
        0.0001,
        "one correction after import",
    );
}

#[test]
fn sampled_lumetri_ranges_preserve_knots_and_grade_the_picked_hue() {
    use bae_effects::LumetriCurve;
    for (picker, id, center) in [
        (113, 42, 0.),
        (114, 106, 0.),
        (115, 108, 0.),
        (116, 110, 0.2126),
        // 1.0116 u² + 0.0603 uv + 1.0899 v² of its (blue, red) less luma.
        (117, 112, 0.843425),
    ] {
        let curve = LumetriCurve::from_param(picker).unwrap();
        assert_eq!(curve.id(), id);
        let added = curve.pick([1., 0., 0.], None);
        let knots = curve.points(Some(&added));
        assert_eq!(knots.len(), 3);
        assert!(knots.iter().any(|p| (p[0] - center).abs() < 1e-5));
        assert!(knots.iter().all(|p| p[1] == 0.));
        assert_eq!(curve.pick([1., 0., 0.], Some(&added)), added);
    }
    let Some(gpu) = context() else { return };
    let curve = LumetriCurve::from_param(113).unwrap();
    let mut knots = curve.points(Some(&curve.pick([1., 0., 0.], None)));
    knots[0][1] = -1.;
    let curve_value = LumetriCurve::value(&knots);
    let more = curve.pick([0., 1., 0.], Some(&curve_value));
    assert!(knots.iter().all(|p| curve.points(Some(&more)).contains(p)));
    let rect = IRect::new(0, 0, 2, 1);
    let input = Pixels::new(rect, |x, _| {
        if x == 0 {
            [0.5, 0., 0., 0.5]
        } else {
            [0., 0.5, 0., 0.5]
        }
    });
    let got = run(
        &gpu,
        Rgba32Float,
        builtin("ADBE Lumetri"),
        vec![(42, more)],
        &input,
        rect,
        1.,
    );
    let mut want = input.clone();
    let gray = 0.5 * 0.2126_f32.powf(1. / 2.4);
    want.data[0] = [gray, gray, gray, 0.5];
    assert_close(
        &got,
        &want,
        rect,
        0.0006,
        "red range wraps at the hue seam; green stays green",
    );
    let curve = LumetriCurve::from_param(114).unwrap();
    let orange = [1., 0.5, 0.];
    let mut knots = curve.points(Some(&curve.pick(orange, None)));
    let orange_x = 0.5_f64.powf(2.4) / 6.;
    knots
        .iter_mut()
        .find(|p| (p[0] - orange_x).abs() < 1e-7)
        .unwrap()[1] = -2. / 3.;
    let input = Pixels::new(rect, |_, _| [0.5, 0.25, 0., 0.5]);
    let got = run(
        &gpu,
        Rgba32Float,
        builtin("ADBE Lumetri"),
        vec![(106, LumetriCurve::value(&knots))],
        &input,
        rect,
        1.,
    );
    // A third of a turn around the grey axis takes red to green and green to blue; the luma goes
    // back to the orange's.
    let shift = 0.5702 - (0.7152 + 0.5 * 0.0722);
    let want = [0., (1. + shift) * 0.5, (0.5 + shift) * 0.5, 0.5];
    assert_close(
        &got,
        &input.map(|_| want),
        rect,
        0.003,
        "the picked orange hue rotates by one third of a turn",
    );
}

#[test]
fn lumetri_secondary_curves_change_only_enabled_channels() {
    let Some(gpu) = context() else { return };
    let rect = IRect::new(0, 0, 3, 2);
    let input = test_image(rect).map(|_| [0.25, 0., 0., 0.5]);
    let gray = 0.25 * 0.2126_f32.powf(1. / 2.4);
    for (id, enable, amount, expected) in [
        // A third of a turn, with the red's luma; the red's luma more of each channel.
        (
            106,
            105,
            -2. / 3.,
            [0., 0.25 * (1. + 0.2126 - 0.7152), 0., 0.5],
        ),
        (
            108,
            107,
            1.,
            [0.25 * 1.2126, 0.25 * 0.2126, 0.25 * 0.2126, 0.5],
        ),
        (110, 109, -1., [gray, gray, gray, 0.5]),
        (112, 111, -1., [gray, gray, gray, 0.5]),
    ] {
        for enabled in [true, false] {
            let params = vec![
                (id, Value::FloatList(vec![0., 0., amount])),
                (enable, Value::Bool(enabled)),
            ];
            let got = run(
                &gpu,
                Rgba32Float,
                builtin("ADBE Lumetri"),
                params,
                &input,
                rect,
                1.,
            );
            let want = input.map(|p| if enabled { expected } else { p });
            assert_close(
                &got,
                &want,
                rect,
                0.0006,
                "Lumetri secondary curve and bypass",
            );
        }
    }
}

#[test]
fn lumetri_secondary_curves_sample_before_hue_and_luma_adjustments() {
    let Some(gpu) = context() else { return };
    let rect = IRect::from_size(1, 1);
    let input = Pixels::new(rect, |_, _| [0.5, 0., 0., 0.5]);
    let fx = builtin("ADBE Lumetri");
    let render = |values| run(&gpu, Rgba32Float, fx, values, &input, rect, 1.);
    let rotation = (106, Value::FloatList(vec![0., 0., -2. / 3.]));
    let brighter = (108, Value::FloatList(vec![0., 0., 1.]));
    let adjusted = render(vec![rotation.clone(), brighter.clone()]);
    // Red is below 0.25 in Rec.709 luma. Rotated, brighter green is near 0.71.
    // A ramp between those thresholds must leave the source red's saturation alone.
    let luma_sat = (110, Value::FloatList(vec![0., 0.25, 0., 0., 0.75, -1.]));
    let combined = render(vec![rotation, brighter, luma_sat]);
    assert!(adjusted.get(0, 0)[1] > 0.4);
    assert_close(&combined, &adjusted, rect, 0.0001, "secondary input luma");
}

/// The five curves alone and together, as After Effects 26.2.1 draws them
/// (8 bits; the points were put into a project's data).
#[test]
fn lumetri_secondary_curves_are_aes() {
    const COLOURS: [[u8; 3]; 6] = [
        [166, 166, 44],
        [67, 122, 222],
        [144, 166, 11],
        [111, 44, 166],
        [111, 188, 144],
        [111, 111, 100],
    ];
    #[rustfmt::skip]
    const AES: [(&[u32], [[u8; 3]; 6]); 9] = [
        (&[42], [[165, 165, 100], [41, 121, 235], [145, 165, 61], [113, 40, 170], [35, 195, 126], [111, 111, 103]]),
        (&[106], [[225, 144, 85], [173, 88, 245], [219, 140, 51], [155, 36, 119], [110, 188, 150], [116, 109, 104]]),
        (&[108], [[164, 164, 42], [59, 114, 214], [133, 155, 0], [122, 55, 177], [68, 145, 101], [111, 111, 100]]),
        (&[110], [[165, 165, 102], [83, 123, 209], [148, 163, 95], [115, 33, 174], [134, 184, 153], [111, 111, 102]]),
        (&[112], [[164, 164, 111], [96, 123, 193], [149, 163, 103], [102, 62, 143], [116, 187, 146], [111, 111, 98]]),
        (&[42, 106, 108], [[194, 151, 119], [165, 71, 255], [184, 137, 74], [169, 42, 130], [0, 154, 100], [114, 109, 105]]),
        (&[42, 110, 112], [[163, 163, 139], [96, 123, 192], [152, 160, 127], [105, 56, 153], [113, 188, 145], [111, 111, 103]]),
        (&[106, 108, 110], [[193, 151, 120], [161, 88, 216], [169, 141, 98], [173, 34, 127], [90, 141, 115], [115, 109, 104]]),
        (&[42, 106, 108, 110, 112], [[173, 157, 146], [154, 95, 192], [161, 149, 127], [154, 61, 130], [69, 144, 108], [114, 109, 105]]),
    ];
    let Some(gpu) = context() else { return };
    let points = |id: u32| match id {
        42 => vec![0., 0.1, -0.4, 0., 0.4, 0.5, 0., 0.7, 0.1],
        106 => vec![0., 0.2, 0.2, 0., 0.6, -0.3],
        108 => vec![0., 0.05, 0.1, 0., 0.5, -0.3, 0., 0.8, 0.25],
        110 => vec![0., 0.1, 0.3, 0., 0.6, -0.3],
        _ => vec![0., 0.05, 0.2, 0., 0.5, -0.4, 0., 0.9, 0.3],
    };
    let rect = IRect::from_size(COLOURS.len() as u32, 1);
    let picture = |colours: &[[u8; 3]; 6]| {
        Pixels::new(rect, |x, _| {
            let [r, g, b] = colours[x as usize].map(|v| f32::from(v) / 255.);
            [r, g, b, 1.]
        })
    };
    let input = picture(&COLOURS);
    for (curves, aes) in AES {
        let params = curves.iter().map(|&id| (id, Value::FloatList(points(id))));
        let fx = builtin("ADBE Lumetri");
        let got = run(&gpu, Rgba32Float, fx, params.collect(), &input, rect, 1.);
        // (AE's are cut to 0 to 255.)
        let got = got.map(|p| p.map(|v| v.clamp(0., 1.)));
        assert_close(
            &got,
            &picture(&aes),
            rect,
            1.6 / 255.,
            &format!("{curves:?}"),
        );
    }
}

#[test]
fn lumetri_add_and_remove_update_the_rendered_key_across_red() {
    let Some(gpu) = context() else { return };
    let fx = builtin("ADBE Lumetri");
    let colors = [[1., 0., 0.2, 1.], [1., 0.5, 0., 1.], [0., 1., 0., 1.]];
    let rect = IRect::from_size(3, 1);
    let input = Pixels::new(rect, |x, _| colors[x as usize].map(|v| v as f32));
    let mut params =
        std::collections::BTreeMap::from([(74, Value::Bool(true)), (75, Value::Int(3))]);
    for (id, sample, expected) in [
        (70, 0, [1., 0., 0.]),
        (71, 1, [1., 1., 0.]),
        (72, 1, [1., 0., 0.]),
        (70, 1, [0., 1., 0.]),
        (72, 1, [0., 0., 0.]),
        (71, 0, [1., 0., 0.]),
    ] {
        let edits =
            bae_effects::lumetri_key_edits(id, colors[sample], |id| params.get(&id).cloned());
        params.extend(edits);
        let mask = run(
            &gpu,
            F32,
            fx,
            params.iter().map(|(&id, v)| (id, v.clone())).collect(),
            &input,
            rect,
            1.,
        );
        for (x, weight) in expected.into_iter().enumerate() {
            assert!(
                (mask.get(x as i32, 0)[0] - weight).abs() < 0.001,
                "picker {id}, sample {x}: {:?}",
                mask.get(x as i32, 0)
            );
        }
    }
}

#[test]
fn lumetri_mask_refinement_and_sharpen_match_full_frame_on_a_tile() {
    let Some(gpu) = context() else { return };
    let rect = IRect::new(-11, 6, 89, 58);
    let roi = IRect::new(12, 17, 54, 35);
    let input = test_image(rect);
    let fx = builtin("ADBE Lumetri");
    let params = vec![
        (11, Value::Float(-0.5)),
        (29, Value::Float(-67.)),
        (70, Value::Color([0.4, 0.6, 0.5, 1.])),
        (1007, Value::Float(80.)),
        (1008, Value::Float(80.)),
        (81, Value::Float(40.)),
        (82, Value::Float(5.)),
        (89, Value::Float(50.)),
        (90, Value::Float(45.)),
        (51, Value::Float(-2.)),
    ];
    let full = run(&gpu, Rgba32Float, fx, params.clone(), &input, rect, 1.);
    let tile = run(&gpu, Rgba32Float, fx, params, &input, roi, 1.);
    assert_close(&tile, &full, roi, 0.0001, "Lumetri tile");
}

#[test]
fn full_layer_histogram_is_stable_across_tiles() {
    let Some(gpu) = context() else { return };
    let rect = IRect::new(-7, 3, 92, 54);
    let roi = IRect::new(5, 10, 50, 32);
    let input = Pixels::new(rect, |x, y| {
        let f = (x + 7) as f32 / 100.;
        let a = if y < 10 { 0. } else { 0.5 };
        [
            (0.1 + 0.6 * f) * a,
            (0.2 + 0.6 * f) * a,
            (0.15 + 0.35 * f) * a,
            a,
        ]
    });
    for name in [
        "ADBE AutoLevels",
        "ADBE AutoContrast",
        "ADBE AutoColor",
        "ADBE Equalize",
    ] {
        let fx = builtin(name);
        let full = run(&gpu, Rgba32Float, fx, vec![], &input, rect, 1.);
        let tile = run(&gpu, Rgba32Float, fx, vec![], &input, roi, 1.);
        assert_close(&tile, &full, roi, 1e-6, name);
        assert!(max_diff(&full, &input, rect).0 > 0.05, "{name}");
        assert_eq!(full.get(15, 5), [0.; 4]);
        assert_eq!(full.get(15, 25)[3], 0.5);
    }
}

#[test]
fn snap_neutral_uses_the_bottom_right_of_complete_areas() {
    let Some(gpu) = context() else { return };
    let rect = IRect::from_size(128, 64);
    let fx = builtin("ADBE AutoColor");
    for spacing in [4, 16] {
        let input = Pixels::new(rect, |x, y| {
            let rgb = if y < 6 {
                [0, 0, 0]
            } else if y < 12 {
                [255, 255, 255]
            } else if y >= 16 && x % spacing < 2 && y % spacing < 2 {
                if x % spacing == 1 && y % spacing == 1 {
                    [143, 114, 126]
                } else {
                    [130, 137, 117]
                }
            } else {
                [240, 25, 235]
            };
            [
                rgb[0] as f32 / 255.,
                rgb[1] as f32 / 255.,
                rgb[2] as f32 / 255.,
                1.,
            ]
        });
        let render = |snap| {
            run(
                &gpu,
                Rgba32Float,
                fx,
                vec![
                    (3, Value::Float(0.)),
                    (4, Value::Float(0.)),
                    (5, Value::Bool(snap)),
                ],
                &input,
                rect,
                1.,
            )
        };
        let on = render(true);
        if spacing == 16 {
            assert_close(&on, &render(false), rect, 1e-6, "under one percent");
        } else {
            let [r, g, b, _] = on.get(1, 17);
            assert!(r.max(g).max(b) - r.min(g).min(b) < 2. / 255.);
            let [r, g, _, _] = on.get(0, 16);
            assert!((r - g).abs() > 15. / 255.);
        }
    }
}

#[test]
fn wheel_uses_custom_stops_and_phase_wraps() {
    let Some(gpu) = context() else { return };
    let rect = IRect::from_size(8, 4);
    let input = Pixels::new(rect, |_, _| [0.25, 0.25, 0.25, 1.0]);
    let render = |angle| {
        run(
            &gpu,
            Rgba32Float,
            builtin("APC Colorama"),
            vec![
                (2, Value::Int(2)),
                (8, Value::Float(angle)),
                (
                    12,
                    Value::Bytes(b"[[0,1,0,0,1],[0.5,0,0,1,1]]".to_vec().into()),
                ),
            ],
            &input,
            rect,
            1.,
        )
    };
    let a = render(0.);
    assert_close(&a, &render(360.), rect, 1e-6, "phase wraps");
    assert_close(
        &a,
        &Pixels::new(rect, |_, _| [0.5, 0., 0.5, 1.]),
        rect,
        0.006,
        "interpolated custom wheel",
    );
}

#[test]
fn colorama_reads_phase_and_mask_from_a_hidden_layer() {
    use bae_model::PrimPath;
    use bae_render::{LayerContent, RenderComp, RenderLayer, RenderRequest, Renderer};

    let Some(gpu) = context() else { return };
    let mut comp = RenderComp::new(PrimPath::new("/comps/main").unwrap(), 8, 8);
    let solid = |name: &str, color| {
        RenderLayer::new(
            PrimPath::new(&format!("/comps/main/layers/{name}")).unwrap(),
            LayerContent::Solid {
                color,
                width: 8,
                height: 8,
            },
        )
    };
    let mut layer = solid("a", [0.0, 0.0, 0.0, 1.0]);
    let mut control = solid("control", [0.25, 0.0, 0.0, 0.5]);
    control.visible = false;
    layer.effects.push(instance(
        "APC Colorama",
        vec![
            (2, Value::Int(10)),
            (4, Value::PrimRef(control.path.clone())),
            (6, Value::Int(2)),
            (28, Value::PrimRef(control.path.clone())),
            (30, Value::Int(3)),
            (32, Value::Bool(false)),
        ],
    ));
    comp.layers = vec![layer, control];
    let mut renderer = Renderer::new(gpu.clone());
    bae_effects::register(
        &mut bae_model::EffectRegistry::new(),
        renderer.effects_mut(),
    );
    let frame = renderer
        .render_frame(&comp, &RenderRequest::full())
        .unwrap();
    let image = bae_gpu::transfer::read_texture(&gpu, &frame.image.texture).unwrap();
    for (channel, expected) in image
        .pixel(4, 4)
        .as_chunks::<2>()
        .0
        .iter()
        .zip([0.25, 0.5, 0.0, 0.5])
    {
        let actual = half::f16::from_le_bytes(*channel).to_f32();
        assert!((actual - expected).abs() < 0.01, "{actual} vs {expected}");
    }
}

#[test]
fn legacy_corrections_clip_straight_hdr_before_premultiplying() {
    let Some(gpu) = context() else { return };
    let rect = IRect::from_size(3, 2);
    let input = Pixels::new(rect, |_, _| [-0.25, 0.75, 0.25, 0.5]);
    let expected = Pixels::new(rect, |_, _| [0.0, 0.5, 0.25, 0.5]);
    for name in [
        "ADBE Gamma/Pedestal/Gain2",
        "ADBE Leave Color",
        "ADBE SelectiveColor",
    ] {
        let actual = run(&gpu, Rgba32Float, builtin(name), vec![], &input, rect, 1.);
        assert_close(&actual, &expected, rect, 1e-5, name);
    }
    for (name, id, value) in [
        ("APC Colorama", 36, 100.),
        ("ADBE AutoLevels", 5, 100.),
        ("ADBE AutoContrast", 5, 100.),
        ("ADBE AutoColor", 6, 100.),
        ("ADBE Equalize", 2, 0.),
    ] {
        let original = run(
            &gpu,
            Rgba32Float,
            builtin(name),
            vec![(id, Value::Float(value))],
            &input,
            rect,
            1.,
        );
        assert_close(&original, &expected, rect, 0.005, name);
    }
    let overwhite = Pixels::new(rect, |_, _| [0.75, 0.75, 0.75, 0.5]);
    let white = Pixels::new(rect, |_, _| [0.5; 4]);
    let actual = run(
        &gpu,
        Rgba32Float,
        builtin("ADBE Broadcast Colors"),
        vec![],
        &overwhite,
        rect,
        1.,
    );
    assert_close(&actual, &white, rect, 1e-5, "broadcast white");
}

#[test]
fn cineon_reuses_the_pass_with_the_current_white_point() {
    let Some(gpu) = context() else { return };
    let rect = IRect::from_size(1, 1);
    let input = Pixels::new(rect, |_, _| [1.; 4]);
    let cineon = builtin("ADBE Cineon Converter2");
    for white in [500., 800., 500.] {
        let out = run(
            &gpu,
            F32,
            cineon,
            vec![
                (1, Value::Int(1)),
                (4, Value::Float(white)),
                (8, Value::Float(0.)),
                (9, Value::Float(1.)),
            ],
            &input,
            rect,
            1.,
        );
        let expected = white as f32 / 1023.;
        assert!((out.get(0, 0)[0] - expected).abs() < 0.0001);
    }
}

#[test]
fn ocio_file_and_cdl_apply_embedded_grades_on_gpu() {
    let Some(gpu) = context() else {
        return;
    };
    let rect = IRect::from_size(4, 4);
    let pixels = Pixels::new(rect, |_, _| [0.15, 0.1, 0.05, 0.5]);
    let cdl =
        b"test.cc\0<ColorCorrection><SOPNode><Slope>2 1 1</Slope></SOPNode></ColorCorrection>"
            .to_vec();
    let cube = b"test.cube\0LUT_1D_SIZE 2\n0 0 0\n2 1 1\n".to_vec();
    for (name, id, bytes) in [
        ("ADBE OCIO CDL Transform", 6, cdl),
        ("ADBE OCIO FILE Transform", 5, cube),
    ] {
        let out = run(
            &gpu,
            F32,
            builtin(name),
            vec![(id, Value::Bytes(bytes.into()))],
            &pixels,
            rect,
            1.,
        );
        for (actual, expected) in out.get(2, 2).into_iter().zip([0.3, 0.1, 0.05, 0.5]) {
            assert!((actual - expected).abs() < 0.0001, "{name}: {actual}");
        }
    }
}

#[test]
fn three_way_preserves_alpha_and_limits_saturation_to_the_selected_range() {
    let Some(gpu) = context() else { return };
    let rect = IRect::from_size(12, 7);
    let input = Pixels::new(rect, |x, _| {
        if x < 6 {
            [0.1, 0.05, 0., 0.5]
        } else {
            [0.5, 0.45, 0.4, 0.5]
        }
    });
    let fx = builtin("ADBE Three-Way Color Corrector");
    let neutral = run(&gpu, Rgba32Float, fx, vec![], &input, rect, 1.);
    assert_close(&neutral, &input, rect, 0.00001, "neutral correction");
    let changed = run(
        &gpu,
        Rgba32Float,
        fx,
        vec![(41, Value::Float(0.))],
        &input,
        rect,
        1.,
    );
    assert!(
        (changed.data[0][0] - changed.data[0][2]).abs() < 0.00001,
        "shadow pixel {:?}",
        changed.data[0]
    );
    assert_eq!(changed.data[0][3], 0.5);
    assert_close(
        &changed,
        &input,
        IRect::new(6, 0, 12, 7),
        0.00001,
        "highlights",
    );
}

/// The smallest Gamma takes light past every number a pixel can hold: what
/// comes out is still one, on clear pixels too, and black is the black point.
#[test]
fn cineon_stays_a_number_at_the_smallest_gamma() {
    let Some(gpu) = context() else { return };
    let rect = IRect::from_size(6, 1);
    let image = Pixels::new(rect, |x, _| match x {
        0 => [0., 0., 0., 1.],
        1 => [1., 1., 1., 1.],
        2 => [0.5, 0.25, 0.9, 1.],
        3 => [0.3, 0.1, 0.2, 0.5],
        4 => [4., 2., 0.001, 1.],
        _ => [0.; 4],
    });
    let fx = builtin("ADBE Cineon Converter2");
    for kind in 1..=3 {
        for (black, white) in [(95., 685.), (95., 193.), (0., 1023.), (900., 100.)] {
            for rolloff in [0., 20., 150.] {
                let params = vec![
                    (1, Value::Int(kind)),
                    (2, Value::Float(black)),
                    (4, Value::Float(white)),
                    (6, Value::Float(0.01)),
                    (7, Value::Float(rolloff)),
                ];
                for format in [F32, bae_gpu::wgpu::TextureFormat::Rgba16Float] {
                    let out = run(&gpu, format, fx, params.clone(), &image, rect, 1.);
                    let ok = out.data.iter().flatten().all(|v| v.is_finite());
                    let at = format!("{kind} {black}..{white} {rolloff} {format:?}");
                    assert!(ok, "{at}: {:?}", out.data);
                    if kind == 1 && black < white {
                        let got = out.get(0, 0)[0] * 1023.;
                        assert!((got - black as f32).abs() < 0.5, "{at}: {got}");
                    }
                }
            }
        }
    }
}

/// AE 26.2.1's own values on a gray ramp (255ths, cut off to whole ones).
#[test]
fn cineon_converts_as_ae() {
    let Some(gpu) = context() else { return };
    let levels = [51, 85, 119, 136, 153, 187, 221, 255];
    let rect = IRect::from_size(levels.len() as u32, 1);
    let input = Pixels::new(rect, |x, _| {
        let v = levels[x as usize] as f32 / 255.;
        [v, v, v, 1.]
    });
    let fx = builtin("ADBE Cineon Converter2");
    let check = |kind: i64, values: &[(u32, f64)], ae: &[i32]| {
        let mut params = vec![(1, Value::Int(kind))];
        params.extend(values.iter().map(|(id, v)| (*id, Value::Float(*v))));
        let out = run(&gpu, F32, fx, params, &input, rect, 1.);
        for (x, want) in ae.iter().enumerate() {
            let got = out.get(x as i32, 0)[1].clamp(0., 1.) * 255.;
            let off = (got - *want as f32).abs();
            assert!(
                off < 2.1,
                "{kind} {values:?} at {}: {got}, {want}",
                levels[x]
            );
        }
    };
    check(1, &[], &[95, 117, 133, 139, 145, 155, 164, 171]);
    // White itself is 254 in AE; the bend here ends lower.
    check(1, &[(7, 100.)], &[95, 117, 133, 139, 145, 161, 184]);
    check(2, &[], &[12, 39, 88, 127, 180, 255, 255, 255]);
    check(2, &[(7, 0.)], &[12, 39, 88, 127, 180, 255, 255, 255]);
    check(2, &[(7, 50.)], &[12, 39, 88, 127, 180, 249, 255, 255]);
    check(2, &[(8, 0.1)], &[36, 60, 105, 140, 188, 255, 255, 255]);
    let plain = [(2, 0.), (4, 1023.)];
    check(3, &[plain[0], plain[1], (6, 1.)], &levels);
    check(
        3,
        &[plain[0], plain[1], (6, 0.6)],
        &[17, 41, 72, 89, 109, 152, 201, 255],
    );
}

/// Color Profile Converter: a picture goes through every profile of the menu and comes back.
#[test]
fn every_colour_profile_is_drawn_and_goes_back() {
    let Some(gpu) = context() else { return };
    let rect = IRect::new(0, 0, 24, 8);
    let ramp = |x: i32, step: i32| ((x * step) % 24) as f32 / 24.0 * 0.9 + 0.05;
    let input = Pixels::new(rect, |x, _| [ramp(x, 1), ramp(x, 5), ramp(x, 7), 1.0]);
    let fx = builtin("ADBE ProfileToProfile");
    let def = fx.def();
    let menu = |id: u32| match &def.param(id).unwrap().kind {
        ParamKind::Popup { options } => options.clone(),
        other => panic!("{other:?}"),
    };
    let (inputs, outputs) = (menu(1), menu(3));
    let place = |menu: &[String], name: &str| menu.iter().position(|o| o == name).unwrap() as i64;
    let srgb = "sRGB IEC61966-2.1";
    let convert = |from: i64, to: i64, image: &Pixels| {
        let choice = |id, i| (id, Value::Int(i + 1));
        let params = vec![choice(1, from), choice(3, to)];
        run(&gpu, Rgba32Float, fx, params, image, rect, 1.0)
    };
    let mut drawn = 0;
    for (to, name) in outputs.iter().enumerate() {
        let from = inputs.iter().position(|o| o == name);
        let same = ["(-", "Project Working Space", "Embedded"].contains(&name.as_str())
            || name.starts_with("sRGB")
            || name == "* wsRGB";
        if same || name.ends_with("(not available)") {
            continue;
        }
        let Some(from) = from else { continue };
        let there = convert(place(&inputs, srgb), to as i64, &input);
        assert!(max_diff(&there, &input, rect).0 > 0.004, "{name}: nothing");
        let back = convert(from as i64, place(&outputs, srgb), &there);
        assert_close(&back, &input, rect, 0.002 * tolerance_scale(&gpu), name);
        drawn += 1;
    }
    assert!(drawn > 70, "{drawn}");
}

/// PS Arbitrary Map as After Effects 26.2.1 draws it: every channel's own map, then the one of
/// all three colours, at the level the phase brings.
#[test]
fn ps_arbitrary_map_turns_and_changes_levels_as_ae_does() {
    let Some(gpu) = context() else {
        return;
    };
    let mut amp: Vec<u8> = (0..5).flat_map(|_| 0..=255).collect();
    for level in 0..256_usize {
        amp[level] = 255 - level as u8;
        amp[256 + level] = (level * level / 255) as u8;
        amp[4 * 256 + level] = (level + 60).min(255) as u8;
    }
    let maps = bae_effects::CurveSettings::from_amp(&amp).unwrap();
    let rect = IRect::new(0, 0, 4, 1);
    let levels = [0., 100., 224., 255.].map(|v| v / 255.);
    let input = Pixels::new(rect, |x, _| {
        let v = levels[x as usize];
        [v, v, v, 1.]
    });
    let draw = |params: Vec<(u32, Value)>| {
        let fx = builtin("ADBE PS Arbitrary Map");
        let out = run_depth(&gpu, F16, fx, params, &input, rect, 1., false);
        [0, 1, 2, 3].map(|x| out.get(x, 0).map(|v| (v * 255.).round() as i32))
    };
    // Only the phase, below zero too.
    let [a, b, c, d] = draw(vec![(1, Value::Float(45.))]);
    assert_eq!([a[0], b[0], c[0], d[0]], [32, 132, 0, 31]);
    let [a, b, ..] = draw(vec![(1, Value::Float(-30.))]);
    assert_eq!([a[0], b[0]], [235, 78]);
    // Red has a map of its own, all three have one, and so has alpha.
    let all = draw(vec![(1, Value::Float(45.)), (3, maps.to_value())]);
    assert_eq!(all[1], [187, 123, 123, 255]);
}
