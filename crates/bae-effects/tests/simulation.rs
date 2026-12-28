mod common;

use bae_effects::Standalone;
use bae_gpu::wgpu::TextureFormat;
use bae_model::{Time, Value, effect::STATE_PARAM};
use bae_render::{EffectParams, IRect, RenderComp, Renderer};
use common::{Pixels, builtin, context, instance, test_image};

#[test]
fn playground_grid_emits_with_the_cannon_off() {
    let Some(gpu) = context() else { return };
    let rect = IRect::from_size(64, 48);
    let input = test_image(rect).upload(&gpu, TextureFormat::Rgba16Float);
    let mut target = Standalone::new(gpu.clone(), TextureFormat::Rgba16Float);
    let emit = instance(
        "ADBE Playgnd",
        vec![
            (103, Value::Float(0.)),
            (132, Value::Float(32.)),
            (133, Value::Float(24.)),
            (134, Value::Float(2.)),
            (135, Value::Float(2.)),
            (
                501,
                Value::PrimRef(bae_model::PrimPath::new("/comps/main/layers/map").unwrap()),
            ),
            (502, Value::Int(3)),
        ],
    );
    let params = EffectParams::new(&emit);
    let fx = builtin(&emit.effect);
    let dep = fx.effect().layer_dependencies(&params).pop().unwrap();
    let map = Pixels::new(rect, |_, _| [0.75, 0., 0., 1.]).upload(&gpu, TextureFormat::Rgba16Float);
    target.set_effect_inputs(vec![(dep, map)], vec![]);
    let out = fx.render(&mut target, &params, &input, rect).unwrap();
    target.finish().unwrap();
    let pixels = Pixels::download(&gpu, &out);
    for y in [18, 30] {
        for x in [24, 40] {
            assert!(pixels.get(x, y)[3] > 0.9);
            assert!((pixels.get(x, y)[1] - 0.75).abs() < 0.01);
        }
    }
    assert_eq!(pixels.get(32, 24), [0.; 4]);
}

/// Of more particles than an effect draws at once the others are left out, and it says so
/// until there is room for all again: Particle Playground, and one of those on the GPU.
#[test]
fn particles_left_out_are_told() {
    let Some(gpu) = context() else { return };
    let rect = IRect::from_size(32, 18);
    let input = test_image(rect).upload(&gpu, TextureFormat::Rgba16Float);
    let drawn = |name: &str, set: Vec<(u32, f64)>, t: f64| {
        let set = set.into_iter().map(|(id, v)| (id, Value::Float(v)));
        let mut emit = instance(name, set.collect());
        let path = format!("/comps/crowd/layers/{}/effects/fx", emit.effect.len());
        emit.path = bae_model::PrimPath::new(&path).unwrap();
        let params = EffectParams {
            time: Time::from_seconds(t),
            layer_bounds: rect,
            ..EffectParams::new(&emit)
        };
        let mut target = Standalone::new(gpu.clone(), TextureFormat::Rgba16Float);
        let fx = builtin(name);
        fx.render(&mut target, &params, &input, rect).unwrap();
        target.finish().unwrap();
        bae_render::effect::most_drawn(&emit.path)
    };
    let grid = |across, down| vec![(103, 0.), (134, across), (135, down)];
    let playground = |set| drawn("ADBE Playgnd", set, 0.1);
    assert_eq!(playground(grid(1_001., 1_000.)), Some(1_000_000));
    assert_eq!(playground(grid(20., 10.)), None);
    // (4000 a second for each of the rate, in lines.)
    let world = |rate| {
        drawn(
            "CC Particle World",
            vec![(4, rate), (5, 1.), (23, 1.)],
            0.02,
        )
    };
    assert_eq!(world(30_000.), Some(2_000_000));
    assert_eq!(world(2.), None);
}

/// The settings of the effects that may leave some out: at their highest they ask for more
/// than two million, as they come for fewer.
#[test]
fn settings_tell_how_many_they_ask_for() {
    use bae_model::ParamKind;
    for name in [
        "ADBE Playgnd",
        "CC Hair",
        "CC Mr. Mercury",
        "CC PS Classic",
        "CC PS LE Classic",
        "CC Particle Systems II",
        "CC Particle World",
    ] {
        let def = builtin(name).def();
        let asked = |highest: bool| {
            let value = |id| {
                let p = def.params.iter().find(|p| p.id == id)?;
                match &p.kind {
                    ParamKind::Slider { valid_max, .. } if highest => Some(*valid_max),
                    _ => p.default.as_ref()?.as_f64(),
                }
            };
            bae_effects::things_asked(name, value).unwrap()
        };
        assert!(asked(true) > 2e6, "{name}: {}", asked(true));
        // (Particle Playground's stay for ever.)
        let usual = asked(false);
        assert!(usual < 2e6 || name == "ADBE Playgnd", "{name}: {usual}");
    }
    assert_eq!(bae_effects::things_asked("APC Foam", |_| Some(1e9)), None);
}

/// Particle Playground as `set` has it at `t`, on a layer of 640 by 360 in a comp of 25 frames
/// a second, with `map` on the layers that it asks for.
fn playground(t: f64, set: Vec<(u32, Value)>, map: Option<Pixels>) -> Option<Pixels> {
    let gpu = context()?;
    let rect = IRect::from_size(640, 360);
    let format = TextureFormat::Rgba16Float;
    let input = test_image(rect).upload(&gpu, format);
    let emit = instance("ADBE Playgnd", set);
    let p = EffectParams {
        time: Time::from_seconds(t),
        layer_bounds: rect,
        frame_rate: bae_model::FrameRate::FPS_25,
        ..EffectParams::new(&emit)
    };
    let fx = builtin(&emit.effect);
    let mut target = Standalone::new(gpu.clone(), format);
    let below = |dep| Some((dep, map.as_ref()?.upload(&gpu, format)));
    let inputs = fx.effect().layer_dependencies(&p).into_iter();
    target.set_effect_inputs(inputs.filter_map(below).collect(), vec![]);
    let out = fx.render(&mut target, &p, &input, rect).unwrap();
    target.finish().unwrap();
    Some(Pixels::download(&gpu, &out))
}

/// How much of the pixels the dots cover, and which is over which, with AE 26.2.1's levels.
#[test]
fn playground_draws_as_in_ae() {
    let off = |id| (id, Value::Float(0.));
    let falling = vec![
        off(103),
        (132, Value::Float(400.)),
        (133, Value::Float(20.)),
        (134, Value::Float(5.)),
        (135, Value::Float(1.)),
    ];
    for (t, ae) in [
        (0.001, [206, 255, 255, 255, 49, 0, 0, 0]),
        (0.041, [227, 255, 255, 255, 168, 0, 0, 0]),
        (0.081, [227, 255, 255, 255, 255, 39, 0, 0]),
    ] {
        let Some(out) = playground(t, falling.clone(), None) else {
            return;
        };
        for (y, ae) in (178..).zip(ae) {
            let ours = 255. * out.get(320, y)[3];
            assert!(
                (ours - ae as f32).abs() < 1.5,
                "{t} {y}: AE {ae}, this {ours}"
            );
        }
    }

    // The cannon's red is over the grid's green, and older dots over newer ones.
    let green = Value::Color([0., 1., 0., 1.]);
    let still = vec![
        (103, Value::Float(25.)),
        off(106),
        off(107),
        off(108),
        off(331),
        (110, Value::Float(20.)),
        (131, Value::Vec2([335., 190.])),
        (134, Value::Float(1.)),
        (135, Value::Float(1.)),
        (136, Value::Float(20.)),
        (137, green),
    ];
    let out = playground(0.5, still, None).unwrap();
    assert_eq!(out.get(330, 185), [1., 0., 0., 1.]);
    assert_eq!(out.get(350, 205), [0., 1., 0., 1.]);
    assert_eq!(out.get(360, 215), [0.; 4]);

    // Every dot is a copy of a layer in its own size, as opaque as another says.
    let layer = |id: &str| {
        Value::PrimRef(bae_model::PrimPath::new(&format!("/comps/main/layers/{id}")).unwrap())
    };
    let copies = vec![
        off(103),
        off(331),
        (132, Value::Float(640.)),
        (133, Value::Float(360.)),
        (134, Value::Float(8.)),
        (135, Value::Float(5.)),
        (281, layer("small")),
        (303, layer("small")),
    ];
    let half = Pixels::new(IRect::from_size(40, 24), |_, _| [0.5, 0.5, 0.5, 1.]);
    let out = playground(0., copies, Some(half)).unwrap();
    let mut seen = 0;
    for y in 0..360 {
        for x in 0..640 {
            let c = out.get(x, y);
            if c[3] > 0. {
                assert!(
                    (c[3] - 0.5).abs() < 0.01 && (c[0] - 0.25).abs() < 0.01,
                    "{c:?}"
                );
                seen += 1;
            }
        }
    }
    assert_eq!(seen, 8 * 5 * 40 * 24);
}

#[test]
fn foam_draft_shows_the_selected_flow_map_before_emission() {
    let Some(gpu) = context() else { return };
    let rect = IRect::from_size(40, 32);
    let format = TextureFormat::Rgba16Float;
    let source = test_image(rect).upload(&gpu, format);
    let flow = Pixels::new(rect, |_, _| [0.125, 0.75, 0.5, 1.]).upload(&gpu, format);
    let emit = instance(
        "APC Foam",
        vec![
            (2, Value::Int(2)),
            (14, Value::Float(0.)),
            (
                64,
                Value::PrimRef(bae_model::PrimPath::new("/comps/main/layers/flow").unwrap()),
            ),
            (68, Value::Int(2)),
        ],
    );
    let p = EffectParams::new(&emit);
    let fx = builtin(&emit.effect);
    let mut target = Standalone::new(gpu.clone(), format);
    let dep = fx.effect().layer_dependencies(&p).pop().unwrap();
    target.set_effect_inputs(vec![(dep, flow)], vec![]);
    let out = fx.render(&mut target, &p, &source, rect).unwrap();
    target.finish().unwrap();
    // As AE 26.2.1 shows it: a third of white, and on it how light red and green are.
    let grey = (1. + 0.125 + 0.75) / 3.;
    for (seen, ae) in Pixels::download(&gpu, &out)
        .get(12, 16)
        .into_iter()
        .zip([grey, grey, grey, 1.])
    {
        assert!((seen - ae).abs() < 2e-3, "{seen} {ae}");
    }
}

/// Foam as `set` has it at `t`, on a layer of 640 by 360, with `map` on layer 54, 58 and 64.
fn foam(t: f64, set: Vec<(u32, Value)>, map: Option<Pixels>) -> Option<Pixels> {
    let gpu = context()?;
    let rect = IRect::from_size(640, 360);
    let format = TextureFormat::Rgba16Float;
    let input = test_image(rect).upload(&gpu, format);
    let emit = instance("APC Foam", set);
    let p = EffectParams {
        time: Time::from_seconds(t),
        layer_bounds: rect,
        ..EffectParams::new(&emit)
    };
    let fx = builtin(&emit.effect);
    let mut target = Standalone::new(gpu.clone(), format);
    let below = |dep| Some((dep, map.as_ref()?.upload(&gpu, format)));
    let inputs = fx.effect().layer_dependencies(&p).into_iter();
    target.set_effect_inputs(inputs.filter_map(below).collect(), vec![]);
    let out = fx.render(&mut target, &p, &input, rect).unwrap();
    target.finish().unwrap();
    Some(Pixels::download(&gpu, &out))
}

