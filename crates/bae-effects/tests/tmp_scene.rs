//! Temporary: an effect that really writes NaN, then the next layer drawn in the textures it leaves.
mod common;
use bae_model::{PrimPath, Time, Value};
use bae_render::{BitDepth, LayerContent, RenderComp, RenderEffect, RenderLayer, RenderRequest, Renderer, RendererConfig};
use glam::{DAffine2, DVec2};

fn path(s: &str) -> PrimPath { PrimPath::new(s).unwrap() }
fn bars(w: u32, h: u32, colors: [[f32; 4]; 4]) -> RenderComp {
    let mut comp = RenderComp::new(path("/comps/bars"), w, h);
    for (i, c) in colors.iter().enumerate() {
        let mut layer = RenderLayer::new(path(&format!("/comps/bars/layers/b{i}")), LayerContent::Solid { color: *c, width: w / 4 + 1, height: h });
        layer.transform = DAffine2::from_translation(DVec2::new(f64::from(i as u32 * w / 4), 0.0));
        comp.layers.push(layer);
    }
    comp
}
fn main_comp(size: [u32; 2], angle: f64, colors: [[f32; 4]; 4], effect: &RenderEffect) -> RenderComp {
    let mut comp = RenderComp::new(path("/comps/main"), 200, 120);
    comp.time = Time::from_seconds(1.0);
    let mut layer = RenderLayer::new(path("/comps/main/layers/a"), LayerContent::Comp(std::sync::Arc::new(bars(size[0], size[1], colors))));
    layer.transform = DAffine2::from_translation(DVec2::new(100.0, 60.0)) * DAffine2::from_angle(angle)
        * DAffine2::from_translation(DVec2::new(-f64::from(size[0]) / 2.0, -f64::from(size[1]) / 2.0));
    layer.effects.push(effect.clone());
    comp.layers.push(layer);
    comp
}
const PLAIN: [[f32; 4]; 4] = [[1.0, 0.2, 0.1, 1.0], [0.0, 0.0, 0.0, 1.0], [0.2, 0.3, 1.0, 1.0], [1.0, 1.0, 1.0, 1.0]];
/// As a render or a linear plate holds: a lamp of 40, values a little under 0.
const BRIGHT: [[f32; 4]; 4] = [[8.0, 0.2, -0.5, 1.0], [0.5, 0.5, 0.5, 1.0], [40.0, 30.0, 100.0, 1.0], [-1.0, -2.0, 1.0, 1.0]];

#[test]
fn next_layer_after_nan() {
    let gpu = common::context().unwrap();
    eprintln!("adapter {:?}", gpu.adapter_info().name);
    let effect = |name: &str, params: Vec<(u32, Value)>| RenderEffect { path: path("/comps/main/layers/a/effects/fx"), enabled: true, effect: name.into(), params };
    let pixels = |renderer: &mut Renderer, comp: &RenderComp| {
        let mut request = RenderRequest::full();
        request.depth = BitDepth::Float32;
        let frame = renderer.render_frame(comp, &request).unwrap();
        bae_render::testing::read_pixels(&gpu, &frame.image).unwrap()
    };
    let new = || {
        let config = RendererConfig { frame_cache_bytes: 0, layer_cache: false, ..RendererConfig::default() };
        let mut renderer = Renderer::with_config(gpu.clone(), config);
        bae_effects::register(&mut bae_model::EffectRegistry::new(), renderer.effects_mut());
        renderer
    };
    let mut cases = vec![("ADBE Invert".to_owned(), Vec::new())];
    for fx in bae_effects::builtins() {
        let name = fx.info.match_name.as_str();
        if !(name.starts_with("ADBE OCIO") || name == "ADBE ProfileToProfile") { continue; }
        let mut rng = common::Rng::of(name);
        for _ in 0..3 { cases.push((name.to_owned(), common::values(fx, &mut rng, [150., 90.]))); }
    }
    for (name, params) in cases {
        for (angle, how) in [(0.0, "upright"), (0.3, "turned")] {
            let next = main_comp([150, 90], angle, PLAIN, &effect("ADBE Tint", vec![]));
            let right = pixels(&mut new(), &next);
            let mut renderer = new();
            let first = pixels(&mut renderer, &main_comp([190, 115], 0.0, BRIGHT, &effect(&name, params.clone())));
            let shown = pixels(&mut renderer, &next);
            let nan = first.iter().filter(|p| p.iter().any(|v| !v.is_finite())).count();
            let wrong: Vec<_> = shown.iter().zip(&right).enumerate().filter(|(_, (a, b))| a.map(f32::to_bits) != b.map(f32::to_bits)).collect();
            eprintln!("SCENE {name} then Tint, {how}: {nan} pixels not finite in the first picture; {} of {} wrong in the next {:?}", wrong.len(), right.len(), wrong.iter().take(3).collect::<Vec<_>>());
        }
    }
}

