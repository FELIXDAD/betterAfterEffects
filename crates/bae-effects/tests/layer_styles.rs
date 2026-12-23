mod common;

#[test]
fn native_stroke_and_overlay_follow_the_transformed_silhouette() {
    use bae_model::{PrimPath, Value, layer_styles::RENDER_ID};
    use bae_render::{
        LayerContent, OutputAlpha, RenderComp, RenderEffect, RenderLayer, RenderRequest, Renderer,
    };
    use glam::{DAffine2, DVec2};
    let Some(gpu) = context() else {
        return;
    };
    let mut renderer = Renderer::new(gpu);
    renderer
        .effects_mut()
        .register(get(RENDER_ID).unwrap().effect());
    let path = PrimPath::new("/comps/C").unwrap();
    let mut comp = RenderComp::new(path.clone(), 48, 32);
    let mut layer = RenderLayer::new(
        path.child("a").unwrap(),
        LayerContent::Solid {
            color: [0., 1., 0., 1.],
            width: 8,
            height: 8,
        },
    );
    layer.transform =
        DAffine2::from_scale_angle_translation(DVec2::new(2., 1.), 0., DVec2::new(12., 12.));
    layer.layer_styles = Some(RenderEffect {
        path: layer.path.child("layer_styles").unwrap(),
        effect: RENDER_ID.into(),
        enabled: true,
        params: vec![
            (700, Value::Bool(true)),
            (900, Value::Bool(true)),
            (902, Value::Color([0., 0., 1., 1.])),
        ],
    });
    comp.layers.push(layer);
    let frame = renderer
        .render_frame(&comp, &RenderRequest::full())
        .unwrap();
    let img = renderer.read_rgba8(&frame, OutputAlpha::Straight).unwrap();
    let pix = |x: usize, y: usize| &img.data[(y * 48 + x) * 4..(y * 48 + x + 1) * 4];
    assert_eq!(pix(18, 16), [255, 0, 0, 255]);
    assert_eq!(pix(10, 16), [0, 0, 255, 255]);
    assert_eq!(pix(8, 16)[3], 0);
    assert_eq!(pix(18, 10), [0, 0, 255, 255]);
    // A red multiply shadow on blue is black. Layer opacity mixes that
    // intersection with blue once, after the style has blended with the backdrop.
    let mut back = RenderLayer::new(
        path.child("back").unwrap(),
        LayerContent::Solid {
            color: [0., 0., 1., 1.],
            width: 48,
            height: 32,
        },
    );
    back.transform = DAffine2::IDENTITY;
    let front = &mut comp.layers[0];
    front.opacity = 0.5;
    front.layer_styles.as_mut().unwrap().params = vec![
        (100, Value::Bool(true)),
        (102, Value::Color([1., 0., 0., 1.])),
        (103, Value::Float(100.)),
        (105, Value::Float(180.)),
        (106, Value::Float(8.)),
        (108, Value::Float(0.)),
    ];
    comp.layers.push(back);
    let frame = renderer
        .render_frame(&comp, &RenderRequest::full())
        .unwrap();
    let img = renderer.read_rgba8(&frame, OutputAlpha::Straight).unwrap();
    let at = |x: usize| &img.data[(16 * 48 + x) * 4..(16 * 48 + x + 1) * 4];
    assert_eq!(at(2), [0, 0, 255, 255]);
    let shadow = at(32);
    assert!(
        shadow[0] == 0 && shadow[1] == 0 && (126..=129).contains(&shadow[2]) && shadow[3] == 255,
        "{shadow:?}"
    );
}

use bae_effects::get;
use bae_render::IRect;
use common::{F32, Pixels, context, run};

#[test]
fn photoshop_styles_follow_the_alpha_edge() {
    let Some(gpu) = context() else { return };
    let rect = IRect::from_size(32, 32);
    let input = Pixels::new(rect, |x, y| {
        if (8..24).contains(&x) && (8..24).contains(&y) {
            [0.35, 0.35, 0.35, 1.]
        } else {
            [0.; 4]
        }
    });
    for name in [
        "Drop Shadow",
        "Inner Shadow",
        "Outer Glow",
        "Inner Glow",
        "Bevel Emboss",
    ] {
        let fx = get(&format!("ADBE PSL {name}")).unwrap();
        let out = run(&gpu, F32, fx, vec![], &input, rect, 1.);
        assert!(out.data.iter().flatten().all(|v| v.is_finite()));
        if matches!(name, "Drop Shadow" | "Outer Glow") {
            assert!(out.get(24, 18)[3] > 0., "{name}");
            assert_eq!(out.get(15, 15), input.get(15, 15));
        } else {
            assert_eq!(out.get(25, 18)[3], 0., "{name}");
            assert!(
                out.data
                    .iter()
                    .zip(&input.data)
                    .any(|(a, b)| (a[0] - b[0]).abs() > 0.02),
                "{name}"
            );
        }
    }
}