/// How far from the middle a tenth, half and all but a tenth of the pixels of `out` are that
/// are `like` this, and how many those are.
fn spread(out: &Pixels, like: impl Fn([f32; 4]) -> bool) -> (Vec<f64>, usize) {
    let mut far = Vec::new();
    for y in 0..360 {
        for x in 0..640 {
            if like(out.get(x, y)) {
                far.push((f64::from(x) - 319.5).hypot(f64::from(y) - 179.5));
            }
        }
    }
    far.sort_by(f64::total_cmp);
    let part = |v: f64| far[(v * far.len() as f64) as usize];
    (vec![part(0.1), part(0.5), part(0.9)], far.len())
}

/// The circles that AE 26.2.1 draws with everything as it comes, second by second.
#[test]
fn foam_spreads_as_in_ae() {
    let blue = |c: [f32; 4]| c[2] > 0.9 && c[0] < 0.1 && c[3] > 0.9;
    for (t, ae, count) in [
        (1., [12., 46., 85.], 1478),
        (2., [23., 81., 154.], 3394),
        (4., [33., 109., 244.], 5381),
        (8., [41., 133., 255.], 7397),
    ] {
        let Some(out) = foam(t, vec![], None) else {
            return;
        };
        let (ours, drawn) = spread(&out, blue);
        let near = ours
            .iter()
            .zip(ae)
            .all(|(a, b)| (a - b).abs() < 6. + 0.25 * b);
        assert!(near, "{t}: AE {ae:?}, this {ours:?}");
        let part = drawn as f64 / f64::from(count);
        assert!(
            (0.75..1.35).contains(&part),
            "{t}: AE {count}, this {drawn}"
        );
    }
}

/// One bubble and a few, as AE 26.2.1 shows pictures in them and over each other.
#[test]
fn bubbles_look_as_in_ae() {
    let grey = |c: [f32; 4], [r, a]: [f64; 2]| {
        (f64::from(c[0]) - r).abs() < 0.03 && (f64::from(c[3]) - a).abs() < 0.03
    };
    // A large bubble in the layer's middle: the first.
    let large = vec![
        (2, Value::Int(3)),
        (6, Value::Float(0.)),
        (8, Value::Float(0.)),
        (14, Value::Float(1.)),
        (16, Value::Float(4.)),
        (18, Value::Float(0.)),
        (22, Value::Float(1.)),
        (30, Value::Float(0.)),
        (34, Value::Float(0.)),
        (36, Value::Float(0.)),
        (42, Value::Float(4.)),
    ];
    let with = |more: Vec<(u32, Value)>| [large.clone(), more].concat();
    let layer = || Value::PrimRef(bae_model::PrimPath::new("/comps/main/layers/map").unwrap());
    let half = || {
        Some(Pixels::new(IRect::from_size(64, 36), |_, _| {
            [0.5, 0.5, 0.5, 1.]
        }))
    };

    // Its own picture is a square, turned with nothing else.
    let own = with(vec![(52, Value::Int(1)), (54, layer())]);
    let Some(out) = foam(0.01, own, half()) else {
        return;
    };
    let (_, count) = spread(&out, |c| grey(c, [0.5, 1.]));
    // (AE: 171 by 171, with its edges.)
    assert!((28_500..29_600).contains(&count), "{count}");

    // Without one it is a circle.
    let none = foam(0.01, with(vec![(52, Value::Int(1))]), None).unwrap();
    let (_, count) = spread(&none, |c| c[2] > 0.9 && c[0] < 0.1);
    assert!((400..700).contains(&count), "{count}");

    // What is around shows in it, half of what was there does no more, and it is as clear as
    // it was.
    let look = |more| {
        foam(
            0.01,
            with([vec![(52, Value::Int(8))], more].concat()),
            half(),
        )
        .unwrap()
    };
    let plain = look(vec![]);
    let around = look(vec![(58, layer()), (60, Value::Float(1.))]);
    let mut seen = 0;
    for y in 100..260 {
        for x in 240..400 {
            let (a, b) = (plain.get(x, y), around.get(x, y));
            assert!((a[3] - b[3]).abs() < 2e-3);
            assert!((0.5 * a[0] + 0.5 * a[3] - b[0]).abs() < 4e-3, "{a:?} {b:?}");
            seen += usize::from(a[3] > 0.1);
        }
    }
    assert!(seen > 18_000, "{seen}");

    // Of two over each other none is the nearest, unless one is to be.
    let two = |blend| {
        let set = with(vec![
            (16, Value::Float(1.)),
            (38, Value::Float(0.)),
            (50, Value::Int(blend)),
            (52, Value::Int(13)),
        ]);
        foam(0.2, set, None).unwrap()
    };
    let [clear, old, new] = [1, 2, 3].map(two);
    let mut between = 0;
    for y in 0..360 {
        for x in 0..640 {
            let [a, b, c] = [&clear, &old, &new].map(|p| p.get(x, y));
            assert!((a[3] - b[3]).abs() < 6e-3 && (b[3] - c[3]).abs() < 6e-3);
            between += usize::from((b[0] - c[0]).abs() > 0.1);
        }
    }
    assert!(between > 100, "{between}");
}

#[test]
fn caustics_refracts_the_wave_world_height_map() {
    let Some(gpu) = context() else { return };
    let rect = IRect::from_size(128, 96);
    let format = TextureFormat::Rgba16Float;
    let input = test_image(rect).upload(&gpu, format);
    let mut target = Standalone::new(gpu.clone(), format);
    let wave = instance("APC Wave World", vec![(2, Value::Int(1))]);
    let p = EffectParams {
        time: Time::from_seconds(1.3),
        ..EffectParams::new(&wave)
    };
    let field = builtin(&wave.effect)
        .render(&mut target, &p, &input, rect)
        .unwrap();
    let layer = bae_model::PrimPath::new("/comps/main/layers/water").unwrap();
    let light = instance(
        "APC Caustics",
        vec![(10, Value::PrimRef(layer.clone())), (82, Value::Float(1.))],
    );
    let params = EffectParams::new(&light);
    let fx = builtin(&light.effect);
    let dep = fx
        .effect()
        .layer_dependencies(&params)
        .into_iter()
        .find(|d| d.layer == layer)
        .unwrap();
    assert_eq!(dep.stage, bae_render::effect::LayerStage::EffectsAndMasks);
    let flat = fx.render(&mut target, &params, &input, rect).unwrap();
    target.set_effect_inputs(vec![(dep, field)], vec![]);
    let refracted = fx.render(&mut target, &params, &input, rect).unwrap();
    target.finish().unwrap();
    let flat = Pixels::download(&gpu, &flat);
    let refracted = Pixels::download(&gpu, &refracted);
    assert!(
        flat.data
            .iter()
            .zip(refracted.data)
            .filter(|(a, b)| (a[0] - b[0]).abs() > 0.01)
            .count()
            > 100
    );
}

#[test]
fn particle_world_seek_reproduces_pixels_and_cropped_tiles() {
    let Some(gpu) = context() else { return };
    let rect = IRect::from_size(128, 96);
    let input = test_image(rect).upload(&gpu, TextureFormat::Rgba16Float);
    let inst = instance(
        "CC Particle World",
        vec![
            (4, Value::Float(5.)),
            (3, Value::Float(0.08)),
            (66, Value::Int(4)),
        ],
    );
    let mut target = Standalone::new(gpu.clone(), TextureFormat::Rgba16Float);
    let mut render = |frame, roi| {
        let mut p = EffectParams::new(&inst);
        p.time = p.frame_rate.frame_to_time(frame);
        let out = builtin(&inst.effect)
            .render(&mut target, &p, &input, roi)
            .unwrap();
        target.finish().unwrap();
        Pixels::download(&gpu, &out)
    };
    let a = render(74, rect);
    assert!(a.data.iter().any(|px| px[3] > 0.1));
    assert_ne!(a.data, render(75, rect).data);
    for frame in (0..18)
        .map(|i| i * 90)
        .chain([45, 12, 845, 60, 70, 71, 72, 73])
    {
        let _ = render(frame, rect);
    }
    assert_eq!(a.data, render(74, rect).data);
    let tile = IRect::new(41, 38, 87, 66);
    common::assert_close(&render(74, tile), &a, tile, 0.004, "particle tile");
}

/// CC Particle World in After Effects 26.2.1, its particles standing still at the middle.
#[test]
fn particle_world_solids_light_and_fog_are_as_in_ae() {
    let Some(gpu) = context() else { return };
    let rect = IRect::from_size(640, 360);
    let input = test_image(rect).upload(&gpu, TextureFormat::Rgba32Float);
    let mut target = Standalone::new(gpu.clone(), TextureFormat::Rgba32Float);
    let mut draw = |more: Vec<(u32, Value)>| {
        let color = Value::Color([0.5, 0., 1., 1.]);
        let mut params: Vec<_> = [(16, 0.), (18, 0.), (4, 0.05), (5, 3.), (26, 0.), (27, 100.)]
            .into_iter()
            .chain([
                (10, 0.),
                (11, 0.),
                (12, 0.),
                (42, 0.),
                (43, 0.),
                (87, 0.),
                (88, 0.),
            ])
            .chain([(89, 1.)])
            .map(|(id, v)| (id, Value::Float(v)))
            .chain([(29, color.clone()), (30, color)])
            .collect();
        params.retain(|(id, _)| more.iter().all(|(other, _)| other != id));
        params.extend(more);
        let inst = instance("CC Particle World", params);
        let p = EffectParams {
            time: Time::from_seconds(3.),
            ..EffectParams::new(&inst)
        };
        let out = builtin(&inst.effect)
            .render(&mut target, &p, &input, rect)
            .unwrap();
        target.finish().unwrap();
        Pixels::download(&gpu, &out)
    };
    let near = |got: f32, want: f32, by: f32, what: &str| {
        assert!((got - want).abs() <= by, "{what}: {got}, in AE {want}");
    };
    let wide = |a: &Pixels, y: i32| (0..640).filter(|&x| a.get(x, y)[3] > 0.5).count() as f32;
    let sized = |kind, size| {
        vec![
            (23, Value::Int(kind)),
            (24, Value::Float(size)),
            (25, Value::Float(size)),
        ]
    };
    // QuadPolygon and Cube, straight on: how large, and lit from in front.
    for (kind, width) in [(12, 99.), (16, 100.)] {
        let a = draw(sized(kind, 2.));
        near(wide(&a, 180), width, 1., "width");
        let [r, g, b, _] = a.get(320, 180);
        near(r, 0.689, 0.004, "red");
        near(g, 0.375, 0.004, "green");
        near(b, 1., 0.001, "blue");
        // From behind.
        let mut from_behind = sized(kind, 2.);
        from_behind.push((89, Value::Float(-1.)));
        let [r, g, b, _] = draw(from_behind).get(320, 180);
        near(r, 0.314, 0.004, "red");
        near(g, 0., 0.001, "green");
        near(b, 0.625, 0.004, "blue");
    }
    // A cube turned by the camera shows its right side in its own light.
    let mut turned = sized(16, 2.);
    turned.extend([(35, Value::Float(30.)), (87, Value::Float(1.))]);
    turned.push((89, Value::Float(0.)));
    near(draw(turned).get(375, 180)[2], 0.625, 0.004, "right side");
    // Tetrahedron: a square on its corner.
    let a = draw(sized(15, 4.));
    near(wide(&a, 180), 198., 3., "width");
    near(wide(&a, 131), 99., 4., "width halfway up");
    near(a.get(320, 160)[1], 0.168, 0.004, "green");
    // The depth cue, its fog green.
    for (z, distance, left) in [
        (-0.5, 2., 0.713),
        (0., 2., 0.347),
        (1., 4., 0.423),
        (2., 4., 0.102),
    ] {
        let mut fog = sized(4, 2.);
        fog.extend([
            (9, Value::Float(z)),
            (82, Value::Int(3)),
            (83, Value::Float(distance)),
            (84, Value::Color([0., 1., 0., 1.])),
        ]);
        near(draw(fog).get(320, 180)[2], left, 0.01, "in the fog");
    }
}