/// A 32-bit EXR with some broken pixels, as renderers write them.
#[test]
fn next_layer_after_a_broken_exr() {
    use exr::prelude::*;
    let gpu = common::context().unwrap();
    let dir = tempfile::tempdir().unwrap();
    for (what, broken) in [("whole", 0.5f32), ("NaN", f32::NAN), ("a distance of 1e10", 1e10)] {
        let file = dir.path().join(format!("{}.exr", what.replace(' ', "_")));
        // One pixel in three is broken.
        let image = Image::from_channels((190, 115), SpecificChannels::rgba(|at: Vec2<usize>| if (at.0 + at.1) % 3 == 0 { (broken, broken, broken, 1.0f32) } else { (0.2f32, 0.4, 0.6, 1.0) }));
        image.write().to_file(&file).unwrap();
        for depth in [BitDepth::Bpc8, BitDepth::Bpc16, BitDepth::Float32] {
            for effect_name in ["ADBE Tint", "ADBE Gaussian Blur 2"] {
                let effect = |name: &str, params: Vec<(u32, bae_model::Value)>| RenderEffect { path: path("/comps/main/layers/a/effects/fx"), enabled: true, effect: name.into(), params };
                let pixels = |renderer: &mut Renderer, comp: &RenderComp| {
                    let mut request = RenderRequest::full();
                    request.depth = depth;
                    let frame = renderer.render_frame(comp, &request).unwrap();
                    bae_render::testing::read_pixels(&gpu, &frame.image).unwrap()
                };
                let new = || {
                    let config = RendererConfig { frame_cache_bytes: 0, layer_cache: false, ..RendererConfig::default() };
                    let mut renderer = Renderer::with_config(gpu.clone(), config);
                    bae_effects::register(&mut bae_model::EffectRegistry::new(), renderer.effects_mut());
                    renderer
                };
                let mut plate = RenderComp::new(path("/comps/main"), 200, 120);
                let mut layer = RenderLayer::new(path("/comps/main/layers/plate"), LayerContent::Footage(bae_render::FootageRef { asset: path("/assets/plate"), name: "plate".into(), psd_layer: None, file_revision: 0, file: Some(file.clone()), size: None, alphabetical: false, source_time: Time::ZERO, sequence: None, blend: None, proxy_of: None, color: Default::default() }));
                layer.transform = DAffine2::from_translation(DVec2::new(5.0, 2.0));
                layer.effects.push(effect(effect_name, if effect_name == "ADBE Tint" { vec![(3, bae_model::Value::Float(50.0))] } else { vec![(1, bae_model::Value::Float(4.0))] }));
                plate.layers.push(layer);
                let next = main_comp([150, 90], 0.3, PLAIN, &effect("ADBE Tint", vec![]));
                let right = pixels(&mut new(), &next);
                let mut renderer = new();
                let first = pixels(&mut renderer, &plate);
                let shown = pixels(&mut renderer, &next);
                let count = |p: &[[f32; 4]]| p.iter().filter(|p| p.iter().any(|v| !v.is_finite())).count();
                let wrong: Vec<_> = shown.iter().zip(&right).filter(|(a, b)| a.map(f32::to_bits) != b.map(f32::to_bits)).collect();
                eprintln!("EXR {what}, {depth:?}, {effect_name}: {} pixels not finite in its picture; the next has {} wrong of {}, {} not finite {:?}", count(&first), wrong.len(), right.len(), count(&shown), wrong.first());
            }
        }
    }
}
