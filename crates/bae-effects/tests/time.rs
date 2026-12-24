use bae_model::{Time, Value};
use bae_render::{
    LayerContent, OutputAlpha, RenderComp, RenderEffect, RenderLayer, RenderRequest, Renderer,
};
use std::sync::Arc;
#[path = "ae/categories/mod.rs"]
mod categories;
#[path = "ae/harness.rs"]
mod harness;

#[path = "common/time_scene.rs"]
mod time_scene;
use time_scene::*;

#[test]
fn posterize_freezes_earlier_effects_in_layer_time() {
    let Some(mut r) = renderer() else { return };
    let result = pixels(
        &mut r,
        |time| {
            let mut comp = RenderComp::new(path("/comps/main"), 16, 8);
            comp.time = time;
            let mut layer = solid(CLIP, 16, [1.; 4]);
            let local = time.as_seconds() / 2.;
            layer.time = Time::from_seconds(local);
            layer.time_scale = 2.;
            layer.effects = vec![
                effect(
                    "fill",
                    "ADBE Fill",
                    vec![(2, Value::Color([local, 0., 0., 1.]))],
                ),
                effect("time", "ADBE Posterize Time", vec![(1, Value::Float(2.))]),
            ];
            comp.layers.push(layer);
            comp
        },
        1.5,
    );
    assert_eq!(&result[..4], &[128, 0, 0, 255]);
}

#[test]
fn echo_and_time_displacement_sample_separate_frames() {
    let Some(mut r) = renderer() else { return };
    let color = |t: Time| {
        if t.as_seconds() < 0.99 {
            [1., 0., 0., 1.]
        } else if t.as_seconds() > 1.01 {
            [0., 0., 1., 1.]
        } else {
            [0., 1., 0., 1.]
        }
    };
    let echo = pixels(
        &mut r,
        |time| {
            let mut comp = RenderComp::new(path("/comps/main"), 16, 8);
            comp.time = time;
            let mut layer = solid(CLIP, 16, color(time));
            layer.time = time;
            layer
                .effects
                .push(effect("echo", "ADBE Echo", vec![(1, Value::Float(-0.25))]));
            comp.layers.push(layer);
            comp
        },
        1.,
    );
    assert_eq!(&echo[..4], &[255, 255, 0, 255]);

    let displacement = pixels(
        &mut r,
        |time| {
            let mut comp = RenderComp::new(path("/comps/main"), 16, 8);
            comp.time = time;
            let mut layer = solid(CLIP, 16, color(time));
            layer.time = time;
            layer.effects.push(effect(
                "displace",
                "ADBE Time Displacement",
                vec![
                    (1, Value::PrimRef(path("/comps/main/layers/map"))),
                    (2, Value::Float(0.25)),
                    (3, Value::Float(8.)),
                ],
            ));
            let mut map = RenderComp::new(path("/comps/control"), 16, 8);
            map.layers = vec![
                solid("/comps/control/layers/black", 8, [0., 0., 0., 1.]),
                solid("/comps/control/layers/white", 16, [1.; 4]),
            ];
            let mut map = RenderLayer::new(
                path("/comps/main/layers/map"),
                LayerContent::Comp(Arc::new(map)),
            );
            map.visible = false;
            comp.layers = vec![layer, map];
            comp
        },
        1.,
    );
    assert_eq!(&displacement[0..4], &[255, 0, 0, 255]);
    assert_eq!(&displacement[48..52], &[0, 0, 255, 255]);
}