/// CC Particle World through the comp's camera, in After Effects 26.2.1: where its particles
/// are that stand still off the middle, and how much of them there is.
#[test]
fn particle_world_is_seen_by_the_comps_camera_as_in_ae() {
    use bae_render::camera::Camera;
    use glam::{DAffine2, DMat3, DMat4, DVec2, DVec3};
    let Some(gpu) = context() else { return };
    let mut target = Standalone::new(gpu.clone(), TextureFormat::Rgba32Float);
    let of_comp = Camera::default_for(640, 360, 1.);
    let aside = Camera::from_transform(
        DMat4::IDENTITY,
        DVec3::new(620., 0., -700.),
        Some(DVec3::new(320., 180., 0.)),
        DVec3::ZERO,
        DVec3::ZERO,
        of_comp.zoom,
    );
    let params = [
        (4, 2.),
        (5, 1.),
        (7, 0.08),
        (8, -0.06),
        (9, 0.6),
        (10, 0.),
        (11, 0.),
        (12, 0.),
        (16, 0.),
        (18, 0.),
        (24, 0.5),
        (25, 0.5),
        (26, 0.),
        (27, 100.),
        (41, 0.),
    ];
    let params = params.map(|(id, v)| (id, Value::Float(v))).into_iter();
    let inst = instance(
        "CC Particle World",
        params.chain([(23, Value::Int(4))]).collect(),
    );
    // Half as large, the layer lies up and to the left of the comp's middle, which moves
    // nothing in it. A 3D layer has AE's default camera when the comp has none.
    for (camera, layer_3d, whole, [x, y, much]) in [
        (None, false, true, [354.3, 154.4, 208.]),
        (None, true, true, [355.8, 153.1, 231.]),
        (Some(of_comp), false, true, [355.8, 153.1, 231.]),
        (Some(aside), false, true, [480.6, 87.7, 312.]),
        (None, false, false, [177.3, 77.3, 52.]),
        (None, true, false, [181.1, 74.4, 78.]),
        (Some(of_comp), false, false, [181.1, 74.4, 78.]),
        (Some(aside), false, false, [253.8, 36.1, 104.]),
    ] {
        let ([w, h], corner) = match whole {
            true => ([640, 360], DVec2::ZERO),
            false => ([320, 180], DVec2::new(40., 30.)),
        };
        let rect = IRect::from_size(w, h);
        let scene = bae_render::effect::EffectScene {
            projection: DMat3::from_translation(corner),
            light: None,
            default_camera: None,
            camera,
            size: [640, 360],
            placement: DAffine2::from_translation(corner),
            layer_light: None,
            world: DMat4::from_translation(corner.extend(0.)),
            lights: Vec::new(),
        };
        let p = EffectParams {
            time: Time::from_seconds(2.),
            scene: Some(&scene),
            layer_3d,
            ..EffectParams::new(&inst)
        };
        let input = test_image(rect).upload(&gpu, TextureFormat::Rgba32Float);
        let out = builtin(&inst.effect)
            .render(&mut target, &p, &input, rect)
            .unwrap();
        target.finish().unwrap();
        let a = Pixels::download(&gpu, &out);
        let (mut sum, mut at) = (0., DVec2::ZERO);
        for (px, py) in (0..h as i32).flat_map(|y| (0..w as i32).map(move |x| (x, y))) {
            let here = f64::from(a.get(px, py)[3]);
            sum += here;
            at += here * DVec2::new(f64::from(px), f64::from(py));
        }
        let got = [at.x / sum, at.y / sum, sum];
        assert!(
            (got[0] - x).abs() < 0.5 && (got[1] - y).abs() < 0.5 && (sum / much - 1.).abs() < 0.07,
            "{camera:?}, 3D {layer_3d}, {w} wide: {got:?}, in AE {x}, {y}, {much}"
        );
    }
}

/// Which of CC Particle World's particles are on top: the newest of those as far from the eye
/// as its focal length or farther, and over them the oldest of those nearer. All stand still
/// in one line of sight and redden with age; the red there is in After Effects 26.2.1.
#[test]
fn particle_world_puts_new_ones_on_top_behind_and_old_ones_in_front() {
    use bae_render::camera::Camera;
    use glam::{DAffine2, DMat3, DMat4, DVec3};
    let Some(gpu) = context() else { return };
    let rect = IRect::from_size(320, 180);
    let input = test_image(rect).upload(&gpu, TextureFormat::Rgba16Float);
    let mut target = Standalone::new(gpu.clone(), TextureFormat::Rgba16Float);
    let zoom = Camera::default_for(320, 180, 1.).zoom;
    // Particle Type, Birth Rate, Distance, Position Z, Radius Z, and how far from the layer
    // the comp's camera is. (300 are too many for one go.)
    for (kind, rate, distance, z, deep, camera, red_in_ae) in [
        (4, 10., 1., 0., 0., None, 0.),
        (4, 10., 1., 0.02, 0., None, 0.),
        (4, 10., 1., -0.02, 0., None, 0.96),
        (4, 10., 2., -0.6, 0., None, 0.),
        (4, 10., 2., -1.2, 0., None, 0.96),
        (4, 10., 0.6, 0.2, 0., None, 0.96),
        (4, 10., 0.6, 0.7, 0., None, 0.),
        (4, 10., 1., 0., 0.3, None, 0.96),
        (4, 300., 1., 0.02, 0., None, 0.),
        (4, 300., 1., -0.02, 0., None, 0.96),
        (12, 10., 1., 0.02, 0., None, 0.13),
        (12, 10., 1., -0.02, 0., None, 0.99),
        (16, 10., 1., 0.02, 0., None, 0.22),
        (16, 10., 1., -0.02, 0., None, 0.99),
        (4, 10., 1., -1., 0., Some(800.), 0.),
        (4, 10., 1., -1.3, 0., Some(800.), 0.96),
        (4, 10., 1., 0.2, 0., Some(250.), 0.96),
        (4, 10., 1., 0.8, 0., Some(250.), 0.),
    ] {
        let still = [10, 11, 16, 18, 26].map(|id| (id, 0.));
        let numbers = [(4, rate), (5, 1.), (9, z), (12, deep), (24, 1.), (25, 1.)];
        let numbers = still.into_iter().chain(numbers);
        let params = numbers.chain([(27, 100.), (33, distance)]);
        let params = params.map(|(id, v)| (id, Value::Float(v))).chain([
            (23, Value::Int(kind)),
            (28, Value::Int(2)),
            (29, Value::Color([0., 1., 0., 1.])),
            (30, Value::Color([1., 1., 0., 1.])),
        ]);
        let inst = instance("CC Particle World", params.collect());
        let scene = bae_render::effect::EffectScene {
            projection: DMat3::IDENTITY,
            light: None,
            default_camera: None,
            camera: camera.map(|away: f64| {
                Camera::new(DMat4::from_translation(DVec3::new(160., 90., -away)), zoom)
            }),
            size: [320, 180],
            placement: DAffine2::IDENTITY,
            layer_light: None,
            world: DMat4::IDENTITY,
            lights: Vec::new(),
        };
        let p = EffectParams {
            time: Time::from_seconds(2.),
            scene: Some(&scene),
            ..EffectParams::new(&inst)
        };
        let out = builtin(&inst.effect)
            .render(&mut target, &p, &input, rect)
            .unwrap();
        target.finish().unwrap();
        let [red, green, _, _] = Pixels::download(&gpu, &out).get(160, 90);
        assert!(
            green > 0.5 && (red / green - red_in_ae).abs() < 0.2,
            "type {kind}, rate {rate}, distance {distance}, at {z}, {deep} deep, camera \
             {camera:?}: {red} of {green}, in AE {red_in_ae}"
        );
    }

    // In a project of 32 bpc AE draws it in 16: added up it is no more than white.
    let inst = instance(
        "CC Particle World",
        vec![(4, Value::Float(20.)), (39, Value::Int(3))],
    );
    let p = EffectParams {
        time: Time::from_seconds(2.),
        float: true,
        ..EffectParams::new(&inst)
    };
    let mut target = Standalone::new(gpu.clone(), TextureFormat::Rgba32Float);
    let input = test_image(rect).upload(&gpu, TextureFormat::Rgba32Float);
    let out = builtin(&inst.effect)
        .render(&mut target, &p, &input, rect)
        .unwrap();
    target.finish().unwrap();
    let most = Pixels::download(&gpu, &out).data.into_iter().flatten();
    let most = most.fold(0., f32::max);
    assert!((0.99..=1.).contains(&most), "{most}");
}

/// What AE's plug-in keeps of CC Particle World with this Opacity Map.
fn state(first: u8, map: fn(usize) -> f32) -> (u32, Value) {
    let mut state = vec![0; 92];
    state[0] = first;
    state.extend((0..257).flat_map(|i| map(i).to_le_bytes()));
    state.extend([0; 300]);
    (STATE_PARAM, Value::Bytes(state.into()))
}

