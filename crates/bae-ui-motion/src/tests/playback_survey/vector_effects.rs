//! Compare effects directly on vectors with effects on a composition of the
//! same size containing just those vectors. Both use the app's real providers.
use super::*;
use bae_model::{Keyframe, Time};
use bae_render::{AnimEvaluator, CompEvaluator, OutputAlpha, RenderRequest, Renderer, Resolution};

fn renderer(s: &Survey) -> Option<Renderer> {
    let gpu = bae_gpu::testing::shared_context()?;
    if gpu.adapter_info().device_type == bae_gpu::wgpu::DeviceType::Cpu {
        return None;
    }
    let mut r = Renderer::new(gpu);
    r.sync_effects(&s.h.resources.get::<PreviewEffects>().unwrap().0);
    for src in
        s.h.resources
            .get::<PreviewSources>()
            .unwrap()
            .0
            .snapshot()
            .iter()
    {
        r.providers_mut().register(src.item().clone());
    }
    Some(r)
}

fn picture(s: &Survey, r: &mut Renderer, comp: &PrimPath, resolution: Resolution) -> Vec<u8> {
    let mut evaluator = AnimEvaluator::new(None);
    let rc = evaluator
        .evaluate(&s.h.stage, comp, Time::from_seconds(0.5))
        .unwrap();
    let mut frames = bae_render::eval::EvaluatorFrames {
        stage: &s.h.stage,
        evaluator: &mut evaluator,
    };
    let frame = r
        .render_frame_with(
            &rc,
            &RenderRequest {
                resolution,
                ..RenderRequest::full()
            },
            Some(&mut frames),
        )
        .unwrap();
    assert!(frame.warnings.is_empty(), "{:?}", frame.warnings);
    r.read_rgba8(&frame, OutputAlpha::Premultiplied)
        .unwrap()
        .data
}

fn artwork(s: &mut Survey, text: bool, position: [f64; 2]) -> PrimPath {
    let created = if text {
        s.run(
            "text.create",
            json!({"comp":s.comp,"text":"Ry","font_size":46.,"position":position,
            "fill_color":[0.2,0.8,0.6,1.]}),
        )
    } else {
        s.run(
            "layer.create",
            json!({"comp":s.comp,"kind":"shape","shape":"rect","position":position}),
        )
    };
    path(&created["path"])
}

