mod common;
use bae_model::{Time, Value};
use bae_render::{IRect, RenderComp};
use common::*;

#[test]
fn layer_and_mask_controls_are_enabled() {
    for id in [1, 7, 3, 4] {
        assert!(!builtin("ADBE Fill").def().param(id).unwrap().flags.disabled);
    }
}

#[test]
fn fill_respects_project_depth() {
    let Some(gpu) = context() else { return };
    let r = IRect::from_size(3, 2);
    let source = Pixels::new(r, |_, _| [0.0, 0.0, 0.0, 0.5]);
    for (float, red) in [(true, 1.0), (false, 0.5)] {
        let result = run_depth(
            &gpu,
            F32,
            builtin("ADBE Fill"),
            vec![(2, Value::Color([2., 0., 0., 1.]))],
            &source,
            r,
            1.,
            float,
        );
        assert_eq!(result.get(0, 0), [red, 0., 0., 0.5]);
    }
}

/// AE 26.2.1 at 16 bits on black: (x, y, RGB), at the ends, the edges and the
/// middle of the beam.
#[test]
fn beam_is_after_effects_capsule() {
    let Some(gpu) = context() else { return };
    let rect = IRect::from_size(640, 360);
    let input = Pixels::new(rect, |_, _| [0., 0., 0., 1.]);
    let beam = |length, time, thickness: [f64; 2], softness| {
        vec![
            (1, Value::Vec2([100., 100.])),
            (2, Value::Vec2([540., 260.])),
            (3, Value::Float(length)),
            (4, Value::Float(time)),
            (5, Value::Float(thickness[0])),
            (6, Value::Float(thickness[1])),
            (7, Value::Float(softness)),
        ]
    };
    #[rustfmt::skip]
    let cases = [
        (beam(0.5, 0.3, [60., 10.], 0.), [
            (71, 91, [0.136, 0.013, 0.013]), (71, 100, [1.000, 0.120, 0.127]),
            (179, 101, [0.766, 0.080, 0.082]), (179, 129, [1.000, 0.739, 0.972]),
            (287, 157, [1.000, 0.417, 0.533]), (395, 192, [0.932, 0.109, 0.115]),
            (504, 239, [0.297, 0.029, 0.029]), (504, 244, [1.000, 0.184, 0.216]),
        ]),
        (beam(1., 0.5, [60., 10.], 0.6), [
            (54, 100, [0.060, 0.006, 0.006]), (177, 105, [0.640, 0.133, 0.159]),
            (177, 127, [1.000, 0.721, 0.948]), (300, 141, [0.048, 0.005, 0.005]),
            (300, 172, [1.000, 0.721, 0.948]), (423, 207, [0.638, 0.133, 0.158]),
            (547, 256, [0.021, 0.002, 0.002]), (547, 260, [0.187, 0.018, 0.018]),
        ]),
    ];
    for (params, pixels) in cases {
        let image = run_depth(
            &gpu,
            F32,
            builtin("ADBE Laser"),
            params,
            &input,
            rect,
            1.,
            false,
        );
        for (x, y, rgb) in pixels {
            let got = image.get(x, y);
            for (got, ae) in got.iter().zip(rgb) {
                assert!((got - ae).abs() < 0.003, "{x}, {y}: {got} for {ae}");
            }
        }
    }
}

#[test]
fn gradient_points_stay_with_layer_across_tiles() {
    use bae_effects::Standalone;
    use bae_render::EffectParams;
    let Some(gpu) = context() else { return };
    let bounds = IRect::from_size(128, 128);
    let tile = IRect::new(8, 16, 48, 32);
    let region = Pixels::new(tile, |_, _| [1.; 4]);
    let mut image = region.upload(&gpu, F32);
    // The half-resolution tile covers this region in layer pixels.
    image.rect = IRect::new(16, 32, 96, 64);
    image.pixel_scale = 2.0;
    let fx = builtin("ADBE Ramp");
    let inst = instance(&fx.info.match_name, vec![]);
    let p = EffectParams {
        layer_bounds: bounds,
        scale: 0.5,
        ..EffectParams::new(&inst)
    };
    let mut target = Standalone::new(gpu.clone(), F32);
    let out = fx.render(&mut target, &p, &image, tile).unwrap();
    target.finish().unwrap();
    assert_eq!(out.rect, image.rect);
    assert_eq!(out.texel_size(), tile.size());
    let data = bae_gpu::transfer::read_texture(&gpu, &out.texture).unwrap();
    for (x, y) in [(0, 0), (39, 15)] {
        let value = (tile.y0 as f32 + y as f32) / 64.0;
        let pixel = data.pixel(x, y);
        let rgba: [f32; 4] = std::array::from_fn(|i| {
            f32::from_le_bytes(pixel[4 * i..4 * i + 4].try_into().unwrap())
        });
        assert_eq!(rgba, [value, value, value, 1.]);
    }
}