/// Its Opacity Map is in what AE's plug-in keeps of it, not in its parameters.
#[test]
fn particle_world_takes_its_opacity_map_from_the_plug_ins_data() {
    let Some(gpu) = context() else { return };
    let rect = IRect::from_size(128, 96);
    let input = test_image(rect).upload(&gpu, TextureFormat::Rgba16Float);
    let mut target = Standalone::new(gpu.clone(), TextureFormat::Rgba16Float);
    let mut seen = |state: Option<(u32, Value)>| {
        let inst = instance("CC Particle World", state.into_iter().collect());
        let p = EffectParams {
            time: Time::from_seconds(1.5),
            ..EffectParams::new(&inst)
        };
        let out = builtin(&inst.effect)
            .render(&mut target, &p, &input, rect)
            .unwrap();
        target.finish().unwrap();
        let data = Pixels::download(&gpu, &out).data;
        data.iter().map(|p| p[3]).sum::<f32>()
    };
    let new = seen(None);
    let third = |i: usize| 1. - (1. - (3. * i.min(256 - i) as f32 / 256.).min(1.)).powi(3);
    assert_eq!(seen(Some(state(9, third))), new);
    assert_eq!(seen(Some(state(9, |_| 0.))), 0.);
    let late = seen(Some(state(9, |i| f32::from(u8::from(i > 128)))));
    assert!(late > 0.2 * new && late < 0.95 * new, "{late} of {new}");

    // Where the plug-in is installed BAE draws in its place, unless it cannot read that.
    let own = builtin("CC Particle World").effect();
    let in_its_place = own.stand_in(own.def()).unwrap();
    let draws = |state| {
        let inst = instance("CC Particle World", vec![state]);
        let drawn = in_its_place.resolve_alias_by_keys(&inst, &mut |_| Vec::new());
        // (As where no plug-in is: `ink::told`.)
        assert!(drawn.iter().all(|(e, _)| e.draws_beyond_masks()));
        drawn.is_some()
    };
    assert!(draws(state(9, third)));
    assert!(!draws(state(8, third)) && !draws(state(9, |_| 7.)));
}

#[test]
fn long_lived_floor_particles_match_after_a_backward_seek() {
    let Some(gpu) = context() else { return };
    let rect = IRect::from_size(80, 64);
    let input = test_image(rect).upload(&gpu, TextureFormat::Rgba16Float);
    let inst = instance(
        "CC Particle World",
        vec![
            (4, Value::Float(0.00001)),
            (5, Value::Float(3000.)),
            (16, Value::Float(0.)),
            (18, Value::Float(0.02)),
            (23, Value::Int(4)),
            (24, Value::Float(2.)),
            (25, Value::Float(2.)),
            (66, Value::Int(4)),
        ],
    );
    let mut target = Standalone::new(gpu.clone(), TextureFormat::Rgba16Float);
    let mut render = |seconds| {
        let p = EffectParams {
            time: Time::from_seconds(seconds),
            ..EffectParams::new(&inst)
        };
        let out = builtin(&inst.effect)
            .render(&mut target, &p, &input, rect)
            .unwrap();
        target.finish().unwrap();
        Pixels::download(&gpu, &out).data
    };
    let late = render(2999.);
    assert!(late.iter().any(|p| p[3] > 0.1));
    assert_ne!(render(10.), late);
    assert_eq!(render(2999.), late);
}

#[test]
fn simulation_presets_render_finite_pixels_in_both_working_formats() {
    let Some(gpu) = context() else { return };
    let rect = IRect::from_size(80, 64);
    for format in [TextureFormat::Rgba16Float, TextureFormat::Rgba32Float] {
        let input = test_image(rect).upload(&gpu, format);
        // Where the picture is not whole there is no ball, as in AE.
        let whole = Pixels::new(rect, |x, y| [x as f32 / 80., y as f32 / 64., 0.5, 1.]);
        let whole = whole.upload(&gpu, format);
        let mut target = Standalone::new(gpu.clone(), format);
        for info in bae_effects::builtins()
            .iter()
            .map(|b| &b.info)
            .filter(|fx| fx.category == "Simulation")
        {
            let values = if info.match_name == "CC Scatterize" {
                vec![(1, Value::Float(8.))]
            } else {
                vec![]
            };
            let inst = instance(&info.match_name, values);
            let p = EffectParams {
                time: Time::from_seconds(0.375),
                ..EffectParams::new(&inst)
            };
            let input = if info.match_name == "CC Ball Action" {
                &whole
            } else {
                &input
            };
            let out = builtin(&inst.effect)
                .render(&mut target, &p, input, rect)
                .unwrap();
            target.finish().unwrap();
            let image = Pixels::download(&gpu, &out);
            assert!(
                image.data.iter().flatten().all(|v| v.is_finite()),
                "{}",
                inst.effect
            );
            assert!(image.data.iter().any(|p| p[3] > 0.), "{}", inst.effect);
        }
    }
}

/// What says it does not read the time is kept from frame to frame, so it has to be
/// the same at any time.
#[test]
fn what_stays_the_same_says_so() {
    let Some(gpu) = context() else { return };
    let rect = IRect::from_size(80, 64);
    let whole = Pixels::new(rect, |x, y| [x as f32 / 80., y as f32 / 64., 0.5, 1.]);
    let input = whole.upload(&gpu, TextureFormat::Rgba16Float);
    let mut still = Vec::new();
    for info in bae_effects::builtins().iter().map(|b| &b.info) {
        if info.category != "Simulation" {
            continue;
        }
        // CC Star Burst with Speed at 0.
        let stopped = info.match_name == "CC Star Burst";
        let params = if stopped {
            vec![(2, Value::Float(0.))]
        } else {
            vec![]
        };
        let inst = instance(&info.match_name, params);
        let varies = |p: &EffectParams<'_>| builtin(&inst.effect).effect().varies_with_time(p);
        if varies(&EffectParams::new(&inst)) {
            continue;
        }
        still.push(info.match_name.as_str());
        let mut target = Standalone::new(gpu.clone(), TextureFormat::Rgba16Float);
        let mut draw = |seconds| {
            let p = EffectParams {
                time: Time::from_seconds(seconds),
                ..EffectParams::new(&inst)
            };
            let out = builtin(&inst.effect)
                .render(&mut target, &p, &input, rect)
                .unwrap();
            target.finish().unwrap();
            Pixels::download(&gpu, &out).data
        };
        assert_eq!(draw(0.3), draw(2.), "{}", inst.effect);
    }
    still.sort_unstable();
    let known = [
        "APC CardDanceCam",
        "APC Caustics",
        "CC Ball Action",
        "CC Hair",
        "CC Scatterize",
        "CC Star Burst",
    ];
    assert_eq!(still, known);
    let moving = instance("CC Star Burst", vec![]);
    let varies = builtin(&moving.effect).effect();
    assert!(varies.varies_with_time(&EffectParams::new(&moving)));
}

#[path = "common/time_scene.rs"]
mod time_scene;
use time_scene::{CLIP, effect, path, pixels, renderer, solid};

#[test]
fn particle_texture_clocks_match_in_playback_and_after_a_seek() {
    let Some(mut r) = renderer() else { return };
    for mode in [1, 2, 3] {
        let scene = |t: Time| {
            let mut comp = RenderComp::new(path("/comps/main"), 64, 8);
            comp.time = t;
            let mut emitter = solid(CLIP, 64, [1.; 4]);
            emitter.time = t;
            // Exactly one particle, born at 0.5 s, stationary for its whole life.
            let mut params = vec![
                (4, Value::Float(0.008)),
                (23, Value::Int(24)),
                (24, Value::Float(4.)),
                (25, Value::Float(4.)),
                (29, Value::Color([1.; 4])),
                (30, Value::Color([1.; 4])),
                (45, Value::PrimRef(path("/comps/main/layers/texture"))),
                (47, Value::Int(mode)),
            ];
            params.extend([10, 11, 12, 16, 18, 26, 42, 43].map(|id| (id, Value::Float(0.))));
            // It does not fade in, nor out.
            params.push(state(9, |_| 1.));
            emitter
                .effects
                .push(effect("particles", "CC Particle World", params));
            let color = match t.as_seconds() {
                s if s < 0.5 => [1., 0., 0., 1.],
                s if s < 0.9 => [0., 1., 0., 1.],
                _ => [0., 0., 1., 1.],
            };
            let mut texture = solid("/comps/main/layers/texture", 64, color);
            texture.visible = false;
            texture.time = t;
            comp.layers = vec![emitter, texture];
            comp
        };
        let render = |r: &mut Renderer, frame| pixels(r, scene, f64::from(frame) / 24.);
        let cold = render(&mut r, 30);
        let channel = match mode {
            1 => 0,
            2 => 2,
            _ => 1,
        };
        assert!(
            cold.as_chunks::<4>().0.iter().any(|p| p[channel] > 128),
            "texture mode {mode}"
        );
        for frame in 0..30 {
            let image = render(&mut r, frame);
            if mode == 1 && frame > 12 {
                assert_eq!(image, cold, "birth texture changed at frame {frame}");
            }
        }
        assert_eq!(render(&mut r, 30), cold);
        let _ = render(&mut r, 180);
        assert_eq!(render(&mut r, 30), cold);
    }
}

/// The first four frames as each effect is when it is applied, in After Effects 26.2.1: how
/// many pixels of a 1920 x 1080 layer are lit, at 30 frames a second. CC Particle World has
/// particles in the first frame, the older ones none before the third.
#[test]
fn particles_begin_with_the_frame_they_begin_with_in_ae() {
    let Some(gpu) = context() else { return };
    let rect = IRect::from_size(1920, 1080);
    let format = TextureFormat::Rgba16Float;
    let input = Pixels::new(rect, |_, _| [0., 0., 0., 1.]).upload(&gpu, format);
    let mut target = Standalone::new(gpu.clone(), format);
    let mut lit = |name: &str, frame: i64| {
        let inst = instance(name, vec![]);
        let mut p = EffectParams::new(&inst);
        p.layer_bounds = rect;
        p.frame_rate = bae_model::FrameRate::FPS_30;
        p.time = p.frame_rate.frame_to_time(frame);
        let out = builtin(name).render(&mut target, &p, &input, rect);
        let out = out.unwrap();
        target.finish().unwrap();
        let shown = |c: &&[f32; 4]| c[..3].iter().any(|v| *v > 8.5 / 255.);
        Pixels::download(&gpu, &out)
            .data
            .iter()
            .filter(shown)
            .count()
    };
    for (name, in_ae) in [
        ("CC Particle World", [3618, 11933, 20702, 29293]),
        ("CC Particle Systems II", [0, 0, 11725, 22451]),
        ("CC PS Classic", [0, 0, 404, 1887]),
        ("CC PS LE Classic", [0, 0, 4658, 7254]),
    ] {
        let got = [0, 1, 2, 3].map(|frame| lit(name, frame));
        println!("{name}: {got:?}, in AE {in_ae:?}");
        for (got, in_ae) in got.into_iter().zip(in_ae) {
            assert_eq!(got == 0, in_ae == 0, "{name}");
            let off = got.abs_diff(in_ae);
            assert!(off <= in_ae * 3 / 10 + 2500, "{name}: {got}, in AE {in_ae}");
        }
    }
}

