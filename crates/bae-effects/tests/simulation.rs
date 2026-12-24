mod common;

use bae_effects::Standalone;
use bae_gpu::wgpu::TextureFormat;
use bae_model::{Time, Value};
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
    assert_eq!(
        Pixels::download(&gpu, &out).get(16, 16),
        [0.125, 0.75, 0.5, 1.]
    );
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
                (4, Value::Float(0.001)),
                (23, Value::Int(24)),
                (24, Value::Float(4.)),
                (25, Value::Float(4.)),
                (29, Value::Color([1.; 4])),
                (30, Value::Color([1.; 4])),
                (45, Value::PrimRef(path("/comps/main/layers/texture"))),
                (47, Value::Int(mode)),
            ];
            params.extend([10, 11, 12, 16, 18, 26, 42, 43].map(|id| (id, Value::Float(0.))));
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