#[test]
fn gradient_stops_and_precise_glow_use_the_original_shape() {
    use bae_model::{Value, layer_styles::RENDER_ID};
    let Some(gpu) = context() else { return };
    let rect = IRect::from_size(32, 32);
    let shape = Pixels::new(rect, |x, y| {
        if (8..24).contains(&x) && (8..24).contains(&y) {
            [0., 0., 0., 1.]
        } else {
            [0.; 4]
        }
    });
    let fx = get(RENDER_ID).unwrap();
    // Cross two uniform page boundaries while interpolating red, green and blue.
    let stops = (0..=200)
        .flat_map(|i| {
            let x = f64::from(i) / 200.;
            let r = (1. - 2. * x).max(0.);
            let b = (2. * x - 1.).max(0.);
            [x, r, 1. - r - b, b, 1.]
        })
        .collect();
    let params = vec![
        (800, Value::Bool(true)),
        (805, Value::Float(0.)),
        (803, Value::FloatList(stops)),
        (300, Value::Bool(true)),
        (308, Value::Int(2)),
    ];
    let out = run(&gpu, F32, fx, params, &shape, rect, 1.);
    assert!(out.get(16, 16)[1] > 0.9);
    // At 0° AE starts on the right.
    assert!(out.get(23, 16)[0] > out.get(8, 16)[0]);
    assert!(out.get(8, 16)[2] > out.get(23, 16)[2]);
    assert!(out.get(25, 16)[3] > 0. && out.get(0, 0)[3] == 0.);
}

/// A part of the picture drawn alone is that part of the whole: far from the
/// outline the distance to it must not depend on how it was found.
#[test]
fn a_part_of_a_wide_stroke_is_that_part() {
    use bae_model::{PrimPath, Value, layer_styles::RENDER_ID};
    use bae_render::{
        LayerContent, RenderComp, RenderEffect, RenderLayer, RenderRequest, Renderer,
        RendererConfig,
    };
    use glam::{DAffine2, DVec2};
    let Some(gpu) = context() else { return };
    let config = RendererConfig {
        frame_cache_bytes: 0,
        ..Default::default()
    };
    let mut renderer = Renderer::with_config(gpu, config);
    renderer
        .effects_mut()
        .register(get(RENDER_ID).unwrap().effect());
    // The comp, the layer with its scale and place, the stroke, the part.
    let cases = [
        (
            [17, 90],
            [69, 2],
            0.876,
            [9.786, 58.315],
            250.,
            [11, 44, 17, 62],
        ),
        (
            [300, 200],
            [80, 27],
            1.511,
            [142.908, 92.066],
            211.2,
            [227, 97, 255, 132],
        ),
        (
            [64, 48],
            [16, 42],
            1.384,
            [56.055, 7.554],
            50.94,
            [41, 35, 57, 48],
        ),
    ];
    for (size, layer, scale, at, width, [x0, y0, x1, y1]) in cases {
        let path = PrimPath::new("/comps/C").unwrap();
        let mut comp = RenderComp::new(path.clone(), size[0], size[1]);
        let content = LayerContent::Solid {
            color: [0.6, 0.4, 0.2, 1.],
            width: layer[0],
            height: layer[1],
        };
        let mut layer = RenderLayer::new(path.child("a").unwrap(), content);
        layer.transform =
            DAffine2::from_scale_angle_translation(DVec2::splat(scale), 0.4, DVec2::from(at));
        layer.layer_styles = Some(RenderEffect {
            path: layer.path.child("layer_styles").unwrap(),
            effect: RENDER_ID.into(),
            enabled: true,
            params: vec![(900, Value::Bool(true)), (903, Value::Float(width))],
        });
        comp.layers.push(layer);
        let mut draw = |roi| {
            let request = RenderRequest {
                roi,
                ..RenderRequest::full()
            };
            let frame = renderer.render_frame(&comp, &request).unwrap();
            bae_render::testing::read_pixels(renderer.gpu(), &frame.image).unwrap()
        };
        let whole = draw(None);
        let part = draw(Some(IRect::new(x0, y0, x1, y1)));
        let row = (x1 - x0) as usize;
        for (i, px) in part.iter().enumerate() {
            let (x, y) = (x0 as usize + i % row, y0 as usize + i / row);
            let all = whole[y * size[0] as usize + x];
            let off = px.iter().zip(all).map(|(a, b)| (a - b).abs());
            assert!(
                off.fold(0., f32::max) < 0.004,
                "stroke {width} at {x}, {y}: {px:?} for {all:?}"
            );
        }
    }
}

