//! The longest single GPU submission of every built-in effect. Local only.
#![allow(warnings, clippy::all, clippy::pedantic)]
use bae_gpu::wgpu::hal::metal::{LAB_BUFFERS, LAB_TIMES};
use bae_model::{ParamKind, PrimPath, Time, Value};
use bae_render::{
    graph::CompFrames, LayerContent, RenderComp, RenderEffect, RenderError, RenderLayer,
    RenderRequest, Renderer, RendererConfig,
};
use glam::{DAffine2, DVec2};
use std::{collections::BTreeMap, io::Write, sync::atomic::Ordering, time::Instant};

fn path(s: &str) -> PrimPath {
    PrimPath::new(s).unwrap()
}
struct Frames<F>(F, [u32; 2]);
impl<F: Fn(Time) -> RenderComp> CompFrames for Frames<F> {
    fn comp_at(&mut self, comp: &PrimPath, time: Time) -> Result<Option<RenderComp>, RenderError> {
        Ok(Some(if *comp == path("/comps/sub") { picture(self.1[0], self.1[1], time) } else { (self.0)(time) }))
    }
}
type Params = BTreeMap<u32, Value>;

fn picture(w: u32, h: u32, t: Time) -> RenderComp {
    let mut sub = RenderComp::new(path("/comps/sub"), w, h);
    sub.time = t;
    for i in 0..40u32 {
        let f = |k: u32| f64::from((i * 7919 + k * 104729) % 997) / 997.;
        let mut l = RenderLayer::new(
            path(&format!("/comps/sub/layers/b{i}")),
            LayerContent::Solid {
                color: [f(1) as f32, f(2) as f32, f(3) as f32, if i % 5 == 0 { 0.5 } else { 1. }],
                width: (f64::from(w) * (0.1 + 0.5 * f(4))) as u32,
                height: (f64::from(h) * (0.1 + 0.5 * f(5))) as u32,
            },
        );
        l.transform = DAffine2::from_scale_angle_translation(
            DVec2::ONE, f(6), DVec2::new(f(7) * f64::from(w) * 0.8 + t.as_seconds() * 40., f(8) * f64::from(h) * 0.8),
        );
        sub.layers.push(l);
    }
    sub
}

struct Lab { r: Renderer, gpu: std::sync::Arc<bae_gpu::GpuContext> }
#[derive(Clone, Copy, Default)]
struct Took { longest: f64, all: f64, count: usize, failed: bool }

impl Lab {
    /// The frame's submissions: the longest, all of them, their number.
    fn run(&mut self, name: &str, params: &Params, w: u32, h: u32) -> Result<Took, String> {
        let scene = |t: Time| {
            let mut comp = RenderComp::new(path("/comps/main"), w, h);
            comp.time = t;
            let mut layer = RenderLayer::new(path("/comps/main/layers/a"), LayerContent::Comp(picture(w, h, t).into()));
            layer.time = t;
            layer.effects.push(RenderEffect {
                path: path("/comps/main/layers/a/effects/fx"),
                effect: name.into(), enabled: true,
                params: params.iter().map(|(k, v)| (*k, v.clone())).collect(),
            });
            let mut other = RenderLayer::new(path("/comps/main/layers/b"), LayerContent::Comp(picture(w, h, t).into()));
            other.time = t;
            comp.layers.push(layer);
            comp.layers.push(other);
            comp
        };
        self.gpu.wait_idle().map_err(|e| e.to_string())?;
        let settle = || while LAB_TIMES.lock().len() < LAB_BUFFERS.load(Ordering::Acquire) as usize {
            std::thread::sleep(std::time::Duration::from_micros(200));
        };
        settle();
        let from = LAB_TIMES.lock().len();
        let started = Instant::now();
        let comp = scene(Time::from_seconds(2.));
        let r = &mut self.r;
        let out = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| loop {
            match r.render_frame_with(&comp, &RenderRequest::full(), Some(&mut Frames(&scene, [w, h]))) {
                Err(e) => break Err(e.to_string()),
                Ok(f) if !f.effect_failures.is_empty() => break Err(format!("{:?}", f.effect_failures)),
                Ok(f) if !f.incomplete => break Ok(()),
                Ok(_) if started.elapsed().as_secs() > 20 => break Err("never done".into()),
                Ok(_) => std::thread::sleep(std::time::Duration::from_millis(2)),
            }
        }));
        let _ = self.gpu.wait_idle();
        settle();
        out.map_err(|_| "panic".to_string())??;
        let times = LAB_TIMES.lock();
        let mut each: BTreeMap<u64, (f64, f64, bool)> = BTreeMap::new();
        for &(n, s, e, bad) in &times[from..] {
            let v = each.entry(n).or_insert((s, e, bad));
            *v = (v.0.min(s), v.1.max(e), v.2 | bad);
        }
        let ms = |v: &(f64, f64, bool)| (v.1 - v.0) * 1e3;
        Ok(Took {
            longest: each.values().map(ms).fold(0., f64::max),
            all: each.values().map(ms).sum(),
            count: each.len(),
            failed: each.values().any(|v| v.2),
        })
    }
}

