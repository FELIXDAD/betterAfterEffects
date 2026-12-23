//! Composites that only copy an image handed on as that image, against
//! drawing every composite: the same bits, with fewer passes, for stacked
//! adjustment layers at every bit depth and resolution.

use std::sync::Arc;

use bae_model::{EffectDef, PrimPath};
use glam::{DAffine2, DVec2};

use crate::{
    BitDepth, BlendMode, Effect, EffectParams, EncodeContext, GpuImage, IRect, LayerContent,
    RenderComp, RenderEffect, RenderError, RenderLayer, RenderRequest, Renderer, RendererConfig,
    Resolution,
};

fn p(s: &str) -> PrimPath {
    PrimPath::new(s).unwrap()
}

/// A `size` solid at `at` (comp pixels) in `mode` at `opacity`.
fn solid(
    name: &str,
    color: [f32; 4],
    size: [u32; 2],
    at: [f64; 2],
    mode: BlendMode,
    opacity: f32,
) -> RenderLayer {
    let mut l = RenderLayer::new(
        p(&format!("/comps/main/layers/{name}")),
        LayerContent::Solid {
            color,
            width: size[0],
            height: size[1],
        },
    );
    l.transform = DAffine2::from_translation(DVec2::new(at[0], at[1]));
    l.blend_mode = mode;
    l.opacity = opacity;
    l
}

/// An adjustment layer running the copy effect: over the whole comp with no
/// source, or over a `size` solid at `at`.
fn adjustment(name: &str, area: Option<([u32; 2], [f64; 2])>) -> RenderLayer {
    let mut l = match area {
        None => RenderLayer::new(p(&format!("/comps/main/layers/{name}")), LayerContent::None),
        Some((size, at)) => solid(name, [1.0; 4], size, at, BlendMode::Normal, 1.0),
    };
    l.adjustment = true;
    l.effects.push(RenderEffect {
        path: p(&format!("/comps/main/layers/{name}/effects/fx")),
        effect: "test.copy".into(),
        enabled: true,
        params: Vec::new(),
    });
    l
}

/// Translucent layers that leave part of the comp transparent, then
/// `above`, bottom first.
fn comp(above: Vec<RenderLayer>) -> RenderComp {
    let mut comp = RenderComp::new(p("/comps/main"), 160, 120);
    let mut layers = vec![
        solid(
            "ground",
            [0.4, 0.55, 0.7, 1.0],
            [130, 100],
            [10.0, 5.0],
            BlendMode::Normal,
            0.6,
        ),
        solid(
            "x",
            [0.9, 0.4, 0.2, 0.9],
            [40, 40],
            [10.0, 10.0],
            BlendMode::Multiply,
            0.8,
        ),
        solid(
            "y",
            [0.2, 0.7, 0.9, 0.7],
            [50, 60],
            [95.0, 50.0],
            BlendMode::Normal,
            0.5,
        ),
    ];
    layers.extend(above);
    layers.reverse();
    comp.layers = layers;
    comp
}

/// Leaves its input as it is (the adjusted image is the backdrop).
struct Copy(EffectDef);

impl Effect for Copy {
    fn def(&self) -> &EffectDef {
        &self.0
    }

    fn render(
        &self,
        _ctx: &mut EncodeContext<'_>,
        _params: &EffectParams<'_>,
        input: &GpuImage,
        _roi: IRect,
    ) -> Result<GpuImage, RenderError> {
        Ok(input.clone())
    }
}

/// Renders `comp` handing copies on and drawing every composite; asserts the
/// same bits and returns both pass counts (`None` without a GPU).
fn compare(comp: &RenderComp, request: &RenderRequest, what: &str) -> Option<(usize, usize)> {
    let gpu = bae_gpu::testing::shared_context()?;
    let render = |draw: bool| {
        super::DRAW_COPIES.with(|c| c.set(draw));
        let mut r = Renderer::with_config(
            gpu.clone(),
            RendererConfig {
                frame_cache_bytes: 0,
                layer_cache: false,
                ..Default::default()
            },
        );
        r.effects_mut().register(Arc::new(Copy(EffectDef {
            match_name: "test.copy".into(),
            name: "Copy".into(),
            category: String::new(),
            plugin: None,
            params: Vec::new(),
            thread_safe: true,
            gpu: true,
        })));
        let frame = r.render_frame(comp, request).unwrap();
        let pixels = crate::testing::read_pixels(&gpu, &frame.image).unwrap();
        super::DRAW_COPIES.with(|c| c.set(false));
        let bits: Vec<[u32; 4]> = pixels.iter().map(|p| p.map(f32::to_bits)).collect();
        (bits, frame.stats.passes)
    };
    let (handed, handed_passes) = render(false);
    let (drawn, drawn_passes) = render(true);
    assert!(
        handed == drawn,
        "{what}: handing copies on changes the image"
    );
    Some((handed_passes, drawn_passes))
}

/// Three adjustment layers over the whole comp: the second and third read
/// the image below as it is, and so does the comp (its only layer is the
/// top adjustment layer): three full-frame draws fewer.
#[test]
fn stacked_adjustment_layers_skip_their_copies() {
    let comp = comp(vec![
        adjustment("a1", None),
        adjustment("a2", None),
        adjustment("a3", None),
    ]);
    let requests = [
        ("8 bpc", RenderRequest::default()),
        (
            "16 bpc, half resolution",
            RenderRequest {
                depth: BitDepth::Bpc16,
                resolution: Resolution::Half,
                ..Default::default()
            },
        ),
        (
            "32 bpc float",
            RenderRequest {
                depth: BitDepth::Float32,
                ..Default::default()
            },
        ),
    ];
    for (what, request) in requests {
        let Some((handed, drawn)) = compare(&comp, &request, what) else {
            return;
        };
        assert_eq!(handed + 3, drawn, "{what}: passes");
    }
}

/// A partial adjustment layer (mixed in by its coverage) between full ones,
/// and a layer over the top one: only the copies are skipped.
#[test]
fn partial_adjustment_layers_and_layers_above_are_still_drawn() {
    let comp = comp(vec![
        adjustment("a1", None),
        adjustment("a2", Some(([60, 50], [40.0, 30.0]))),
        adjustment("a3", None),
        solid(
            "z",
            [0.5, 0.9, 0.3, 0.8],
            [30, 30],
            [110.0, 10.0],
            BlendMode::Normal,
            0.8,
        ),
    ]);
    let Some((handed, drawn)) = compare(&comp, &RenderRequest::default(), "partial") else {
        return;
    };
    // The partial layer's backdrop and the full layer's over the mix are
    // the images below as they are; the comp (two ops) is drawn.
    assert_eq!(handed + 2, drawn, "passes");
}
