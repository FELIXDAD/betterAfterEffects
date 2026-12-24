//! Legacy effect schemas come from the AE inventory; rendering uses the modern pipelines.
mod common;
use bae_effects::get;
use bae_model::{ParamKind, Value};
use bae_render::IRect;
use common::{F16, F32, Pixels, assert_close, context, run, run_depth};
use serde_json::Value as Json;

const COLOR: &[&str] = &[
    "ADBE Brightness & Contrast",
    "ADBE Alpha Levels2",
    "ADBE Alpha Levels3",
    "ADBE Easy Levels",
    "ADBE Pro Levels",
    "ADBE Exposure",
    "ADBE Photo Filter",
];

#[test]
fn color_aliases_match_the_legacy_reference() {
    check_schemas(COLOR);
}
#[test]
fn spatial_aliases_match_the_legacy_reference() {
    check_schemas(&[
        "ADBE Fast Blur",
        "ADBE Geometry",
        "ADBE Unsharp Mask",
        "ADBE Set Matte2",
        "ADBE PSL Solid Fill",
        "ADBE Spill Suppressor",
    ]);
}

#[test]
fn fast_blur_maps_direction_and_edges_to_box_blur() {
    let Some(gpu) = context() else { return };
    let rect = IRect::from_size(8, 6);
    let input = Pixels::new(rect, |x, y| {
        [u8::from(x == 3) as f32, 0., u8::from(y == 3) as f32, 1.]
    });
    for repeat in [false, true] {
        let legacy = vec![
            (1, Value::Float(2.)),
            (2, Value::Int(2)),
            (3, Value::Bool(repeat)),
        ];
        // Two boxes this wide are AE's Blurriness 2.
        let modern = vec![
            (1, Value::Float(0.805)),
            (2, Value::Int(2)),
            (3, Value::Int(2)),
            (4, Value::Bool(repeat)),
        ];
        let a = run(
            &gpu,
            F32,
            get("ADBE Fast Blur").unwrap(),
            legacy,
            &input,
            rect,
            1.,
        );
        let b = run(
            &gpu,
            F32,
            get("ADBE Box Blur2").unwrap(),
            modern,
            &input,
            rect,
            1.,
        );
        assert_close(&a, &b, rect, 0.00001, "Fast Blur");
    }
}

