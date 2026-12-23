//! What a plug-in gets of its layer before its in point and after its out point
//! (`LayerDependency::before_effect_at_any_time`), as AE 26.2.1 gives it: what the
//! source has then.

use std::sync::{Arc, Mutex};

use bae_model::{EffectDef, FrameRate, PrimPath, Time, Value};
use bae_render::effect::LayerDependency;
use bae_render::eval::EvaluatorFrames;
use bae_render::fixture::SceneBuilder;
use bae_render::{
    AnimEvaluator, CompEvaluator, Effect, EffectParams, EncodeContext, GpuImage, IRect,
    OutputAlpha, RenderError, RenderRequest, Renderer,
};

const RED: [f64; 4] = [1.0, 0.0, 0.0, 1.0];
const GREEN: [f64; 4] = [0.0, 1.0, 0.0, 1.0];

/// Shows its layer `.1` seconds later, and notes how large that is.
struct Then(EffectDef, f64, Arc<Mutex<Option<[u32; 2]>>>);

impl Then {
    fn dependency(&self, params: &EffectParams<'_>) -> LayerDependency {
        let effect = params.effect.path.clone();
        let layer = effect.parent().unwrap().parent().unwrap();
        let time = params.comp_time + Time::from_seconds(self.1);
        LayerDependency::before_effect_at_any_time(layer, time, effect)
    }
}

impl Effect for Then {
    fn def(&self) -> &EffectDef {
        &self.0
    }

    fn layer_dependencies(&self, params: &EffectParams<'_>) -> Vec<LayerDependency> {
        vec![self.dependency(params)]
    }

    fn render(
        &self,
        ctx: &mut EncodeContext<'_>,
        params: &EffectParams<'_>,
        input: &GpuImage,
        _output_roi: IRect,
    ) -> Result<GpuImage, RenderError> {
        let then = ctx.effect_layer(&self.dependency(params));
        *self.2.lock().unwrap() = then.map(|image| image.texel_size());
        Ok(then.unwrap_or(input).clone())
    }
}

/// The layer `kind` between 0.4 and 1.5 s, seen at 1 s, and what its effect finds of
/// it `later` seconds after: how large, and the colour in the middle.
fn found(kind: &str, later: f64) -> Option<([u32; 2], [u8; 4])> {
    let gpu = bae_gpu::testing::shared_context()?;
    let mut b = SceneBuilder::new();
    let two = Time::from_seconds(2.0);
    let main = b
        .comp("main", 64, 32, FrameRate::FPS_25, Time::from_seconds(10.0))
        .unwrap();
    let layer = if kind == "solid" {
        b.solid_layer(&main, "l", GREEN, [40, 20], [0.0, 0.0])
            .unwrap()
    } else {
        // Red up to 0.9 s, then green.
        let inner = b.comp("inner", 40, 20, FrameRate::FPS_25, two).unwrap();
        let red = b
            .solid_layer(&inner, "red", RED, [40, 20], [0.0, 0.0])
            .unwrap();
        b.set(&red, "out_point", Value::Time(Time::from_seconds(0.9)))
            .unwrap();
        let green = b
            .solid_layer(&inner, "green", GREEN, [40, 20], [0.0, 0.0])
            .unwrap();
        // (Longer than its comp.)
        b.set(&green, "out_point", Value::Time(Time::from_seconds(9.0)))
            .unwrap();
        let l = b.layer(&main, "l", "pre_comp", Some(&inner)).unwrap();
        let collapsed = Value::Bool(kind == "collapsed");
        b.set(&l, "collapse_transformation", collapsed).unwrap();
        l
    };
    for (attr, seconds) in [("in_point", 0.4), ("out_point", 1.5)] {
        b.set(&layer, attr, Value::Time(Time::from_seconds(seconds)))
            .unwrap();
    }
    let effects = format!("{}/effects", layer.as_str());
    b.prim(&effects, "Folder").unwrap();
    let fx = b.prim(&format!("{effects}/then"), "Effect").unwrap();
    b.set(&fx, "match_name", Value::String("test.then".into()))
        .unwrap();
    let stage = b.into_stage();
    let size = Arc::default();
    let def = EffectDef {
        match_name: "test.then".into(),
        name: "then".into(),
        category: String::new(),
        plugin: None,
        params: Vec::new(),
        thread_safe: true,
        gpu: true,
    };
    let mut renderer = Renderer::new(gpu);
    renderer
        .effects_mut()
        .register(Arc::new(Then(def, later, Arc::clone(&size))));
    let mut evaluator = AnimEvaluator::new(None);
    let comp = evaluator.evaluate(&stage, &main, Time::ONE_SECOND).unwrap();
    let mut frames = EvaluatorFrames {
        stage: &stage,
        evaluator: &mut evaluator,
    };
    let frame = renderer
        .render_frame_with(&comp, &RenderRequest::default(), Some(&mut frames))
        .unwrap();
    let image = renderer.read_rgba8(&frame, OutputAlpha::Straight).unwrap();
    let at = ((5 * image.width + 10) * 4) as usize;
    let size = *size.lock().unwrap();
    Some((size?, image.data[at..at + 4].try_into().unwrap()))
}

#[test]
fn a_layer_outside_its_points_is_what_its_source_has() {
    if bae_gpu::testing::shared_context().is_none() {
        return;
    }
    let (red, green) = ([255, 0, 0, 255], [0, 255, 0, 255]);
    let all = |color| Some(([40, 20], color));
    // Between its points.
    assert_eq!(found("solid", 0.1), all(green));
    assert_eq!(found("comp", -0.2), all(red));
    // A solid is there at any time.
    assert_eq!(found("solid", -0.8), all(green));
    assert_eq!(found("solid", -5.0), all(green));
    assert_eq!(found("solid", 7.0), all(green));
    // A trimmed pre-comp has its own picture then, and an empty one before its start
    // and after its end.
    assert_eq!(found("comp", -0.8), all(red));
    assert_eq!(found("comp", 0.7), all(green));
    assert_eq!(found("comp", -1.2), all([0; 4]));
    assert_eq!(found("comp", 3.0), all([0; 4]));
    // Of a collapsed one there is no picture.
    assert_eq!(found("collapsed", 0.7), None);
}