/// Echo draws many echoes in parts, each with the picture so far: they add up as if drawn
/// at once, and as many as the slider goes to neither crash nor fill the GPU's memory.
#[test]
fn echo_draws_any_number_of_echoes() {
    let Some(mut r) = renderer() else { return };
    let red = |frame: i64| ((frame * 37).rem_euclid(256)) as f32 / 255.;
    let frame = |t: Time| (t.as_seconds() * 30.).round() as i64;
    let mut draw = |count: i64, start: f64, decay: f64, begins: f64| {
        let scene = |time: Time| {
            let mut comp = RenderComp::new(path("/comps/main"), 16, 8);
            comp.time = time;
            let mut layer = solid(CLIP, 16, [red(frame(time)), 0., 0., 1.]);
            layer.time = time;
            layer.in_point = Time::from_seconds(begins);
            let values = vec![
                (1, Value::Float(-1. / 30.)),
                (2, Value::Int(count)),
                (3, Value::Float(start)),
                (4, Value::Float(decay)),
            ];
            layer.effects.push(effect("echo", "ADBE Echo", values));
            comp.layers.push(layer);
            comp
        };
        // In half floats 200 sums drift by some levels.
        let request = RenderRequest {
            format: bae_render::WorkFormat::Rgba32Float,
            ..Default::default()
        };
        let comp = scene(Time::from_seconds(10.));
        let frame = r.render_frame_with(&comp, &request, Some(&mut Frames(scene)));
        r.read_rgba8(&frame.unwrap(), OutputAlpha::Premultiplied)
            .unwrap()
            .data
    };
    let mut most = Vec::new();
    for (count, start, decay) in [
        (20_i64, 0.02, 0.98_f64),
        (64, 0.01, 0.99),
        (200, 0.005, 0.995),
    ] {
        let (mut sum, mut there) = (0., 0.);
        for i in 0..=count {
            let gain = start * decay.powi(i as i32);
            sum += f64::from(red(300 - i)) * gain;
            there += gain * (1. - there);
        }
        let got = draw(count, start, decay, 0.);
        most.push(bae_render::testing::last_frame_plan().expected);
        let want = [sum.min(there), there].map(|v| (v * 255.).round() as u8);
        assert!(
            got[0].abs_diff(want[0]) <= 1 && got[3].abs_diff(want[1]) <= 1,
            "{count}: {:?}, not {want:?}",
            &got[..4]
        );
    }
    // 200 take no more memory at once than 64.
    assert!(most[2] < most[1] * 3 / 2, "{most:?}");
    // The layer begins half a second before; the rest of the echoes are of nothing.
    assert_eq!(draw(30000, 0.02, 1., 9.5), draw(15, 0.02, 1., 9.5));
}

/// A motion blur of 133 moments of an effect that reads 160 others: thousands of passes.
/// The viewer's renderer, whose parts wait for the GPU, draws what the export does (Metal
/// has no command buffers for all of them at once: the device was lost, and the viewer
/// empty from then on).
#[test]
fn thousands_of_passes_are_drawn_while_parts_wait() {
    let draw = |paced: bool| {
        let mut r = renderer()?;
        r.yield_to_ui(paced);
        let scene = |time: Time| {
            let t = time.as_seconds() as f32;
            let mut comp = RenderComp::new(path("/comps/main"), 16, 8);
            comp.time = time;
            let mut layer = solid(CLIP, 16, [(t * 0.7).fract(), (t * 1.9).fract(), 0.2, 1.]);
            layer.time = time;
            let displaced = vec![
                (1, Value::PrimRef(path("/comps/main/layers/map"))),
                (2, Value::Float(1.02)),
                (3, Value::Float(78.77)),
            ];
            let blurred = vec![(1, Value::Int(133)), (3, Value::Float(180.))];
            layer.effects = vec![
                effect("displace", "ADBE Time Displacement", displaced),
                effect("blur", "CC Force Motion Blur", blurred),
            ];
            let mut map = RenderComp::new(path("/comps/control"), 16, 8);
            map.layers = (1..=8_u8)
                .map(|i| {
                    let grey = f32::from(i) / 8.;
                    let layer = format!("/comps/control/layers/l{i}");
                    solid(&layer, 2 * u32::from(i), [grey, grey, grey, 1.])
                })
                .collect();
            let map = LayerContent::Comp(Arc::new(map));
            let mut map = RenderLayer::new(path("/comps/main/layers/map"), map);
            map.visible = false;
            comp.layers = vec![layer, map];
            comp
        };
        Some(pixels(&mut r, scene, 2.))
    };
    let Some(export) = draw(false) else { return };
    assert_ne!(export[..4], export[60..64], "it shows other times");
    assert_eq!(draw(true).unwrap(), export);
}