fn animate(s: &mut Survey, target: &PrimPath) {
    for (t, angle) in [(0., -72.), (1., 126.)] {
        s.run("key.set", json!({"path":target,"attr":"transform:rotation",
            "time":Time::from_seconds(t).flicks(),"keyframe":Keyframe::linear(Value::Float(angle))}));
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Scene {
    Flat,
    Parent,
    Mask,
    Feather,
    ThreeD,
    Motion,
    Large,
    Style,
}

fn compare(text: bool, scene: Scene, name: &str, params: &[(u32, Value)]) {
    let mut s = Survey::new([240, 180]);
    let Some(mut r) = renderer(&s) else { return };
    let inner = s.comp.clone();
    let layer = artwork(&mut s, text, [103.25, 97.]);
    let zoom = if scene == Scene::Large {
        [630., 410., 100.]
    } else {
        [124., 81., 100.]
    };
    s.set(&layer, "transform:scale", Value::Vec3(zoom));
    if scene == Scene::Parent {
        let parent = path(&s.run("layer.create", json!({"kind":"null","comp":inner}))["path"]);
        s.run(
            "layer.set_parent",
            json!({"layers":[layer],"parent":parent,"keep_transform":false}),
        );
        s.set(&layer, "transform:position", Value::Vec3([-47., 13., 0.]));
        s.set(&layer, "transform:rotation", Value::Float(-12.));
        animate(&mut s, &parent);
    } else {
        animate(&mut s, &layer);
    }
    if scene == Scene::ThreeD {
        s.layer_attr(std::slice::from_ref(&layer), "three_d", Value::Bool(true));
        s.set(&layer, "transform:rotation_y", Value::Float(43.));
    }
    if matches!(scene, Scene::Mask | Scene::Feather) {
        let mask = path(
            &s.run(
                "mask.create",
                json!({"layer":layer,"kind":"ellipse",
            "position":[10.,-7.],"size":[64.,44.]}),
            )["mask"],
        );
        if scene == Scene::Feather {
            s.set(&mask, "feather", Value::Vec2([4., 7.]));
        }
    }
    let outer = path(&s.run("comp.create", json!({"width":240,"height":180,"fps":60}))["path"]);
    let pre = path(
        &s.run(
            "layer.create",
            json!({"comp":outer,"kind":"pre_comp","source":inner}),
        )["path"],
    );
    if scene == Scene::Motion {
        // The precomp switch also gates shutter sampling in its contents.
        for p in [&outer, &pre, &inner, &layer] {
            s.set(p, "motion_blur", Value::Bool(true));
        }
    }
    let add = |s: &mut Survey, target: &PrimPath| {
        if scene == Scene::Parent {
            s.effect(target, "ADBE Venetian Blinds", &[(1, Value::Float(38.))]);
        }
        s.effect(target, name, params);
        if scene == Scene::Style {
            s.run(
                "layer.styles",
                json!({"layers":[target],"operation":"add","style":"dropShadow"}),
            );
        }
    };
    let resolutions = [Resolution::Full, Resolution::Half, Resolution::Third];
    add(&mut s, &pre);
    let reference = resolutions.map(|res| picture(&s, &mut r, &outer, res));
    add(&mut s, &layer);
    for (res, expected) in resolutions.into_iter().zip(reference) {
        let actual = picture(&s, &mut r, &inner, res);
        assert_eq!(actual.len(), expected.len());
        let (pixels, _) = expected.as_chunks::<4>();
        let ink = pixels.iter().filter(|p| p[3] > 20).count();
        let delta = actual.iter().zip(&expected).map(|(a, b)| a.abs_diff(*b));
        let max = delta.clone().max().unwrap();
        let count = delta.filter(|&d| d > 2).count();
        assert!(
            ink > 12 && count == 0,
            "{name} text={text} {scene:?} {res:?}: ink={ink}, max={max}, mismatches={count}"
        );
    }
}

#[test]
fn filters_match_a_transformed_precomp() {
    use Value::*;
    for text in [false, true] {
        for (name, params) in [
            ("ADBE Twirl", vec![(1, Float(40.)), (2, Float(34.2))]),
            (
                "ADBE Gaussian Blur 2",
                vec![(1, Float(30.)), (3, Bool(false))],
            ),
            ("ADBE Drop Shadow", vec![(4, Float(12.)), (5, Float(7.))]),
            (
                "ADBE Radial Blur",
                vec![(1, Float(18.)), (2, Vec2([89., 76.]))],
            ),
            ("ADBE Polar Coordinates", vec![(1, Float(0.75))]),
            ("ADBE Turbulent Displace", vec![(2, Float(23.))]),
            (
                "ADBE Ramp",
                vec![(1, Vec2([30., 50.])), (3, Vec2([192., 165.]))],
            ),
            (
                "ADBE Venetian Blinds",
                vec![(1, Float(43.)), (2, Float(17.))],
            ),
        ] {
            compare(text, Scene::Flat, name, &params);
        }
    }
}

#[test]
fn echo_samples_the_layer_and_its_parent_at_each_time() {
    for text in [false, true] {
        for scene in [Scene::Flat, Scene::Parent] {
            compare(
                text,
                scene,
                "ADBE Echo",
                &[(1, Value::Float(-0.12)), (2, Value::Int(3))],
            );
        }
    }
}

#[test]
fn projection_masks_and_shutter_precede_vector_effects() {
    for text in [false, true] {
        for scene in [
            Scene::ThreeD,
            Scene::Motion,
            Scene::Mask,
            Scene::Feather,
            Scene::Large,
            Scene::Style,
        ] {
            compare(
                text,
                scene,
                "ADBE Twirl",
                &[(1, Value::Float(40.)), (2, Value::Float(34.2))],
            );
        }
    }
}

/// These draw where the shape or text is, or as far as they move it.
#[test]
fn effects_drawn_from_the_ink_match_a_precomp() {
    use Value::*;
    for text in [false, true] {
        for scene in [
            Scene::Flat,
            Scene::Parent,
            Scene::ThreeD,
            Scene::Motion,
            Scene::Mask,
            Scene::Feather,
            Scene::Large,
            Scene::Style,
        ] {
            compare(text, scene, "ADBE Fractal Noise", &[(4, Float(180.))]);
        }
        for (name, params) in [
            ("ADBE Tint", vec![(2, Color([0.9, 0.2, 0.1, 1.]))]),
            ("ADBE Easy Levels2", vec![(3, Float(0.3)), (7, Float(0.8))]),
            ("ADBE Bevel Alpha", vec![(1, Float(6.))]),
        ] {
            compare(text, Scene::Flat, name, &params);
        }
        // As far as they move it.
        for (name, params) in [
            (
                "ADBE Turbulent Displace",
                vec![(2, Float(40.)), (3, Float(20.)), (5, Float(2.))],
            ),
            ("ADBE Wave Warp", vec![(2, Int(9)), (4, Float(35.))]),
            ("ADBE Twirl", vec![(1, Float(110.)), (3, Vec2([90., 80.]))]),
            ("ADBE Bulge", vec![(1, Float(45.)), (4, Float(1.6))]),
            ("ADBE Spherize", vec![(1, Float(50.))]),
            ("ADBE Mirror", vec![(1, Vec2([110., 90.])), (2, Float(70.))]),
            (
                "ADBE Magnify",
                vec![(1, Vec2([110., 90.])), (2, Float(30.))],
            ),
            ("CC Slant", vec![(1, Float(40.))]),
        ] {
            for scene in [Scene::Flat, Scene::ThreeD, Scene::Style] {
                compare(text, scene, name, &params);
            }
        }
    }
}

#[test]
fn an_effect_keeps_the_intersection_with_another_3d_plane() {
    let mut s = Survey::new([240, 180]);
    let Some(mut r) = renderer(&s) else { return };
    let flat = path(
        &s.run(
            "layer.create",
            json!({"comp":s.comp,"kind":"solid","size":[120,90],"color":[1.,0.,0.,1.]}),
        )["path"],
    );
    let shape = artwork(&mut s, false, [120., 90.]);
    s.layer_attr(&[flat, shape.clone()], "three_d", Value::Bool(true));
    s.set(&shape, "transform:rotation_y", Value::Float(43.));
    let sample = |s: &Survey, r: &mut Renderer| {
        let pixels = picture(s, r, &s.comp, Resolution::Full);
        [110, 130].map(|x: usize| {
            let i = 4 * (90 * 240 + x);
            pixels[i..i + 4].to_vec()
        })
    };
    let expected = sample(&s, &mut r);
    assert_ne!(expected[0], expected[1]);
    // Both samples are well inside the solid part of the rotated rectangle.
    s.effect(
        &shape,
        "ADBE Twirl",
        &[(1, Value::Float(40.)), (2, Value::Float(34.2))],
    );
    assert_eq!(sample(&s, &mut r), expected);
}

#[test]
fn plugin_sees_composition_bounds_and_transformed_mask() {
    use bae_render::{
        Effect, EffectParams, EncodeContext, GpuImage, IRect, RenderError, effect::MaskSelect,
    };
    struct Probe {
        show_mask: bool,
    }
    impl Effect for Probe {
        fn def(&self) -> &bae_model::EffectDef {
            bae_effects::get("ADBE Twirl").unwrap().def()
        }
        fn uses_comp_layers(&self) -> bool {
            true
        }
        fn path_dependencies(&self, _: &EffectParams<'_>) -> Option<MaskSelect> {
            Some(MaskSelect::All)
        }
        fn mask_dependencies(&self, _: &EffectParams<'_>) -> Vec<MaskSelect> {
            vec![MaskSelect::All]
        }
        fn render(
            &self,
            ctx: &mut EncodeContext<'_>,
            p: &EffectParams<'_>,
            input: &GpuImage,
            _: IRect,
        ) -> Result<GpuImage, RenderError> {
            assert_eq!(p.layer_bounds, IRect::from_size(240, 180));
            assert_eq!(p.point(3), Some([120., 90.]));
            assert_eq!(input.rect, p.layer_bounds);
            assert_eq!(input.texel_size(), [120, 90]);
            let points = &p.mask_paths[0].shape.vertices;
            let x = points.iter().map(|p| p[0]).sum::<f64>() / points.len() as f64;
            assert!((x - 100.).abs() < 1e-5, "{x}");
            let mask = ctx.effect_mask(&MaskSelect::All).unwrap();
            Ok(if self.show_mask { mask } else { input }.clone())
        }
    }
    for text in [false, true] {
        let mut s = Survey::new([240, 180]);
        let Some(mut r) = renderer(&s) else { return };
        let layer = artwork(&mut s, text, [100., 90.]);
        s.run(
            "mask.create",
            json!({"layer":layer,"kind":"ellipse","position":[0.,0.],"size":[100.,80.]}),
        );
        s.effect(&layer, "ADBE Twirl", &[]);
        r.effects_mut()
            .register(Arc::new(Probe { show_mask: false }));
        let pixels = picture(&s, &mut r, &s.comp, Resolution::Half);
        let (pixels, _) = pixels.as_chunks::<4>();
        assert!(pixels.iter().any(|p| p[3] > 128));
    }
    // A mask entirely inside a rectangle has the same alpha on the drawing
    // as it does when the effect checks the mask out separately.
    let mut s = Survey::new([240, 180]);
    let Some(mut r) = renderer(&s) else { return };
    let layer = artwork(&mut s, false, [100., 90.]);
    s.set(&layer, "transform:rotation", Value::Float(42.));
    s.set(&layer, "transform:scale", Value::Vec3([170., 112., 100.]));
    let mask = path(
        &s.run(
            "mask.create",
            json!({"layer":layer,"kind":"ellipse","position":[0.,0.],"size":[28.,24.]}),
        )["mask"],
    );
    s.set(&mask, "feather", Value::Vec2([1., 5.]));
    let reference = picture(&s, &mut r, &s.comp, Resolution::Half);
    s.effect(&layer, "ADBE Twirl", &[]);
    r.effects_mut()
        .register(Arc::new(Probe { show_mask: true }));
    let actual = picture(&s, &mut r, &s.comp, Resolution::Half);
    let (actual, _) = actual.as_chunks::<4>();
    let (reference, _) = reference.as_chunks::<4>();
    let delta = actual
        .iter()
        .zip(reference)
        .map(|(a, b)| a[3].abs_diff(b[3]))
        .max()
        .unwrap();
    assert!(delta <= 2, "mask alpha delta {delta}");
}

#[test]
fn repeat_edge_preserves_an_opaque_rectangle() {
    let mut s = Survey::new([240, 180]);
    let Some(mut r) = renderer(&s) else { return };
    let layer = artwork(&mut s, false, [120., 90.]);
    s.effect(
        &layer,
        "ADBE Gaussian Blur 2",
        &[(1, Value::Float(30.)), (3, Value::Bool(true))],
    );
    for res in [Resolution::Full, Resolution::Half, Resolution::Third] {
        let pixels = picture(&s, &mut r, &s.comp, res);
        let step = res.factor() as usize;
        let alpha = |x: usize| pixels[4 * ((90 / step) * (240 / step) + x / step) + 3];
        assert!(
            alpha(90) >= 253 && alpha(89) <= 2,
            "{res:?}: {}, {}",
            alpha(90),
            alpha(89)
        );
    }
}

#[test]
#[ignore = "GPU throughput benchmark"]
fn static_text_twirl_4k() {
    let gpu = bench_gpu();
    let mut s = Survey::new([3840, 2160]);
    for i in 0..10 {
        let position = s.cell(i, 10);
        let layer = path(
            &s.run(
                "text.create",
                json!({"comp":s.comp, "text":format!("Vector {i}"), "position":position,
                "style":{"font_size":94., "fill_color":[0.8,0.9,0.7,1.]}}),
            )["path"],
        );
        s.effect(
            &layer,
            "ADBE Twirl",
            &[(1, Value::Float(40.)), (2, Value::Float(34.2))],
        );
    }
    let m = measure(&gpu, &s.h, &s.comp, s.size, 8, bench_frames(), None);
    println!("static text twirl 4K {m}");
    assert_eq!(m.incomplete, 0);
}

#[test]
#[ignore = "GPU throughput benchmark"]
fn moving_shapes_and_type() {
    let gpu = bench_gpu();
    let mut s = Survey::new([1920, 1080]);
    for i in 0..80 {
        let position = s.cell(i, 80);
        let layer = artwork(&mut s, i % 2 == 0, position);
        s.expression(&layer, "transform:rotation", &format!("time*120 + {i}"));
        if i % 10 < 2 {
            s.effect(&layer, "ADBE Drop Shadow", &[(4, Value::Float(10.))]);
        }
    }
    let m = measure(&gpu, &s.h, &s.comp, s.size, 30, bench_frames(), None);
    println!("moving shapes and type {m}");
    assert_eq!(m.incomplete, 0);
}

#[test]
fn static_twirl_reuses_the_placed_text_until_a_change() {
    let mut s = Survey::new([240, 180]);
    let Some(mut r) = renderer(&s) else { return };
    // Only one full frame fits. Layer and effect inputs cannot be kept.
    r.set_frame_cache_budget(512 << 10);
    r.set_layer_cache(Some(bae_render::LayerCache::private(1)));
    let layer = artwork(&mut s, true, [103., 97.]);
    s.effect(
        &layer,
        "ADBE Twirl",
        &[(1, Value::Float(40.)), (2, Value::Float(34.2))],
    );
    let mut draw = |s: &Survey, t: f64| {
        let rc = AnimEvaluator::new(None)
            .evaluate(&s.h.stage, &s.comp, Time::from_seconds(t))
            .unwrap();
        let f = r.render_frame(&rc, &RenderRequest::default()).unwrap();
        assert!(!f.incomplete && f.warnings.is_empty());
        (f.stats.draw_calls, f.content_key)
    };
    let (drawn, key) = draw(&s, 0.);
    assert!(drawn > 0 && key.is_some());
    assert_eq!(draw(&s, 0.1), (0, key));
    s.set(&layer, "transform:position", Value::Vec3([121., 79., 0.]));
    let (drawn, moved) = draw(&s, 0.2);
    assert!(drawn > 0 && moved != key);
    assert_eq!(draw(&s, 0.3), (0, moved));
}

/// Where blurs of text and shapes end, against AE 26.2.1 (480 × 270 comp; the
/// box of all pixels with an alpha of 8 of 255 or more). With Repeat Edge Pixels the Gaussian
/// Blur stops at the layer's `sourceRectAtTime` with extents, placed in the
/// comp and rounded out: strokes leave it room, masks do not move it. Fast Box
/// Blur blurs text and shapes freely, checked or not.
#[test]
fn blurs_end_where_aes_do() {
    #[derive(Clone, Copy, Default)]
    struct Case {
        blur: &'static str,
        repeat: bool,
        stroke: f64,
        scale: Option<[f64; 2]>,
        rotation: f64,
        mask: bool,
    }
    const GAUSSIAN: &str = "ADBE Gaussian Blur 2";
    const BOX: &str = "ADBE Box Blur2";
    let case = |blur: &'static str, repeat: bool| Case {
        blur,
        repeat,
        ..Case::default()
    };
    let gauss = case(GAUSSIAN, true);
    let free = case(GAUSSIAN, false);
    let scaled = Some([180.0, 130.0]);
    let shapes = [
        (gauss, [180, 100, 300, 170]),
        (free, [170, 90, 310, 180]),
        (
            Case {
                stroke: 16.0,
                ..gauss
            },
            [162, 82, 318, 188],
        ),
        (
            Case {
                stroke: 16.0,
                ..free
            },
            [162, 82, 318, 188],
        ),
        (
            Case {
                scale: scaled,
                ..gauss
            },
            [132, 89, 348, 181],
        ),
        (
            Case {
                scale: scaled,
                ..free
            },
            [122, 79, 358, 191],
        ),
        (
            Case {
                rotation: 25.0,
                ..gauss
            },
            [170, 77, 310, 193],
        ),
        (
            Case {
                mask: true,
                ..gauss
            },
            [200, 105, 280, 165],
        ),
        (case(BOX, true), [160, 80, 320, 190]),
        (case(BOX, false), [160, 80, 320, 190]),
    ];
    let texts = [
        (gauss, [179, 88, 296, 182]),
        (free, [172, 79, 307, 192]),
        (
            Case {
                stroke: 16.0,
                ..gauss
            },
            [163, 72, 312, 198],
        ),
        (
            Case {
                scale: scaled,
                ..gauss
            },
            [119, 86, 329, 208],
        ),
        (
            Case {
                rotation: 25.0,
                ..gauss
            },
            [179, 98, 308, 228],
        ),
    ];
    let mut s = Survey::new([480, 270]);
    let Some(mut r) = renderer(&s) else { return };
    bae_anim::set_source_bounds(bae_text::render::TextProvider::shared());
    let mut wrong = Vec::new();
    let cases = shapes.iter().map(|c| (false, c));
    for (text, (case, want)) in cases.chain(texts.iter().map(|c| (true, c))) {
        let comp = path(&s.run("comp.create", json!({"width":480,"height":270,"fps":25}))["path"]);
        let layer = if text {
            let at = if case.scale.is_some() {
                [120.0, 180.0]
            } else {
                [180.0, 160.0]
            };
            let created = s.run(
                "text.create",
                json!({"comp":comp,"text":"Ag","font":"ArialMT","font_size":100.,
                    "position":at,"fill_color":[1.,1.,1.,1.]}),
            );
            path(&created["path"])
        } else {
            let created = s.run(
                "layer.create",
                json!({"comp":comp,"kind":"shape","shape":"rect","position":[240.,135.],
                    "color":[1.,1.,1.,1.]}),
            );
            path(&created["path"])
        };
        if text {
            let ec = bae_anim::evaluate_comp(&s.h.stage, &comp, Time::ZERO).unwrap();
            let [_, _, w, h] = bae_anim::layer_source_rect(&ec, &ec.layers[0], false);
            if (w - 115.77).abs() > 0.1 || (h - 92.63).abs() > 0.1 {
                eprintln!("no Arial ({w} x {h}): the text cases are skipped");
                break;
            }
            if case.stroke > 0.0 {
                s.run(
                    "text.set_style",
                    json!({"layers":[layer],"style":{"stroke_color":[1.,1.,1.,1.],
                        "stroke_width":case.stroke,"stroke_over_fill":true}}),
                );
            }
        } else {
            let mut todo = vec![layer.child("contents").unwrap()];
            while let Some(p) = todo.pop() {
                todo.extend(s.h.stage.children(&p));
                let kind = s.h.stage.prim(&p).and_then(|v| v.prim_type().cloned());
                if kind != Some(bae_model::PrimType::RECT) {
                    continue;
                }
                s.set(&p, "size", Value::Vec2([120.0, 70.0]));
                if case.stroke > 0.0 {
                    s.run(
                        "shape.add_item",
                        json!({"targets":[p],"item":"stroke","color":[1.,1.,1.,1.],"width":case.stroke}),
                    );
                }
            }
        }
        if let Some([x, y]) = case.scale {
            s.set(&layer, "transform:scale", Value::Vec3([x, y, 100.0]));
        }
        s.set(&layer, "transform:rotation", Value::Float(case.rotation));
        if case.mask {
            s.run(
                "mask.create",
                json!({"layer":layer,"kind":"rect","position":[0.,0.],"size":[60.,40.]}),
            );
        }
        let (amount, repeat) = if case.blur == BOX {
            (10.0, 4)
        } else {
            (20.0, 3)
        };
        s.effect(
            &layer,
            case.blur,
            &[
                (1, Value::Float(amount)),
                (repeat, Value::Bool(case.repeat)),
            ],
        );
        let pixels = picture(&s, &mut r, &comp, Resolution::Full);
        let mut got = [480, 270, 0, 0];
        for (i, p) in pixels.as_chunks::<4>().0.iter().enumerate() {
            if p[3] >= 8 {
                let (x, y) = (i as i32 % 480, i as i32 / 480);
                got = [
                    got[0].min(x),
                    got[1].min(y),
                    got[2].max(x + 1),
                    got[3].max(y + 1),
                ];
            }
        }
        if got.iter().zip(want).any(|(a, b)| (a - b).abs() > 1) {
            wrong.push(format!(
                "text={text} {} repeat={} stroke={} scale={:?} rotation={} mask={}: {got:?}, AE {want:?}",
                case.blur, case.repeat, case.stroke, case.scale, case.rotation, case.mask
            ));
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}