fn check_schemas(names: &[&str]) {
    let hidden: Json = serde_json::from_str(include_str!(
        "../../../docs/reference/ae/effects/obsolete-hidden.json"
    ))
    .unwrap();
    let visible: Json = serde_json::from_str(include_str!(
        "../../../docs/reference/ae/effects/obsolete.json"
    ))
    .unwrap();
    let mut errors = Vec::new();
    for &name in names {
        let fx = get(name).unwrap_or_else(|| panic!("missing {name}"));
        let data = [&hidden, &visible]
            .into_iter()
            .flat_map(|j| j["effects"].as_array().unwrap())
            .find(|e| e["matchName"] == name)
            .unwrap();
        assert!(fx.info.obsolete);
        assert_eq!(fx.info.name_zh, data["displayName"].as_str().unwrap());
        let props = data["properties"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|p| p["matchName"] != "ADBE Effect Built In Params");
        let params = fx.def().params.iter().filter(|p| p.match_name.is_some());
        assert_eq!(params.clone().count(), props.clone().count(), "{name}");
        for (param, prop) in params.zip(props) {
            let raw = prop["matchName"].as_str().unwrap();
            if param.match_name.as_deref() != Some(raw) {
                errors.push(format!("{raw}: disk order, got {:?}", param.match_name));
                continue;
            }
            if fx.info.param_name_zh(param.id) != prop["name"].as_str() {
                errors.push(format!(
                    "{raw}: label {:?} expected {}",
                    fx.info.param_name_zh(param.id),
                    prop["name"]
                ));
            }
            let value = &prop["defaultValue"];
            let ok = match &param.default {
                Some(Value::Float(x)) => Some(*x) == value.as_f64(),
                Some(Value::Int(x)) => Some(*x) == value.as_i64(),
                Some(Value::Bool(x)) => Some(i64::from(*x)) == value.as_i64(),
                Some(Value::Vec2(x)) => value
                    .as_array()
                    .is_some_and(|v| v.iter().map(Json::as_f64).eq(x.iter().copied().map(Some))),
                Some(Value::Color(x)) => value
                    .as_array()
                    .is_some_and(|v| v.iter().map(Json::as_f64).eq(x.iter().copied().map(Some))),
                None => value.is_null() || matches!(param.kind, ParamKind::Layer | ParamKind::Path),
                // AE reports no default for custom data; BAE's numeric data
                // (Levels' settings) starts at its own.
                Some(Value::FloatList(_)) => {
                    value.is_null() && param.kind == ParamKind::ArbitraryData
                }
                _ => false,
            };
            if !ok {
                errors.push(format!(
                    "{raw}: default {:?}, expected {value}",
                    param.default
                ));
            }
            if let ParamKind::Slider {
                valid_min,
                valid_max,
                ..
            } = param.kind
                && (Some(valid_min) != prop["minValue"].as_f64()
                    || Some(valid_max) != prop["maxValue"].as_f64())
            {
                errors.push(format!(
                    "{raw}: range {valid_min}..{valid_max}, expected {}..{}",
                    prop["minValue"], prop["maxValue"]
                ));
            }
            if let Some(opts) = prop["dropdownOptions"].as_array() {
                let actual = fx
                    .info
                    .param_options_zh
                    .iter()
                    .find(|(i, _)| *i == param.id)
                    .map(|(_, opts)| opts.as_slice());
                let english = match &param.kind {
                    ParamKind::Popup { options } => Some(options.as_slice()),
                    _ => None,
                };
                let actual = actual.or(english).unwrap_or_default();
                if !actual
                    .iter()
                    .map(String::as_str)
                    .eq(opts.iter().map(|s| s.as_str().unwrap()))
                {
                    errors.push(format!("{raw}: popup choices differ"));
                }
            }
        }
    }
    assert!(errors.is_empty(), "{}", errors.join("\n"));
}

#[test]
fn alpha_levels_converts_8bit_controls_and_brightness_selects_legacy_mode() {
    let Some(gpu) = context() else { return };
    let rect = IRect::from_size(8, 4);
    let input = Pixels::new(rect, |x, _| {
        let alpha = (x + 1) as f32 / 8.;
        [0.4 * alpha, 0.2 * alpha, 0.1 * alpha, alpha]
    });
    for (old, old_params, new, new_params) in [
        (
            "ADBE Alpha Levels2",
            vec![(2, Value::Float(204.))],
            "ADBE Easy Levels2",
            vec![
                (1, Value::Int(5)),
                (4, Value::Float(0.8)),
                (8, Value::Int(1)),
                (9, Value::Int(1)),
            ],
        ),
        (
            "ADBE Exposure",
            vec![(3, Value::Float(1.)), (5, Value::Float(0.5))],
            "ADBE Exposure2",
            vec![(3, Value::Float(1.)), (5, Value::Float(2.))],
        ),
    ] {
        let got = run(&gpu, F32, get(old).unwrap(), old_params, &input, rect, 1.);
        let expected = run(&gpu, F32, get(new).unwrap(), new_params, &input, rect, 1.);
        assert_close(&got, &expected, rect, 0.00001, old);
    }
}

/// An effect, its values, and the levels AE gives nine greys.
type Greys<'a> = (&'a str, &'a [(u32, f64)], [f32; 9]);