/// Smoothing takes in the frames around, but not those of another scene, with
/// Scene Detect or without, as in After Effects 26.2.1 (a frame counts the less
/// the further its levels are off).
#[test]
fn smoothing_stops_at_a_cut_in_both_directions() {
    let Some(gpu) = bae_gpu::testing::shared_context() else {
        return;
    };
    for (name, smooth, detect) in [
        ("ADBE AutoLevels", 1, 2),
        ("ADBE AutoContrast", 1, 2),
        ("ADBE AutoColor", 1, 2),
        ("ADBE ShadowHighlight", 4, 5),
    ] {
        // How far the picture is from the same without smoothing.
        let off = |around: &str, detects: bool| {
            let text = serde_json::json!({"cases":[{
                "name":"scene", "effect":name, "input":"frame-mid", "time":2. / 30.,
                "frames":[around,around,"frame-mid","frame-mid",around],
                "params":{}
            }]});
            let mut case = harness::parse_cases(&text.to_string()).remove(0);
            let single = harness::render(&gpu, &case);
            case.params.push((smooth, Value::Float(0.16)));
            case.params.push((detect, Value::Bool(detects)));
            let image = harness::render(&gpu, &case);
            (image.iter().flatten().zip(single.iter().flatten()))
                .map(|(a, b)| a.abs_diff(*b))
                .max()
                .unwrap()
        };
        for detects in [false, true] {
            let alike = off("frame-light", detects);
            assert!(alike > 2, "{name} leaves out alike frames: {alike}");
            let across = off("frame-cut", detects);
            assert!(across <= 1, "{name} takes in another scene: {across}");
        }
    }
}

#[test]
fn wide_time_averages_frames_and_time_difference_compares_them() {
    let Some(mut r) = renderer() else { return };
    // Red before 1 s, blue from then on.
    let scene = |match_name: &'static str, params: Vec<(u32, Value)>| {
        move |time: Time| {
            let mut comp = RenderComp::new(path("/comps/main"), 16, 8);
            comp.time = time;
            let color = if time.as_seconds() < 0.99 {
                [1., 0., 0., 1.]
            } else {
                [0., 0., 1., 1.]
            };
            let mut layer = solid(CLIP, 16, color);
            layer.time = time;
            layer
                .effects
                .push(effect("time", match_name, params.clone()));
            comp.layers.push(layer);
            comp
        }
    };
    // One frame back (red) counts half as much as now, and so does one on (blue).
    let wide = pixels(&mut r, scene("CC Wide Time", Vec::new()), 1.);
    let near = |a: &[u8], b: [u8; 4]| a.iter().zip(b).all(|(a, b)| a.abs_diff(b) <= 2);
    assert!(near(&wide[..4], [64, 0, 191, 255]), "{:?}", &wide[..4]);
    // Blue now against red one frame earlier: 50 % grey ± the difference.
    let difference = pixels(
        &mut r,
        scene("ADBE Difference", vec![(2, Value::Float(-1. / 30.))]),
        1.,
    );
    assert!(
        near(&difference[..4], [0, 128, 255, 255]),
        "{:?}",
        &difference[..4]
    );
}

/// A white 8 × 8 square on black moving 8 px right per frame (x = 4 at
/// frame 0), inside a pre-comp layer carrying `effect`.
fn moving_square(effect: RenderEffect) -> impl Fn(Time) -> RenderComp {
    move |time: Time| {
        let frame = (time.as_seconds() * 30.).round();
        let mut inner = RenderComp::new(path("/comps/inner"), 48, 8);
        inner.time = time;
        let mut square = solid("/comps/inner/layers/square", 8, [1.; 4]);
        square.transform = glam::DAffine2::from_translation(glam::DVec2::new(4. + 8. * frame, 0.));
        inner.layers = vec![
            square,
            solid("/comps/inner/layers/bg", 48, [0., 0., 0., 1.]),
        ];
        let mut comp = RenderComp::new(path("/comps/main"), 48, 8);
        comp.time = time;
        let mut layer = RenderLayer::new(path(CLIP), LayerContent::Comp(Arc::new(inner)));
        layer.time = time;
        layer.effects.push(effect.clone());
        comp.layers.push(layer);
        comp
    }
}

