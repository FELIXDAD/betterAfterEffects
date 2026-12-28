#[path = "common/time_scene.rs"]
mod scene;
use bae_gpu::wgpu;
use bae_model::{Time, Value};
use bae_render::RenderComp;
use scene::*;

#[test]
fn roto_foreground_and_background_propagate_on_both_sides_of_a_seed() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    let stamp = Time::from_seconds(1.).0 as f64;
    let scene = |t: Time| {
        let mut comp = RenderComp::new(path("/comps/main"), 64, 8);
        comp.time = t;
        let mut layer = solid(CLIP, 64, [1.; 4]);
        layer.time = t;
        layer.effects.push(effect(
            "roto",
            bae_vision::ROTO,
            vec![(
                0,
                Value::FloatList(vec![
                    stamp, 2., 3., 4., 6., 4., stamp, -2., 44., 4., 48., 4.,
                ]),
            )],
        ));
        comp.layers.push(layer);
        comp
    };
    for t in [1., 0.96, 1.04] {
        let frame = pixels(&mut renderer, scene, t);
        let alpha = |x| frame[(4 * 64 + x) * 4 + 3];
        assert!(
            alpha(4usize) > 245 && alpha(10usize) > 200 && alpha(45usize) < 8,
            "matte at {t}"
        );
    }
}

mod common;
#[test]
fn fill_uses_visible_temporal_samples_or_spatial_boundaries_and_keeps_the_exterior_clear() {
    use bae_vision::{FillMethod, FillSettings};
    use common::{F16, Pixels};
    let Some(gpu) = common::context() else {
        return;
    };
    let rect = bae_render::IRect::new(0, 0, 32, 16);
    let pattern = |x: i32| {
        if x < 16 {
            [1., 0., 0., 1.]
        } else {
            [0., 0., 1., 1.]
        }
    };
    let src = Pixels::new(rect, |x, _| {
        if (11..21).contains(&x) {
            [0.; 4]
        } else {
            pattern(x)
        }
    })
    .upload(&gpu, F16);
    let other = Pixels::new(rect, |x, _| {
        if (11..21).contains(&x) {
            [0., 1., 0., 1.]
        } else {
            pattern(x)
        }
    })
    .upload(&gpu, F16);
    let mut target = bae_effects::Standalone::new(gpu.clone(), F16);
    for method in [
        FillMethod::Object,
        FillMethod::Surface,
        FillMethod::EdgeBlend,
    ] {
        let patch = bae_effects::content_aware_fill(
            &mut target,
            &src,
            &other,
            &other,
            None,
            FillSettings {
                method,
                expansion: 1,
                lighting: 0.,
                whole_frame: false,
            },
        )
        .unwrap();
        target.submit();
        let px = Pixels::download(&gpu, &patch);
        assert_eq!(px.get(3, 8), [0.; 4]);
        assert_eq!(px.get(10, 8)[3], 1., "one-pixel expansion");
        let p = px.get(15, 8);
        assert_eq!(p[3], 1.);
        match method {
            FillMethod::Object => assert!(p[1] > 0.9, "temporal donor: {p:?}"),
            FillMethod::Surface => assert!(p[0] > 0.9 || p[2] > 0.9, "intact patch: {p:?}"),
            FillMethod::EdgeBlend => assert!(p[0] > 0.02 && p[2] > 0.02, "boundary blend: {p:?}"),
        }
    }
}

/// Create Reference Frame: the whole frame with the fill in place; a fill
/// given that frame follows it where the neighbouring frames have the same
/// hole (a static occluder), except with Edge Blend.
#[test]
fn reference_frames_are_whole_and_guide_the_fill() {
    use bae_vision::{FillMethod, FillSettings};
    use common::{F16, Pixels};
    let Some(gpu) = common::context() else {
        return;
    };
    let rect = bae_render::IRect::new(0, 0, 32, 16);
    let hole = |x: i32| (11..21).contains(&x);
    let src = Pixels::new(
        rect,
        |x, _| {
            if hole(x) { [0.; 4] } else { [1., 0., 0., 1.] }
        },
    )
    .upload(&gpu, F16);
    let mut target = bae_effects::Standalone::new(gpu.clone(), F16);
    let mut fill = |reference: Option<&bae_render::GpuImage>, method, whole_frame| {
        let patch = bae_effects::content_aware_fill(
            &mut target,
            &src,
            &src,
            &src,
            reference,
            FillSettings {
                method,
                expansion: 0,
                lighting: 0.,
                whole_frame,
            },
        )
        .unwrap();
        target.submit();
        Pixels::download(&gpu, &patch)
    };
    let frame = fill(None, FillMethod::Object, true);
    assert_eq!(
        frame.get(3, 8),
        [1., 0., 0., 1.],
        "the layer around the fill"
    );
    assert_eq!(
        frame.get(15, 8),
        [1., 0., 0., 1.],
        "filled from the boundary"
    );
    // The reference as the user painted it: green where the hole is.
    let painted = Pixels::new(rect, |x, _| {
        if hole(x) {
            [0., 1., 0., 1.]
        } else {
            [1., 0., 0., 1.]
        }
    })
    .upload(&gpu, F16);
    for method in [
        FillMethod::Object,
        FillMethod::Surface,
        FillMethod::EdgeBlend,
    ] {
        let patch = fill(Some(&painted), method, false);
        assert_eq!(patch.get(3, 8), [0.; 4], "a patch only");
        let p = patch.get(15, 8);
        if method == FillMethod::EdgeBlend {
            assert!(p[1] < 0.1, "edge blend ignores the reference: {p:?}");
        } else {
            assert!(p[1] > 0.9 && p[0] < 0.1, "follows the reference: {p:?}");
        }
    }
}

