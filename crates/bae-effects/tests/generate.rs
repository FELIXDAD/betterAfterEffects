mod common;
use bae_model::{Time, Value};
use bae_render::{EffectParams, IRect, RenderComp};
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

/// A pixel and AE's colour there.
type Measured = (i32, i32, [f32; 3]);

/// AE 26.2.1 at 16 bits on black: the glow, the rings and discs of each lens,
/// and two more brightnesses.
#[test]
fn lens_flare_is_after_effects_flare() {
    let Some(gpu) = context() else { return };
    let rect = IRect::from_size(960, 540);
    let input = Pixels::new(rect, |_, _| [0., 0., 0., 1.]);
    #[rustfmt::skip]
    let cases: [(i64, f64, [f64; 2], &[Measured]); 5] = [
        (1, 100., [240., 270.], &[
            (240, 270, [1.000, 1.000, 1.000]), (262, 285, [0.855, 0.674, 0.678]),
            (321, 270, [0.580, 0.274, 0.267]), (300, 340, [0.361, 0.192, 0.192]),
            (432, 270, [0.286, 0.184, 0.110]), (588, 240, [0.173, 0.102, 0.020]),
            (637, 270, [0.161, 0.255, 0.420]), (720, 180, [0.082, 0.090, 0.004]),
            (900, 500, [0.000, 0.000, 0.000]),
        ]),
        (2, 100., [240., 270.], &[
            (240, 320, [0.608, 0.353, 0.373]), (398, 270, [0.157, 0.133, 0.243]),
            (697, 270, [0.137, 0.153, 0.078]), (735, 270, [0.165, 0.161, 0.078]),
        ]),
        (3, 100., [160., 90.], &[
            (200, 120, [0.604, 0.643, 0.694]), (251, 108, [0.400, 0.396, 0.463]),
            (700, 500, [0.027, 0.020, 0.000]), (847, 477, [0.482, 0.404, 0.204]),
        ]),
        (1, 50., [240., 270.], &[
            (280, 270, [0.282, 0.071, 0.071]), (588, 240, [0.075, 0.039, 0.004]),
        ]),
        (1, 150., [240., 270.], &[
            (240, 350, [0.953, 0.733, 0.741]), (400, 400, [0.514, 0.420, 0.439]),
        ]),
    ];
    for (lens, brightness, flare, pixels) in cases {
        let params = vec![
            (1, Value::Vec2(flare)),
            (2, Value::Float(brightness)),
            (4, Value::Int(lens)),
        ];
        let effect = builtin("ADBE Lens Flare");
        let image = run_depth(&gpu, F32, effect, params, &input, rect, 1., false);
        for (x, y, rgb) in pixels {
            let got = image.get(*x, *y);
            for (got, ae) in got.iter().zip(rgb) {
                assert!(
                    (got - ae).abs() < 0.03,
                    "lens {lens}, {x}, {y}: {got} for {ae}"
                );
            }
        }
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

/// CC Glue Gun in After Effects 26.2.1: where a stroke ends, and what a blob shows.
#[test]
fn glue_gun_follows_its_brush_as_in_ae() {
    use bae_effects::Standalone;
    use bae_render::EffectParams;
    use bae_render::effect::ParameterSample;
    let Some(gpu) = context() else { return };
    let r = IRect::from_size(640, 360);
    // Where a pixel is from is seen in its red.
    let input = Pixels::new(r, |x, _| [x as f32 / 1024., 0.5, 0.5, 1.]);
    let input = input.upload(&gpu, F32);
    let fx = builtin("CC Glue Gun");
    let mut target = Standalone::new(gpu.clone(), F32);
    let mut draw = |params: Vec<(u32, Value)>, seconds: f64, at: fn(f64) -> f64| {
        // Lit all round.
        let light = [(22, 100.), (23, 0.), (24, 0.)].map(|(id, v)| (id, Value::Float(v)));
        let inst = instance("CC Glue Gun", params.into_iter().chain(light).collect());
        let mut p = EffectParams::new(&inst);
        p.time = Time::from_seconds(seconds);
        p.frame_rate = bae_model::FrameRate { num: 25, den: 1 };
        let samples: Vec<_> = fx
            .effect()
            .parameter_times(&p)
            .into_iter()
            .map(|time| ParameterSample {
                time,
                values: vec![(1, Value::Vec2([at(time.as_seconds()), 180.]))],
            })
            .collect();
        p.parameter_samples = &samples;
        let out = fx.render(&mut target, &p, &input, r).unwrap();
        target.finish().unwrap();
        (samples.len(), Pixels::download(&gpu, &out))
    };
    // It goes 16 pixels a frame. (The width, and how far back it goes.)
    let goes = |t: f64| 100. + 400. * t;
    let width = (2, Value::Float(20.));
    for (span, seconds, frames, from, to) in [
        (0., 1., 26, 77, 518),
        (0., 0.5, 13, 77, 310),
        (0.2, 1., 6, 399, 518),
        (0.2, 0.9, 6, 351, 470),
    ] {
        let span = (4, Value::Float(span));
        let (asked, a) = draw(vec![width.clone(), span], seconds, goes);
        assert_eq!(asked, frames);
        let seen: Vec<i32> = (0..640).filter(|&x| a.get(x, 180)[3] > 0.5).collect();
        let ends = [seen[0], seen[seen.len() - 1]];
        assert!(
            (ends[0] - from).abs() <= 1 && (ends[1] - to).abs() <= 1,
            "{ends:?}"
        );
        assert_eq!(seen.len() as i32, ends[1] - ends[0] + 1);
    }
    let (_, blob) = draw(vec![(2, Value::Float(40.))], 0., |_| 320.);
    assert!((blob.get(279, 180)[3] - 0.54).abs() < 0.02);
    for (x, moved) in [
        (296, -9.3),
        (308, -3.6),
        (332, 5.7),
        (344, 15.1),
        (350, 24.7),
    ] {
        let from = blob.get(x, 180)[0] * 1024. - x as f32;
        assert!(
            (from - moved).abs() < 0.1 * moved.abs() + 0.5,
            "{x}: {from}, in AE {moved}"
        );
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

/// A path or a shape far larger than the layer (a damaged project, a preset
/// read wrongly) is drawn where it is seen: the same dabs, at once, without
/// what is not seen taking all the memory.
#[test]
fn paths_out_of_all_bounds_are_drawn_where_they_are_seen() {
    use bae_model::{BezierPath, PrimPath};
    use bae_render::{EffectParams, MaskMode, RenderMask};
    let Some(gpu) = context() else { return };
    let mask = PrimPath::new("/comps/main/layers/a/masks/m").unwrap();
    let path = |vertices: &[[f64; 2]], closed| RenderMask {
        path: mask.clone(),
        shape: BezierPath {
            in_tangents: vec![[0.; 2]; vertices.len()],
            out_tangents: vec![[0.; 2]; vertices.len()],
            vertices: vertices.to_vec(),
            closed,
            ..Default::default()
        },
        mode: MaskMode::None,
        inverted: false,
        opacity: 1.,
        feather: [0.; 2],
        expansion: 0.,
        linear_falloff: false,
        motion: vec![],
    };
    let layer = IRect::from_size(200, 100);
    let draw = |name: &str, masks: Vec<RenderMask>, params: Vec<(u32, Value)>, roi: IRect| {
        let fx = builtin(name);
        let inst = instance(name, params);
        let p = EffectParams {
            layer_bounds: layer,
            mask_paths: &masks,
            ..EffectParams::new(&inst)
        };
        let input = Pixels::new(roi, |_, _| [0.; 4]).upload(&gpu, F32);
        let mut target = bae_effects::Standalone::new(gpu.clone(), F32);
        let start = std::time::Instant::now();
        let out = fx.render(&mut target, &p, &input, roi).unwrap();
        assert!(start.elapsed().as_secs() < 20, "{name}");
        target.finish().unwrap();
        Pixels::download(&gpu, &out)
    };
    let brush = |radius, spacing| {
        let of = (1, Value::PrimRef(mask.clone()));
        vec![of, (3, Value::Float(radius)), (6, Value::Float(spacing))]
    };
    // Every 5 pixels from either start.
    let (far, near) = ([[-1e7, 50.], [1e7, 50.]], [[-100., 50.], [300., 50.]]);
    let long = draw(
        "ADBE Stroke",
        vec![path(&far, false)],
        brush(5., 50.),
        layer,
    );
    let short = draw(
        "ADBE Stroke",
        vec![path(&near, false)],
        brush(5., 50.),
        layer,
    );
    assert!(short.get(100, 50)[3] > 0.9);
    assert_close(&long, &short, layer, 1e-4, "a long line");
    // In and out of what is drawn: as drawn whole.
    let turns: Vec<[f64; 2]> = (0..60)
        .map(|i| {
            let a = f64::from(i) * 2.4;
            let r = 20. + f64::from(i) * 9.;
            [100. + a.cos() * r, 50. + a.sin() * r]
        })
        .collect();
    let around = IRect::new(-600, -600, 800, 700);
    for spacing in [1., 15., 100.] {
        for radius in [1., 7.5, 60.] {
            let [part, whole] = [layer, around].map(|roi| {
                let params = brush(radius, spacing);
                draw("ADBE Stroke", vec![path(&turns, true)], params, roi)
            });
            let what = format!("radius {radius}, spacing {spacing}");
            assert_close(&part, &whole, layer, 1e-4, &what);
        }
    }
    // Thousands of millions of dabs, and hundreds of millions of rows.
    let square = [[-1e7, -1e7], [1e7, -9e6], [9e6, 1e7], [-1e7, 1e7]];
    let square = || vec![path(&square, true)];
    draw("ADBE Stroke", square(), brush(0.71, 1.), layer);
    for (spacing, variation) in [(5., 0.), (5., 8.), (0.1, 0.)] {
        let params = vec![
            (64, Value::Int(4)),
            (60, Value::Float(spacing)),
            (62, Value::Float(variation)),
        ];
        let out = draw("ADBE Scribble Fill", square(), params, layer);
        let lit = out.data.iter().filter(|p| p[3] > 0.5).count();
        assert!(lit > 100, "{spacing}, {variation}: {lit}");
    }
}

/// Write-on over hours takes no more moments than there is memory for, and
/// all of them until then.
#[test]
fn write_on_over_hours_takes_every_so_many_moments() {
    use bae_render::EffectParams;
    let inst = instance("ADBE Write-on", vec![]);
    let times = |seconds: f64| {
        let p = EffectParams {
            time: Time::from_seconds(seconds),
            comp_time: Time::from_seconds(seconds),
            ..EffectParams::new(&inst)
        };
        let effect = builtin("ADBE Write-on").effect();
        effect.parameter_sample_times(&p)
    };
    let minute = times(60.);
    assert_eq!(minute.len(), 6004);
    let hours = times(4. * 3600.);
    assert!(
        (131_072..=262_144).contains(&hours.len()),
        "{}",
        hours.len()
    );
    assert_eq!(hours[0], minute[0]);
    let step = hours[1] - hours[0];
    assert!(hours.windows(2).all(|w| w[1] - w[0] == step));
    assert!(hours.last().unwrap().as_seconds() > 4. * 3600. - 1.);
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

/// Any number of them in one submission: each draws its own line, also where
/// the next frame uses the buffers again.
#[test]
fn many_audio_effects_in_one_submission_keep_their_lines() {
    use bae_render::EffectParams;
    let Some(gpu) = context() else { return };
    let rect = IRect::from_size(80, 80);
    let empty = Pixels::new(rect, |_, _| [0.; 4]).upload(&gpu, F32);
    let mut target = bae_effects::Standalone::new(gpu.clone(), F32);
    for frame in 0..3 {
        let rows: Vec<i32> = (0..20).map(|i| 5 + (i * 7 + frame * 3) % 70).collect();
        let draw = |(i, row): (usize, &i32)| {
            let y = f64::from(*row);
            let name = ["ADBE AudWave", "ADBE AudSpect"][i % 2];
            let ends = [(2, [20., y]), (3, [60., y])];
            let inst = instance(name, ends.map(|(id, p)| (id, Value::Vec2(p))).to_vec());
            let p = EffectParams::new(&inst);
            builtin(name).render(&mut target, &p, &empty, rect).unwrap()
        };
        let images: Vec<_> = rows.iter().enumerate().map(draw).collect();
        target.finish().unwrap();
        for (image, row) in images.iter().zip(&rows) {
            let out = Pixels::download(&gpu, image);
            let lit = (0..80).filter(|y| (20..60).any(|x| out.get(x, *y)[3] > 0.99));
            assert_eq!(lit.collect::<Vec<_>>(), [*row], "frame {frame}");
        }
    }
}

/// The right end of a row of AE 26.2.1's own frames (opacity in 255ths, on a
/// 300 × 300 layer with the waves in its middle).
#[test]
fn radio_waves_match_ae() {
    use bae_model::{BezierPath, PrimPath};
    use bae_render::{EffectParams, MaskMode, RenderMask};
    let Some(gpu) = context() else { return };
    let rect = IRect::from_size(300, 300);
    let empty = Pixels::new(rect, |_, _| [0.; 4]).upload(&gpu, F32);
    let fx = builtin("APC Radio Waves");
    let mask = PrimPath::new("/comps/main/layers/a/masks/m").unwrap();
    let triangle = RenderMask {
        path: mask.clone(),
        shape: BezierPath {
            vertices: vec![[150., 100.], [200., 190.], [100., 190.]],
            in_tangents: vec![[0.; 2]; 3],
            out_tangents: vec![[0.; 2]; 3],
            closed: true,
            ..Default::default()
        },
        mode: MaskMode::None,
        inverted: false,
        opacity: 1.,
        feather: [0.; 2],
        expansion: 0.,
        linear_falloff: false,
        motion: vec![],
    };
    let float = |v: &[(u32, f64)]| -> Vec<(u32, Value)> {
        v.iter().map(|(id, v)| (*id, Value::Float(*v))).collect()
    };
    let check = |what: &str, frame: i64, params: Vec<(u32, Value)>, y, x, ae: &[i32]| {
        let mut all = vec![(4, Value::Vec2([150.; 2])), (34, Value::Float(0.1))];
        all.retain(|(id, _)| params.iter().all(|(p, _)| p != id));
        all.extend(params);
        let inst = instance("APC Radio Waves", all);
        let p = EffectParams {
            time: Time::from_seconds(frame as f64 / 24.),
            float: false,
            layer_bounds: rect,
            mask_paths: std::slice::from_ref(&triangle),
            ..EffectParams::new(&inst)
        };
        // Also outside what the layer's masks leave of it.
        let masked = IRect::from_size(20, 20);
        assert_eq!(fx.effect().output_bounds(&p, masked), rect);
        let mut target = bae_effects::Standalone::new(gpu.clone(), F32);
        let out = fx.render(&mut target, &p, &empty, rect).unwrap();
        target.finish().unwrap();
        let out = Pixels::download(&gpu, &out);
        let got: Vec<f32> = (x..)
            .take(ae.len())
            .map(|x| out.get(x, y)[3] * 255.)
            .collect();
        let off = got.iter().zip(ae).map(|(a, b)| (a - *b as f32).abs());
        assert!(off.fold(0., f32::max) < 2.1, "{what}: {got:?} for {ae:?}");
    };
    let ring = [0, 0, 63, 255, 255, 255, 255, 207, 0];
    check("a wave", 12, vec![], 150, 217, &ring);
    check("no frequency", 12, float(&[(34, 0.)]), 150, 217, &ring);
    // A fade-out longer than the wave lives.
    let fading = float(&[(60, 5.), (56, 2.), (36, 2.)]);
    let faded = [0, 0, 47, 191, 191, 191, 191, 155, 0];
    check("fade", 12, fading, 150, 172, &faded);
    let moved = float(&[(40, 5.), (42, 45.)]);
    let ae = [0, 143, 255, 255, 255, 255, 255, 31, 0];
    check("velocity", 10, moved, 120, 200, &ae);
    let turned = float(&[(8, 3.), (38, -20.), (44, -30.)]);
    let ae = [0, 95, 255, 255, 255, 255, 255, 15, 0];
    check("spin", 15, turned, 150, 193, &ae);
    let mut star = float(&[(8, 5.)]);
    star.push((14, Value::Bool(true)));
    let ae = [0, 0, 175, 255, 255, 255, 255, 79, 0];
    check("star", 15, star, 120, 173, &ae);
    let curved = float(&[(8, 4.), (10, 0.5), (12, 0.5)]);
    let ae = [0, 95, 239, 255, 255, 255, 255, 255, 207, 15, 0];
    check("curves", 15, curved, 120, 205, &ae);
    let mut mask = vec![
        (2, Value::Int(3)),
        (66, Value::PrimRef(mask.clone())),
        (48, Value::Int(2)),
    ];
    mask.extend(float(&[(50, 20.), (52, 20.)]));
    let ae = [205, 182, 160, 138, 116, 93, 71, 49, 27, 6, 0];
    check("mask", 15, mask, 150, 181, &ae);
}

/// A picture that takes the GPU long is drawn in bands, each a submission of
/// its own: the same pixels as in one piece.
#[test]
fn a_picture_drawn_in_bands_is_the_same() {
    let Some(gpu) = context() else { return };
    let rect = IRect::from_size(240, 160);
    let input = test_image(rect).upload(&gpu, F16);
    let fx = builtin("ADBE Fractal");
    // Every pixel of a Julia set 16 x 16 times.
    let settings = [(2, 6), (25, 2), (26, 16)].map(|(id, v)| (id, Value::Int(v)));
    let instance = instance("ADBE Fractal", settings.to_vec());
    let p = EffectParams {
        layer_bounds: rect,
        ..EffectParams::new(&instance)
    };
    let effect = fx.effect();
    let bands =
        bae_render::testing::render_effect(&gpu, effect.as_ref(), &p, &input, rect).unwrap();
    let mut target = bae_effects::Standalone::new(gpu.clone(), F16);
    let whole = fx.render(&mut target, &p, &input, rect).unwrap();
    target.finish().unwrap();
    assert_close(
        &Pixels::download(&gpu, &bands),
        &Pixels::download(&gpu, &whole),
        rect,
        0.,
        "bands",
    );
}

/// Circle in AE 26.2.1 (black, 8 bpc): the inner edge is feathered too where
/// a thick or empty edge leaves no hole (Edge other than None).
#[test]
fn a_circle_without_a_hole_is_still_feathered_inside() {
    let Some(gpu) = context() else { return };
    let rect = IRect::from_size(700, 300);
    let black = Pixels::new(rect, |_, _| [0., 0., 0., 1.]);
    // Edge, radius, its slider, outer and inner feather; x and what AE has.
    type Scene = (i64, [f64; 4], &'static [(i32, i32)]);
    let scenes: [Scene; 5] = [
        (
            3,
            [85., 480., 5., 220.],
            &[(350, 240), (400, 254), (500, 255)],
        ),
        (
            2,
            [100., 0., 0., 100.],
            &[(350, 130), (380, 184), (420, 240)],
        ),
        (3, [50., 100., 0., 100.], &[(350, 130), (400, 216)]),
        (4, [50., 400., 0., 100.], &[(350, 216), (400, 255)]),
        // None: a disc.
        (
            1,
            [100., 20., 0., 100.],
            &[(350, 255), (380, 255), (420, 255)],
        ),
    ];
    for (edge, [radius, slider, outer, inner], ae) in scenes {
        let out = run(
            &gpu,
            F32,
            builtin("ADBE Circle"),
            vec![
                (1, Value::Vec2([350., 150.])),
                (2, Value::Float(radius)),
                (3, Value::Int(edge)),
                (4, Value::Float(slider)),
                (6, Value::Float(outer)),
                (7, Value::Float(inner)),
            ],
            &black,
            rect,
            1.,
        );
        for &(x, want) in ae {
            let has = (out.get(x, 150)[0] * 255.).round() as i32;
            assert!(
                (has - want).abs() <= 1,
                "edge {edge} at {x}: {has}, AE {want}"
            );
        }
    }
}
