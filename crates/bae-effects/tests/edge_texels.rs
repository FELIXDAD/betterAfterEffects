//! `GpuContext::loads_edge_texels`: the texels at an image's edge loaded one
//! by one, as on a software GPU, draw what the hardware's lookups do.
mod common;

use bae_gpu::{GpuContext, GpuContextDescriptor};
use bae_model::{PrimPath, Time, Value};
use bae_render::{
    BitDepth, CompMotionBlur, LayerContent, LayerSample, RenderComp, RenderEffect, RenderLayer,
    RenderRequest, Renderer, RendererConfig, testing,
};
use glam::{DAffine2, DVec2};
use std::sync::Arc;

fn path(s: &str) -> PrimPath {
    PrimPath::new(s).unwrap()
}

/// Stripes, so that every edge has detail along it.
fn striped(size: [u32; 2]) -> LayerContent {
    let mut comp = RenderComp::new(path("/comps/stripes"), size[0], size[1]);
    let upright = size[0] < size[1];
    let along = size[usize::from(upright)];
    for i in 0..along.div_ceil(3) {
        let v = (i * 7 % 11) as f32 / 11.0;
        let mut stripe = RenderLayer::new(
            path(&format!("/comps/stripes/layers/s{i}")),
            LayerContent::Solid {
                color: [v, 1.0 - v, 0.3, 0.5 + 0.5 * v],
                width: if upright { size[0] } else { 3 },
                height: if upright { 3 } else { size[1] },
            },
        );
        let at = f64::from(i * 3);
        stripe.transform = DAffine2::from_translation(if upright {
            DVec2::new(0.0, at)
        } else {
            DVec2::new(at, 0.0)
        });
        comp.layers.push(stripe);
    }
    LayerContent::Comp(Arc::new(comp))
}

#[test]
fn both_ways_of_reading_an_edge_draw_the_same() {
    let Some(shared) = common::context() else {
        return;
    };
    let context = |load| {
        GpuContext::new_headless(GpuContextDescriptor {
            load_edge_texels: Some(load),
            ..shared.descriptor().clone()
        })
        .unwrap()
    };
    let (gpu, loading) = (context(false), context(true));
    assert!(!gpu.loads_edge_texels() && loading.loads_edge_texels());
    let renderer = |gpu: &Arc<GpuContext>| {
        let config = RendererConfig {
            frame_cache_bytes: 0,
            layer_cache: false,
            ..RendererConfig::default()
        };
        let mut renderer = Renderer::with_config(gpu.clone(), config);
        bae_effects::register(
            &mut bae_model::EffectRegistry::new(),
            renderer.effects_mut(),
        );
        renderer
    };
    let mut filtering = renderer(&gpu);
    let mut loading_renderer = renderer(&loading);
    let f = Value::Float;
    let effects = [
        ("", vec![]),
        ("ADBE Motion Blur", vec![(1, f(30.0)), (2, f(5.0))]),
        ("ADBE Radial Blur", vec![(1, f(20.0))]),
        ("CC Radial Blur", vec![(2, f(10.0))]),
        ("CS CrossBlur", vec![(1, f(4.0)), (2, f(3.0))]),
    ];
    // A step of a half float just under 1. Direct3D also rounds a lookup's
    // weights to 1/256, in a way that is the GPU's own.
    let step = if cfg!(target_os = "macos") {
        0.0
    } else {
        1.0 / 256.0
    };
    let limit = step + 1.0 / 2048.0;
    let (mut differing, mut largest) = (0, 0.0f32);
    // (An image one texel wide or high has only an edge.)
    for size in [[90, 60], [1, 40], [37, 1], [1, 1]] {
        for (name, params) in &effects {
            for (scale, moving) in [(1.0, false), (1.6, false), (0.4, false), (1.0, true)] {
                let place = |angle: f64| {
                    DAffine2::from_translation(DVec2::new(60.3, 40.6))
                        * DAffine2::from_scale_angle_translation(
                            DVec2::splat(scale),
                            angle,
                            DVec2::ZERO,
                        )
                        * DAffine2::from_translation(
                            -DVec2::new(f64::from(size[0]), f64::from(size[1])) / 2.0,
                        )
                };
                let mut comp = RenderComp::new(path("/comps/main"), 120, 80);
                let mut layer = RenderLayer::new(path("/comps/main/layers/a"), striped(size));
                layer.transform = place(0.3);
                if moving {
                    layer.motion_samples = (0..8)
                        .map(|k| LayerSample {
                            transform: place(0.3 + 0.02 * f64::from(k)),
                            matrix_3d: None,
                        })
                        .collect();
                    comp.motion_blur = Some(Arc::new(CompMotionBlur {
                        lights: Vec::new(),
                        times: (0..8).map(Time::from_flicks).collect(),
                        cameras: vec![None; 8],
                        adaptive_limit: 128,
                    }));
                }
                if !name.is_empty() {
                    layer.effects.push(RenderEffect {
                        path: path("/comps/main/layers/a/effects/fx"),
                        effect: (*name).to_owned(),
                        enabled: true,
                        params: params.clone(),
                    });
                }
                comp.layers.push(layer);
                for depth in [BitDepth::Bpc8, BitDepth::Float32] {
                    let mut request = RenderRequest::full();
                    request.depth = depth;
                    let draw = |renderer: &mut Renderer, gpu| {
                        let frame = renderer.render_frame(&comp, &request).unwrap();
                        testing::read_pixels(gpu, &frame.image).unwrap()
                    };
                    let want = draw(&mut filtering, &gpu);
                    let got = draw(&mut loading_renderer, &loading);
                    let what = format!("{name} on {size:?} at {scale}, {moving}, {depth:?}");
                    assert!(want.iter().any(|p| p[3] > 0.0), "{what}: nothing drawn");
                    differing += (want != got) as usize;
                    let most = (want.iter().flatten().zip(got.iter().flatten()))
                        .map(|(a, b)| (a - b).abs())
                        .fold(0.0, f32::max);
                    // The other side of where a level is rounded.
                    let level = if depth == BitDepth::Bpc8 {
                        1. / 255.
                    } else {
                        0.
                    };
                    assert!(most <= limit + level, "{what}: {most}");
                    largest = largest.max(most);
                }
            }
        }
    }
    println!("{differing} pictures differ in a pixel, by at most {largest}");
}