/// Before/after shots for Create Reference Frame (`BAE_SHOTS=dir`): a post
/// cut out of a striped wall, filled without and with a reference frame in
/// which the wall continues and a white sign was painted.
#[test]
fn reference_frame_screenshots() {
    use bae_vision::{FillMethod, FillSettings};
    use common::{F16, Pixels};
    let Some(gpu) = common::context() else {
        return;
    };
    let rect = bae_render::IRect::new(0, 0, 160, 96);
    let wall = |x: i32, y: i32| {
        let band = ((x + y) / 12) % 2 == 0;
        if y > 70 {
            [0.25, 0.45, 0.2, 1.]
        } else if band {
            [0.85, 0.55, 0.3, 1.]
        } else {
            [0.6, 0.3, 0.2, 1.]
        }
    };
    let hole = |x: i32, y: i32| (64..96).contains(&x) && (16..84).contains(&y);
    let sign = |x: i32, y: i32| (70..90).contains(&x) && (34..54).contains(&y);
    let src = Pixels::new(rect, |x, y| if hole(x, y) { [0.; 4] } else { wall(x, y) });
    let reference = Pixels::new(rect, |x, y| if sign(x, y) { [1.; 4] } else { wall(x, y) });
    let (src_gpu, reference_gpu) = (src.upload(&gpu, F16), reference.upload(&gpu, F16));
    let mut target = bae_effects::Standalone::new(gpu.clone(), F16);
    let mut fill = |reference: Option<&bae_render::GpuImage>| {
        let out = bae_effects::content_aware_fill(
            &mut target,
            &src_gpu,
            &src_gpu,
            &src_gpu,
            reference,
            FillSettings {
                method: FillMethod::Object,
                expansion: 0,
                lighting: 0.,
                whole_frame: true,
            },
        )
        .unwrap();
        target.submit();
        Pixels::download(&gpu, &out)
    };
    let shots = [
        ("caf-reference-target.png", src.clone()),
        ("caf-reference-before.png", fill(None)),
        ("caf-reference-frame.png", reference.clone()),
        ("caf-reference-after.png", fill(Some(&reference_gpu))),
    ];
    let white = |px: &Pixels| (70..90).all(|x| px.get(x, 44).iter().all(|&c| c > 0.95));
    assert!(!white(&shots[1].1) && white(&shots[3].1));
    if let Some(dir) = std::env::var_os("BAE_SHOTS") {
        for (name, px) in shots {
            let data = px
                .data
                .iter()
                .flat_map(|p| {
                    let a = p[3].max(1e-6);
                    let straight = |c: f32| ((c / a).clamp(0., 1.) * 255. + 0.5) as u8;
                    [
                        straight(p[0]),
                        straight(p[1]),
                        straight(p[2]),
                        (p[3] * 255. + 0.5) as u8,
                    ]
                })
                .collect();
            let image = bae_gpu::transfer::ImageData {
                width: 160,
                height: 96,
                format: wgpu::TextureFormat::Rgba8Unorm,
                bytes_per_row: 160 * 4,
                data,
            };
            bae_render::png_out::write_rgba8(&std::path::Path::new(&dir).join(name), &image)
                .unwrap();
        }
    }
}

#[test]
fn refine_edge_brush_recovers_partial_coverage_on_a_colour_ramp() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    let scene = |edge: bool| {
        let mut comp = RenderComp::new(path("/comps/main"), 64, 8);
        let mut layer = solid(CLIP, 64, [1.; 4]);
        layer.effects.push(effect(
            "ramp",
            "ADBE Ramp",
            vec![
                (1, Value::Vec2([0., 4.])),
                (2, Value::Color([0., 0., 0., 1.])),
                (3, Value::Vec2([63., 4.])),
                (4, Value::Color([1.; 4])),
            ],
        ));
        let mut params = vec![(
            0,
            Value::FloatList(vec![0., 3., 48., 3., 48., 6., 0., -3., 16., 3., 16., 6.]),
        )];
        if edge {
            params.push((
                bae_vision::EDGE_STROKES,
                Value::FloatList(vec![0., 8., 32., 1., 32., 7.]),
            ));
        }
        layer.effects.push(effect("roto", bae_vision::ROTO, params));
        comp.layers.push(layer);
        comp
    };
    let raw = pixels(&mut renderer, |_| scene(false), 0.);
    let refined = pixels(&mut renderer, |_| scene(true), 0.);
    assert!((26usize..38).any(|x| {
        let i = (4 * 64 + x) * 4 + 3;
        refined[i] > 10 && refined[i] < 245 && refined[i].abs_diff(raw[i]) > 10
    }));
    assert_eq!(&raw[..16], &refined[..16]);
}