/// Levels of AE 26.2.1 at 8 bpc, on the greys 0, 32, 64, 96, 128, 160, 192, 224
/// and 255 (Mercury Metal).
#[test]
fn old_colour_effects_give_the_levels_of_ae() {
    let Some(gpu) = context() else { return };
    let greys = [0., 32., 64., 96., 128., 160., 192., 224., 255.];
    let rect = IRect::from_size(greys.len() as u32, 1);
    let input = Pixels::new(rect, |x, _| {
        let v = greys[x as usize] / 255.;
        [v, v, v, 1.]
    });
    let contrast = "ADBE Brightness & Contrast";
    let (balance, exposure) = ("ADBE Color Balance", "ADBE Exposure");
    #[rustfmt::skip]
    let cases: [Greys<'_>; 13] = [
        (contrast, &[(1, 30.)], [76., 108., 140., 172., 204., 236., 255., 255., 255.]),
        (contrast, &[(1, -60.)], [0., 0., 0., 0., 0., 7., 39., 71., 102.]),
        (contrast, &[(2, 50.)], [0., 0., 0., 64., 128., 192., 255., 255., 255.]),
        (contrast, &[(2, -50.)], [63., 79., 95., 111., 127., 143., 159., 175., 191.]),
        (contrast, &[(1, 30.), (2, 50.)], [0., 13., 77., 141., 205., 255., 255., 255., 255.]),
        (contrast, &[(1, -50.), (2, -50.)], [0., 0., 0., 0., 0., 16., 32., 48., 63.]),
        (balance, &[(1, 20.)], [51., 83., 115., 147., 179., 211., 243., 255., 255.]),
        (balance, &[(1, -50.)], [0., 0., 0., 0., 0., 32., 64., 96., 127.]),
        (exposure, &[(3, 1.)], [0., 43., 85., 128., 171., 214., 255., 255., 255.]),
        (exposure, &[(4, 0.1)], [98., 100., 111., 129., 153., 179., 207., 236., 255.]),
        (exposure, &[(5, 0.5)], [0., 90., 128., 156., 181., 202., 221., 239., 255.]),
        (exposure, &[(5, 2.)], [0., 4., 16., 36., 64., 100., 145., 197., 255.]),
        (exposure, &[(3, 1.), (4, 0.05), (5, 1.5), (22, 1.)], [3., 42., 105., 183., 255., 255., 255., 255., 255.]),
    ];
    for (name, params, ae) in cases {
        let values = params.iter().map(|&(id, v)| {
            let on = id == 22;
            (
                id,
                if on {
                    Value::Bool(true)
                } else {
                    Value::Float(v)
                },
            )
        });
        let fx = get(name).unwrap();
        let out = run_depth(&gpu, F16, fx, values.collect(), &input, rect, 1., false);
        for (x, ae) in ae.into_iter().enumerate() {
            let got = out.get(x as i32, 0)[0] * 255.;
            assert!(
                (got - ae).abs() < 1.1,
                "{name} {params:?} of {}: {got}, AE {ae}",
                greys[x]
            );
        }
    }
}

#[test]
fn noise_and_utility_aliases_and_targets_are_registered() {
    for (old, modern) in [
        ("ADBE Noise", "ADBE Noise2"),
        ("ADBE Noise Alpha", "ADBE Noise Alpha2"),
        ("ADBE Noise HLS", "ADBE Noise HLS2"),
        ("ADBE Noise HLS Auto", "ADBE Noise HLS Auto2"),
        ("ADBE Cineon Converter", "ADBE Cineon Converter2"),
        ("CC Composite", "CS Composite"),
    ] {
        get(modern).unwrap_or_else(|| panic!("missing {modern}"));
        check_schemas(&[old]);
    }
}

#[test]
fn legacy_composite_reads_its_own_source() {
    let fx = get("CC Composite").unwrap();
    let instance = common::instance("CC Composite", vec![]);
    let params = bae_render::EffectParams::new(&instance);
    let dependencies = fx.effect().layer_dependencies(&params);
    assert_eq!(dependencies.len(), 1);
    assert_eq!(
        dependencies[0].layer,
        instance.path.parent().unwrap().parent().unwrap()
    );
    assert_eq!(
        dependencies[0].stage,
        bae_render::effect::LayerStage::Source
    );
}

#[test]
fn cineon_legacy_modes_use_the_modern_conversion_directions() {
    let old = get("ADBE Cineon Converter").unwrap();
    let modern = get("ADBE Cineon Converter2").unwrap();
    let Some(gpu) = context() else { return };
    let rect = IRect::from_size(7, 1);
    let input = Pixels::new(rect, |x, _| [x as f32 / 7., 0.35, 0.75, 1.]);
    for (legacy, direction) in [(1, 2), (2, 1), (3, 2), (4, 3), (5, 2), (6, 3)] {
        let a = run(
            &gpu,
            F32,
            old,
            vec![(1, Value::Int(legacy))],
            &input,
            rect,
            1.,
        );
        let b = run(
            &gpu,
            F32,
            modern,
            vec![(1, Value::Int(direction))],
            &input,
            rect,
            1.,
        );
        assert_close(&a, &b, rect, 0.00001, "Cineon");
    }
}

