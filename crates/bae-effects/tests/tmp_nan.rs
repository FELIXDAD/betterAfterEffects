//! Temporary: which effects write NaN or infinities into their textures.
mod common;
use bae_gpu::wgpu;
use bae_model::{ParamKind, PrimPath, Time, Value};
use bae_render::{BitDepth, LayerContent, RenderComp, RenderEffect, RenderError, RenderLayer, RenderRequest, Renderer, RendererConfig, WorkFormat, graph::CompFrames};
use glam::{DAffine2, DVec2};

fn path(s: &str) -> PrimPath { PrimPath::new(s).unwrap() }

/// Coloured bars; `input` 0: 0 to 1, 1: some brighter than white and below black, 2: near a half float's end.
fn bars(w: u32, h: u32, shade: f32, input: usize) -> RenderComp {
    let mut comp = RenderComp::new(path("/comps/bars"), w, h);
    let colors = [
        [[1.0, 0.2, 0.1, 1.0], [0.0, 0.0, 0.0, 1.0], [0.2, 0.3, 1.0, 0.6], [1.0, 1.0, 1.0, 1.0]],
        [[8.0, 0.2, -0.5, 1.0], [0.0, 0.0, 0.0, 0.5], [40.0, 30.0, 100.0, 0.6], [-1.0, -2.0, 1.0, 1.0]],
        [[60000.0, 0.2, 0.0, 1.0], [0.0, 0.0, 0.0, 1.0], [30000.0, 60000.0, 60000.0, 0.6], [1.0, 1.0, 1.0, 1.0]],
    ][input];
    for (i, c) in colors.iter().enumerate() {
        let mut layer = RenderLayer::new(path(&format!("/comps/bars/layers/b{i}")), LayerContent::Solid { color: [c[0] * shade, c[1] * shade, c[2] * shade, c[3]], width: w / 4 + 1, height: h * 3 / 4 });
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


struct Moving<'a>(Option<&'a RenderEffect>, usize);
impl Moving<'_> {
    fn at(&self, time: Time) -> RenderComp {
        let t = time.as_seconds();
        let shade = if t < 0.9 { 0.4 } else { 1.0 };
        let mut comp = RenderComp::new(path("/comps/main"), 200, 120);
        comp.time = time;
        for name in ["a", "map"] {
            let mut layer = RenderLayer::new(path(&format!("/comps/main/layers/{name}")), LayerContent::Comp(std::sync::Arc::new(bars(150, 90, shade, self.1))));
            layer.time = time;
            layer.transform = DAffine2::from_translation(DVec2::new(100.0, 60.0)) * DAffine2::from_angle(0.3 * t) * DAffine2::from_translation(DVec2::new(-75.0, -45.0));
            if name == "a" { layer.effects.extend(self.0.cloned()); } else { layer.visible = false; }
            comp.layers.push(layer);
        }
        comp
    }
}
impl CompFrames for Moving<'_> {
    fn comp_at(&mut self, _: &PrimPath, time: Time) -> Result<Option<RenderComp>, RenderError> { Ok(Some(self.at(time))) }
}

#[test]
fn which_effects_write_nan() {
    let gpu = common::context().unwrap();
    let mut cases = Vec::new();
    for fx in bae_effects::builtins() {
        if !fx.effect().renders_pixels() { continue; }
        let name = fx.info.match_name.as_str();
        let layers: Vec<_> = fx.def().params.iter().filter(|p| matches!(p.kind, ParamKind::Layer)).map(|p| (p.id, Value::PrimRef(path("/comps/main/layers/map")))).collect();
        cases.push((name, "defaults".to_owned(), Vec::new()));
        if !layers.is_empty() { cases.push((name, "layers".into(), layers.clone())); }
        let mut rng = common::Rng::of(name);
        for k in 0..3 {
            let mut other = common::values(fx, &mut rng, [150., 90.]);
            for (_, v) in &mut other { if let Value::Int(n) = v { *n = (*n).min(40); } }
            other.extend(layers.iter().cloned());
            cases.push((name, format!("other {k}"), other));
        }
    }
    let next = std::sync::atomic::AtomicUsize::new(0);
    let found = std::sync::Mutex::new(Vec::new());
    std::thread::scope(|scope| {
        for _ in 0..4 {
            scope.spawn(|| {
                let config = RendererConfig { frame_cache_bytes: 0, layer_cache: false, ..RendererConfig::default() };
                let mut renderer = Renderer::with_config(gpu.clone(), config);
                bae_effects::register(&mut bae_model::EffectRegistry::new(), renderer.effects_mut());
                while let Some((name, what, params)) = cases.get(next.fetch_add(1, std::sync::atomic::Ordering::Relaxed)) {
                    let effect = effect("fx", name, params.clone());
                    // 8 bits a channel, and 32 with each of the inputs.
                    for (depth, input) in [(BitDepth::default(), 0), (BitDepth::Float32, 0), (BitDepth::Float32, 1), (BitDepth::Float32, 2)] {
                        let mut request = RenderRequest::full();
                        request.depth = depth;
                        if depth == BitDepth::Float32 { request.format = WorkFormat::Rgba32Float; }
                        let mut frames = Moving(Some(&effect), input);
                        let comp = frames.at(Time::from_seconds(1.0));
                        let shown = bae_render::testing::with_leftovers(&gpu, false, || renderer.render_frame_with(&comp, &request, Some(&mut frames)));
                        let made = bae_render::testing::MADE.with(|m| std::mem::take(&mut *m.borrow_mut()));
                        let Ok(shown) = shown else { continue };
                        let mut worst: Vec<String> = Vec::new();
                        for texture in &made {
                            let format = texture.format();
                            let texel = format.block_copy_size(None).unwrap_or(8) as usize;
                            let wide = match texel / usize::from(format.components()) { 2 => false, 4 => true, _ => continue };
                            if !matches!(format, wgpu::TextureFormat::Rgba16Float | wgpu::TextureFormat::Rgba32Float | wgpu::TextureFormat::R16Float | wgpu::TextureFormat::Rg16Float | wgpu::TextureFormat::R32Float | wgpu::TextureFormat::Rg32Float) { continue; }
                            let Ok(raw) = bae_gpu::transfer::read_texture(&gpu, texture) else { continue };
                            let (mut nan, mut inf) = (0, 0);
                            for y in 0..texture.height() { for x in 0..texture.width() {
                                let px = raw.pixel(x, y);
                                for i in (0..px.len()).step_by(if wide { 4 } else { 2 }) {
                                    let v = if wide { f32::from_le_bytes(px[i..i + 4].try_into().unwrap()) } else { half::f16::from_le_bytes([px[i], px[i + 1]]).to_f32() };
                                    nan += usize::from(v.is_nan()); inf += usize::from(v.is_infinite());
                                }
                            } }
                            if nan + inf > 0 {
                                let own = *texture == shown.image.texture;
                                worst.push(format!("{}{:?} {}x{}: {nan} NaN {inf} inf", if own { "PICTURE " } else { "" }, format, texture.width(), texture.height()));
                            }
                        }
                        if !worst.is_empty() {
                            let line = format!("FOUND {name} | {what} | {} bits, input {input} | {}", if depth == BitDepth::Float32 { 32 } else { 8 }, worst.join("; "));
                            eprintln!("{line}"); found.lock().unwrap().push(line);
                        }
                    }
                }
            });
        }
    });
    eprintln!("{} of {} cases x 4", found.lock().unwrap().len(), cases.len());
}