/// A head of dark hair with loose strands before a wall, dark coats elsewhere in the
/// picture: how much shows through is known. The refine-edge brush along the outline finds
/// it all over its stroke, wherever in it the outline was drawn.
#[test]
fn the_refine_edge_brush_brings_loose_hair_back() {
    use common::{F16, Pixels};
    let Some(gpu) = common::context() else { return };
    const SIZE: [i32; 2] = [480, 270];
    let rect = bae_render::IRect::new(0, 0, SIZE[0], SIZE[1]);
    let noise = |x: i32, y: i32| {
        let n = (x.wrapping_mul(374_761_393) ^ y.wrapping_mul(668_265_263)) as u32;
        let n = (n ^ (n >> 13)).wrapping_mul(1_274_126_177);
        (n >> 24) as f32 / 255. - 0.5
    };
    let around = |t: f32, out: f32| [170. + (58. + out) * t.cos(), 118. - (88. + out) * t.sin()];
    let strands: Vec<[[f32; 2]; 2]> = (0..48)
        .map(|k| {
            let t = 2.2 + 2.1 * k as f32 / 47.;
            let [x, y] = around(t, 0.);
            let long = 13.5 + 13. * noise(k, 1);
            [[x, y], [x + t.cos() * long, y + (0.6 - t.sin()) * long]]
        })
        .collect();
    let far = |[x, y]: [f32; 2], [[ax, ay], [bx, by]]: [[f32; 2]; 2]| {
        let [vx, vy] = [bx - ax, by - ay];
        let t = (((x - ax) * vx + (y - ay) * vy) / (vx * vx + vy * vy)).clamp(0., 1.);
        ((x - ax - t * vx).hypot(y - ay - t * vy), t)
    };
    let truth = |x: i32, y: i32| {
        let p = [x as f32 + 0.5, y as f32 + 0.5];
        let head =
            ((1. - ((p[0] - 170.) / 58.).hypot((p[1] - 118.) / 88.)) * 58. + 0.5).clamp(0., 1.);
        strands.iter().fold(head, |most, strand| {
            let (d, t) = far(p, *strand);
            most.max((1.1 - 0.5 * t - d).clamp(0., 0.9))
        })
    };
    let pixels = Pixels::new(rect, |x, y| {
        let [n, s] = [noise(x / 2, y / 2), noise(x / 2, y / 9)];
        let [px, py] = [x as f32 + 0.5, y as f32 + 0.5];
        let lit = 1. - 0.8 * (((px - 250.).hypot(py - 40.) - 60.) / 260.).clamp(0., 1.);
        let dark = [0.11, 0.085, 0.08];
        let coat = (x > 330 && y > 60) || ((21..90).contains(&x) && y > 200);
        let behind = [0, 1, 2].map(|c| match coat {
            true => dark[c] + 0.1 * n,
            false => [0.15, 0.29, 0.62][c] * lit + 0.03 * n,
        });
        let face = ((px - 206.) / 22.).hypot((py - 112.) / 40.) < 1.;
        let own = [0, 1, 2].map(|c| match face {
            true => [0.78, 0.58, 0.48][c] + 0.05 * n,
            false => dark[c] + [0.13, 0.1, 0.09][c] * s + 0.03 * n,
        });
        let a = truth(x, y);
        let [r, g, b] = [0, 1, 2].map(|c| (own[c] * a + behind[c] * (1. - a)).clamp(0., 1.));
        [r, g, b, 1.]
    });
    let wide = |points: &[[f32; 2]]| points.iter().map(|p| p.map(f64::from)).collect::<Vec<_>>();
    let mut strokes = Vec::new();
    let inside = [
        [176., 48.],
        [172., 100.],
        [206., 100.],
        [206., 140.],
        [180., 190.],
    ];
    bae_vision::append_stroke(&mut strokes, bae_model::Time::ZERO, 4., &wide(&inside));
    let along: Vec<_> = (0..9)
        .map(|k| around(1.5 + 2.9 * k as f32 / 8., 3.))
        .collect();
    let run = |edge: bool| {
        let mut params = vec![(0, Value::FloatList(strokes.clone()))];
        if edge {
            let mut edges = Vec::new();
            bae_vision::append_stroke(&mut edges, bae_model::Time::ZERO, 13., &wide(&along));
            params.push((bae_vision::EDGE_STROKES, Value::FloatList(edges)));
        }
        let roto = common::builtin(bae_vision::ROTO);
        let out = common::run(&gpu, F16, roto, params, &pixels, rect, 1.);
        // Under the brush: how far off, and how much of the thin hair is there.
        let (mut off, mut count, mut thin, mut all) = (0., 0., 0., 0.);
        for (x, y) in (0..SIZE[1]).flat_map(|y| (0..SIZE[0]).map(move |x| (x, y))) {
            let p = [x as f32 + 0.5, y as f32 + 0.5];
            let nearest = along.windows(2).map(|l| far(p, [l[0], l[1]]).0);
            if nearest.fold(f32::MAX, f32::min) > 11.5 {
                continue;
            }
            let (want, got) = (truth(x, y), out.get(x, y)[3]);
            off += (want - got).abs();
            count += 1.;
            if (0.3..0.9).contains(&want) {
                thin += got;
                all += want;
            }
        }
        (off / count, thin / all)
    };
    let (hard, _) = run(false);
    let (off, thin) = run(true);
    assert!(
        off < 0.05 && off < 0.6 * hard,
        "off by {off}, without the brush by {hard}"
    );
    assert!((0.7..1.3).contains(&thin), "{thin} of the thin hair");
}