#[test]
fn the_planner_resolves_an_alias_to_its_target_once() {
    let fx = get("ADBE Exposure").unwrap().effect();
    let old = common::instance("ADBE Exposure", vec![(5, Value::Float(0.5))]);
    let (target, mapped) = fx.resolve_alias(&old).expect("alias");
    assert_eq!(target.def().match_name, "ADBE Exposure2");
    assert_eq!(mapped.effect, "ADBE Exposure2");
    assert!(mapped.params.contains(&(5, Value::Float(2.))));
    assert!(
        get("ADBE Exposure2")
            .unwrap()
            .effect()
            .resolve_alias(&old)
            .is_none()
    );
}

#[test]
fn legacy_keys_thin_and_feather_the_modern_matte() {
    let Some(gpu) = context() else { return };
    let rect = IRect::from_size(40, 17);
    let input = Pixels::new(rect, |x, _| {
        if x < 20 {
            [0., 0., 1., 1.]
        } else {
            [1., 0., 0., 1.]
        }
    });
    let fx = get("ADBE Color Key").unwrap();
    let hard = run(&gpu, F32, fx, vec![], &input, rect, 1.);
    let soft = run(
        &gpu,
        F32,
        fx,
        vec![(3, Value::Float(2.)), (4, Value::Float(4.))],
        &input,
        rect,
        1.,
    );
    let edge = 8 * 40 + 20;
    assert_eq!(hard.data[edge - 1][3], 0.);
    assert_eq!(hard.data[edge][3], 1.);
    assert!((0.01..0.5).contains(&soft.data[edge][3]));
    assert_eq!(soft.data[edge][0], soft.data[edge][3]);
}

/// Color Key takes what is within Color Tolerance of its colour, in red, green
/// and blue together, and Luma Key goes by 0.3, 0.59 and 0.11: all or nothing,
/// as AE 26.2.1, limits included. Above 8 bpc a step is 1 of 32768, so that a
/// colour can end up beside a limit that it is on at 8.
#[test]
fn old_keys_take_all_or_nothing() {
    let Some(gpu) = context() else { return };
    let color = |c: [i32; 3]| {
        let [r, g, b] = c.map(|v| v as f32 / 255.);
        [r * 0.5, g * 0.5, b * 0.5, 0.5]
    };
    let keyed = |name: &str, params: Vec<(u32, Value)>, c: [i32; 3], deep: bool| {
        let rect = IRect::from_size(4, 4);
        let input = Pixels::new(rect, |_, _| color(c));
        let fx = get(name).unwrap();
        let out = run_depth(&gpu, F16, fx, params, &input, rect, 1., deep).get(1, 1);
        let stays = out[3] > 0.25;
        // The layer's own alpha counts too.
        let want = if stays { color(c) } else { [0.; 4] };
        let same = out.iter().zip(want).all(|(a, b)| (a - b).abs() < 1e-3);
        assert!(same, "{out:?} {want:?}");
        stays
    };
    let near = |tolerance: f64, c, deep| {
        let key = [100., 150., 60., 255.].map(|v| v / 255.);
        let params = vec![(1, Value::Color(key)), (2, Value::Float(tolerance))];
        keyed("ADBE Color Key", params, c, deep)
    };
    for (tolerance, gone, stays) in [
        (0., [100, 150, 60], [101, 150, 60]),
        (5., [103, 154, 60], [103, 154, 61]),
        (20., [112, 166, 60], [112, 166, 61]),
        (100., [40, 230, 60], [40, 230, 58]),
    ] {
        assert!(!near(tolerance, gone, false), "{tolerance}: {gone:?}");
        assert!(near(tolerance, stays, false), "{tolerance}: {stays:?}");
    }
    for (c, stays) in [([95, 150, 60], false), ([105, 150, 60], true)] {
        assert!(!near(5., c, false));
        assert_eq!(near(5., c, true), stays, "{c:?}");
    }
    // Types 1 to 4 at threshold 120, tolerance 10: which of these stay.
    let greys = [100, 110, 111, 119, 120, 121, 129, 130, 140];
    for (kind, deep, stays) in [
        (1, false, &[100, 110, 111, 119, 120][..]),
        (2, false, &[120, 121, 129, 130, 140]),
        (3, false, &[100, 110, 130, 140]),
        (4, false, &[110, 111, 119, 120, 121, 129, 130]),
        (1, true, &[100, 110, 111, 119, 120]),
        (2, true, &[121, 129, 130, 140]),
    ] {
        let params = vec![
            (1, Value::Int(kind)),
            (2, Value::Float(120.)),
            (3, Value::Float(10.)),
        ];
        let stay = |g: &i32| keyed("ADBE Luma Key", params.clone(), [*g; 3], deep);
        let got: Vec<i32> = greys.into_iter().filter(stay).collect();
        assert_eq!(got, stays, "type {kind}, {deep}");
    }
}

