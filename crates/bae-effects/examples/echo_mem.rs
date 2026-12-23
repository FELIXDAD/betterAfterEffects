//! GPU memory and pixels of effects that hold many frames. Local only.
#![allow(warnings, clippy::all, clippy::pedantic)]
use bae_model::{PrimPath, Time, Value};
use bae_render::{graph::CompFrames, LayerContent, OutputAlpha, RenderComp, RenderEffect, RenderError, RenderLayer, RenderRequest, Renderer, RendererConfig};
use glam::{DAffine2, DVec2};
use std::{hash::{Hash, Hasher}, sync::{Arc, atomic::{AtomicBool, AtomicU64, Ordering}}, time::Instant};
fn path(s: &str) -> PrimPath { PrimPath::new(s).unwrap() }
struct Frames<F>(F);
impl<F: Fn(Time) -> RenderComp> CompFrames for Frames<F> {
    fn comp_at(&mut self, _: &PrimPath, time: Time) -> Result<Option<RenderComp>, RenderError> { Ok(Some((self.0)(time))) }
}
fn picture(w: u32, h: u32, t: Time) -> RenderComp {
    let mut sub = RenderComp::new(path("/comps/sub"), w, h);
    sub.time = t;
    for i in 0..12u32 {
        let f = |k: u32| f64::from((i * 7919 + k * 104729) % 997) / 997.;
        let mut l = RenderLayer::new(path(&format!("/comps/sub/layers/b{i}")), LayerContent::Solid {
            color: [f(1) as f32, f(2) as f32, f(3) as f32, 0.7],
            width: (f64::from(w) * (0.05 + 0.2 * f(4))) as u32, height: (f64::from(h) * (0.05 + 0.2 * f(5))) as u32 });
        l.transform = DAffine2::from_scale_angle_translation(DVec2::ONE, f(6), DVec2::new(f(7) * f64::from(w) * 0.6 + t.as_seconds() * 200., f(8) * f64::from(h) * 0.8));
        sub.layers.push(l);
    }
    sub
}
fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let (w, h): (u32, u32) = (a[0].parse().unwrap(), a[1].parse().unwrap());
    let name = a[2].clone();
    let params: Vec<(u32, Value)> = a[3..].iter().map(|s| { let (k, v) = s.split_once('=').unwrap();
        (k.parse().unwrap(), if v == "map" { Value::PrimRef(path("/comps/main/layers/map")) } else if v.contains('.') { Value::Float(v.parse().unwrap()) } else { Value::Int(v.parse().unwrap()) }) }).collect();
    let gpu = bae_gpu::testing::shared_context().expect("gpu");
    let _media = bae_media::MediaGpu::new(gpu.clone());
    let mut r = Renderer::with_config(gpu.clone(), RendererConfig { frame_cache_bytes: 0, layer_cache: false, ..Default::default() });
    bae_effects::register(&mut bae_model::EffectRegistry::new(), r.effects_mut());
    let scene = |t: Time| {
        let mut comp = RenderComp::new(path("/comps/main"), w, h);
        comp.time = t;
        let mut l = RenderLayer::new(path("/comps/main/layers/a"), LayerContent::Comp(picture(w, h, t).into()));
        l.time = t;
        l.effects.push(RenderEffect { path: path("/comps/main/layers/a/effects/fx"), effect: name.as_str().into(), enabled: true, params: params.clone() });
        let mut m = RenderLayer::new(path("/comps/main/layers/map"), LayerContent::Comp({
            let mut c = RenderComp::new(path("/comps/map"), w, h);
            for i in 0..64u32 { let v = i as f32 / 63.; let mut s = RenderLayer::new(path(&format!("/comps/map/layers/s{i}")), LayerContent::Solid { color: [v, v, v, 1.], width: w / 64 + 1, height: h });
                s.transform = DAffine2::from_translation(DVec2::new(f64::from(i * w / 64), 0.)); c.layers.push(s); }
            c }.into()));
        m.visible = false; m.time = t;
        comp.layers = vec![l, m];
        comp
    };
    let (peak, stop) = (Arc::new(AtomicU64::new(0)), Arc::new(AtomicBool::new(false)));
    let used = || bae_media::memory::gpu_memory().map_or(0, |m| m.used);
    let base = used();
    let watch = { let (peak, stop) = (peak.clone(), stop.clone()); std::thread::spawn(move || while !stop.load(Ordering::Relaxed) {
        peak.fetch_max(bae_media::memory::gpu_memory().map_or(0, |m| m.used), Ordering::Relaxed); std::thread::sleep(std::time::Duration::from_millis(1)); }) };
    let started = Instant::now();
    let comp = scene(Time::from_seconds(5.));
    let frame = loop {
        let f = r.render_frame_with(&comp, &RenderRequest::full(), Some(&mut Frames(&scene))).unwrap();
        if !f.incomplete { break f; }
        std::thread::sleep(std::time::Duration::from_millis(2));
    };
    let px = r.read_rgba8(&frame, OutputAlpha::Premultiplied).unwrap().data;
    peak.fetch_max(used(), Ordering::Relaxed);
    stop.store(true, Ordering::Relaxed); watch.join().unwrap();
    let mut hash = std::hash::DefaultHasher::new(); px.hash(&mut hash);
    let lit = px.chunks(4).filter(|p| p[3] > 0).count() * 100 / (px.len() / 4);
    println!("{name} {w}x{h} {:?} | peak {} MB (from {}) | {:.0} ms | pixels {:016x} lit {lit}%", &a[3..], peak.load(Ordering::Relaxed) >> 20, base >> 20, started.elapsed().as_secs_f64() * 1e3, hash.finish());
    println!("warnings {:?} budget {:?}", frame.warnings.len(), bae_media::memory::gpu_memory().map(|m| m.budget >> 20));
    println!("short {:?}", frame.effect_shortages);
}