/// A seed frame that does not render (the layer is trimmed away there) leaves
/// the layer as it is instead of failing the whole frame.
#[test]
fn roto_without_its_seed_frame_still_renders() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    let seed = Time::from_seconds(1.);
    let stamp = seed.0 as f64;
    let scene = |t: Time| {
        let mut comp = RenderComp::new(path("/comps/main"), 64, 8);
        comp.time = t;
        if t == seed {
            return comp;
        }
        let mut layer = solid(CLIP, 64, [1.; 4]);
        layer.time = t;
        layer.effects.push(effect(
            "roto",
            bae_vision::ROTO,
            vec![(0, Value::FloatList(vec![stamp, 2., 3., 4., 6., 4.]))],
        ));
        comp.layers.push(layer);
        comp
    };
    let frame = pixels(&mut renderer, scene, 1.04);
    assert_eq!(frame[(4 * 64 + 45) * 4 + 3], 255);
}

/// The way from a base frame without strokes: what it left on the frames
/// before the first stroke is taken up again when they are drawn.
#[test]
fn roto_frames_before_the_first_stroke_render_again() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    let step = bae_model::FrameRate::FPS_30.frame_duration();
    let at = |frame: i64| Time(frame * step.0);
    let scene = |t: Time| {
        let mut comp = RenderComp::new(path("/comps/main"), 64, 8);
        comp.time = t;
        comp.frame_rate = bae_model::FrameRate::FPS_30;
        let mut layer = solid(CLIP, 64, [1.; 4]);
        layer.time = t;
        let span = bae_vision::Span {
            start: at(0),
            base: at(0),
            end: at(9),
        };
        let stroke = vec![at(3).0 as f64, 2., 3., 4., 6., 4.];
        layer.effects.push(effect(
            "roto",
            bae_vision::ROTO,
            vec![
                (bae_vision::STROKES, Value::FloatList(stroke)),
                (bae_vision::SPAN, bae_vision::span_value(&[span])),
            ],
        ));
        comp.layers.push(layer);
        comp
    };
    let mut far = |frame| {
        let image = pixels(&mut renderer, scene, at(frame).as_seconds());
        image[(4 * 64 + 45) * 4 + 3]
    };
    far(5);
    assert_eq!([far(1), far(2), far(0)], [255; 3], "nothing selected yet");
}

/// Paints the layer grey once `ready`; until then its picture is still to
/// come.
struct Later(
    bae_model::EffectDef,
    std::sync::Arc<std::sync::atomic::AtomicBool>,
);

impl bae_render::Effect for Later {
    fn def(&self) -> &bae_model::EffectDef {
        &self.0
    }
    fn render(
        &self,
        ctx: &mut bae_render::EncodeContext<'_>,
        _: &bae_render::EffectParams<'_>,
        input: &bae_render::GpuImage,
        _: bae_render::IRect,
    ) -> Result<bae_render::GpuImage, bae_render::RenderError> {
        if !self.1.load(std::sync::atomic::Ordering::Relaxed) {
            return Err(bae_render::warming_up("test.later"));
        }
        let out = ctx.allocate(input.rect, input.pixel_scale)?;
        let view = out.view.clone();
        let grey = wgpu::Color {
            r: 0.5,
            g: 0.5,
            b: 0.5,
            a: 1.,
        };
        let pass = wgpu::RenderPassColorAttachment {
            view: &view,
            depth_slice: None,
            resolve_target: None,
            ops: wgpu::Operations {
                load: wgpu::LoadOp::Clear(grey),
                store: wgpu::StoreOp::Store,
            },
        };
        ctx.encoder()
            .begin_render_pass(&wgpu::RenderPassDescriptor {
                color_attachments: &[Some(pass)],
                ..Default::default()
            });
        Ok(out)
    }
}

/// A matte made while the layer's picture was still to come would stay.
#[test]
fn roto_waits_for_the_picture_it_selects_on() {
    use std::sync::{Arc, atomic::AtomicBool};
    let with = |ready: &Arc<AtomicBool>| {
        let mut renderer = renderer()?;
        let def = bae_model::EffectDef {
            match_name: "test.later".into(),
            name: "Later".into(),
            category: String::new(),
            plugin: None,
            params: Vec::new(),
            thread_safe: true,
            gpu: true,
        };
        renderer
            .effects_mut()
            .register(Arc::new(Later(def, ready.clone())));
        Some(renderer)
    };
    let scene = |t: Time| {
        let mut sub = RenderComp::new(path("/comps/sub"), 64, 8);
        sub.layers = vec![
            solid("/comps/sub/layers/subject", 16, [1., 0., 0., 1.]),
            solid("/comps/sub/layers/back", 64, [0., 0., 1., 1.]),
        ];
        let mut layer =
            bae_render::RenderLayer::new(path(CLIP), bae_render::LayerContent::Comp(sub.into()));
        layer.time = t;
        let stroke = Value::FloatList(vec![0., 2., 3., 4., 12., 4.]);
        layer.effects = vec![
            effect("later", "test.later", Vec::new()),
            effect("roto", bae_vision::ROTO, vec![(0, stroke)]),
        ];
        let mut comp = RenderComp::new(path("/comps/main"), 64, 8);
        comp.time = t;
        comp.layers.push(layer);
        comp
    };
    let request = bae_render::RenderRequest::default();
    let ready = Arc::new(AtomicBool::new(false));
    let (Some(mut early), Some(mut fresh)) = (with(&ready), with(&ready)) else {
        return;
    };
    let mut frames = Frames(scene);
    let frame = early.render_frame_with(&scene(Time::ZERO), &request, Some(&mut frames));
    assert!(frame.unwrap().incomplete);
    ready.store(true, std::sync::atomic::Ordering::Relaxed);
    let want = pixels(&mut fresh, scene, 0.);
    assert_eq!(pixels(&mut early, scene, 0.), want);
    // Not the matte of the picture without the effect.
    assert!(want[(4 * 64 + 17) * 4 + 3] > 127, "past the red subject");
}

