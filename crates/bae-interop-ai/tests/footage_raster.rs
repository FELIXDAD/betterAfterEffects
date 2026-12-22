//! Vector footage in bae-render's graph: with Continuously Rasterize on it is
//! drawn at the layer's composition transform (AE), off at its own size and
//! then transformed (AE, like any footage).

use std::path::Path;
use std::sync::Arc;

use bae_interop_ai::render::VectorFootageProvider;
use bae_model::{EffectDef, PrimPath};
use bae_render::graph::{self, NodeKind, SourceResolver};
use bae_render::{
    CustomContent, Effect, EffectLibrary, EffectParams, EncodeContext, FootageRef, GpuImage, IRect,
    LayerContent, LayerSource, RenderComp, RenderEffect, RenderError, RenderLayer, RenderRequest,
    SourceProvider, VECTOR_FOOTAGE_PROVIDER, VectorFootageRef,
};

struct Provider(VectorFootageProvider);

impl SourceResolver for Provider {
    fn footage(&mut self, _: &FootageRef) -> Result<Option<Arc<dyn LayerSource>>, RenderError> {
        Ok(None)
    }

    fn custom(&mut self, content: &CustomContent) -> Result<Arc<dyn LayerSource>, RenderError> {
        self.0.source(content)
    }
}

/// An effect that changes nothing.
struct Keep(EffectDef);

impl Effect for Keep {
    fn def(&self) -> &EffectDef {
        &self.0
    }

    fn render(
        &self,
        _: &mut EncodeContext<'_>,
        _: &EffectParams<'_>,
        input: &GpuImage,
        _: IRect,
    ) -> Result<GpuImage, RenderError> {
        Ok(input.clone())
    }
}

/// A 100×100 artboard on a layer at (300.25, 200.5), scaled 150%, with the
/// switch `continuous`, planned; with or without an effect on it.
fn plan(continuous: bool, effect: bool) -> graph::RenderGraph {
    let file = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/illustrator/basic.ai");
    let path = PrimPath::new("/comps/main/layers/art").unwrap();
    let content = CustomContent {
        provider: VECTOR_FOOTAGE_PROVIDER.to_owned(),
        prim: path.clone(),
        size: Some([100, 100]),
        hash: 1,
        data: Arc::new(VectorFootageRef {
            asset: PrimPath::new("/art").unwrap(),
            file: Some(file),
        }),
    };
    let mut layer = RenderLayer::new(path, LayerContent::Custom(content));
    layer.transform = glam::DAffine2::from_scale_angle_translation(
        glam::DVec2::splat(1.5),
        0.0,
        glam::DVec2::new(300.25, 200.5),
    );
    layer.continuous = continuous;
    let mut effects = EffectLibrary::new();
    if effect {
        effects.register(Arc::new(Keep(EffectDef {
            match_name: "test.keep".into(),
            name: "Keep".into(),
            category: String::new(),
            plugin: None,
            params: Vec::new(),
            thread_safe: true,
            gpu: true,
        })));
        layer.effects.push(RenderEffect {
            path: PrimPath::new("/comps/main/layers/art/effects/keep").unwrap(),
            effect: "test.keep".into(),
            enabled: true,
            params: Vec::new(),
        });
    }
    let mut comp = RenderComp::new(PrimPath::new("/comps/main").unwrap(), 640, 480);
    comp.layers.push(layer);
    graph::build(
        &comp,
        &RenderRequest::full(),
        &mut Provider(VectorFootageProvider::new()),
        &effects,
    )
    .unwrap()
}

/// The source request of [`plan`] without an effect.
fn request(continuous: bool) -> bae_render::SourceRequest {
    plan(continuous, false)
        .nodes
        .iter()
        .find_map(|n| match &n.kind {
            NodeKind::Source(s) => Some(s.request),
            _ => None,
        })
        .expect("a source node")
}

#[test]
fn continuously_rasterized_footage_is_drawn_at_its_transform() {
    // On: composition pixels around where the artboard lands.
    let on = request(true);
    assert!(on.roi.x0 >= 290 && on.roi.x1 <= 460, "{on:?}");
    // Off: its own pixels, one texel each, transformed afterwards.
    let off = request(false);
    assert!(off.roi.x0 >= 0 && off.roi.x1 <= 100, "{off:?}");
    assert_eq!(off.scale, 1.0, "{off:?}");
}

/// Effects on continuously rasterized footage work in the comp's pixels, after
/// the layer's transform (AE 26.2.1: a drop shadow to the right stays to the
/// right of a turned PDF), otherwise in the footage's own.
#[test]
fn effects_on_continuously_rasterized_footage_work_in_the_comp() {
    let bounds = |continuous: bool| {
        let g = plan(continuous, true);
        let node = g.nodes.iter().find_map(|n| match &n.kind {
            NodeKind::Effect(e) => Some(e.frame.layer_bounds),
            _ => None,
        });
        node.expect("an effect node")
    };
    assert_eq!(bounds(true), IRect::from_size(640, 480));
    let own = bounds(false);
    assert!(own.x1 <= 100 && own.y1 <= 100, "{own:?}");
}
