//! The renderer's texture pool and the textures it reuses (#1080).
//!
//! An interactive preview ([`Renderer::set_continuous_preview`]) reuses free
//! textures larger than an image needs, holding older pixels around it.
//! Nothing reads those texels: the result is the same whatever they hold.
//! Bilinear sampling scales sample positions by the texture's size, so a few
//! pixels round differently than on a texture of just the bucketed size, by
//! less than one 8-bit step. Final output ([`Renderer::set_continuous`])
//! reuses only textures of the bucketed size: a frame renders the same bytes
//! whatever the pool holds. Covered: effects that read up to the edges of
//! their input (Repeat Edge Pixels, mirrored tiles) and Glow; and for every
//! built-in effect, that what textures held does not show.

mod common;

use bae_gpu::wgpu;
use bae_model::{ParamKind, PrimPath, Time, Value};
use bae_render::{
    BitDepth, LayerContent, RenderComp, RenderEffect, RenderError, RenderLayer, RenderRequest,
    Renderer, RendererConfig, graph::CompFrames,
};
use glam::{DAffine2, DMat4, DVec2, DVec3};

fn path(s: &str) -> PrimPath {
    PrimPath::new(s).unwrap()
}

/// A `w` × `h` precomp of coloured bars (some translucent): different
/// pixels up to its edges. `shade` scales the colours.
fn bars(w: u32, h: u32, shade: f32) -> RenderComp {
    let mut comp = RenderComp::new(path("/comps/bars"), w, h);
    let colors = [
        [1.0, 0.2, 0.1, 1.0],
        [0.1, 0.8, 0.3, 1.0],
        [0.2, 0.3, 1.0, 0.6],
        [1.0, 1.0, 0.2, 1.0],
    ];
    for (i, c) in colors.iter().enumerate() {
        let mut layer = RenderLayer::new(
            path(&format!("/comps/bars/layers/b{i}")),
            LayerContent::Solid {
                color: [c[0] * shade, c[1] * shade, c[2] * shade, c[3]],
                width: w / 4 + 1,
                height: h,
            },
        );
        layer.transform = DAffine2::from_translation(DVec2::new(f64::from(i as u32 * w / 4), 0.0));
        comp.layers.push(layer);
    }
    comp
}

fn effect(name: &str, match_name: &str, params: Vec<(u32, Value)>) -> RenderEffect {
    RenderEffect {
        path: path(&format!("/comps/main/layers/a/effects/{name}")),
        enabled: true,
        effect: match_name.into(),
        params,
    }
}

/// A 640 × 360 comp with the bars (`w` × `h`) as a turned layer carrying
/// `effects`.
fn scene(w: u32, h: u32, shade: f32, effects: &[RenderEffect]) -> RenderComp {
    let mut comp = RenderComp::new(path("/comps/main"), 640, 360);
    let mut layer = RenderLayer::new(
        path("/comps/main/layers/a"),
        LayerContent::Comp(std::sync::Arc::new(bars(w, h, shade))),
    );
    layer.transform = DAffine2::from_translation(DVec2::new(320.0, 180.0))
        * DAffine2::from_angle(0.3)
        * DAffine2::from_translation(DVec2::new(-f64::from(w) / 2.0, -f64::from(h) / 2.0));
    layer.effects = effects.to_vec();
    comp.layers.push(layer);
    comp
}

/// The picture of [`SIZE`]; [`LARGER`] leaves larger textures in the pool.
const SIZE: [u32; 2] = [301, 173];
const LARGER: [u32; 2] = [389, 223];

fn picture(effects: &[RenderEffect]) -> RenderComp {
    scene(SIZE[0], SIZE[1], 1.0, effects)
}

/// A larger picture (its working images, and so its textures, are larger),
/// in other colours.
fn larger(shade: f32, effects: &[RenderEffect]) -> RenderComp {
    scene(LARGER[0], LARGER[1], shade, effects)
}

/// A renderer that draws every frame: no frame cache, and none of the
/// layered cache every renderer on the GPU shares (a test running at the same
/// time could have drawn the same picture).
fn renderer() -> Option<Renderer> {
    let config = RendererConfig {
        frame_cache_bytes: 0,
        layer_cache: false,
        ..RendererConfig::default()
    };
    let mut renderer = Renderer::with_config(common::context()?, config);
    bae_effects::register(
        &mut bae_model::EffectRegistry::new(),
        renderer.effects_mut(),
    );
    Some(renderer)
}