/// Freezing before any stroke stores "nothing masked out", not the layer's
/// own pixels as a matte.
#[test]
fn roto_bake_without_strokes_keeps_the_whole_layer() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    let scene = |t: Time| {
        let mut comp = RenderComp::new(path("/comps/main"), 64, 8);
        comp.time = t;
        let mut layer = solid(CLIP, 64, [0.2, 0.9, 0.1, 1.]);
        layer.time = t;
        layer.effects.push(effect(
            "roto",
            bae_vision::ROTO,
            vec![(bae_vision::BAKE, Value::Bool(true))],
        ));
        comp.layers.push(layer);
        comp
    };
    let frame = pixels(&mut renderer, scene, 1.);
    let at = (4 * 64 + 45) * 4;
    assert_eq!(&frame[at..at + 4], &[255, 0, 255, 255]);
}

/// The Layer panel's views of Object Matte (preview-only parameters): Alpha
/// Boundary keeps the whole layer and draws the matte's outline in the
/// colour; Alpha Overlay tints what is outside the matte by the opacity.
#[test]
fn roto_views_show_the_whole_layer_with_the_boundary_or_an_overlay() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    let scene = |view: i64| {
        let mut comp = RenderComp::new(path("/comps/main"), 64, 8);
        let mut layer = solid(CLIP, 64, [1.; 4]);
        let mut params = vec![(
            0,
            Value::FloatList(vec![0., 2., 3., 4., 6., 4., 0., -2., 44., 4., 48., 4.]),
        )];
        if view != 0 {
            params.push((bae_vision::VIEW, Value::Int(view)));
            let opacity = if view == bae_vision::VIEW_BOUNDARY {
                1.
            } else {
                0.5
            };
            params.push((bae_vision::VIEW_COLOR, Value::Color([1., 0., 1., opacity])));
        }
        layer.effects.push(effect("roto", bae_vision::ROTO, params));
        comp.layers.push(layer);
        comp
    };
    let at = |frame: &[u8], x: usize| {
        let i = (4 * 64 + x) * 4;
        [frame[i], frame[i + 1], frame[i + 2], frame[i + 3]]
    };
    let matte = pixels(&mut renderer, |_| scene(0), 0.);
    assert!(at(&matte, 46)[3] < 8, "the matte cuts the right side");
    let boundary = pixels(&mut renderer, |_| scene(bae_vision::VIEW_BOUNDARY), 0.);
    assert!(
        (0..64).all(|x| at(&boundary, x)[3] > 245),
        "the whole layer"
    );
    assert_eq!(at(&boundary, 4), [255; 4], "inside stays white");
    assert_eq!(at(&boundary, 46), [255; 4], "outside stays white");
    let edge = (0..64).filter(|x| at(&boundary, *x)[1] < 10).count();
    assert!(
        (1..8).contains(&edge),
        "a thin magenta outline: {edge} texels"
    );
    let overlay = pixels(&mut renderer, |_| scene(bae_vision::VIEW_OVERLAY), 0.);
    assert_eq!(at(&overlay, 4), [255; 4]);
    let tinted = at(&overlay, 46);
    assert!(
        tinted[0] > 245 && (118..138).contains(&tinted[1]) && tinted[3] > 245,
        "half magenta outside: {tinted:?}"
    );
}