#[test]
fn cc_time_effects_respect_nested_motion_blur_on_the_current_sample() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    for (name, popup, settings) in [
        (
            "CC Wide Time",
            3,
            vec![(1, Value::Int(0)), (2, Value::Int(0))],
        ),
        ("CC Force Motion Blur", 4, vec![(3, Value::Float(0.))]),
    ] {
        let mut draw = |mode| {
            let mut params = settings.clone();
            params.push((popup, Value::Int(mode)));
            let scene = moving_square(effect("time", name, params));
            pixels(
                &mut renderer,
                |time| {
                    let mut comp = scene(time);
                    let LayerContent::Comp(inner) = &mut comp.layers[0].content else {
                        unreachable!()
                    };
                    let square = &mut Arc::make_mut(inner).layers[0];
                    square.motion_samples = [0., 8.]
                        .map(|offset| bae_render::LayerSample {
                            transform: square.transform
                                * glam::DAffine2::from_translation(glam::DVec2::new(offset, 0.)),
                            matrix_3d: None,
                        })
                        .into();
                    comp
                },
                0.,
            )
        };
        let off = draw(2);
        let on = draw(1);
        let edge = (4 * 48 + 13) * 4;
        assert_eq!(off[edge], 0, "{name}");
        assert!(on[edge] > 20, "{name}");
    }
}

#[test]
fn force_motion_blur_samples_the_backdrop_on_an_adjustment_layer() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    let image = pixels(
        &mut renderer,
        |time| {
            let mut comp = RenderComp::new(path("/comps/main"), 16, 8);
            comp.time = time;
            let mut adjustment = RenderLayer::new(path(CLIP), LayerContent::None);
            adjustment.adjustment = true;
            adjustment.time = time;
            adjustment.effects.push(effect(
                "blur",
                "CC Force Motion Blur",
                vec![
                    (1, Value::Int(2)),
                    (3, Value::Float(360.)),
                    (5, Value::Float(-180.)),
                ],
            ));
            let color = if time.as_seconds() < 1. {
                [1., 0., 0., 1.]
            } else {
                [0., 0., 1., 1.]
            };
            comp.layers = vec![adjustment, solid("/comps/main/layers/bg", 16, color)];
            comp
        },
        1.,
    );
    assert!(
        image[0].abs_diff(128) <= 1 && image[2].abs_diff(128) <= 1,
        "{:?}",
        &image[..4]
    );
}

#[test]
fn pixel_motion_tweens_and_blurs_along_the_optical_flow() {
    let Some(mut r) = renderer() else { return };
    let red = |image: &[u8], x: usize| image[(4 * 48 + x) * 4];
    // Timewarp at 50 % shows source frame 0.5 at comp frame 1: Pixel Motion
    // puts the square half way ([8, 16)); Frame Mix leaves two half images.
    let tween = |method: i64| {
        effect(
            "warp",
            "ADBE Timewarp",
            vec![(1, Value::Int(method)), (6, Value::Float(100.))],
        )
    };
    let motion = pixels(&mut r, moving_square(tween(3)), 1. / 30.);
    assert!(red(&motion, 14) > 200 && red(&motion, 6) < 55, "{motion:?}");
    let mix = pixels(&mut r, moving_square(tween(2)), 1. / 30.);
    assert!(red(&mix, 14).abs_diff(128) < 10, "{mix:?}");
    // Pixel Motion Blur at 180°: ±2 px of the 8 px motion, smeared outwards
    // past the square's edges; its middle and the far background stay.
    let blur = pixels(
        &mut r,
        moving_square(effect(
            "blur",
            "ADBE OFMotionBlur",
            vec![(4, Value::Float(100.))],
        )),
        1. / 30.,
    );
    assert!((20..235).contains(&red(&blur, 11)), "{blur:?}");
    assert!(red(&blur, 16) > 240 && red(&blur, 2) < 15, "{blur:?}");
}

#[test]
fn timewarp_reuses_vectors_on_a_seek_and_recomputes_after_source_edits() {
    let Some(mut r) = renderer() else { return };
    let draw = |r: &mut Renderer, phase: f64, shift: f64| {
        let scene = moving_square(effect(
            "warp",
            "ADBE Timewarp",
            vec![
                (2, Value::Int(2)),
                (4, Value::Float(phase)),
                (6, Value::Float(100.)),
            ],
        ));
        pixels(
            r,
            |t| {
                let mut comp = scene(t);
                let LayerContent::Comp(inner) = &mut comp.layers[0].content else {
                    unreachable!()
                };
                Arc::make_mut(inner).layers[0].transform.translation.x += shift;
                comp
            },
            2. / 30.,
        )
    };
    let first = draw(&mut r, 0.25, 0.);
    let before = r.frame_cache().stats();
    let second = draw(&mut r, 0.75, 0.);
    assert_ne!(first, second);
    assert_eq!(
        r.frame_cache().stats().hits - before.hits,
        2,
        "both directions reused"
    );
    let before_edit = r.frame_cache().stats();
    let changed = draw(&mut r, 0.75, 8.);
    assert_ne!(second, changed);
    assert_eq!(
        r.frame_cache().stats().hits,
        before_edit.hits,
        "edited plates require new vectors"
    );
    r.set_frame_cache_budget(0);
    assert_eq!(changed, draw(&mut r, 0.75, 8.));
    assert_eq!(r.frame_cache().stats().entries, 0);
}