/// AE 26.2.1's own values, measured with one style at a time on an 80 × 50
/// layer in the middle of a 200 × 140 comp: a channel along the row at 78, at
/// every `step`th pixel from `x`.
#[test]
fn styles_fall_off_from_the_outline_as_in_ae() {
    use bae_model::{
        Value,
        layer_styles::{Control, GROUPS, RENDER_ID},
    };
    let Some(gpu) = context() else { return };
    let rect = IRect::from_size(200, 140);
    let fx = get(RENDER_ID).unwrap();
    let draw = |style: &str, gray: f32, set: &[(&str, f64)]| {
        let group = GROUPS.iter().find(|g| g.token == style).unwrap();
        let mut params = vec![(group.enabled, Value::Bool(true))];
        let white = [("mode2", 1.), ("opacity", 100.), ("color", 1.)];
        let given = |name: &str| set.iter().any(|(n, _)| *n == name);
        for (name, v) in white.iter().filter(|(n, _)| !given(n)).chain(set) {
            let named = |m: &str| m.rsplit('/').next() == Some(name);
            let Some(field) = group.fields.iter().find(|f| named(f.match_name)) else {
                assert!(!given(name), "{style}/{name}");
                continue;
            };
            let value = match field.kind {
                Control::Color(_) => Value::Color([*v, *v, *v, 1.]),
                Control::Switch(_) => Value::Bool(*v != 0.),
                Control::Menu(..) => Value::Int(*v as i64),
                _ => Value::Float(*v),
            };
            params.push((field.id, value));
        }
        let layer = IRect::new(60, 45, 140, 95);
        let shape = Pixels::new(layer, |_, _| [gray, gray, gray, 1.]);
        run(&gpu, F32, fx, params, &shape, rect, 1.)
    };
    let check = |style: &str, gray, set: &[(&str, f64)], x: i32, step: i32, ae: &[u8]| {
        let out = draw(style, gray, set);
        for (i, want) in ae.iter().enumerate() {
            let at = x + step * i as i32;
            let got = out.get(at, 78)[2] * 255.;
            let off = (got - f32::from(*want)).abs();
            assert!(off < 1.6, "{style} {set:?} at {at}: {got} for {want}");
        }
    };
    let glow = |technique: f64, size: f64, spread: f64| {
        [
            ("glowTechnique", technique),
            ("blur", size),
            ("chokeMatte", spread),
            ("inputRange", 100.),
        ]
    };
    let shadow = [("distance", 0.), ("blur", 20.), ("chokeMatte", 50.)];
    let outer = [&shadow[..], &[("layerConceals", 0.)]].concat();
    check(
        "outerGlow",
        0.,
        &glow(1., 10., 0.),
        140,
        3,
        &[115, 53, 15, 0],
    );
    let precise = [232, 186, 139, 93, 46, 0];
    check("outerGlow", 0., &glow(2., 20., 50.), 140, 4, &precise);
    check(
        "innerGlow",
        0.,
        &glow(1., 20., 0.),
        118,
        4,
        &[4, 5, 17, 38, 70],
    );
    check(
        "dropShadow",
        0.,
        &outer,
        140,
        4,
        &[255, 230, 163, 71, 15, 0],
    );
    check("innerShadow", 0., &shadow, 120, 4, &[15, 39, 102, 188, 241]);
    let satin = [
        ("localLightingAngle", 0.),
        ("distance", 10.),
        ("blur", 10.),
        ("invert", 0.),
    ];
    check("chromeFX", 0., &satin, 118, 4, &[0, 7, 53, 140, 217]);
    let bevel = |technique: f64| {
        [
            ("highlightMode", 1.),
            ("shadowMode", 1.),
            ("highlightOpacity", 100.),
            ("shadowOpacity", 100.),
            ("highlightColor", 0.),
            ("shadowColor", 1.),
            ("useGlobalAngle", 0.),
            ("localLightingAngle", 90.),
            ("localLightingAltitude", 30.),
            ("bevelTechnique", technique),
            ("blur", 10.),
        ]
    };
    let smooth = [127, 127, 132, 144, 158];
    check("bevelEmboss", 0.5, &bevel(1.), 126, 3, &smooth);
    let chisel = [127, 131, 139, 139, 139];
    check("bevelEmboss", 0.5, &bevel(2.), 126, 3, &chisel);
    let radial = [("gradientSmoothness", 0.), ("angle", 0.), ("type", 2.)];
    let ramp = [7, 63, 118, 168, 203, 187, 141];
    check("gradientFill", 0.5, &radial, 62, 9, &ramp);
}