/// Screenshots of the Layer panel's Object Matte views on a black-to-white
/// ramp (foreground stroked on the white side, background on the black):
/// with `BAE_SHOTS=<dir>`, the matte alone (what the panel showed before)
/// and the Alpha Boundary and Alpha Overlay views, over grey.
#[test]
fn roto_view_screenshots() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    let (w, h) = (320u32, 120u32);
    let scene = |view: i64| {
        let mut comp = RenderComp::new(path("/comps/main"), w, h);
        let mut layer = bae_render::RenderLayer::new(
            path(CLIP),
            bae_render::LayerContent::Solid {
                color: [1.; 4],
                width: w,
                height: h,
            },
        );
        layer.effects.push(effect(
            "ramp",
            "ADBE Ramp",
            vec![
                (1, Value::Vec2([40., 60.])),
                (2, Value::Color([0.05, 0.05, 0.1, 1.])),
                (3, Value::Vec2([280., 60.])),
                (4, Value::Color([1., 0.85, 0.6, 1.])),
            ],
        ));
        let mut params = vec![(
            0,
            Value::FloatList(vec![
                0., 12., 250., 30., 250., 90., 0., -12., 60., 30., 60., 90.,
            ]),
        )];
        if view != 0 {
            params.push((bae_vision::VIEW, Value::Int(view)));
            let opacity = if view == bae_vision::VIEW_BOUNDARY {
                1.
            } else {
                0.5
            };
            params.push((bae_vision::VIEW_COLOR, Value::Color([1., 0., 1., opacity])));
        }
        layer.effects.push(effect("roto", bae_vision::ROTO, params));
        comp.layers.push(layer);
        comp
    };
    let shots = [
        ("roto-view-before.png", 0),
        ("roto-view-boundary.png", bae_vision::VIEW_BOUNDARY),
        ("roto-view-overlay.png", bae_vision::VIEW_OVERLAY),
    ];
    for (name, view) in shots {
        let mut data = pixels(&mut renderer, |_| scene(view), 0.);
        // Premultiplied over grey.
        for p in data.chunks_mut(4) {
            let keep = 255 - u16::from(p[3]);
            for c in &mut p[..3] {
                *c = (u16::from(*c) + 90 * keep / 255).min(255) as u8;
            }
            p[3] = 255;
        }
        // Texels the boundary or overlay colour went into.
        let magenta = data
            .chunks(4)
            .filter(|p| p[0] > p[1].saturating_add(60) && p[2] > p[1].saturating_add(60))
            .count();
        if let Some(dir) = std::env::var_os("BAE_SHOTS") {
            let image = bae_gpu::transfer::ImageData {
                width: w,
                height: h,
                format: wgpu::TextureFormat::Rgba8Unorm,
                bytes_per_row: w * 4,
                data,
            };
            bae_render::png_out::write_rgba8(&std::path::Path::new(&dir).join(name), &image)
                .unwrap();
        }
        assert_eq!(view != 0, magenta > 0, "{name}: {magenta} magenta texels");
    }
}

#[test]
fn roto_connects_a_multicolour_subject_without_selecting_the_backdrop() {
    use common::{F16, Pixels};
    let Some(gpu) = common::context() else { return };
    let rect = bae_render::IRect::new(0, 0, 160, 144);
    let subject = |x: i32, y: i32| {
        if (x - 80).pow(2) + (y - 34).pow(2) < 23 * 23 {
            if y < 27 { 1 } else { 2 }
        } else if (53..107).contains(&x) && (52..129).contains(&y) {
            3
        } else if (36..124).contains(&x) && (58..113).contains(&y) {
            2
        } else {
            0
        }
    };
    let pixels = Pixels::new(rect, |x, y| match subject(x, y) {
        1 => [0.09, 0.06, 0.04, 1.],
        2 => [0.94, 0.68, 0.49, 1.],
        3 if (x + y) % 8 < 3 => [0.52, 0.10, 0.08, 1.],
        3 => [0.83, 0.21, 0.14, 1.],
        _ => [0.27, 0.5, 0.64, 1.],
    });
    // Dabs on the hair, the face, the shirt and both arms.
    let mut strokes = Vec::new();
    for at in [[80., 20.], [80., 40.], [80., 90.], [45., 85.], [115., 85.]] {
        bae_vision::append_stroke(&mut strokes, bae_model::Time::ZERO, 4., &[at]);
    }
    // The texels of each class in the matte, and all of them.
    let select = |strokes, mode| {
        let mask = common::run(
            &gpu,
            F16,
            common::builtin(bae_vision::ROTO),
            vec![
                (0, Value::FloatList(strokes)),
                (bae_vision::STROKE_MODES, Value::FloatList(vec![mode; 5])),
            ],
            &pixels,
            rect,
            1.,
        );
        let mut hit = [0; 4];
        let mut total = [0; 4];
        for y in 0..144 {
            for x in 0..160 {
                let class = subject(x, y);
                total[class] += 1;
                hit[class] += i32::from(mask.get(x, y)[3] > 0.5);
            }
        }
        eprintln!("mode {mode}: hits {hit:?} of {total:?}");
        (hit, total)
    };
    let (hit, total) = select(strokes, 0.);
    assert!(hit[0] < total[0] / 50 && (1..4).all(|i| hit[i] * 10 > total[i] * 9));
    // Quick Selection: one dab on the shirt gets the shirt around it.
    let mut dab = Vec::new();
    bae_vision::append_stroke(&mut dab, bae_model::Time::ZERO, 4., &[[80., 90.]]);
    let (hit, total) = select(dab, 2.);
    assert!(hit[0] < total[0] / 50 && hit[3] * 4 > total[3], "{hit:?}");
}