/// The frame's own texels (not the rest of its texture) as half floats.
fn frame(renderer: &mut Renderer, comp: &RenderComp) -> Vec<u16> {
    let gpu = common::context().unwrap();
    let frame = renderer.render_frame(comp, &RenderRequest::full()).unwrap();
    assert_eq!(
        frame.image.texture.format(),
        wgpu::TextureFormat::Rgba16Float
    );
    texels(&gpu, &frame.image)
}

/// The image's own texels as half floats.
fn texels(gpu: &bae_gpu::GpuContext, image: &bae_render::GpuImage) -> Vec<u16> {
    let [w, h] = image.texel_size();
    let raw = bae_gpu::transfer::read_texture(gpu, &image.texture).unwrap();
    let mut out = Vec::new();
    for y in 0..h {
        for x in 0..w {
            let px = raw.pixel(x, y);
            for i in (0..px.len()).step_by(2) {
                out.push(u16::from_le_bytes([px[i], px[i + 1]]));
            }
        }
    }
    out
}

/// Where `a` and `b` first differ, if they do.
fn first_difference(a: &[u16], b: &[u16]) -> Option<usize> {
    assert_eq!(a.len(), b.len());
    a.iter().zip(b).position(|(x, y)| x != y)
}

/// The largest difference of two frames' channels.
fn max_difference(a: &[u16], b: &[u16]) -> f32 {
    let f = |v: u16| half::f16::from_bits(v).to_f32();
    a.iter()
        .zip(b)
        .map(|(x, y)| (f(*x) - f(*y)).abs())
        .fold(0.0, f32::max)
}

/// The two guarantees for `effects`.
fn check(what: &str, effects: &[RenderEffect]) {
    let Some(mut fresh) = renderer() else {
        return;
    };
    let exact = frame(&mut fresh, &picture(effects));
    let needed = fresh.pool_stats().created;

    // Preview: the larger textures a larger picture left are reused (few new
    // textures), whatever they hold, within one 8-bit step of the textures
    // of just the bucketed size.
    let preview = |shade: f32| {
        let mut r = renderer().unwrap();
        r.set_continuous_preview(true);
        frame(&mut r, &larger(shade, effects));
        let before = r.pool_stats().created;
        let pixels = frame(&mut r, &picture(effects));
        let created = r.pool_stats().created - before;
        assert!(
            created * 2 < needed,
            "{what}: the preview made {created} new textures of {needed}"
        );
        pixels
    };
    let a = preview(0.5);
    let b = preview(4.0);
    assert_eq!(
        first_difference(&a, &b),
        None,
        "{what}: the preview depends on what the reused textures held"
    );
    let off = max_difference(&a, &exact);
    assert!(
        off <= 1.0 / 255.0,
        "{what}: the preview is {off} away from textures of the bucketed size"
    );

    // Final output: the same bytes again after a larger frame left larger
    // free textures in the pool.
    let mut output = renderer().unwrap();
    output.set_continuous(true);
    let first = frame(&mut output, &picture(effects));
    frame(&mut output, &larger(0.5, effects));
    let again = frame(&mut output, &picture(effects));
    assert_eq!(first_difference(&first, &exact), None, "{what}");
    assert_eq!(
        first_difference(&again, &first),
        None,
        "{what}: final output changed with what the pool held"
    );
}

#[test]
fn gaussian_blur_repeating_edge_pixels() {
    check(
        "Gaussian Blur",
        &[effect(
            "blur",
            "ADBE Gaussian Blur 2",
            vec![(1, Value::Float(30.0)), (3, Value::Bool(true))],
        )],
    );
}

#[test]
fn fast_box_blur_repeating_edge_pixels() {
    check(
        "Fast Box Blur",
        &[effect(
            "box",
            "ADBE Box Blur2",
            vec![(1, Value::Float(12.0)), (4, Value::Bool(true))],
        )],
    );
}

#[test]
fn motion_tile_mirroring_edges() {
    check(
        "Motion Tile",
        &[effect(
            "tile",
            "ADBE Tile",
            vec![
                (2, Value::Float(40.0)),
                (3, Value::Float(60.0)),
                (4, Value::Float(150.0)),
                (5, Value::Float(150.0)),
                (6, Value::Bool(true)),
            ],
        )],
    );
}