/// AE 26.2.1: a channel switched off keeps what is below it, not lightened by
/// the transparency the layer adds; with all three off that stays too.
#[test]
fn channels_switched_off_keep_what_is_below() {
    use bae_model::{PrimPath, Value, layer_styles::RENDER_ID};
    use bae_render::{
        LayerContent, RenderComp, RenderEffect, RenderLayer, RenderRequest, Renderer,
    };
    let Some(gpu) = context() else { return };
    let mut renderer = Renderer::new(gpu);
    renderer
        .effects_mut()
        .register(get(RENDER_ID).unwrap().effect());
    let path = PrimPath::new("/comps/C").unwrap();
    // On nothing, and on half a coat of (51, 102, 153).
    for (off, empty, half) in [
        (&[][..], [138, 107, 46, 153], [148, 127, 76, 204]),
        (&[4], [0, 107, 46, 153], [25, 127, 76, 204]),
        (&[4, 5], [0, 0, 46, 153], [25, 51, 76, 204]),
        (&[4, 5, 6], [0, 0, 0, 0], [25, 51, 76, 127]),
    ] {
        let mut comp = RenderComp::new(path.clone(), 16, 8);
        let mut solid = |name: &str, color, width, opacity| {
            let content = LayerContent::Solid {
                color,
                width,
                height: 8,
            };
            let mut layer = RenderLayer::new(path.child(name).unwrap(), content);
            layer.opacity = opacity;
            comp.layers.push(layer);
        };
        solid("styled", [0.5, 0.5, 0.5, 1.], 16, 0.6);
        solid("below", [0.2, 0.4, 0.6, 1.], 8, 0.5);
        let mut params = vec![
            (700, Value::Bool(true)),
            (702, Value::Color([0.9, 0.7, 0.3, 1.])),
        ];
        params.extend(off.iter().map(|id| (*id, Value::Bool(false))));
        let styled = &mut comp.layers[0];
        styled.layer_styles = Some(RenderEffect {
            path: styled.path.child("layer_styles").unwrap(),
            effect: RENDER_ID.into(),
            enabled: true,
            params,
        });
        let frame = renderer
            .render_frame(&comp, &RenderRequest::full())
            .unwrap();
        let px = bae_render::testing::read_pixels(renderer.gpu(), &frame.image).unwrap();
        for (x, want) in [(4, half), (12, empty)] {
            let got = px[4 * 16 + x].map(|v| v * 255.);
            let near = |(a, b): (&f32, i32)| (a - b as f32).abs() < 1.6;
            assert!(
                got.iter().zip(want).all(near),
                "{off:?}: {got:?} for {want:?}"
            );
        }
    }
}