/// Someone in striped clothes before a rough place, no plain colour anywhere:
/// one stroke down the middle takes the person, not what is around the stroke.
#[test]
fn roto_takes_a_person_out_of_a_rough_place() {
    use common::{F16, Pixels};
    let Some(gpu) = common::context() else { return };
    const SIZE: [i32; 2] = [480, 270];
    let rect = bae_render::IRect::new(0, 0, SIZE[0], SIZE[1]);
    let noise = |x: i32, y: i32| {
        let n = (x.wrapping_mul(374_761_393) ^ y.wrapping_mul(668_265_263)) as u32;
        let n = (n ^ (n >> 13)).wrapping_mul(1_274_126_177);
        (n >> 24) as f32 / 255.
    };
    let part = |x: i32, y: i32| {
        let [dx, dy] = [x - 240, y - 60];
        if dx * dx + (dy + 8) * (dy + 8) < 18 * 18 {
            1
        } else if dx.abs() < 26 && (10..80).contains(&dy) {
            2
        } else if (3..22).contains(&dx.abs()) && (80..160).contains(&dy) {
            3
        } else {
            0
        }
    };
    let pixels = Pixels::new(rect, |x, y| {
        let n = noise(x / 2, y / 2) - 0.5;
        let [r, g, b] = match part(x, y) {
            1 => [0.75, 0.55, 0.45],
            2 if (x / 6) % 2 == 0 => [0.75, 0.75, 0.8],
            2 => [0.2, 0.25, 0.5],
            3 => [0.12, 0.13, 0.2],
            // Stones, some light and some dark, and grass between them.
            _ => match (noise(x / 23, y / 17) * 3.) as i32 {
                0 => [0.45, 0.42, 0.34],
                1 => [0.62, 0.58, 0.48],
                _ => [0.32, 0.4, 0.2],
            },
        };
        [r + 0.16 * n, g + 0.16 * n, b + 0.16 * n, 1.]
    });
    // Down to the feet, and on the clothes alone: those at least.
    for (ends, least) in [
        ([[240., 50.], [234., 210.]], 0.9),
        ([[240., 90.], [240., 130.]], 0.45),
    ] {
        let mut strokes = Vec::new();
        bae_vision::append_stroke(&mut strokes, bae_model::Time::ZERO, 4., &ends);
        let params = vec![(0, Value::FloatList(strokes))];
        let roto = common::builtin(bae_vision::ROTO);
        let mask = common::run(&gpu, F16, roto, params, &pixels, rect, 1.);
        let (mut both, mut either, mut beside) = (0, 0, 0);
        for (x, y) in (0..SIZE[1]).flat_map(|y| (0..SIZE[0]).map(move |x| (x, y))) {
            let (truth, got) = (part(x, y) != 0, mask.get(x, y)[3] > 0.5);
            both += i32::from(truth && got);
            either += i32::from(truth || got);
            beside += i32::from(got && !truth);
        }
        let overlap = f64::from(both) / f64::from(either);
        eprintln!("a stroke at {ends:?}: {overlap:.3}");
        assert!(overlap > least, "a stroke at {ends:?}: {overlap:.3}");
        assert!(beside * 12 < both, "{beside} beside, {both} of the person");
    }
}

#[test]
fn roto_corrections_follow_each_arrow_and_stop_at_the_next_span() {
    use bae_vision::{SPAN, STROKE_MODES, STROKES, Span, append_stroke, span_value};
    let Some(mut renderer) = renderer() else {
        return;
    };
    let at = Time::from_seconds;
    let scene = |t: Time| {
        let mut comp = RenderComp::new(path("/comps/main"), 64, 8);
        comp.time = t;
        let mut layer = solid(CLIP, 64, [1.; 4]);
        layer.time = t;
        let mut data = Vec::new();
        for (seed, x, radius) in [
            (1., 6., 2.),
            (1.04, 25., 2.),
            (0.96, 40., 2.),
            (1.08, 6., -2.),
            (1.2, 54., 2.),
        ] {
            append_stroke(&mut data, at(seed), radius, &[[x, 4.]]);
        }
        layer.effects.push(effect(
            "roto",
            bae_vision::ROTO,
            vec![
                (STROKES, Value::FloatList(data)),
                (STROKE_MODES, Value::FloatList(vec![1.; 5])),
                (
                    SPAN,
                    span_value(&[
                        Span {
                            start: at(0.92),
                            base: at(1.),
                            end: at(1.08),
                        },
                        Span {
                            start: at(1.12),
                            base: at(1.2),
                            end: at(1.28),
                        },
                    ]),
                ),
            ],
        ));
        comp.layers.push(layer);
        comp
    };
    for (t, expected) in [
        (0.92, [true, false, true, false]),
        (1., [true, false, false, false]),
        (1.04, [true, true, false, false]),
        (1.08, [false, true, false, false]),
        (1.12, [false, false, false, true]),
    ] {
        let frame = pixels(&mut renderer, scene, t);
        assert_eq!(
            [6usize, 25, 40, 54].map(|x| frame[(4 * 64 + x) * 4 + 3] > 127),
            expected,
            "at {t}"
        );
    }
}