/// What the particles of CC PS Classic and CC PS LE Classic grow with, in After Effects
/// 26.2.1: Velocity in Rain Drops and Star Light, Turbulence in the others that are not lines.
/// How much of a 640 x 360 layer they cover, by both.
#[test]
fn classic_particles_grow_with_velocity_or_turbulence() {
    let Some(gpu) = context() else { return };
    let rect = IRect::from_size(640, 360);
    let input =
        Pixels::new(rect, |_, _| [0.5, 0.5, 0.5, 1.]).upload(&gpu, TextureFormat::Rgba16Float);
    let mut target = Standalone::new(gpu.clone(), TextureFormat::Rgba16Float);
    let ids = |le| match le {
        // Velocity, Birth Rate, Gravity, Turbulence, Animation.
        true => [4, 5, 7, 8, 12],
        false => [1, 2, 4, 5, 9],
    };
    let mut covered = |le: bool, animation: i64, velocity: f64, turbulence: f64| {
        let [v, rate, gravity, t, a] = ids(le);
        let mut params = vec![
            (v, Value::Float(velocity)),
            (rate, Value::Float(2.)),
            (gravity, Value::Float(0.)),
            (t, Value::Float(turbulence)),
            (a, Value::Int(animation)),
        ];
        if le {
            params.extend([(1, Value::Float(0.5)), (2, Value::Float(0.5))]);
        }
        let name = if le {
            "CC PS LE Classic"
        } else {
            "CC PS Classic"
        };
        let inst = instance(name, params);
        let p = EffectParams {
            time: Time::from_seconds(2.),
            ..EffectParams::new(&inst)
        };
        let out = builtin(&inst.effect)
            .render(&mut target, &p, &input, rect)
            .unwrap();
        target.finish().unwrap();
        let data = Pixels::download(&gpu, &out).data;
        data.iter().filter(|c| c[3] > 0.1).count() as f32 / data.len() as f32
    };
    // (Velocity, Turbulence) of 1 and 1, 0.5 and 1, 1 and 2, 0 and 1, 1 and 0.
    for (le, animation, in_ae) in [
        (false, 12, [0.101, 0.026, 0.101, 0., 0.101]),
        (false, 13, [0.111, 0.029, 0.111, 0., 0.111]),
        (false, 14, [0.635, 0.702, 0.990, 0.747, 0.]),
        (true, 21, [0.236, 0.119, 0.468, 0.053, 0.]),
    ] {
        let settings = [(1., 1.), (0.5, 1.), (1., 2.), (0., 1.), (1., 0.)];
        for ((velocity, turbulence), want) in settings.into_iter().zip(in_ae) {
            let got = covered(le, animation, velocity, turbulence);
            assert!(
                (got - want).abs() < 0.25 * want + 0.01,
                "LE {le}, {animation}, velocity {velocity}, turbulence {turbulence}: {got}, in AE {want}"
            );
        }
    }
    // Drops that do not grow leave no streak either.
    assert_eq!(covered(false, 17, 1., 0.), 0.);
}

#[test]
fn classic_emitters_render_births_with_the_selected_animation_and_opacity() {
    let Some(gpu) = context() else { return };
    let rect = IRect::from_size(96, 64);
    let format = TextureFormat::Rgba16Float;
    let input = test_image(rect).upload(&gpu, format);
    let mut target = Standalone::new(gpu.clone(), format);
    for (name, offset) in [("CC PS Classic", 0), ("CC PS LE Classic", 3)] {
        let mut draw = |mode, opacity| {
            let emit = instance(
                name,
                vec![
                    (offset + 6, Value::Float(opacity)),
                    (offset + 9, Value::Int(mode)),
                ],
            );
            let mut params = EffectParams::new(&emit);
            params.time = Time::from_seconds(0.5);
            let out = builtin(name)
                .render(&mut target, &params, &input, rect)
                .unwrap();
            target.finish().unwrap();
            Pixels::download(&gpu, &out).data
        };
        let burst = draw(1, 75.);
        assert!(burst.iter().any(|p| p[3] > 0.1));
        assert_ne!(burst, draw(5, 75.), "{name} twirl");
        assert!(draw(1, 0.).iter().all(|p| p[3] == 0.), "{name} opacity");
    }
}

/// Card Wipe, Card Dance and Shatter with "Comp Camera": the layer is in the comp's middle
/// for it, wherever it lies; a 2D layer of a comp without a camera shows nothing, a 3D one
/// AE's usual one (AE 26.2.1).
#[test]
fn cards_and_pieces_are_seen_by_the_comps_camera() {
    use bae_render::camera::Camera;
    use glam::{DAffine2, DMat3, DMat4, DVec2, DVec3};
    let Some(gpu) = context() else { return };
    let rect = IRect::from_size(320, 180);
    let format = TextureFormat::Rgba32Float;
    let input = test_image(rect).upload(&gpu, format);
    let turned = DMat4::from_rotation_y(0.3) * DMat4::from_rotation_x(-0.2);
    let camera = Camera::new(
        DMat4::from_translation(DVec3::new(200., 80., -700.)) * turned,
        800.,
    );
    for (effect, menu, more) in [
        ("APC CardWipeCam", 28, vec![(2, Value::Float(50.))]),
        ("APC CardDanceCam", 66, vec![(46, Value::Float(30.))]),
        ("APC Shatter", 72, vec![(2, Value::Int(1))]),
    ] {
        let draw = |camera: Option<Camera>, corner: [f64; 2], layer_3d: bool| {
            let mut params = more.clone();
            params.push((menu, Value::Int(3)));
            let inst = instance(effect, params);
            let corner = DVec2::from_array(corner);
            let scene = bae_render::effect::EffectScene {
                projection: DMat3::from_translation(corner),
                light: None,
                default_camera: None,
                camera,
                size: [640, 360],
                placement: DAffine2::from_translation(corner),
                layer_light: None,
                world: DMat4::from_translation(corner.extend(0.)),
                lights: Vec::new(),
            };
            let p = EffectParams {
                time: Time::from_seconds(0.4),
                scene: Some(&scene),
                layer_3d,
                ..EffectParams::new(&inst)
            };
            let mut target = Standalone::new(gpu.clone(), format);
            let out = builtin(effect)
                .render(&mut target, &p, &input, rect)
                .unwrap();
            target.finish().unwrap();
            Pixels::download(&gpu, &out).data
        };
        let seen = draw(Some(camera), [160., 90.], false);
        assert!(seen.iter().any(|c| c[3] > 0.1), "{effect}");
        assert_eq!(
            draw(Some(camera), [10., 150.], false),
            seen,
            "{effect}: elsewhere"
        );
        let nothing = draw(None, [160., 90.], false);
        assert!(nothing.iter().all(|c| *c == [0.; 4]), "{effect}: no camera");
        let usual = Camera::default_for(640, 360, 1.);
        let usual = draw(Some(usual), [160., 90.], true);
        assert!(usual.iter().any(|c| c[3] > 0.1), "{effect}");
        assert_eq!(draw(None, [160., 90.], true), usual, "{effect}: a 3D layer");
    }
}

/// How far Card Dance's cards go, as measured in AE 26.2.1: 6 by 4 of them on a layer of 640
/// by 360. A position of 1 is a fifth of the layer's width in each direction, a map gives -1
/// to 1, and an edge is as sharp as eight parts of a pixel.
#[test]
fn cards_dance_as_far_as_in_ae() {
    let Some(gpu) = context() else { return };
    let r = IRect::from_size(640, 360);
    let white = Pixels::new(r, |_, _| [1.; 4]).upload(&gpu, TextureFormat::Rgba32Float);
    let f = Value::Float;
    let map = bae_model::PrimPath::new("/comps/main/layers/map").unwrap();
    // Red runs from left to right; grey rises by 2 of 255 from a card's middle to the pixel
    // right of it, and by 2 to the one above it.
    let ramp = Pixels::new(r, |x, _| [x as f32 / 639., 0.25, 0.25, 1.]);
    let slope = Pixels::new(r, |x, y| {
        let off = (x % 107 - 53) as f32 - (y % 90 - 45) as f32;
        let v = 0.5 + 2. * off.clamp(-3., 3.) / 255.;
        [v, v, v, 1.]
    });
    let draw = |params: Vec<(u32, Value)>, maps: &Pixels| {
        let mut all = vec![(4, f(4.)), (6, f(6.)), (10, Value::PrimRef(map.clone()))];
        all.extend(params);
        let inst = instance("APC CardDanceCam", all);
        let p = EffectParams::new(&inst);
        let fx = builtin(&inst.effect);
        let mut target = Standalone::new(gpu.clone(), TextureFormat::Rgba32Float);
        let dep = fx.effect().layer_dependencies(&p);
        let dep = dep.into_iter().find(|d| d.layer == map).unwrap();
        let image = maps.upload(&gpu, TextureFormat::Rgba32Float);
        target.set_effect_inputs(vec![(dep, image)], vec![]);
        let out = fx.render(&mut target, &p, &white, r).unwrap();
        target.finish().unwrap();
        Pixels::download(&gpu, &out)
    };
    // Where something begins or ends along a line.
    let edges = |line: Vec<f32>| {
        let mut all = Vec::new();
        let mut run = line[0] > 0.5;
        for (i, a) in line.iter().enumerate().skip(1) {
            let (a, before) = (f64::from(*a), f64::from(line[i - 1]));
            let next = line.get(i + 1).map_or(a, |v| f64::from(*v));
            if !run && a > 0. {
                all.push(i as f64 + 1. - if next >= a { a } else { 1. });
                run = true;
            } else if run && a < 0.999 {
                all.push(i as f64 + if before > 0.999 { a } else { 0. });
                run = false;
            }
        }
        all
    };
    let rows = |out: &Pixels| edges((0..640).map(|x| out.get(x, 200)[3]).collect());
    let columns = |out: &Pixels| edges((0..360).map(|y| out.get(300, y)[3]).collect());
    type Ae<'a> = (&'a str, Vec<(u32, Value)>, &'a [f64], &'a [f64]);
    let cases: [Ae<'_>; 7] = [
        ("X", vec![(22, f(0.1))], &[12.75], &[]),
        ("Y", vec![(28, f(0.1))], &[], &[347.25]),
        ("Z", vec![(34, f(-0.5))], &[15.25, 624.75], &[8.62, 351.37]),
        (
            "X Scale",
            vec![(58, f(0.5))],
            &[
                26.63, 80., 133.38, 186.63, 240., 293.38, 346.63, 400., 453.38, 506.62, 560.01,
                613.37,
            ],
            &[],
        ),
        (
            "Red",
            vec![(18, Value::Int(3)), (20, f(0.2))],
            &[
                85.25, 94., 200.63, 209.12, 315.76, 324.38, 431.13, 439.75, 546.37, 554.88,
            ],
            &[],
        ),
        // 50 times 2 of 255 to the right, a fifth of the layer's width each.
        (
            "slope to the right",
            vec![(18, Value::Int(7)), (20, f(0.25))],
            &[12.5],
            &[],
        ),
        (
            "slope up",
            vec![(18, Value::Int(8)), (20, f(0.25))],
            &[12.5],
            &[],
        ),
    ];
    for (what, params, across, down) in cases {
        let maps = if what.starts_with("slope") {
            &slope
        } else {
            &ramp
        };
        let out = draw(params, maps);
        for (got, want) in [(rows(&out), across), (columns(&out), down)] {
            if want.is_empty() {
                continue;
            }
            assert_eq!(got.len(), want.len(), "{what}: {got:?}");
            for (a, b) in got.iter().zip(want) {
                // (AE's are read from a picture of colours, to a quarter of a pixel.)
                assert!((a - b).abs() < 0.3, "{what}: {got:?}, AE {want:?}");
            }
        }
    }
    // The slopes of red are nothing in AE.
    for menu in [9, 10] {
        let out = draw(vec![(18, Value::Int(menu)), (20, f(4.))], &slope);
        assert!(out.data.iter().all(|c| c[3] > 0.999), "{menu}");
    }
}