/// Every blend mode of a style as AE 26.2.1 draws it (measured, times alpha):
/// a Color Overlay on a half transparent layer alone, a style around a layer
/// on that, the overlay on the layer at 40 % Fill Opacity over dark gray, and
/// the same with the interior styles blended as a group. The opacity is 70 %.
#[test]
fn styles_blend_as_in_ae() {
    use bae_model::Value;
    use bae_render::BlendMode;
    let Some(gpu) = context() else { return };
    type Row = (i64, [i32; 4], [i32; 4], [i32; 3], [i32; 3]);
    #[rustfmt::skip]
    let modes: [Row; 22] = [
        (1, [69, 37, 84, 128], [131, 64, 133, 217], [73, 39, 71], [38, 25, 44]),
        (4, [19, 32, 84, 128], [82, 59, 133, 217], [18, 23, 56], [18, 23, 44]),
        (5, [15, 16, 79, 128], [77, 43, 128, 217], [16, 15, 40], [16, 17, 42]),
        (6, [0, 0, 109, 128], [63, 27, 157, 217], [6, 6, 20], [10, 10, 54]),
        (7, [0, 0, 74, 128], [63, 27, 123, 217], [6, 6, 16], [10, 10, 40]),
        (8, [19, 32, 115, 128], [82, 59, 163, 217], [18, 23, 56], [18, 23, 56]),
        (10, [69, 37, 115, 128], [131, 64, 163, 217], [73, 39, 71], [38, 25, 56]),
        (11, [73, 53, 120, 128], [135, 79, 168, 217], [75, 47, 86], [39, 31, 58]),
        (12, [38, 41, 128, 128], [100, 67, 177, 217], [29, 28, 87], [25, 27, 61]),
        (13, [82, 59, 128, 128], [145, 86, 177, 217], [81, 50, 105], [43, 34, 61]),
        (16, [25, 23, 116, 128], [88, 50, 165, 217], [21, 19, 60], [20, 20, 57]),
        (18, [50, 23, 115, 128], [112, 50, 164, 217], [51, 19, 62], [30, 20, 56]),
        (19, [27, 0, 123, 128], [89, 27, 172, 217], [23, 6, 60], [21, 10, 59]),
        (20, [55, 0, 123, 128], [117, 27, 172, 217], [54, 6, 65], [32, 10, 60]),
        (21, [42, 32, 115, 128], [105, 59, 163, 217], [46, 23, 56], [27, 23, 56]),
        (22, [0, 0, 128, 128], [63, 27, 177, 217], [6, 6, 38], [10, 10, 61]),
        (24, [44, 5, 66, 128], [106, 32, 115, 217], [58, 17, 7], [28, 12, 37]),
        (25, [63, 46, 75, 128], [126, 72, 124, 217], [70, 43, 67], [36, 29, 40]),
        (27, [74, 11, 77, 128], [137, 38, 126, 217], [40, 15, 41], [40, 15, 41]),
        (30, [35, 47, 124, 128], [98, 74, 173, 217], [46, 51, 84], [24, 29, 60]),
        (32, [6, 10, 66, 128], [68, 37, 115, 217], [10, 11, 22], [13, 14, 37]),
        (33, [25, 84, 124, 128], [88, 111, 173, 217], [22, 50, 85], [20, 44, 60]),
    ];
    let half = [0.15, 0.25, 0.9, 0.5];
    let dark = [0.05, 0.05, 0.05, 1.];
    // A style (its first parameter), its mode, colour and opacity.
    let ink = |id: u32, mode, opacity: u32| {
        vec![
            (id, Value::Bool(true)),
            (id + 1, Value::Int(mode)),
            (id + 2, Value::Color([0.7, 0.3, 0.55, 1.])),
            (opacity, Value::Float(70.)),
        ]
    };
    let mut wrong = Vec::new();
    let mut check = |what: String, got: [f32; 4], want: &[i32], most: f32| {
        let off = |(a, b): (&f32, &i32)| (a * 255. - *b as f32).abs();
        if got.iter().zip(want).map(off).fold(0., f32::max) > most {
            let got = got.map(|v| (v * 255.).round());
            wrong.push(format!("{what}: {got:?} for {want:?}"));
        }
    };
    for (mode, alone, around, over, group) in modes {
        // AE's eight bits show most where Hard Mix divides.
        let most = if mode == 22 { 5. } else { 3. };
        let mut style = ink(700, mode, 703);
        let px = styled(&gpu, half, None, &style, BlendMode::Normal, 16);
        check(format!("{mode} alone"), px, &alone, most);
        style.push((3, Value::Float(40.)));
        let px = styled(&gpu, half, Some(dark), &style, BlendMode::Normal, 16);
        check(format!("{mode} over"), px, &over, most);
        style.push((7, Value::Bool(true)));
        let px = styled(&gpu, half, Some(dark), &style, BlendMode::Normal, 16);
        check(format!("{mode} group"), px, &group, most);
        // A stroke, 8 pixels outside the layer.
        let mut stroke = ink(900, mode, 904);
        stroke.push((903, Value::Float(8.)));
        let px = styled(&gpu, dark, Some(half), &stroke, BlendMode::Normal, 36);
        check(format!("{mode} around"), px, &around, most);
    }
    // The layer's own mode, at 40 % Fill Opacity with a style on it.
    #[rustfmt::skip]
    let own: [(BlendMode, [i32; 3]); 17] = [
        (BlendMode::Normal, [18, 23, 56]),
        (BlendMode::Multiply, [11, 11, 13]),
        (BlendMode::ColorBurn, [6, 6, 8]),
        (BlendMode::LinearBurn, [6, 6, 8]),
        (BlendMode::Add, [21, 26, 59]),
        (BlendMode::Screen, [20, 25, 56]),
        (BlendMode::ColorDodge, [14, 14, 17]),
        (BlendMode::LinearDodge, [21, 26, 59]),
        (BlendMode::Overlay, [11, 12, 15]),
        (BlendMode::LinearLight, [6, 6, 53]),
        (BlendMode::VividLight, [6, 6, 16]),
        (BlendMode::HardMix, [6, 6, 9]),
        (BlendMode::Difference, [7, 13, 46]),
        (BlendMode::ClassicDifference, [7, 13, 46]),
        (BlendMode::Subtract, [10, 10, 10]),
        (BlendMode::Divide, [28, 21, 13]),
        (BlendMode::StencilAlpha, [18, 23, 56]),
    ];
    for (mode, want) in own {
        let style = [
            (700, Value::Bool(true)),
            (703, Value::Float(0.)),
            (3, Value::Float(40.)),
        ];
        let px = styled(&gpu, half, Some(dark), &style, mode, 16);
        check(format!("{mode:?}"), px, &want, 3.);
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// White with a black Color Overlay on black is black, its smooth edges too:
/// the overlay covers the layer before the layer's edge does.
#[test]
fn an_overlay_leaves_no_rim_of_the_layers_own_colour() {
    use bae_model::Value;
    use bae_render::BlendMode;
    let Some(gpu) = context() else { return };
    let style = [
        (700, Value::Bool(true)),
        (702, Value::Color([0., 0., 0., 1.])),
    ];
    for alpha in [0.25, 0.5, 1.] {
        let white = [1., 1., 1., alpha];
        let back = Some([0., 0., 0., 1.]);
        let px = styled(&gpu, white, back, &style, BlendMode::Normal, 16);
        assert_eq!(px, [0., 0., 0., 1.], "{alpha}");
    }
}

/// The pixel at `x` in the middle row of a layer 32 pixels wide with styles, in
/// a comp of 64 over `back`; its colour times its alpha.
fn styled(
    gpu: &std::sync::Arc<bae_gpu::GpuContext>,
    color: [f32; 4],
    back: Option<[f32; 4]>,
    params: &[(u32, bae_model::Value)],
    mode: bae_render::BlendMode,
    x: usize,
) -> [f32; 4] {
    use bae_model::{PrimPath, layer_styles::RENDER_ID};
    use bae_render::{
        LayerContent, RenderComp, RenderEffect, RenderLayer, RenderRequest, Renderer,
    };
    let mut renderer = Renderer::new(gpu.clone());
    renderer
        .effects_mut()
        .register(get(RENDER_ID).unwrap().effect());
    let path = PrimPath::new("/comps/C").unwrap();
    let mut comp = RenderComp::new(path.clone(), 64, 32);
    let mut solid = |name: &str, color, width| {
        let content = LayerContent::Solid {
            color,
            width,
            height: 32,
        };
        let layer = RenderLayer::new(path.child(name).unwrap(), content);
        comp.layers.push(layer);
    };
    solid("styled", color, 32);
    if let Some(back) = back {
        solid("back", back, 64);
    }
    let layer = &mut comp.layers[0];
    layer.blend_mode = mode;
    layer.layer_styles = Some(RenderEffect {
        path: layer.path.child("layer_styles").unwrap(),
        effect: RENDER_ID.into(),
        enabled: true,
        params: params.to_vec(),
    });
    let frame = renderer
        .render_frame(&comp, &RenderRequest::full())
        .unwrap();
    let px = bae_render::testing::read_pixels(renderer.gpu(), &frame.image).unwrap();
    px[16 * 64 + x]
}