#[test]
fn timewarp_reads_the_matte_at_source_time_and_repeats_the_crop_edge() {
    let Some(mut r) = renderer() else { return };
    let render = |r: &mut Renderer, show, channel, left| {
        pixels(
            r,
            |t| {
                let mut comp = RenderComp::new(path("/comps/main"), 16, 8);
                comp.time = t;
                let matte_path = "/comps/main/layers/matte";
                let mut matte = solid(matte_path, 8, [1.; 4]);
                matte.visible = false;
                let mut layer = solid(CLIP, 16, [1., 0., 0., 1.]);
                layer.time = t;
                layer.effects.push(effect(
                    "warp",
                    "ADBE Timewarp",
                    vec![
                        (1, Value::Int(1)),
                        (2, Value::Int(2)),
                        (4, Value::Float(0.)),
                        (29, Value::PrimRef(path(matte_path))),
                        (30, Value::Int(channel)),
                        (32, Value::Int(show)),
                        (34, Value::Float(left)),
                    ],
                ));
                if t != Time::ZERO {
                    matte.content = LayerContent::None;
                }
                comp.layers = vec![layer, matte];
                comp
            },
            2. / 30.,
        )
    };
    let matte = render(&mut r, 2, 3, 0.);
    assert_eq!(
        (&matte[..4], &matte[48..52]),
        (&[255; 4][..], &[0, 0, 0, 255][..])
    );
    let cropped = render(&mut r, 3, 4, 60.);
    assert_eq!(&cropped[..4], &[255, 0, 0, 255]);
}

#[test]
fn footage_pixel_motion_uses_the_app_interpolator() {
    use bae_model::FrameRate;
    use bae_render::fixture::SceneBuilder;
    use bae_render::{
        AnimEvaluator, CompEvaluator, ExportFormat, ExportJob, ExportSettings, RenderPurpose,
        export_frames,
    };

    let Some(gpu) = bae_gpu::testing::shared_context() else {
        return;
    };
    let mut app = bae_app::AppBuilder::new();
    app.add_module(bae_effects::EffectsModule);
    let app = app.build();
    let mut renderer = Renderer::new(gpu);
    renderer.sync_effects(&app.get_registry::<dyn bae_render::Effect>().unwrap());
    let dir = tempfile::tempdir().unwrap();
    for i in 0..2 {
        let left = 4 + 8 * i;
        let data = (0..48 * 8)
            .flat_map(|p| {
                let v = if (left..left + 8).contains(&(p % 48)) {
                    255
                } else {
                    0
                };
                [v, v, v, 255]
            })
            .collect();
        bae_render::png_out::write_rgba8(
            &dir.path().join(format!("motion_{i}.png")),
            &bae_gpu::transfer::ImageData {
                width: 48,
                height: 8,
                format: bae_gpu::wgpu::TextureFormat::Rgba8Unorm,
                bytes_per_row: 48 * 4,
                data,
            },
        )
        .unwrap();
    }
    let rate = FrameRate::FPS_30;
    let mut scene = SceneBuilder::new();
    let comp = scene
        .comp("main", 48, 8, rate, rate.frame_to_time(6))
        .unwrap();
    let asset = scene
        .footage_asset(
            "clip",
            &dir.path().join("motion_0.png"),
            None,
            Some([48, 8]),
        )
        .unwrap();
    scene
        .set(&asset, "kind", Value::Enum("sequence".into()))
        .unwrap();
    scene
        .set(&asset, "frame_rate", Value::FrameRate(rate))
        .unwrap();
    let layer = scene.layer(&comp, "clip", "footage", Some(&asset)).unwrap();
    scene.set(&layer, "stretch", Value::Float(200.0)).unwrap();
    scene
        .set(&comp, "frame_blending", Value::Bool(true))
        .unwrap();
    let mut sample = |mode: &str, frame| {
        scene
            .set(&layer, "frame_blending", Value::Enum(mode.into()))
            .unwrap();
        let request = RenderRequest {
            purpose: RenderPurpose::Preview,
            ..Default::default()
        };
        let evaluated = AnimEvaluator::new(None)
            .with_purpose(request.purpose)
            .evaluate(scene.stage(), &comp, rate.frame_to_time(frame))
            .unwrap();
        let output = renderer.render_frame(&evaluated, &request).unwrap();
        assert!(output.warnings.is_empty(), "{:?}", output.warnings);
        renderer
            .read_rgba8(&output, OutputAlpha::Straight)
            .unwrap()
            .data
    };
    let red = |image: &[u8], x: usize| image[(4 * 48 + x) * 4];
    let motion = sample("pixel_motion", 1);
    let mix = sample("frame_mix", 1);
    assert!(
        red(&motion, 14) > 200 && red(&motion, 6) < 55,
        "moving square: {} / {}",
        red(&motion, 14),
        red(&motion, 6)
    );
    assert!(red(&mix, 14).abs_diff(128) <= 1 && red(&mix, 6).abs_diff(128) <= 1);
    assert_eq!(red(&sample("pixel_motion", 0), 6), 255);
    assert_eq!(red(&sample("pixel_motion", 3), 6), 0);
    assert_eq!(sample("pixel_motion", 1), motion);
    let file = dir.path().join("export.png");
    let job = ExportJob {
        stage: scene.stage(),
        comp: &comp,
        times: &[(Some(1), rate.frame_to_time(1))],
        rate,
        request: &RenderRequest {
            purpose: RenderPurpose::Final,
            ..Default::default()
        },
        settings: &ExportSettings::new(ExportFormat::Png, &file),
        encoders: None,
        preview: None,
    };
    let out = export_frames(
        &mut renderer,
        &mut AnimEvaluator::new(None),
        &job,
        None,
        &mut |_| {},
    )
    .unwrap();
    assert!(out.warnings.is_empty(), "{:?}", out.warnings);
    assert_eq!(bae_render::png_out::read_rgba8(&file).unwrap().2, motion);
}