#[test]
fn glow_after_a_blur() {
    check(
        "Gaussian Blur + Glow",
        &[
            effect(
                "blur",
                "ADBE Gaussian Blur 2",
                vec![(1, Value::Float(25.0))],
            ),
            effect("glow", "ADBE Glo2", vec![]),
        ],
    );
}

/// The comp at every time: a layer that turns and changes colour under
/// effects, and a hidden one for their layer controls.
struct Moving<'a>(&'a RenderEffect);

impl Moving<'_> {
    fn at(&self, time: Time) -> RenderComp {
        let t = time.as_seconds();
        // A cut (Scene Detect).
        let shade = if t < 0.9 { 0.4 } else { 1.0 };
        let mut comp = RenderComp::new(path("/comps/main"), 200, 120);
        comp.time = time;
        for name in ["a", "map"] {
            let mut layer = RenderLayer::new(
                path(&format!("/comps/main/layers/{name}")),
                LayerContent::Comp(std::sync::Arc::new(bars(150, 90, shade))),
            );
            layer.time = time;
            layer.transform = DAffine2::from_translation(DVec2::new(100.0, 60.0))
                * DAffine2::from_angle(0.3 * t)
                * DAffine2::from_translation(DVec2::new(-75.0, -45.0));
            // Compute shaders write the image and leave the rest of its
            // texture; the comps' render passes clear all of theirs.
            layer.effects = vec![effect("first", "ADBE Invert", vec![])];
            if name == "a" {
                layer.effects.push(self.0.clone());
            } else {
                layer.visible = false;
            }
            comp.layers.push(layer);
        }
        comp
    }
}

impl CompFrames for Moving<'_> {
    fn comp_at(&mut self, _: &PrimPath, time: Time) -> Result<Option<RenderComp>, RenderError> {
        Ok(Some(self.at(time)))
    }
}

/// How many 8-bit steps larger textures may change `name` with `params`: one, as
/// for any sample position that rounds differently ([`check`]). CC Light Burst
/// cuts off twice in 8 bits, as AE's plug-in does (`burst.wgsl`): the average,
/// and then what is brighter by `gain`. A step of the average is up to `gain`
/// steps of the result, rounded up.
fn steps(name: &str, params: &[(u32, Value)]) -> f32 {
    if name != "CC Light Burst 2.5" {
        return 1.0;
    }
    let float = |id, default| match params.iter().find(|(i, _)| *i == id) {
        Some((_, Value::Float(v))) => *v as f32,
        Some((_, v)) => panic!("{v:?}"),
        None => default,
    };
    // (`gain` at the light itself, where it is brightest.)
    let (intensity, ray_length) = (float(2, 100.0), float(3, 50.0));
    (1.0 + intensity * ray_length.abs() / 8000.0).ceil()
}