/// A two-coloured subject crosses a striped backdrop, past a look-alike: its
/// matte goes along from the only frame with strokes, the same whichever
/// frame is asked for first, and a correction holds from its frame on.
#[test]
fn roto_follows_a_moving_subject_from_frame_to_frame() {
    use bae_vision::{STROKES, append_stroke};
    use glam::{DAffine2, DVec2};
    const SIZE: [u32; 2] = [320, 180];
    let step = bae_model::FrameRate::FPS_30.frame_duration();
    let at = |frame: i64| Time(frame * step.0);
    let block = |name: &str, [x, y]: [f64; 2], [width, height]: [u32; 2], color: [f32; 4]| {
        let mut layer = bae_render::RenderLayer::new(
            path(&format!("/comps/sub/layers/{name}")),
            bae_render::LayerContent::Solid {
                color,
                width,
                height,
            },
        );
        layer.transform = DAffine2::from_translation(DVec2::new(x, y));
        layer
    };
    let corner = |t: Time| {
        let frame = t.0 as f64 / step.0 as f64;
        [40. + 5. * frame, 50. + 1.5 * frame]
    };
    // A stroke on frame 6: its radius (negative: background) and its ends
    // from the subject's corner.
    type Fix = Option<(f64, [[f64; 2]; 2])>;
    let scene = |t: Time, fix: Fix| {
        let mut sub = RenderComp::new(path("/comps/sub"), SIZE[0], SIZE[1]);
        let [x, y] = corner(t);
        let red = [0.75, 0.2, 0.15, 1.];
        sub.layers = vec![
            block("head", [x + 10., y], [30, 26], [0.2, 0.12, 0.1, 1.]),
            block("body", [x, y + 26.], [50, 44], red),
            block("twin", [250., 20.], [40, 40], red),
        ];
        for i in 0..8 {
            let x = f64::from(i) * 40. + 7.;
            sub.layers.push(block(
                &format!("bar{i}"),
                [x, 0.],
                [9, 180],
                [0.5, 0.62, 0.4, 1.],
            ));
        }
        sub.layers
            .push(block("back", [0., 0.], SIZE, [0.3, 0.5, 0.7, 1.]));
        let mut strokes = Vec::new();
        append_stroke(&mut strokes, at(0), 4., &[[65., 60.], [65., 110.]]);
        if let Some((radius, ends)) = fix {
            let corner = corner(at(6));
            let ends = ends.map(|p| [0, 1].map(|i| corner[i] + p[i]));
            append_stroke(&mut strokes, at(6), radius, &ends);
        }
        let mut layer =
            bae_render::RenderLayer::new(path(CLIP), bae_render::LayerContent::Comp(sub.into()));
        layer.time = t;
        layer.effects.push(effect(
            "roto",
            bae_vision::ROTO,
            vec![(STROKES, Value::FloatList(strokes))],
        ));
        let mut comp = RenderComp::new(path("/comps/main"), SIZE[0], SIZE[1]);
        comp.time = t;
        comp.frame_rate = bae_model::FrameRate::FPS_30;
        comp.layers.push(layer);
        comp
    };
    // Overlap of the matte with the subject, or with its body alone.
    let overlap = |frame: &[u8], t: Time, headless: bool| {
        let [x, y] = corner(t);
        let (mut both, mut either) = (0, 0);
        for (i, px) in frame.as_chunks::<4>().0.iter().enumerate() {
            let p = [i as u32 % SIZE[0], i as u32 / SIZE[0]].map(|v| f64::from(v) + 0.5);
            let [dx, dy] = [p[0] - x, p[1] - y];
            let body = (0. ..50.).contains(&dx) && (26. ..70.).contains(&dy);
            let head = !headless && (10. ..40.).contains(&dx) && (0. ..26.).contains(&dy);
            let (truth, got) = (body || head, px[3] > 127);
            both += i32::from(truth && got);
            either += i32::from(truth || got);
        }
        f64::from(both) / f64::from(either)
    };
    let shot = |renderer: &mut _, frame: i64, fix: Fix| {
        pixels(renderer, |t| scene(t, fix), at(frame).as_seconds())
    };
    let (Some(mut forth), Some(mut back)) = (renderer(), renderer()) else {
        return;
    };
    let last = shot(&mut forth, 20, None);
    assert!(
        overlap(&last, at(20), false) > 0.93,
        "{}",
        overlap(&last, at(20), false)
    );
    for frame in [0, 7, 13] {
        let image = shot(&mut forth, frame, None);
        let same = overlap(&image, at(frame), false);
        assert!(same > 0.93, "frame {frame}: {same}");
        assert_eq!(image, shot(&mut back, frame, None), "frame {frame}");
    }
    assert_eq!(last, shot(&mut back, 20, None));
    let behead = Some((-4., [[25., 5.], [25., 20.]]));
    let before = shot(&mut forth, 5, behead);
    assert!(overlap(&before, at(5), false) > 0.93);
    for frame in [6, 12] {
        let image = shot(&mut forth, frame, behead);
        let same = overlap(&image, at(frame), true);
        assert!(same > 0.9, "corrected, frame {frame}: {same}");
    }
    // Strokes on what is on their side already change nothing.
    let plain = shot(&mut back, 6, None);
    for (radius, ends) in [
        (4., [[20., 45.], [30., 55.]]),
        (-4., [[90., 60.], [120., 60.]]),
    ] {
        let image = shot(&mut back, 6, Some((radius, ends)));
        assert!(image == plain, "a stroke of {radius} at {ends:?}");
    }
    // A preview plans several frames before it draws the first.
    let Some(mut preview) = renderer() else {
        return;
    };
    let plain = |t| scene(t, None);
    let plans: Vec<_> = (0..6)
        .map(|frame| {
            let comp = plain(at(frame)).into();
            preview
                .prepare_frame(comp, Default::default(), &mut Frames(plain))
                .unwrap()
        })
        .collect();
    for (frame, plan) in plans.into_iter().enumerate() {
        let (image, _) = preview.render_prepared_output(plan, None).unwrap();
        assert!(!image.incomplete, "planned ahead, frame {frame}");
    }
}