/// What AE 26.2.1 draws, frame by frame and through the render queue: no frame has any of
/// the one before it. (BAE mixed them in before.)
#[test]
fn time_blend_starts_every_frame_afresh() {
    let Some(mut r) = renderer() else { return };
    // Transfer, Accumulation, Clear To and what half red gets to, premultiplied.
    let cases = [
        (1, 0.6, 1, [29, 0, 0, 29]),
        (1, 0.2, 1, [71, 0, 0, 71]),
        (1, 0.6, 2, [128, 0, 0, 128]),
        (16, 0.6, 1, [20, 0, 0, 51]),
        (16, 0.6, 2, [128, 0, 0, 128]),
        (2, 0.6, 1, [128, 0, 0, 128]),
        (4, 0.6, 1, [128, 0, 0, 128]),
    ];
    for ((transfer, accumulation, clear, want), paired) in
        cases.into_iter().flat_map(|c| [(c, false), (c, true)])
    {
        let scene = |time: Time| {
            let mut comp = RenderComp::new(path("/comps/main"), 16, 8);
            comp.time = time;
            let mut layer = solid(
                CLIP,
                16,
                if time == Time::ZERO {
                    [0., 0., 1., 1.]
                } else {
                    [1., 0., 0., 128. / 255.]
                },
            );
            layer.time = time;
            let shift = u32::from(paired);
            let mut values = vec![
                (1 + shift, Value::Int(transfer)),
                (2 + shift, Value::Float(accumulation)),
                (3 + shift, Value::Int(clear)),
            ];
            let name = if paired {
                values.push((1, Value::Int(2)));
                "CC Time Blend FX"
            } else {
                "CC Time Blend"
            };
            layer.effects = vec![effect("blend", name, values)];
            if paired {
                layer.effects.push(effect("copy", name, vec![]));
            }
            comp.layers.push(layer);
            comp
        };
        let _first = pixels(&mut r, scene, 0.);
        let second = pixels(&mut r, scene, 1. / 30.);
        let near = |(got, want): (&u8, &u8)| got.abs_diff(*want) <= 1;
        assert!(
            second[..4].iter().zip(&want).all(near),
            "{transfer}, {accumulation}, {clear}, {paired}: {:?}, AE {want:?}",
            &second[..4]
        );
    }
}