/// Every built-in effect draws the same whatever its textures held, around
/// their images and in them, and however much larger they are: with its
/// defaults, with a layer for its layer controls, with other settings, and
/// those that compare or average frames. (Software adapters try the other
/// settings, which have the layers too, and the last.)
#[test]
fn no_effect_shows_what_textures_held() {
    let Some(gpu) = common::context() else { return };
    let software = common::software(&gpu);
    let mut cases = Vec::new();
    for fx in bae_effects::builtins() {
        if !fx.effect().renders_pixels() {
            continue;
        }
        let name = fx.info.match_name.as_str();
        let layers: Vec<_> = (fx.def().params.iter())
            .filter(|p| matches!(p.kind, ParamKind::Layer))
            .map(|p| (p.id, Value::PrimRef(path("/comps/main/layers/map"))))
            .collect();
        let mut rng = common::Rng::of(name);
        let mut other = common::values(fx, &mut rng, [150., 90.]);
        for (_, value) in &mut other {
            // Not thousands of echoes.
            if let Value::Int(n) = value {
                *n = (*n).min(40);
            }
        }
        other.extend(layers.iter().cloned());
        cases.push((name, "other settings", other));
        if software {
            continue;
        }
        cases.push((name, "defaults", Vec::new()));
        if !layers.is_empty() {
            cases.push((name, "layers", layers));
        }
    }
    for (name, smooth, detect) in [
        ("ADBE AutoLevels", 1, 2),
        ("ADBE AutoContrast", 1, 2),
        ("ADBE AutoColor", 1, 2),
        ("ADBE ShadowHighlight", 4, 5),
    ] {
        let smooth = (smooth, Value::Float(0.4));
        cases.push((name, "smoothed", vec![smooth.clone()]));
        let detect = (detect, Value::Bool(true));
        cases.push((name, "scenes", vec![smooth, detect]));
    }
    // Software adapters round sample positions more.
    let most = common::tolerance_scale(&gpu) / 255.0;
    let next = std::sync::atomic::AtomicUsize::new(0);
    let wrong = std::sync::Mutex::new(Vec::new());
    std::thread::scope(|scope| {
        for _ in 0..4 {
            scope.spawn(|| {
                let mut renderer = renderer().unwrap();
                while let Some((name, what, params)) =
                    cases.get(next.fetch_add(1, std::sync::atomic::Ordering::Relaxed))
                {
                    let effect = effect("fx", name, params.clone());
                    let mut frames = Moving(&effect);
                    let comp = frames.at(Time::from_seconds(1.0));
                    let mut draw = |depth, larger, garbage| {
                        renderer.set_continuous_preview(larger);
                        bae_render::testing::with_leftovers(&gpu, garbage, || {
                            let mut request = RenderRequest::full();
                            request.depth = depth;
                            // (Some colour profiles are not supported.)
                            renderer
                                .render_frame_with(&comp, &request, Some(&mut frames))
                                .map(|frame| texels(&gpu, &frame.image))
                                .unwrap_or_default()
                        })
                    };
                    let exact = draw(BitDepth::Bpc8, false, false);
                    let clean = draw(BitDepth::Bpc8, true, false);
                    let garbage = draw(BitDepth::Bpc8, true, true);
                    let steps = steps(name, params);
                    let mut off = vec![(max_difference(&exact, &clean), most * steps, "")];
                    if steps > 1.0 {
                        // Only because of the 8 bits.
                        let [exact, clean] = [false, true].map(|l| draw(BitDepth::Bpc16, l, false));
                        off.push((max_difference(&exact, &clean), most, " in 16 bits"));
                    }
                    for (off, most, bits) in off {
                        if off.is_nan() || off > most {
                            let line = format!("{name}, {what}: {off} with larger textures{bits}");
                            eprintln!("{line}");
                            wrong.lock().unwrap().push(line);
                        }
                    }
                    if let Some(at) = first_difference(&clean, &garbage) {
                        let count = (clean.iter().zip(&garbage)).filter(|(a, b)| a != b).count();
                        let line = format!("{name}, {what}: {count} values, first {at}");
                        eprintln!("{line}");
                        wrong.lock().unwrap().push(line);
                    }
                }
            });
        }
    });
    let mut wrong = wrong.into_inner().unwrap();
    wrong.sort();
    assert!(
        wrong.is_empty(),
        "{} of {} depend on what textures held:\n{}",
        wrong.len(),
        cases.len(),
        wrong.join("\n")
    );
}

/// The corner of a turned 3D layer at the comp's top edge: a pixel whose
/// centre is just outside the layer shows a sliver of it, a texel further
/// along than what lies under the comp itself.
#[test]
fn a_turned_layers_corner_at_the_comps_edge() {
    let Some(mut renderer) = renderer() else {
        return;
    };
    let gpu = common::context().unwrap();
    let mut comp = RenderComp::new(path("/comps/main"), 200, 130);
    let mut layer = RenderLayer::new(
        path("/comps/main/layers/a"),
        LayerContent::Solid {
            color: [0.9, 0.4, 0.7, 0.9],
            width: 212,
            height: 31,
        },
    );
    layer.effects = vec![effect("tint", "ADBE Tint", vec![])];
    let at = DVec3::new(104.541_531, -16.795_970, -49.226_448);
    let turn = DMat4::from_rotation_y(0.923_477_287_f64.acos());
    layer.matrix_3d = Some(DMat4::from_translation(at) * turn);
    comp.layers.push(layer);
    let pixels = bae_render::testing::with_leftovers(&gpu, true, || {
        let frame = renderer
            .render_frame(&comp, &RenderRequest::full())
            .unwrap();
        bae_render::testing::read_pixels(&gpu, &frame.image).unwrap()
    });
    let wrong = pixels.iter().position(|p| p.iter().any(|v| v.is_nan()));
    assert_eq!(wrong.map(|i| (i % 200, i / 200)), None);
}