#[test]
fn paint_bucket_connectivity_and_jump_flood_stroke() {
    let Some(gpu) = context() else { return };
    let rect = IRect::from_size(17, 13);
    let mut src = test_image(rect);
    for (i, pixel) in src.data.iter_mut().enumerate() {
        *pixel = if i % 17 == 8 {
            [1.; 4]
        } else {
            [0., 0., 0., 1.]
        };
    }
    for (stroke, last_red) in [(1, 7), (3, 9)] {
        let got = run(
            &gpu,
            F32,
            builtin("ADBE Paint Bucket"),
            vec![
                (2, Value::Vec2([3., 6.])),
                (8, Value::Int(stroke)),
                (5, Value::Float(2.)),
            ],
            &src,
            rect,
            1.,
        );
        assert_eq!(got.get(last_red, 6), [1., 0., 0., 1.]);
        assert_eq!(got.get(12, 6), [0., 0., 0., 1.]);
    }
}

#[test]
fn eyedropper_fills_a_distant_tile_with_the_sample_disk_mean() {
    let Some(gpu) = context() else { return };
    let input = Pixels::new(IRect::from_size(32, 16), |x, y| {
        if (x, y) == (8, 6) {
            [0.5, 0., 0., 0.5]
        } else {
            [0., 0., 0.5, 0.5]
        }
    });
    let tile = IRect::new(21, 4, 29, 12);
    for format in [F16, F32] {
        let out = run(
            &gpu,
            format,
            builtin("ADBE Eyedropper Fill"),
            vec![
                (1, Value::Vec2([8., 6.])),
                (2, Value::Float(1.)),
                (3, Value::Int(4)),
            ],
            &input,
            tile,
            1.,
        );
        for px in &out.data {
            for (got, want) in px.iter().zip([0.1, 0., 0.4, 0.5]) {
                assert!((got - want).abs() < 0.001, "{px:?}");
            }
        }
    }
}

#[test]
fn eyedropper_reduces_to_one_texel_at_supersampled_resolution() {
    let Some(gpu) = context() else { return };
    let src = Pixels::new(IRect::from_size(8, 8), |_, _| [0.25, 0., 0., 1.]);
    let input = src.upload(&gpu, F32);
    let inst = instance("ADBE Eyedropper Fill", vec![]);
    let params = bae_render::EffectParams {
        scale: 4.,
        layer_bounds: src.rect,
        ..bae_render::EffectParams::new(&inst)
    };
    let mut target = bae_effects::Standalone::new(gpu.clone(), F32);
    let out = builtin(&inst.effect)
        .render(&mut target, &params, &input, IRect::from_size(32, 32))
        .unwrap();
    target.finish().unwrap();
    assert!(
        Pixels::download(&gpu, &out)
            .data
            .iter()
            .all(|p| *p == [0.25, 0., 0., 1.])
    );
}

#[test]
fn radio_waves_batches_birth_controls_without_evaluating_other_frames() {
    use bae_model::{PrimPath, Time};
    use bae_render::{
        LayerContent, RenderComp, RenderEffect, RenderError, RenderLayer, RenderRequest, Renderer,
        effect::ParameterSample,
        graph::{CompFrames, EffectFrame},
    };

    #[derive(Default)]
    struct BirthControls {
        animated: bool,
        requests: Vec<Vec<Time>>,
    }

    impl CompFrames for BirthControls {
        fn animated_controls(&self, _: &PrimPath, _: &[u32]) -> bool {
            self.animated
        }

        fn parameters_at(
            &mut self,
            effect: &RenderEffect,
            ids: &[u32],
            _: &EffectFrame,
            times: &[Time],
        ) -> Vec<ParameterSample> {
            assert_eq!(effect.effect, "APC Radio Waves");
            assert!(ids.contains(&4) && !ids.contains(&34));
            self.requests.push(times.to_vec());
            times
                .iter()
                .map(|&time| ParameterSample {
                    time,
                    values: vec![(4, Value::Vec2([time.as_seconds(), 3.]))],
                })
                .collect()
        }

        fn comp_at(&mut self, _: &PrimPath, _: Time) -> Result<Option<RenderComp>, RenderError> {
            panic!("a wave birth requested a whole composition")
        }
    }

    let Some(gpu) = context() else { return };
    let mut r = Renderer::new(gpu);
    bae_effects::register(&mut bae_model::EffectRegistry::new(), r.effects_mut());
    let mut comp = RenderComp::new(PrimPath::new("/comps/main").unwrap(), 16, 8);
    comp.time = Time::from_seconds(2.);
    let mut layer = RenderLayer::new(
        PrimPath::new("/comps/main/layers/a").unwrap(),
        LayerContent::Solid {
            color: [0.; 4],
            width: 16,
            height: 8,
        },
    );
    layer.time = comp.time;
    layer
        .effects
        .push(instance("APC Radio Waves", vec![(34, Value::Float(2.))]));
    comp.layers.push(layer);
    let mut controls = BirthControls {
        animated: true,
        requests: Vec::new(),
    };
    r.render_frame_with(&comp, &RenderRequest::default(), Some(&mut controls))
        .unwrap();
    assert_eq!(
        controls.requests,
        [[0., 0.5, 1., 1.5].map(Time::from_seconds)]
    );
    controls.animated = false;
    controls.requests.clear();
    r.render_frame_with(&comp, &RenderRequest::default(), Some(&mut controls))
        .unwrap();
    assert!(controls.requests.is_empty());
}
#[path = "common/time_scene.rs"]
mod time_scene;
use time_scene::*;

