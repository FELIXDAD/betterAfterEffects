//! Effects that change each pixel by itself are drawn in one pass: the same
//! picture as one after another.

mod common;

use bae_effects::Builtin;
use bae_model::{PrimPath, Value};
use bae_render::{
    BitDepth, EffectParams, IRect, LayerContent, RenderComp, RenderEffect, RenderLayer,
    RenderRequest, Renderer, RendererConfig, WorkFormat, testing::take_chains,
};
use common::{Pixels, Rng, context, values};

const SIZE: [u32; 2] = [160, 90];

fn layer(effects: Vec<RenderEffect>) -> RenderComp {
    let path = |s: &str| PrimPath::new(s).unwrap();
    let mut comp = RenderComp::new(path("/comps/main"), SIZE[0], SIZE[1]);
    let content = LayerContent::Solid {
        color: [0.8, 0.5, 0.2, 1.0],
        width: SIZE[0],
        height: SIZE[1],
    };
    let mut layer = RenderLayer::new(path("/comps/main/layers/a"), content);
    layer.effects = effects;
    comp.layers = vec![layer];
    comp
}

fn effect(fx: &Builtin, n: usize) -> RenderEffect {
    let mut rng = Rng::of(&fx.info.match_name);
    let mut params = values(fx, &mut rng, SIZE.map(f64::from));
    if fx.info.match_name == "ADBE CurvesCustom" {
        // Red bent, the other channels as they are.
        let curve = vec![1., 0., 0., 1., 0.5, 0.25, 1., 1., 1.];
        params.push((1, Value::FloatList(curve)));
    }
    RenderEffect {
        path: PrimPath::new(&format!("/comps/main/layers/a/effects/e{n}")).unwrap(),
        effect: fx.info.match_name.clone(),
        enabled: true,
        params,
    }
}

/// `comp` drawn one effect after another, and with its chains in one pass.
fn both(comp: &RenderComp, request: &RenderRequest) -> Option<[Pixels; 2]> {
    let gpu = context()?;
    let mut renderer = Renderer::with_config(
        gpu.clone(),
        RendererConfig {
            frame_cache_bytes: 0,
            layer_cache: false,
            ..Default::default()
        },
    );
    bae_effects::register(
        &mut bae_model::EffectRegistry::new(),
        renderer.effects_mut(),
    );
    let mut draw = || {
        take_chains();
        let frame = renderer.render_frame(comp, request).unwrap();
        (Pixels::download(&gpu, &frame.image), take_chains())
    };
    let (apart, chains) = draw();
    assert_eq!(chains, 0, "a shader is compiled for what is drawn again");
    let start = std::time::Instant::now();
    loop {
        let (together, chains) = draw();
        if chains > 0 {
            return Some([apart, together]);
        }
        assert!(start.elapsed().as_secs() < 300, "never in one pass");
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
}

/// How many pixels are off by more than a half float's rounding: a threshold
/// may take a few of them for the other side.
fn off([a, b]: &[Pixels; 2]) -> usize {
    (a.data.iter().zip(&b.data))
        .filter(|(a, b)| (0..4).any(|k| (a[k] - b[k]).abs() > 0.002 * a[k].abs().max(1.)))
        .count()
}

#[test]
fn effects_in_one_pass_draw_what_they_draw_one_by_one() {
    let joining: Vec<&Builtin> = bae_effects::builtins()
        .iter()
        .filter(|fx| {
            let inst = effect(fx, 0);
            let params = EffectParams {
                layer_bounds: IRect::from_size(SIZE[0], SIZE[1]),
                ..EffectParams::new(&inst)
            };
            fx.effect().per_pixel(&params).is_some()
        })
        .collect();
    assert!(joining.len() > 40, "{}", joining.len());
    for rust in [
        "ADBE CurvesCustom",
        "ADBE Easy Levels2",
        "ADBE HUE SATURATION",
    ] {
        assert!(
            joining.iter().any(|fx| fx.info.match_name == rust),
            "{rust}"
        );
    }
    let depths = [
        (BitDepth::Bpc8, WorkFormat::Rgba16Float),
        (BitDepth::Float32, WorkFormat::Rgba32Float),
    ];
    for (depth, format) in depths {
        let request = RenderRequest {
            depth,
            format,
            ..RenderRequest::full()
        };
        for some in joining.chunks(5) {
            let ramp = effect(bae_effects::get("ADBE Ramp").unwrap(), 0);
            let effects = std::iter::once(ramp)
                .chain(some.iter().enumerate().map(|(n, fx)| effect(fx, n + 1)))
                .collect();
            let Some(drawn) = both(&layer(effects), &request) else {
                return;
            };
            let names: Vec<&str> = some.iter().map(|fx| fx.info.match_name.as_str()).collect();
            let off = off(&drawn);
            assert!(off < 50, "{off} pixels, {depth:?}, {names:?}");
        }
    }
}