/// The orders of Card Dance's turns and of its changes: a single card, whose points are where
/// AE 26.2.1 has them. X and Y turn one way, Z the other.
#[test]
fn a_card_turns_in_the_order_of_the_menu() {
    use glam::{DMat3, DVec2, DVec3};
    let Some(gpu) = context() else { return };
    let r = IRect::from_size(640, 360);
    let input = Pixels::new(r, |x, y| [x as f32 / 640., y as f32 / 360., 0., 1.])
        .upload(&gpu, TextureFormat::Rgba32Float);
    let orders = [
        [0, 1, 2],
        [0, 2, 1],
        [1, 0, 2],
        [1, 2, 0],
        [2, 0, 1],
        [2, 1, 0],
    ];
    let angles = [30f64, 40., 50.];
    let turns = [
        DMat3::from_rotation_x(angles[0].to_radians()),
        DMat3::from_rotation_y(angles[1].to_radians()),
        DMat3::from_rotation_z(-angles[2].to_radians()),
    ];
    let size = DVec3::new(0.6, 0.8, 1.);
    let shift = DVec3::new(0.3 * 128., -0.2 * 128., 0.);
    for (turning, changing) in (0..6).map(|i| (i, 5)).chain((0..6).map(|i| (0, i))) {
        let f = Value::Float;
        let inst = instance(
            "APC CardDanceCam",
            vec![
                (4, f(1.)),
                (6, f(1.)),
                (14, Value::Int(turning as i64 + 1)),
                (16, Value::Int(changing as i64 + 1)),
                (22, f(0.3)),
                (28, f(0.2)),
                (40, f(angles[0])),
                (46, f(angles[1])),
                (52, f(angles[2])),
                (58, f(size.x)),
                (64, f(size.y)),
                (94, f(0.)),
                (104, f(1.)),
            ],
        );
        let mut target = Standalone::new(gpu.clone(), TextureFormat::Rgba32Float);
        let p = EffectParams::new(&inst);
        let out = builtin(&inst.effect)
            .render(&mut target, &p, &input, r)
            .unwrap();
        target.finish().unwrap();
        let out = Pixels::download(&gpu, &out);
        let turn = orders[turning]
            .iter()
            .fold(DMat3::IDENTITY, |m, &i| turns[i] * m);
        let mut seen = 0;
        for at in [
            [0., 0.],
            [100., 60.],
            [-150., 80.],
            [180., -110.],
            [-90., -100.],
        ] {
            let mut q = DVec2::from_array(at).extend(0.);
            for change in orders[changing] {
                q = [q + shift, turn * q, q * size][change];
            }
            // Two widths of the layer away, through a lens as long.
            let q = q.truncate() * 1280. / (1280. + q.z) + DVec2::new(320., 180.);
            let got = out.get(q.x.floor() as i32, q.y.floor() as i32);
            let want = [at[0] / 640. + 0.5, at[1] / 360. + 0.5];
            let off = (0..2)
                .map(|i| (f64::from(got[i]) - want[i]).abs())
                .fold(0., f64::max);
            assert!(
                got[3] == 1. && off < 0.006,
                "{turning} {changing}: {got:?} {want:?}"
            );
            seen += 1;
        }
        assert_eq!(seen, 5);
    }
}

/// Cards next to each other leave nothing dark between them, and what is clear in one shows
/// those behind it.
#[test]
fn cards_close_up_and_show_what_is_behind_them() {
    let Some(gpu) = context() else { return };
    let r = IRect::from_size(320, 180);
    let f = Value::Float;
    let draw = |params: Vec<(u32, Value)>, input: &Pixels| {
        let fx = builtin("APC CardDanceCam");
        common::run(&gpu, TextureFormat::Rgba32Float, fx, params, input, r, 1.)
    };
    let white = Pixels::new(r, |_, _| [1.; 4]);
    // All of them together, nearer: 13 by 7, whose edges are in the middle of pixels.
    let out = draw(vec![(4, f(7.)), (6, f(13.)), (34, f(0.4))], &white);
    let open = |(x, y): &(i32, i32)| out.get(*x, *y)[3] <= 0.999;
    let all = (0..180).flat_map(|y| (0..320).map(move |x| (x, y)));
    let open: Vec<_> = all
        .filter(open)
        .map(|(x, y)| (x, y, out.get(x, y)[3]))
        .collect();
    assert!(
        open.is_empty(),
        "{}: {:?}",
        open.len(),
        &open[..open.len().min(12)]
    );
    // Two cards twice as wide lie over each other, the left one on top; its right half is
    // clear.
    let two = Pixels::new(r, |x, _| match x {
        0..80 => [1., 0., 0., 1.],
        80..160 => [0.; 4],
        _ => [0., 1., 0., 1.],
    });
    let params = vec![
        (4, f(1.)),
        (6, f(2.)),
        (58, f(2.)),
        (94, f(0.)),
        (104, f(1.)),
    ];
    let out = draw(params, &two);
    assert_eq!(out.get(40, 90), [1., 0., 0., 1.]);
    assert_eq!(out.get(160, 90), [0., 1., 0., 1.]);
    assert_eq!(out.get(300, 90), [0., 1., 0., 1.]);
}

/// Shatter in squares of 64 pixels of a layer of 640 by 360, lit evenly, with nothing left
/// to chance, `t` seconds after it began.
fn shattered(
    gpu: &std::sync::Arc<bae_gpu::GpuContext>,
    layer: &Pixels,
    t: f64,
    more: &[(u32, Value)],
) -> Pixels {
    let (f, menu) = (Value::Float, Value::Int);
    // View, Pattern; Rotation Speed, Tumble Axis, Randomness, Viscosity, Mass Variance,
    // Gravity; Light Intensity, Ambient Light.
    let mut params = vec![
        (2, menu(1)),
        (6, menu(18)),
        (40, f(0.)),
        (42, menu(2)),
        (44, f(0.)),
    ];
    params.extend([
        (46, f(0.)),
        (48, f(0.)),
        (50, f(0.)),
        (100, f(0.)),
        (110, f(1.)),
    ]);
    params.retain(|(id, _)| more.iter().all(|(other, _)| other != id));
    params.extend(more.iter().cloned());
    let inst = instance("APC Shatter", params);
    let p = EffectParams {
        time: Time::from_seconds(t),
        ..EffectParams::new(&inst)
    };
    draw_shattered(gpu, layer, &p, None)
}

fn draw_shattered(
    gpu: &std::sync::Arc<bae_gpu::GpuContext>,
    layer: &Pixels,
    p: &EffectParams<'_>,
    map: Option<(&bae_model::PrimPath, &Pixels)>,
) -> Pixels {
    let fx = builtin("APC Shatter");
    let mut target = Standalone::new(gpu.clone(), TextureFormat::Rgba32Float);
    let input = layer.upload(gpu, TextureFormat::Rgba32Float);
    if let Some((path, map)) = map {
        let deps = fx.effect().layer_dependencies(p);
        let dep = deps.into_iter().find(|d| d.layer == *path).unwrap();
        let image = map.upload(gpu, TextureFormat::Rgba32Float);
        target.set_effect_inputs(vec![(dep, image)], vec![]);
    }
    let out = fx.render(&mut target, p, &input, layer.rect).unwrap();
    target.finish().unwrap();
    Pixels::download(gpu, &out)
}

/// Where there is something along a line of pixels, from and to.
fn covered(line: impl Iterator<Item = f32>) -> Vec<[usize; 2]> {
    let mut all: Vec<[usize; 2]> = Vec::new();
    let mut last = false;
    for (i, a) in line.enumerate() {
        let there = a > 1e-3;
        if there && !last {
            all.push([i, i]);
        }
        if there {
            all.last_mut().unwrap()[1] = i + 1;
        }
        last = there;
    }
    all
}

/// The pieces of Shatter go where AE 26.2.1's went, whose pictures these numbers are from:
/// blown off by a force behind the layer's middle; falling; turning.
#[test]
fn pieces_fly_fall_and_turn_as_far_as_in_ae() {
    let Some(gpu) = context() else { return };
    let r = IRect::from_size(640, 360);
    let white = Pixels::new(r, |_, _| [1.; 4]);
    let f = Value::Float;
    let along = |p: &Pixels, y: usize| covered((0..640).map(|x| p.data[y * 640 + x][3]));
    let down = |p: &Pixels, x: usize| covered((0..360).map(|y| p.data[y * 640 + x][3]));
    let same = |is: Vec<[usize; 2]>, ae: &[[usize; 2]], what: &str| {
        let near = |a: &[usize; 2], b: &[usize; 2]| (0..2).all(|i| a[i].abs_diff(b[i]) <= 1);
        let all = is.len() == ae.len() && is.iter().zip(ae).all(|(a, b)| near(a, b));
        assert!(all, "{what}: {is:?}, in AE {ae:?}");
    };
    // The default force: a radius of 0.4 of the layer's width, 0.1 behind it, strength 5.
    let blown = shattered(&gpu, &white, 0.2, &[]);
    let ae = [[0, 169], [175, 242], [286, 354], [398, 465], [471, 640]];
    same(along(&blown, 180), &ae, "across");
    let ae = [[0, 29], [35, 102], [146, 214], [258, 325], [331, 360]];
    same(down(&blown, 320), &ae, "down");
    // Not pushed, only let go, everywhere: Gravity 10.
    let all = [(28, f(2.)), (30, f(0.)), (50, f(10.))];
    same(
        down(&shattered(&gpu, &white, 0.4, &all), 320),
        &[[114, 360]],
        "falling",
    );
    // Everything at rest is the layer itself.
    let ramp = Pixels::new(r, |x, y| [x as f32 / 640., y as f32 / 360., 0.5, 1.]);
    let whole = shattered(&gpu, &ramp, 0.4, &[(28, f(0.))]);
    let (off, at, _) = common::max_diff(&whole, &ramp, r);
    assert!(off < 2e-3, "{off} at {at:?}");
    // By 26 degrees about X: the one above the middle is 0.9 as high, the middle one is not
    // turned, and both are nearer.
    let turned = [(28, f(2.)), (30, f(1.)), (40, f(0.25)), (42, Value::Int(3))];
    let turned = down(&shattered(&gpu, &white, 0.4, &turned), 320);
    let high = |r: [usize; 2]| r[1] - r[0];
    assert!(
        turned.iter().any(|r| high(*r).abs_diff(66) < 3),
        "the middle one: {turned:?}"
    );
    assert!(
        turned.iter().any(|r| high(*r).abs_diff(61) < 4),
        "one above it: {turned:?}"
    );
}

