//! An effect that could not render a frame says so ([`effect_failed`]):
//! the rendered frame lists it, and only that frame.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use bae_model::{EffectDef, PrimPath};
use bae_render::effect::effect_failed;
use bae_render::{
    Effect, EffectParams, EncodeContext, GpuImage, IRect, LayerContent, RenderComp, RenderEffect,
    RenderError, RenderLayer, RenderRequest, Renderer, RendererConfig,
};

/// Hands its input on, noting a failure while `fail` is set (as an AE
/// plug-in whose runner failed).
struct Flaky {
    def: EffectDef,
    fail: Arc<AtomicBool>,
}

impl Effect for Flaky {
    fn def(&self) -> &EffectDef {
        &self.def
    }

    fn varies_with_time(&self, _params: &EffectParams<'_>) -> bool {
        true
    }

    fn render(
        &self,
        _ctx: &mut EncodeContext<'_>,
        _params: &EffectParams<'_>,
        input: &GpuImage,
        _roi: IRect,
    ) -> Result<GpuImage, RenderError> {
        if self.fail.load(Ordering::Relaxed) {
            effect_failed("Flaky", "SMART_RENDER failed (515)");
        }
        Ok(input.clone())
    }
}

#[test]
fn a_frame_lists_the_effects_left_out_of_it() {
    let Some(gpu) = bae_gpu::testing::shared_context() else {
        return;
    };
    let fail = Arc::new(AtomicBool::new(true));
    let mut r = Renderer::with_config(
        gpu,
        RendererConfig {
            frame_cache_bytes: 0,
            layer_cache: false,
            ..RendererConfig::default()
        },
    );
    r.effects_mut().register(Arc::new(Flaky {
        def: EffectDef {
            match_name: "test.flaky".into(),
            name: "Flaky".into(),
            category: String::new(),
            plugin: None,
            params: Vec::new(),
            thread_safe: true,
            gpu: true,
        },
        fail: fail.clone(),
    }));
    let comp = |t: i64| {
        let mut l = RenderLayer::new(
            PrimPath::new("/comps/failures/layers/l").unwrap(),
            LayerContent::Solid {
                color: [1.0, 0.0, 0.0, 1.0],
                width: 16,
                height: 16,
            },
        );
        l.effects = vec![RenderEffect {
            path: PrimPath::new("/comps/failures/layers/l/effects/flaky").unwrap(),
            effect: "test.flaky".into(),
            enabled: true,
            params: Vec::new(),
        }];
        let mut c = RenderComp::new(PrimPath::new("/comps/failures").unwrap(), 16, 16);
        c.layers = vec![l];
        c.time = bae_model::Time::from_flicks(t);
        c
    };
    let frame = r.render_frame(&comp(0), &RenderRequest::default()).unwrap();
    assert_eq!(frame.effect_failures.len(), 1);
    assert_eq!(frame.effect_failures[0].effect, "Flaky");
    assert_eq!(
        frame.effect_failures[0].message,
        "SMART_RENDER failed (515)"
    );
    // The next frame renders: nothing carried over.
    fail.store(false, Ordering::Relaxed);
    let frame = r.render_frame(&comp(1), &RenderRequest::default()).unwrap();
    assert!(frame.effect_failures.is_empty());
}

/// The export's warning for an effect left out of frames names it, the
/// frames (runs as ranges) and why.
#[test]
fn a_failed_effect_warning_names_the_frames() {
    let f = |frames: Vec<i64>| bae_render::FailedEffect {
        effect: "Swarm Builder".into(),
        message: "SMART_RENDER failed (515)".into(),
        frames,
    };
    assert_eq!(
        f(vec![0, 1, 2, 15]).warning(),
        "effect “Swarm Builder” could not render frames 0–2, 15 and was left out of them: \
         SMART_RENDER failed (515)"
    );
    assert_eq!(
        f(vec![7]).warning(),
        "effect “Swarm Builder” could not render frame 7 and was left out of them: \
         SMART_RENDER failed (515)"
    );
}