#[test]
fn write_on_evaluates_subframe_history_from_the_layer_in_point() {
    let Some(mut r) = renderer() else { return };
    let scene = |time: Time| {
        let mut comp = RenderComp::new(path("/comps/main"), 32, 8);
        comp.time = time;
        let mut layer = solid(CLIP, 32, [1.; 4]);
        layer.in_point = Time::from_seconds(0.25);
        let elapsed = (time - layer.in_point).as_seconds();
        layer.time = Time::from_seconds(elapsed);
        layer.effects.push(effect(
            "write",
            "ADBE Write-on",
            vec![
                (1, Value::Vec2([4. + elapsed * 160., 4.])),
                (7, Value::Float(0.05)),
                (10, Value::Int(2)),
            ],
        ));
        comp.layers.push(layer);
        comp
    };
    let result = pixels(&mut r, scene, 0.36);
    let alpha = |x: usize| result[(3 * 32 + x) * 4 + 3];
    assert!(alpha(4) > 200 && alpha(12) > 200 && alpha(20) > 200);
    assert_eq!(alpha(8), 0);
}

#[test]
fn vegas_selects_connected_image_contours_in_scan_order() {
    let Some(gpu) = context() else { return };
    let rect = IRect::new(-4, 2, 60, 38);
    let image = Pixels::new(rect, |x, y| {
        let inside = (4..18).contains(&x) && (6..20).contains(&y)
            || (32..48).contains(&x) && (18..33).contains(&y);
        let l = f32::from(inside);
        [l, l, l, 1.]
    });
    for (index, here, other) in [(1, (4, 12), (32, 25)), (2, (32, 25), (4, 12))] {
        let output = run(
            &gpu,
            bae_gpu::wgpu::TextureFormat::Rgba16Float,
            builtin("APC Vegas"),
            vec![
                (8, Value::Int(1)),
                (44, Value::Int(2)),
                (46, Value::Int(index)),
                (24, Value::Float(1.)),
                (28, Value::Int(1)),
                (36, Value::Float(1.)),
                (38, Value::Float(0.)),
                (42, Value::Float(1.)),
            ],
            &image,
            rect,
            1.,
        );
        assert!(output.get(here.0, here.1)[3] > 0.4);
        assert_eq!(output.get(other.0, other.1)[3], 0.);
    }
}

#[test]
fn generated_sets_weave_and_brush_respond_to_controls() {
    let Some(gpu) = context() else { return };
    let r = IRect::from_size(32, 24);
    let input = Pixels::new(r, |_, _| [0.5, 0.4, 0.3, 1.]);
    for (name, param, value) in [
        ("ADBE Fractal", 2, Value::Int(5)),
        ("CS Threads", 6, Value::Float(0.)),
        ("CC Glue Gun", 2, Value::Float(20.)),
    ] {
        let fx = builtin(name);
        let a = run(&gpu, F32, fx, vec![], &input, r, 1.);
        let b = run(&gpu, F32, fx, vec![(param, value)], &input, r, 1.);
        let (diff, _, _) = max_diff(&a, &b, r);
        assert!(diff.is_finite() && diff > 0.001, "{name}: {diff}");
    }
}