/// Edge Thin works in a square, Edge Feather is one curve at every size, and
/// what is beside the layer does not count (AE 26.2.1, 16 bpc).
#[test]
fn old_keys_soften_their_edges_as_ae_does() {
    let Some(gpu) = context() else { return };
    let rect = IRect::from_size(120, 90);
    let input = Pixels::new(rect, |x, y| {
        if x >= 60 && y >= 30 {
            [0., 0., 1., 1.]
        } else {
            [1., 0., 0., 1.]
        }
    });
    let keyed = |thin: f64, feather: f64, roi| {
        let params = vec![(3, Value::Float(thin)), (4, Value::Float(feather))];
        run(
            &gpu,
            F32,
            get("ADBE Color Key").unwrap(),
            params,
            &input,
            roi,
            1.,
        )
    };
    let alpha = |out: &Pixels, x, y| 255. * out.get(x, y)[3];
    // From the last pixel that stays, outwards.
    for (feather, want) in [
        (1., &[190.9, 255.][..]),
        (2., &[169.3, 231.4, 255.]),
        (3., &[158.7, 211.7, 243.3, 255.]),
        (5., &[148.2, 186.8, 217.8, 238.8, 250.4, 255.]),
    ] {
        let out = keyed(0., feather, rect);
        for (i, want) in want.iter().enumerate() {
            let got = alpha(&out, 59 - i as i32, 70);
            assert!(
                (got - want).abs() < 0.6,
                "feather {feather} at {i}: {got}, AE {want}"
            );
        }
        // Not darker or lighter at the layer's edge.
        assert!((alpha(&out, 59, 89) - want[0]).abs() < 0.6);
        let part = keyed(0., feather, IRect::new(50, 20, 70, 40));
        assert!((alpha(&part, 58, 31) - alpha(&out, 58, 31)).abs() < 0.05);
    }
    for (thin, edge) in [(3., 57), (-3., 63)] {
        let out = keyed(thin, 0., rect);
        assert_eq!(
            (alpha(&out, edge - 1, 70), alpha(&out, edge, 70)),
            (255., 0.)
        );
        // The corner goes along whole.
        let y = 30 - (60 - edge);
        assert_eq!((alpha(&out, edge, y - 1), alpha(&out, edge, y)), (255., 0.));
    }
}

#[test]
fn legacy_lightning_uses_the_advanced_core_and_preserves_its_background() {
    let Some(gpu) = context() else { return };
    let rect = IRect::from_size(48, 32);
    let background = Pixels::new(rect, |_, _| [0.12, 0.02, 0., 1.]);
    let fx = get("ADBE Lightning").unwrap();
    let args = vec![
        (1, Value::Vec2([8., 16.5])),
        (2, Value::Vec2([40., 16.5])),
        (4, Value::Float(0.)),
        (7, Value::Float(0.)),
        (16, Value::Float(5.)),
    ];
    let image = run(&gpu, F32, fx, args, &background, rect, 1.);
    assert!(image.data[16 * 48 + 24][1] > 0.8);
    let corner = image.data[0];
    assert!((corner[0] - 0.12).abs() < 0.001 && (corner[1] - 0.02).abs() < 0.001);
    assert_eq!(corner[3], 1.);
}
