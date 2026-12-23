//! Scratch: 4K frames of one layer with N colour effects (never committed).
use bae_model::{PrimPath, Value};
use bae_render::{
    BitDepth, LayerContent, RenderComp, RenderEffect, RenderLayer, RenderRequest, Renderer,
    RendererConfig, WorkFormat,
};
use std::time::Instant;

const SIZE: [u32; 2] = [3840, 2160];

fn comp(names: &[(&str, Vec<(u32, Value)>)], t: f64) -> RenderComp {
    let path = |s: &str| PrimPath::new(s).unwrap();
    let mut comp = RenderComp::new(path("/comps/main"), SIZE[0], SIZE[1]);
    let content = LayerContent::Solid { color: [0.8, 0.5, 0.2, 1.0], width: SIZE[0], height: SIZE[1] };
    let mut layer = RenderLayer::new(path("/comps/main/layers/a"), content);
    layer.effects = names
        .iter()
        .enumerate()
        .map(|(n, (name, params))| {
            let mut params = params.clone();
            // Every frame differs: nothing comes from a cache.
            for (_, v) in &mut params {
                if let Value::Float(f) = v {
                    *f += t * 1e-3;
                }
            }
            RenderEffect {
                path: path(&format!("/comps/main/layers/a/effects/e{n}")),
                effect: (*name).to_owned(),
                enabled: true,
                params,
            }
        })
        .collect();
    comp.layers = vec![layer];
    comp
}

fn main() {
    let gpu = bae_gpu::GpuContext::new_headless(Default::default()).unwrap();
    let mut renderer = Renderer::with_config(
        gpu.clone(),
        RendererConfig { frame_cache_bytes: 0, layer_cache: false, ..Default::default() },
    );
    bae_effects::register(&mut bae_model::EffectRegistry::new(), renderer.effects_mut());
    let curve = vec![1., 0., 0., 1., 0.5, 0.25, 1., 1., 1.];
    let f = Value::Float;
    let ramp = ("ADBE Ramp", vec![]);
    let all: Vec<(&str, Vec<(u32, Value)>)> = vec![
        ("ADBE Easy Levels2", vec![(5, f(1.2))]),
        ("ADBE CurvesCustom", vec![(1, Value::FloatList(curve))]),
        ("ADBE HUE SATURATION", vec![(4, f(20.0)), (5, f(10.0))]),
        ("ADBE Exposure2", vec![(3, f(0.3))]),
        ("ADBE Tint", vec![(3, f(40.0))]),
        ("ADBE PhotoFilterPS", vec![(3, f(25.0))]),
        ("ADBE Vibrance", vec![(1, f(20.0)), (2, f(10.0))]),
        ("ADBE Brightness & Contrast 2", vec![(1, f(12.0)), (2, f(8.0))]),
    ];
    let depths = [("16f", BitDepth::Bpc16, WorkFormat::Rgba16Float), ("32f", BitDepth::Float32, WorkFormat::Rgba32Float)];
    for (label, depth, format) in depths {
        let request = RenderRequest { depth, format, ..RenderRequest::full() };
        // Arguments: stacks of the effects above by number, "0,1,2".
        let mut stacks: Vec<Vec<usize>> = std::env::args()
            .skip(1)
            .map(|a| a.split(',').filter_map(|n| n.parse().ok()).collect())
            .collect();
        if stacks.is_empty() {
            stacks = [0usize, 1, 3, 5, 8].map(|n| (0..n).collect()).to_vec();
        }
        for stack in &stacks {
            let n = stack.len();
            let effects: Vec<_> = std::iter::once(ramp.clone())
                .chain(stack.iter().map(|&i| all[i].clone()))
                .collect();
            let mut frame = |t: f64| {
                let c = comp(&effects, t);
                renderer.render_frame(&c, &request).unwrap()
            };
            // Shaders, and the joined one.
            for i in 0..12 {
                drop(frame(-1.0 - f64::from(i)));
                std::thread::sleep(std::time::Duration::from_millis(60));
            }
            let mut best = f64::MAX;
            let mut runs = Vec::new();
            for round in 0..8 {
                let start = Instant::now();
                let mut last = None;
                for i in 0..20 {
                    last = Some(frame(f64::from(round * 20 + i)));
                }
                bae_render::testing::read_pixels(&gpu, &last.unwrap().image).map(|p| p[0]).unwrap();
                let ms = start.elapsed().as_secs_f64() * 1e3 / 20.0;
                best = best.min(ms);
                runs.push(ms);
            }
            runs.sort_by(f64::total_cmp);
            println!("{label} effects {n} {stack:?}: median {:.2} best {best:.2} ms/frame", runs[runs.len() / 2]);
        }
    }
}
