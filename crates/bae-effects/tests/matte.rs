#[path = "common/time_scene.rs"]
mod scene;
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
            alpha(4usize) > 245 && alpha(12usize) > 200 && alpha(45usize) < 8,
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
                format: bae_gpu::wgpu::TextureFormat::Rgba8Unorm,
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
            params.push((bae_vision::VIEW_COLOR, Value::Color([1., 0., 1., 0.5])));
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
            params.push((bae_vision::VIEW_COLOR, Value::Color([1., 0., 1., 0.5])));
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
                format: bae_gpu::wgpu::TextureFormat::Rgba8Unorm,
                bytes_per_row: w * 4,
                data,
            };
            bae_render::png_out::write_rgba8(&std::path::Path::new(&dir).join(name), &image)
                .unwrap();
        }
        assert_eq!(view != 0, magenta > 0, "{name}: {magenta} magenta texels");
    }
}