/// Values worth trying for a parameter: the ends of its range, the slider's end, every choice.
fn tries(kind: &ParamKind) -> Vec<Value> {
    match kind {
        ParamKind::Slider { valid_min, valid_max, slider_min, slider_max, integer, .. } => {
            let mut v = vec![*valid_max, *slider_max, *slider_min, *valid_min];
            // SLIDER=1: only what dragging the slider reaches.
            if std::env::var("SLIDER").is_ok() { v = vec![*slider_max, *slider_min]; }
            v.dedup();
            v.into_iter().map(|x| if *integer { Value::Int(x as i64) } else { Value::Float(x) }).collect()
        }
        ParamKind::Angle => vec![Value::Float(37.), Value::Float(3600.)],
        ParamKind::Checkbox => vec![Value::Bool(true), Value::Bool(false)],
        ParamKind::Popup { options } => (1..=options.len().min(40) as i64).map(Value::Int).collect(),
        ParamKind::Layer => vec![Value::PrimRef(path("/comps/main/layers/b"))],
        _ => Vec::new(),
    }
}

fn main() {
    let env = |k: &str, d: f64| std::env::var(k).map_or(d, |v| v.parse().unwrap());
    let args: Vec<String> = std::env::args().skip(1).collect();
    let cap = env("CAP", 4.);
    let gpu = bae_gpu::testing::shared_context().expect("gpu");
    let mut r = Renderer::with_config(gpu.clone(), RendererConfig { frame_cache_bytes: 0, layer_cache: false, ..Default::default() });
    let mut defs = bae_model::EffectRegistry::new();
    bae_effects::register(&mut defs, r.effects_mut());
    let mut lab = Lab { r, gpu };
    if std::env::var("SET").is_err() { std::panic::set_hook(Box::new(|_| {})); }
    let mut names: Vec<_> = defs.iter().map(|d| d.match_name.clone()).collect();
    if !args.is_empty() {
        // Those named come first, in that order; ONLY: no others.
        let place = |n: &String| args.iter().position(|a| n.to_lowercase().contains(&a.to_lowercase())
            || defs.get(n).is_some_and(|d| d.name.to_lowercase().contains(&a.to_lowercase()))).unwrap_or(args.len());
        names.sort_by_key(|n| place(n));
        if env("ONLY", 0.) != 0. { names.retain(|n| place(n) < args.len()); }
    }
    // Their shader is being replaced.
    names.retain(|n| !["ADBE PS Median", "ADBE Median", "ADBE Dust & Scratches"].contains(&n.as_str()));
    let over = env("OVER", 1500.);
    let base = lab.run("none", &Params::new(), 1920, 1080);
    let base4 = lab.run("none", &Params::new(), 3840, 2160);
    println!("# no effect: 1080p {:.1} ms, 4K {:.1} ms", base.map_or(-1., |t| t.longest), base4.map_or(-1., |t| t.longest));
    println!("# effect | name | 1080p longest | submissions | total | 4K longest | submissions | total | renders | settings");
    for name in names {
        let def = defs.get(&name).unwrap().clone();
        let started = Instant::now();
        let mut count = 0;
        let mut best: (Took, Params) = Default::default();
        let mut error = None;
        let mut attempt = |lab: &mut Lab, p: Params, best: &mut (Took, Params)| {
            count += 1;
            // A small picture first: some settings would hang the GPU on a large one.
            let small = lab.run(&name, &p, 240, 136).and_then(|t| if t.longest * 16. > 500. {
                Ok(Took { longest: t.longest * 16., all: t.all * 16., ..t })
            } else { lab.run(&name, &p, 960, 540) });
            if std::env::var("VERBOSE").is_ok() {
                println!("   {:?} {:?}", small.as_ref().map(|t| (t.longest * 100.).round() / 100.), p);
            }
            match small {
                Ok(t) => if t.longest > best.0.longest * 1.02 {
                    // Once more: a first run may hold uploads or another program's work.
                    let factor = if t.longest > 500. { 16. } else { 1. };
                    let size = if factor > 1. { (240, 136) } else { (960, 540) };
                    let t = match lab.run(&name, &p, size.0, size.1) {
                        Ok(b) if b.longest * factor < t.longest => Took { longest: b.longest * factor, all: b.all * factor, ..b },
                        _ => t,
                    };
                    if t.longest > best.0.longest * 1.02 { *best = (t, p); }
                },
                Err(e) => error = Some((e, p)),
            }
        };
        let all = |k: usize| -> Params {
            def.params.iter().filter_map(|p| match &p.kind {
                ParamKind::Slider { .. } => tries(&p.kind).get(k).or(tries(&p.kind).last()).map(|v| (p.id, v.clone())),
                ParamKind::Layer => tries(&p.kind).first().map(|v| (p.id, v.clone())),
                _ => None,
            }).collect()
        };
        let layers: Params = def.params.iter().filter(|p| matches!(p.kind, ParamKind::Layer))
            .map(|p| (p.id, tries(&p.kind)[0].clone())).collect();
        // SET="name=value;#id=value;…": just these settings, a layer parameter given as `layer`.
        let set = std::env::var("SET").ok();
        if let Some(set) = &set {
            let mut p = Params::new();
            for one in set.split(';').map(str::trim).filter(|s| !s.is_empty()) {
                let (k, v) = one.split_once('=').expect("name=value");
                let q = def.params.iter().find(|q| k.strip_prefix('#').map_or(q.name == k, |id| q.id.to_string() == id))
                    .unwrap_or_else(|| panic!("no parameter {k}"));
                p.insert(q.id, match &q.kind {
                    ParamKind::Layer => Value::PrimRef(path("/comps/main/layers/b")),
                    ParamKind::Checkbox => Value::Bool(v == "true"),
                    ParamKind::Popup { .. } | ParamKind::Slider { integer: true, .. } => Value::Int(v.parse().unwrap()),
                    _ => Value::Float(v.parse().unwrap()),
                });
            }
            for _ in 0..2 { let _ = lab.run(&name, &p, 240, 136); }
            best = (Took::default(), p);
        } else {
        for _ in 0..2 { let _ = lab.run(&name, &all(1), 240, 136); }
        for p in [Params::new(), layers, all(0), all(1)] { attempt(&mut lab, p, &mut best); }
        // One parameter after the other to the value that costs most, twice round.
        'search: for round in 0..2 {
            let before = best.0.longest;
            for p in &def.params {
                for v in tries(&p.kind) {
                    if best.0.longest > over || started.elapsed().as_secs_f64() > cap { break 'search; }
                    if best.1.get(&p.id) == Some(&v) { continue; }
                    let mut q = best.1.clone();
                    q.insert(p.id, v);
                    attempt(&mut lab, q, &mut best);
                }
            }
            if best.0.longest < before * 1.05 { break; }
        }
        }
        // Step by step larger, while the last two steps promise a time the GPU survives.
        let (found, params) = best;
        let mut big = Vec::new();
        // (time, area) of the last two sizes.
        let (mut last, mut area, mut power) = (0f64, 0f64, 1f64);
        for (i, (w, h)) in [(240, 136), (336, 190), (480, 270), (960, 540), (1920, 1080), (3840, 2160)].into_iter().enumerate() {
            let now = f64::from(w * h);
            let guess = if i == 0 { 0. } else { last * (now / area).powf(power) };
            if guess > env("BIG", 5000.) {
                (last, area) = (guess, now);
                big.push(format!("~{guess:.0}"));
                continue;
            }
            let runs = [0; 2].map(|_| lab.run(&name, &params, w, h));
            let [Ok(a), Ok(b)] = runs else { big.push("-".into()); break };
            let t = if a.longest < b.longest { a } else { b };
            if i > 0 { power = ((t.longest / last).ln() / (now / area).ln()).clamp(0., 1.3); }
            (last, area) = (t.longest, now);
            big.push(format!("{:.0}{}/{}", t.longest, if t.failed { " FAILED" } else { "" }, t.count));
        }
        let big = big.join(" | ");
        let settings: Vec<_> = params.iter().map(|(id, v)| format!("#{id} {}={}", def.param(*id).map_or("?", |p| p.name.as_str()),
            match v { Value::Float(f) => format!("{f}"), Value::Int(i) => format!("{i}"), Value::Bool(b) => format!("{b}"), Value::PrimRef(_) => "layer".into(), v => format!("{v:?}") })).collect();
        println!("{} | {} | {big} | {count} | {}{}", name, def.name, settings.join("; "),
            error.map_or(String::new(), |(e, _)| format!(" !! {}", e.chars().take(120).collect::<String>())));
        std::io::stdout().flush().unwrap();
    }
    println!("# done");
}