/// Two copies of a layer break the same way in AE, whatever they are called and wherever
/// they are, and so does a comp of another frame rate.
#[test]
fn copies_of_a_layer_shatter_the_same_way() {
    let Some(gpu) = context() else { return };
    let r = IRect::from_size(320, 180);
    let layer = test_image(r);
    let draw = |path: &str, rate: f64| {
        let mut inst = instance(
            "APC Shatter",
            vec![(2, Value::Int(1)), (44, Value::Float(1.))],
        );
        inst.path = bae_model::PrimPath::new(path).unwrap();
        let p = EffectParams {
            time: Time::from_seconds(0.5),
            frame_rate: bae_model::FrameRate::from_fps(rate),
            ..EffectParams::new(&inst)
        };
        draw_shattered(&gpu, &layer, &p, None).data
    };
    let one = draw("/comps/main/layers/a/effects/fx", 25.);
    assert!(one.iter().any(|c| c[3] == 0.));
    assert!(one == draw("/comps/main/layers/b/effects/fx", 25.));
    assert!(one == draw("/comps/main/layers/a/effects/fx", 60.));
}

/// A force that grows reaches the pieces one after the other, and pushes each once.
#[test]
fn a_force_that_grows_lets_the_pieces_go_one_after_the_other() {
    let Some(gpu) = context() else { return };
    let r = IRect::from_size(640, 360);
    let white = Pixels::new(r, |_, _| [1.; 4]);
    let (f, menu) = (Value::Float, Value::Int);
    let mut params = vec![(2, menu(1)), (6, menu(18)), (42, menu(2)), (28, f(0.4))];
    params.extend([44, 46, 48, 50, 100].map(|id| (id, f(0.))));
    let inst = instance("APC Shatter", params);
    let gone = |radius: &dyn Fn(f64) -> f64| {
        let p = EffectParams {
            time: Time::from_seconds(0.4),
            ..EffectParams::new(&inst)
        };
        let times = builtin("APC Shatter").effect().parameter_times(&p);
        assert_eq!(times.len(), 13, "thirty steps a second");
        let sample = |time: Time| bae_render::effect::ParameterSample {
            values: vec![(28, f(radius(time.as_seconds())))],
            time,
        };
        let samples: Vec<_> = times.into_iter().map(sample).collect();
        let p = EffectParams {
            parameter_samples: &samples,
            ..p
        };
        let out = draw_shattered(&gpu, &white, &p, None);
        out.data.iter().filter(|c| c[3] < 0.5).count()
    };
    let at_once = gone(&|_| 0.4);
    let growing = gone(&|t| t);
    let late = gone(&|t| if t < 0.39 { 0. } else { 0.4 });
    assert!(3 * at_once > 5 * growing, "{at_once}, {growing}");
    assert!(growing > 10 * late.max(1), "{growing}, {late}");
    // Once it has had them all it does nothing more.
    assert_eq!(gone(&|t| if t < 0.1 { 0.4 } else { 0. }), at_once);
}

/// What is not opaque shows what is behind it, and patches of a map are pieces, of which the
/// white ones may stay.
#[test]
fn pieces_show_what_is_behind_them_and_follow_a_map() {
    let Some(gpu) = context() else { return };
    let r = IRect::from_size(640, 360);
    let f = Value::Float;
    let half = Pixels::new(r, |_, _| [0.5; 4]);
    // Its front and its back.
    let seen = shattered(&gpu, &half, 0., &[]).data[180 * 640 + 320][3];
    assert!((seen - 0.75).abs() < 0.01, "{seen}");
    let path = bae_model::PrimPath::new("/comps/main/layers/map").unwrap();
    // A white layer with a black square in its middle.
    let map = Pixels::new(r, |x, y| {
        match (220..420).contains(&x) && (80..280).contains(&y) {
            true => [0., 0., 0., 1.],
            false => [1.; 4],
        }
    });
    let white = Pixels::new(r, |_, _| [1.; 4]);
    let draw = |stays: bool| {
        let mut params = vec![
            (2, Value::Int(1)),
            (6, Value::Int(1)),
            (8, Value::PrimRef(path.clone())),
        ];
        params.extend([44, 46, 48, 100, 40].map(|id| (id, f(0.))));
        params.extend([
            (144, Value::Bool(stays)),
            (28, f(3.)),
            (30, f(0.)),
            (50, f(10.)),
            (110, f(1.)),
        ]);
        let inst = instance("APC Shatter", params);
        let p = EffectParams {
            time: Time::from_seconds(0.4),
            ..EffectParams::new(&inst)
        };
        let out = draw_shattered(&gpu, &white, &p, Some((&path, &map)));
        [100, 300].map(|x| covered((0..360).map(|y| out.data[y * 640 + x][3])))
    };
    // Both fall by 115 pixels, or only the square does and leaves a hole.
    let [beside, through] = draw(false);
    assert!(
        beside.len() == 1 && beside[0][0].abs_diff(115) < 3,
        "{beside:?}"
    );
    assert!(
        through.len() == 1 && through[0][0].abs_diff(115) < 3,
        "{through:?}"
    );
    let [beside, through] = draw(true);
    assert_eq!(beside, [[0, 360]]);
    assert!(
        through.len() == 2 && through[0][1].abs_diff(80) < 2,
        "{through:?}"
    );
    assert!(through[1][0].abs_diff(195) < 3, "{through:?}");
}

/// A large picture is drawn in strips, each like that part of it alone, opaque or not.
#[test]
fn strips_of_a_large_shatter_fit_together() {
    let Some(gpu) = context() else { return };
    let r = IRect::from_size(1600, 1500);
    let f = Value::Float;
    let params = vec![(2, Value::Int(1)), (10, f(24.)), (76, f(25.)), (40, f(0.5))];
    let inst = instance("APC Shatter", params);
    for alpha in [1., 0.6] {
        let ramp = |x: i32, y: i32| {
            let c = [x as f32 / 1600., y as f32 / 1500., 0.5, 1.];
            c.map(|v| v * alpha)
        };
        let layer = Pixels::new(r, ramp);
        let input = layer.upload(&gpu, TextureFormat::Rgba16Float);
        let p = EffectParams {
            time: Time::from_seconds(0.4),
            input_opaque: alpha == 1.,
            ..EffectParams::new(&inst)
        };
        let draw = |part: IRect| {
            let mut target = Standalone::new(gpu.clone(), TextureFormat::Rgba16Float);
            let fx = builtin("APC Shatter");
            let out = fx.render(&mut target, &p, &input, part).unwrap();
            target.finish().unwrap();
            Pixels::download(&gpu, &out)
        };
        let whole = draw(r);
        assert!(whole.data.iter().any(|c| c[3] == 0.), "some flew off");
        // (Across where one strip of the whole ends and the next begins.)
        for from in [560, 1200] {
            let part = draw(IRect::new(100, from, 1500, from + 200));
            let inner = IRect::new(104, from + 4, 1496, from + 196);
            // (An edge right on one of a pixel's sixteen samples may have it or not. A seam
            // would be a row of them.)
            let (off, at, _) = common::max_diff(&part, &whole, inner);
            assert!(off < 0.26, "{alpha}: {off} at {at:?}");
            let apart = |y: i32| {
                let one = |x: i32| {
                    let (a, b) = (part.get(x, y), whole.get(x, y));
                    (0..4).any(|k| (a[k] - b[k]).abs() > 0.004)
                };
                (inner.x0..inner.x1).filter(|x| one(*x)).count()
            };
            let rows: Vec<usize> = (inner.y0..inner.y1).map(apart).collect();
            let (all, most) = (rows.iter().sum::<usize>(), rows.iter().max().unwrap());
            assert!(
                all < 192 * 2 && *most < 24,
                "{alpha}: {all}, {most} in a row"
            );
        }
    }
}

/// Two copies of a layer have the same rain, snow and particles, as in AE 26.2.1, where each
/// of these made the same picture on another layer, in another comp, after another effect.
/// Their own Random Seed tells them apart.
#[test]
fn copies_of_a_layer_have_the_same_particles() {
    let Some(gpu) = context() else { return };
    let r = IRect::from_size(160, 90);
    let input = test_image(r).upload(&gpu, TextureFormat::Rgba16Float);
    let draw = |effect: &str, path: &str, more: Vec<(u32, Value)>| {
        let mut inst = instance(effect, more);
        inst.path = bae_model::PrimPath::new(path).unwrap();
        let p = EffectParams {
            time: Time::from_seconds(1.2),
            ..EffectParams::new(&inst)
        };
        let mut target = Standalone::new(gpu.clone(), TextureFormat::Rgba16Float);
        let out = builtin(effect).render(&mut target, &p, &input, r).unwrap();
        target.finish().unwrap();
        Pixels::download(&gpu, &out).data
    };
    let [one, other] = [
        "/comps/a/layers/one/effects/fx",
        "/comps/b/layers/two/effects/fx",
    ];
    for effect in [
        "CSRainfall",
        "CSSnowfall",
        "CC Bubbles",
        "CC Drizzle",
        "CC Mr. Mercury",
        "CC Particle Systems II",
        "CC Particle World",
        "CC Ball Action",
        "APC Foam",
        "ADBE Playgnd",
        "APC Shatter",
        "CC Scatterize",
        "CC Star Burst",
        "CC Glue Gun",
        "CC Pixel Polly",
        "CC Hair",
        "CC PS Classic",
        "CC PS LE Classic",
    ] {
        let first = draw(effect, one, Vec::new());
        assert!(first == draw(effect, other, Vec::new()), "{effect}");
    }
    for (effect, seed) in [("CSRainfall", 22), ("CSSnowfall", 31)] {
        let first = draw(effect, one, Vec::new());
        let another = draw(effect, one, vec![(seed, Value::Float(7.))]);
        assert!(first != another, "{effect}: Random Seed");
    }
}

/// Wave World on a layer of `size`, `t` seconds in, over `ground`.
fn waves(
    size: [u32; 2],
    t: f64,
    params: Vec<(u32, Value)>,
    ground: Option<&Pixels>,
) -> Option<Pixels> {
    let gpu = context()?;
    let r = IRect::from_size(size[0], size[1]);
    let input = Pixels::new(r, |_, _| [0.5, 0.5, 0.5, 1.]).upload(&gpu, TextureFormat::Rgba16Float);
    let mut params = params;
    if ground.is_some() {
        let layer = bae_model::PrimPath::new("/comps/main/layers/ground").unwrap();
        params.push((36, Value::PrimRef(layer)));
    }
    let inst = instance("APC Wave World", params);
    let p = EffectParams {
        time: Time::from_seconds(t),
        ..EffectParams::new(&inst)
    };
    let mut target = Standalone::new(gpu.clone(), TextureFormat::Rgba16Float);
    let fx = builtin(&inst.effect);
    let below = |dep| Some((dep, ground?.upload(&gpu, TextureFormat::Rgba16Float)));
    let inputs = fx.effect().layer_dependencies(&p).into_iter();
    target.set_effect_inputs(inputs.filter_map(below).collect(), vec![]);
    let out = fx.render(&mut target, &p, &input, r).unwrap();
    target.finish().unwrap();
    Some(Pixels::download(&gpu, &out))
}

