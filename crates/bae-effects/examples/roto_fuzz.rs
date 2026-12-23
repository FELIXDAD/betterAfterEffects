//! Object Matte at random: sizes, strokes, spans, jumps, depths. Local only.
#![allow(warnings, clippy::all, clippy::pedantic)]
use bae_model::{PrimPath, Time, Value};
use bae_render::{
    BitDepth, LayerContent, OutputAlpha, RenderComp, RenderEffect, RenderError, RenderLayer,
    RenderPurpose, RenderRequest, Renderer, Resolution, graph::CompFrames,
};
use bae_vision::{Span, append_stroke, span_value};
use glam::{DAffine2, DVec2};
use std::time::Instant;

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn below(&mut self, n: u64) -> u64 {
        (self.next() >> 11) % n
    }
    fn unit(&mut self) -> f64 {
        (self.next() >> 11) as f64 / (1u64 << 53) as f64
    }
    fn chance(&mut self, p: f64) -> bool {
        self.unit() < p
    }
    fn pick<T: Copy>(&mut self, v: &[T]) -> T {
        v[self.below(v.len() as u64) as usize]
    }
}
fn path(s: &str) -> PrimPath {
    PrimPath::new(s).unwrap()
}
struct Frames<F>(F);
impl<F: Fn(Time) -> RenderComp> CompFrames for Frames<F> {
    fn comp_at(&mut self, _: &PrimPath, time: Time) -> Result<Option<RenderComp>, RenderError> {
        Ok(Some((self.0)(time)))
    }
}
const CLIP: &str = "/comps/main/layers/clip";
fn main() {
    let env = |k: &str, d: u64| std::env::var(k).map_or(d, |v| v.parse().unwrap());
    let seconds = env("SECONDS", 50);
    let gpu = bae_gpu::testing::shared_context().expect("gpu");
    let new = || {
        let mut r = Renderer::new(gpu.clone());
        bae_effects::register(&mut bae_model::EffectRegistry::new(), r.effects_mut());
        r
    };
    let mut r = new();
    let started = Instant::now();
    let (mut projects, mut renders, mut worst) = (0, 0, (0., String::new()));
    let mut seed = env("SEED", 1);
    let mut incomplete = 0;
    let mut stall = (0., String::new());
    while started.elapsed().as_secs() < seconds {
        seed += 1;
        projects += 1;
        let mut g = Rng(seed.wrapping_mul(0x9E3779B97F4A7C15) | 1);
        for _ in 0..4 {
            g.next();
        }
        if g.chance(0.1) {
            r = new();
        }
        let [w, h] = g.pick(&[
            [1u32, 1],
            [2, 2],
            [7, 500],
            [500, 3],
            [64, 8],
            [320, 180],
            [320, 180],
            [640, 360],
            [961, 541],
            [1280, 720],
            [1440, 810],
            [1920, 1080],
            [1080, 1920],
            [3840, 2160],
            [6000, 4],
            [71, 71],
            [141, 140],
        ]);
        let rate = g.pick(&[
            bae_model::FrameRate::new(24, 1),
            bae_model::FrameRate::new(30000, 1001),
            bae_model::FrameRate::new(60, 1),
            bae_model::FrameRate::new(1, 1),
        ]);
        let step = rate.frame_duration().0;
        let scale = g.pick(&[1., 1., 1., -1., 0.37, 2.5]);
        let blocks: Vec<([f64; 4], [f32; 4], [f64; 2])> = (0..g.below(12))
            .map(|_| {
                (
                    [
                        g.unit() * w as f64,
                        g.unit() * h as f64,
                        1. + g.unit() * w as f64 * 0.6,
                        1. + g.unit() * h as f64 * 0.6,
                    ],
                    [
                        g.unit() as f32,
                        g.unit() as f32,
                        g.unit() as f32,
                        g.pick(&[1., 1., 1., 0.3, 0.]),
                    ],
                    [
                        (g.unit() - 0.5) * w as f64 * 0.05,
                        (g.unit() - 0.5) * h as f64 * 0.05,
                    ],
                )
            })
            .collect();
        let hole = g.chance(0.2).then(|| g.below(12) as i64);
        // The layer's time at a comp time.
        let layer_time = move |t: Time| Time((t.0 as f64 * scale).round() as i64);
        let mut frame = |g: &mut Rng| layer_time(Time(step * g.below(14) as i64));
        let mut strokes = Vec::new();
        let mut modes = Vec::new();
        let mut edges = Vec::new();
        let mut order: Vec<_> = (0..g.below(7)).map(|_| frame(&mut g)).collect();
        for at in order {
            let radius =
                g.pick(&[0.01, 0.5, 2., 12.5, 80., 4000.]) * if g.chance(0.3) { -1. } else { 1. };
            let n = g.pick(&[1u64, 1, 2, 30, 700]);
            let mut p = [
                g.unit() * w as f64 * 1.4 - 0.2 * w as f64,
                g.unit() * h as f64 * 1.4 - 0.2 * h as f64,
            ];
            let points: Vec<_> = (0..n)
                .map(|_| {
                    p = [
                        p[0] + (g.unit() - 0.5) * w as f64 * 0.05,
                        p[1] + (g.unit() - 0.5) * h as f64 * 0.05,
                    ];
                    p
                })
                .collect();
            if g.chance(0.2) {
                append_stroke(&mut edges, at, radius, &points);
            } else {
                append_stroke(&mut strokes, at, radius, &points);
                let mode = g.pick(&[0., 0., 0., 1., 2.]);
                modes.resize(strokes.len() / bae_vision::SEGMENT_LEN, mode);
            }
        }
        if g.chance(0.2) {
            modes.truncate(modes.len() / 2);
        }
        let mut params = vec![
            (bae_vision::STROKES, Value::FloatList(strokes)),
            (bae_vision::EDGE_STROKES, Value::FloatList(edges)),
            (bae_vision::STROKE_MODES, Value::FloatList(modes)),
            (1, Value::Int(1 + g.below(4) as i64)),
            (2, Value::Int(1 + g.below(2) as i64)),
            (4, Value::Float(1. + g.unit() * 99.)),
            (6, Value::Bool(g.chance(0.5))),
            (9, Value::Int(1 + g.below(3) as i64)),
            (12, Value::Bool(g.chance(0.2))),
            (13, Value::Bool(g.chance(0.8))),
            (15, Value::Float(g.unit() * 100.)),
            (16, Value::Float(g.unit() * 100.)),
            (17, Value::Float(g.unit() * 200. - 100.)),
            (18, Value::Float(g.unit() * 100.)),
        ];
        if g.chance(0.6) {
            let mut t = [frame(&mut g), frame(&mut g), frame(&mut g)];
            if g.chance(0.9) {
                t.sort();
            }
            params.push((
                bae_vision::SPAN,
                span_value(&[Span {
                    start: t[0],
                    base: t[1],
                    end: t[2],
                }]),
            ));
        }
        if g.chance(0.2) {
            params.push((bae_vision::BAKE, Value::Bool(true)));
        }
        if g.chance(0.2) {
            params.push((bae_vision::VIEW, Value::Int(1 + g.below(2) as i64)));
            params.push((bae_vision::XRAY, Value::Bool(g.chance(0.5))));
        }
        let scene = |t: Time| {
            let mut sub = RenderComp::new(path("/comps/sub"), w, h);
            for (i, (b, color, speed)) in blocks.iter().enumerate() {
                let k = t.0 as f64 / step as f64;
                let mut l = RenderLayer::new(
                    path(&format!("/comps/sub/layers/b{i}")),
                    LayerContent::Solid {
                        color: *color,
                        width: b[2].max(1.) as u32,
                        height: b[3].max(1.) as u32,
                    },
                );
                l.transform = DAffine2::from_translation(DVec2::new(
                    b[0] + speed[0] * k,
                    b[1] + speed[1] * k,
                ));
                sub.layers.push(l);
            }
            let mut comp = RenderComp::new(path("/comps/main"), w.min(4000), h.min(4000));
            comp.time = t;
            comp.frame_rate = rate;
            if hole == Some(t.0 / step) {
                return comp;
            }
            let mut layer = RenderLayer::new(path(CLIP), LayerContent::Comp(sub.into()));
            layer.time = layer_time(t);
            layer.time_scale = scale;
            layer.effects.push(RenderEffect {
                path: path(&format!("{CLIP}/effects/roto")),
                enabled: true,
                effect: bae_vision::ROTO.into(),
                params: params.clone(),
            });
            comp.layers.push(layer);
            comp
        };
        if std::env::var("DBG").is_ok() {
            eprintln!("DBG {seed}: {w}x{h} rate {rate:?} scale {scale} hole {hole:?} {params:?}");
        }
        for _ in 0..6 {
            let mut request = RenderRequest::full();
            request.resolution = g.pick(&[
                Resolution::Full,
                Resolution::Full,
                Resolution::Half,
                Resolution::Quarter,
            ]);
            request.depth = g.pick(&[BitDepth::Bpc8, BitDepth::Bpc16, BitDepth::Float32]);
            request.purpose = g.pick(&[RenderPurpose::Preview, RenderPurpose::Final]);
            let at = Time(step * g.below(14) as i64);
            let ui = g.chance(0.3);
            bae_render::set_interactive_thread(ui);
            let one = Instant::now();
            let mut turns = 0;
            let mut told = false;
            loop {
                turns += 1;
                let call = Instant::now();
                let f = r
                    .render_frame_with(&scene(at), &request, Some(&mut Frames(&scene)))
                    .unwrap_or_else(|e| panic!("seed {seed}: {e}"));
                let call = call.elapsed().as_secs_f64() * 1e3;
                if ui && call > stall.0 {
                    stall = (call, format!("seed {seed} {w}x{h} turn {turns}"));
                }
                if one.elapsed().as_secs() >= 5 && !told {
                    told = true;
                    println!(
                        "seed {seed} {w}x{h}: slow, turn {turns}, strokes {}",
                        match &params[0].1 {
                            Value::FloatList(v) => v.len() / bae_vision::SEGMENT_LEN,
                            _ => 0,
                        }
                    );
                }
                if !f.warnings.is_empty() || !f.effect_failures.is_empty() {
                    println!("seed {seed}: {:?} {:?}", f.warnings, f.effect_failures);
                }
                if !f.incomplete {
                    break;
                }
                incomplete += 1;
                assert!(
                    ui || turns < 50,
                    "seed {seed}: a worker's frame stays incomplete"
                );
                assert!(
                    one.elapsed().as_secs() < 30,
                    "seed {seed}: never done, {turns} turns"
                );
                if ui {
                    std::thread::sleep(std::time::Duration::from_millis(4));
                }
            }
            gpu.wait_idle().unwrap();
            renders += 1;
            let ms = one.elapsed().as_secs_f64() * 1e3;
            if ms > worst.0 {
                worst = (ms, format!("seed {seed} {w}x{h} turns {turns}"));
            }
        }
        bae_render::set_interactive_thread(false);
    }
    println!(
        "{projects} projects, {renders} frames, {incomplete} turns more, slowest {:.0} ms ({}), last seed {seed}; UI blocked {:.0} ms at most ({})",
        worst.0, worst.1, stall.0, stall.1
    );
}