#[test]
fn glue_gun_connects_historical_brush_positions() {
    use bae_effects::Standalone;
    use bae_render::EffectParams;
    let Some(gpu) = context() else { return };
    let r = IRect::from_size(40, 16);
    let input = Pixels::new(r, |_, _| [0.; 4]).upload(&gpu, F32);
    let fx = builtin("CC Glue Gun");
    let brush = |x| {
        instance(
            "CC Glue Gun",
            vec![(1, Value::Vec2([x, 8.])), (4, Value::Float(0.5))],
        )
    };
    let now = brush(32.);
    let p = EffectParams {
        comp_time: Time::from_seconds(3.),
        ..EffectParams::new(&now)
    };
    let times = fx.effect().parameter_sample_times(&p);
    assert!(times.len() > 1 && times.len() <= 64);
    assert!(
        times
            .iter()
            .all(|t| t.as_seconds() >= 2.5 && t.as_seconds() <= 3.)
    );
    let history = [(times[0], brush(8.))];
    let mut target = Standalone::new(gpu.clone(), F32);
    for (samples, expected) in [(&history[..], 1.), (&[][..], 0.)] {
        let frame = EffectParams {
            history: samples,
            ..p
        };
        let out = fx.render(&mut target, &frame, &input, r).unwrap();
        target.finish().unwrap();
        let a = Pixels::download(&gpu, &out).get(20, 8)[3];
        assert!((a - expected).abs() < 0.001, "stroke alpha {a}");
    }
}

/// AE draws Stroke along its path wherever that is on the layer: outside a
/// mask's inside, and beside a text layer's letters.
#[test]
fn stroke_reaches_past_the_layers_pixels() {
    use bae_render::{EffectParams, MaskMode, RenderMask};
    let fx = builtin("ADBE Stroke");
    let inst = instance(&fx.info.match_name, vec![(3, Value::Float(5.))]);
    let shape = bae_model::BezierPath {
        vertices: vec![[40., 40.], [90., 40.], [90., 90.]],
        in_tangents: vec![[0.; 2]; 3],
        out_tangents: vec![[0.; 2]; 3],
        closed: false,
        feather: Vec::new(),
    };
    let paths = [RenderMask {
        path: bae_model::PrimPath::new("/c/layers/l/masks/m").unwrap(),
        shape,
        mode: MaskMode::None,
        inverted: false,
        opacity: 1.,
        feather: [0.; 2],
        expansion: 0.,
        linear_falloff: false,
        motion: Vec::new(),
    }];
    let p = EffectParams {
        layer_bounds: IRect::from_size(100, 95),
        ..EffectParams::new(&inst)
    };
    let letters = IRect::new(60, 50, 80, 70);
    let fx = fx.effect();
    // Without a path it draws nothing.
    assert_eq!(fx.output_bounds(&p, letters), letters);
    let p = EffectParams {
        mask_paths: &paths,
        ..p
    };
    // The path and the brush around it, on the layer.
    assert_eq!(fx.output_bounds(&p, letters), IRect::new(33, 33, 97, 95));
    let half = EffectParams { scale: 0.5, ..p };
    let bounds = fx.output_bounds(&half, IRect::new(30, 25, 40, 35));
    assert_eq!(bounds, IRect::new(16, 16, 49, 48));
}

/// Without sound AE draws the waveform as a flat line and each band of the
/// spectrum as a dot, along the path when there is one (AE 26.2.1).
#[test]
fn audio_effects_draw_silence() {
    let Some(gpu) = context() else { return };
    let rect = IRect::from_size(80, 20);
    let empty = Pixels::new(rect, |_, _| [0.; 4]);
    let ends = || vec![(2, Value::Vec2([20., 10.])), (3, Value::Vec2([60., 10.]))];
    let alpha = |name: &str, params| {
        let out = run(&gpu, F32, builtin(name), params, &empty, rect, 1.);
        move |x: i32, y: i32| (out.get(x, y)[3] * 255.).round() as i32
    };
    let wave = alpha("ADBE AudWave", ends());
    let row: Vec<i32> = (7..14).map(|y| wave(40, y)).collect();
    assert_eq!(row, [0, 64, 191, 255, 191, 64, 0]);
    let mut params = ends();
    params.push((8, Value::Int(5)));
    let spectrum = alpha("ADBE AudSpect", params);
    let dots: Vec<i32> = (16..36).map(|x| spectrum(x, 10)).collect();
    let dot = [64, 191, 255, 191, 64];
    assert_eq!(dots[2..7], dot);
    assert_eq!(dots[12..17], dot);
    assert!(dots[7..12].iter().all(|a| *a == 0), "{dots:?}");
}