/// Grey levels of AE 26.2.1's height map, from the middle to the right and down.
#[test]
fn waves_look_as_in_ae() {
    let set = vec![(2, Value::Int(1))];
    let Some(map) = waves([640, 360], 0.6, set, None) else {
        return;
    };
    let grey = |x, y| (map.get(x, y)[0] * 255.).round() as i32;
    let right = [
        193, 195, 177, 125, 79, 88, 135, 157, 144, 123, 118, 121, 125, 126, 127,
    ];
    let down = [
        193, 195, 197, 176, 138, 96, 75, 90, 125, 151, 156, 144, 128, 120, 118,
    ];
    for (i, (right, down)) in right.into_iter().zip(down).enumerate() {
        let i = i as i32;
        let ours = [grey(320 + 16 * i, 180), grey(320, 180 + 12 * i)];
        assert!(
            (ours[0] - right).abs() < 6,
            "right {i}: AE {right}, {ours:?}"
        );
        assert!((ours[1] - down).abs() < 5, "down {i}: AE {down}, {ours:?}");
        assert_eq!(map.get(320 + 16 * i, 180)[3], 1.);
    }
    // Ten times as fast, on a coarse grid.
    let set = vec![
        (2, Value::Int(1)),
        (26, Value::Float(20.)),
        (30, Value::Float(5.)),
    ];
    let map = waves([640, 360], 0.6, set, None).unwrap();
    let ae = [
        137, 130, 114, 95, 103, 129, 131, 130, 129, 129, 129, 129, 129, 129,
    ];
    for (i, ae) in ae.into_iter().enumerate() {
        let ours = (map.get(320 + 24 * i as i32, 180)[0] * 255.).round() as i32;
        assert!((ours - ae).abs() < 6, "fast {i}: AE {ae}, {ours}");
    }
}

/// Water that is clear where it is shallow, over a ground that rises to the right out of it.
#[test]
fn shallow_water_is_clear_as_in_ae() {
    let ramp = Pixels::new(IRect::from_size(200, 200), |x, _| {
        let v = (x as f32 * 255. / 199.).floor() / 255.;
        [v, v, v, 1.]
    });
    let f = Value::Float;
    for (clear, ae) in [
        (0.1, [255, 255, 255, 165, 54, 0]),
        (0.5, [100, 78, 55, 33, 10, 0]),
    ] {
        let set = vec![
            (2, Value::Int(1)),
            (16, Value::Int(2)),
            (18, f(clear)),
            (52, f(0.)),
        ];
        let Some(map) = waves([200, 200], 0.2, set, Some(&ramp)) else {
            return;
        };
        for (i, ae) in ae.into_iter().enumerate() {
            let ours = (map.get(36 * i as i32, 100)[3] * 255.).round() as i32;
            assert!((ours - ae).abs() < 3, "{clear}, {i}: AE {ae}, {ours}");
        }
    }
}

/// From right above: the water's lines, the ground's, and the frames of white and black.
#[test]
fn the_wire_frame_is_as_in_ae() {
    let f = Value::Float;
    let set = vec![(4, f(0.)), (6, f(90.)), (26, f(10.)), (52, f(0.))];
    let Some(wire) = waves([640, 360], 0.2, set, None) else {
        return;
    };
    let span = |color: [i32; 3]| {
        let is = |x: i32, y: i32| {
            let c = wire.get(x, y);
            (0..3).all(|k| ((c[k] * 255.).round() as i32 - color[k]).abs() < 2)
        };
        let all = |r: std::ops::Range<i32>, on: &dyn Fn(i32) -> bool| {
            let first = r.clone().find(|i| on(*i)).unwrap();
            [first, r.rev().find(|i| on(*i)).unwrap()]
        };
        let across = all(0..640, &|x| (0..360).any(|y| is(x, y)));
        [across, all(0..360, &|y| (0..640).any(|x| is(x, y)))]
    };
    let ae = [
        ("water", [255, 255, 255], [[90, 549], [82, 277]]),
        ("ground", [43, 181, 84], [[145, 494], [106, 253]]),
        ("white", [95, 231, 241], [[63, 576], [71, 288]]),
        ("black", [128, 128, 255], [[111, 528], [91, 268]]),
    ];
    for (of, color, ae) in ae {
        let ours = span(color);
        let off = ours.iter().flatten().zip(ae.iter().flatten());
        assert!(
            off.clone().all(|(a, b)| (a - b).abs() < 2),
            "{of}: AE {ae:?}, {ours:?}"
        );
    }
    assert_eq!(wire.get(2, 2), [0.; 4]);
}

/// A layer of 240 by 160 in 8 bits.
fn picture(of: impl Fn(f32, f32) -> [f32; 3]) -> Pixels {
    Pixels::new(IRect::from_size(240, 160), |x, y| {
        let [r, g, b] = of(x as f32, y as f32).map(|v| (v * 255. + 0.5).floor() / 255.);
        [r, g, b, 1.]
    })
}

/// Caustics on `floor`, with waves and a sky, as grey levels.
fn caustics(floor: &Pixels, set: &[(u32, Value)], maps: [Option<&Pixels>; 2]) -> Option<Pixels> {
    let gpu = context()?;
    let format = TextureFormat::Rgba16Float;
    let layers = [(10, "waves"), (70, "sky")].map(|(id, name)| {
        let layer = bae_model::PrimPath::new(&format!("/comps/main/layers/{name}")).unwrap();
        (id, layer)
    });
    let mut params = set.to_vec();
    for ((id, layer), map) in layers.iter().zip(maps) {
        if map.is_some() {
            params.push((*id, Value::PrimRef(layer.clone())));
        }
    }
    let inst = instance("APC Caustics", params);
    let p = EffectParams::new(&inst);
    let fx = builtin(&inst.effect);
    let map = |dep: bae_render::effect::LayerDependency| {
        let i = layers.iter().position(|(_, layer)| dep.layer == *layer)?;
        Some((dep, maps[i]?.upload(&gpu, format)))
    };
    let inputs = fx.effect().layer_dependencies(&p).into_iter();
    let mut target = Standalone::new(gpu.clone(), format);
    target.set_effect_inputs(inputs.filter_map(map).collect(), vec![]);
    let input = floor.upload(&gpu, format);
    let out = fx.render(&mut target, &p, &input, floor.rect).unwrap();
    target.finish().unwrap();
    Some(Pixels::download(&gpu, &out))
}

/// Grey levels of AE 26.2.1 at 24, 72, 120, 168 and 216 from the left.
#[track_caller]
fn as_in_ae(ours: &Pixels, channel: usize, ae: [i32; 5]) {
    let at = |i: usize| (ours.get(24 + 48 * i as i32, 80)[channel] * 255.).round() as i32;
    let ours: [i32; 5] = std::array::from_fn(at);
    let off = ours.iter().zip(ae).map(|(a, b)| (a - b).abs()).max();
    assert!(off < Some(3), "AE {ae:?}, {ours:?}");
}

/// The floor through water, the light that its waves gather there, and the sky in them.
#[test]
fn caustics_are_as_in_ae() {
    let f = Value::Float;
    // Nothing but what is asked for.
    let plain = |more: &[(u32, Value)]| {
        let mut set = vec![(22, f(0.)), (40, f(1.)), (42, f(0.)), (44, f(0.))];
        set.extend(more.iter().cloned());
        set
    };
    let grey = picture(|_, _| [0.5; 3]);
    let place = picture(|x, y| [(x + 0.5) / 240., (y + 0.5) / 160., 0.5]);
    let ramp = picture(|x, _| [(x + 0.5) / 240.; 3]);
    let Some(all) = caustics(&grey, &[], [None; 2]) else {
        return;
    };
    for (channel, ae) in [119, 157, 165].into_iter().enumerate() {
        as_in_ae(&all, channel, [ae; 5]);
    }

    let bent = plain(&[(12, f(0.5)), (14, f(1.)), (16, f(1.5)), (28, f(1.))]);
    let seen = caustics(&place, &bent, [Some(&ramp), None]).unwrap();
    as_in_ae(&seen, 0, [6, 56, 106, 156, 206]);

    let dome = picture(|x, _| [1. - ((x - 119.5) / 120.).powi(2); 3]);
    let bowl = picture(|x, _| [((x - 119.5) / 120.).powi(2); 3]);
    let shapes = [
        (&dome, 0.1, [138, 143, 143, 143, 139]),
        (&dome, 0.2, [145, 161, 164, 160, 147]),
        (&bowl, 0.3, [88, 91, 93, 90, 86]),
    ];
    for (waves, high, ae) in shapes {
        let more = [(12, high), (14, 0.5), (16, 2.), (28, 10.), (82, 1.)];
        let set = plain(&more.map(|(id, v)| (id, f(v))));
        as_in_ae(&caustics(&grey, &set, [Some(waves), None]).unwrap(), 0, ae);
    }

    let sky = plain(&[(12, f(0.8)), (28, f(5.)), (78, f(1.)), (80, f(1.))]);
    let black = picture(|_, _| [0.; 3]);
    let mirrored = caustics(&black, &sky, [Some(&ramp), Some(&place)]).unwrap();
    as_in_ae(&mirrored, 0, [46, 97, 149, 200, 250]);
}

/// The lights: at a point, as high as the highest wave, or far away; and a mirrored one,
/// which covers what is below.
#[test]
fn lights_on_water_are_as_in_ae() {
    let f = Value::Float;
    let lit = |more: &[(u32, Value)]| {
        let mut set = vec![(20, Value::Color([1.; 4])), (22, f(1.)), (30, f(0.5))];
        set.extend([(40, f(0.)), (42, f(1.)), (44, f(0.))]);
        set.extend(more.iter().cloned());
        set
    };
    let grey = picture(|_, _| [0.5; 3]);
    let ramp = picture(|x, _| [(x + 0.5) / 240.; 3]);
    let point = lit(&[(38, Value::Int(1))]);
    let Some(point) = caustics(&grey, &point, [None; 2]) else {
        return;
    };
    as_in_ae(&point, 0, [30, 57, 127, 57, 30]);
    let far = lit(&[(34, Value::Vec2([60., 40.])), (36, f(0.2))]);
    as_in_ae(&caustics(&grey, &far, [None; 2]).unwrap(), 0, [70; 5]);
    let aslant = lit(&[(12, f(1.)), (28, f(1.)), (34, Value::Vec2([360., 80.]))]);
    let aslant = caustics(&grey, &aslant, [Some(&ramp), None]).unwrap();
    as_in_ae(&aslant, 0, [43; 5]);
    let white = picture(|_, _| [1.; 3]);
    let shine = [(22, 0.), (40, 0.), (42, 0.), (44, 0.5), (46, 0.)];
    let mut shine = shine.map(|(id, v)| (id, f(v))).to_vec();
    shine.push((32, Value::Color([1., 0.5, 0.25, 1.])));
    let shine = caustics(&white, &shine, [None; 2]).unwrap();
    for (channel, ae) in [255, 191, 159].into_iter().enumerate() {
        as_in_ae(&shine, channel, [ae; 5]);
    }
}
