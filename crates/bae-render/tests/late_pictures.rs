//! What a frame lacks (a shader still compiling, a file still opening) is
//! left out of the preview for a moment; an export waits for it.

#![cfg(feature = "media")]

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use bae_model::{FrameRate, PrimPath, Stage, Time, Value};
use bae_render::export::{ExportFormat, ExportJob, ExportSettings, export_frames};
use bae_render::source::{SourceProvider, SourceRequest};
use bae_render::{
    CompEvaluator, CustomContent, EncodeContext, GpuImage, LayerContent, LayerSource, RenderComp,
    RenderError, RenderLayer, RenderRequest, Renderer,
};

/// Colour bars that are not ready the first times a frame asks.
struct Late(Arc<AtomicUsize>);

impl LayerSource for Late {
    fn size(&self) -> [u32; 2] {
        [16, 16]
    }

    fn content_hash(&self, time: Time) -> u64 {
        time.0 as u64
    }

    fn render(
        &self,
        ctx: &mut EncodeContext<'_>,
        request: &SourceRequest,
    ) -> Result<GpuImage, RenderError> {
        let less = |n: usize| n.checked_sub(1);
        if self
            .0
            .try_update(Ordering::Relaxed, Ordering::Relaxed, less)
            .is_ok()
        {
            return Err(bae_render::warming_up("the bars"));
        }
        bae_render::bars::ColorBars::new([16, 16], None).render(ctx, request)
    }
}

struct Provider(Arc<AtomicUsize>);

impl SourceProvider for Provider {
    fn id(&self) -> &str {
        "test.late"
    }

    fn source(&self, _: &CustomContent) -> Result<Arc<dyn LayerSource>, RenderError> {
        Ok(Arc::new(Late(self.0.clone())))
    }
}

struct Bars;

impl CompEvaluator for Bars {
    fn evaluate(
        &mut self,
        _: &Stage,
        comp: &PrimPath,
        time: Time,
    ) -> Result<RenderComp, RenderError> {
        let mut c = RenderComp::new(comp.clone(), 16, 16);
        c.layers = vec![RenderLayer::new(
            PrimPath::new("/comps/shot/layers/bars").unwrap(),
            LayerContent::Custom(CustomContent {
                provider: "test.late".into(),
                prim: PrimPath::new("/assets/bars").unwrap(),
                size: Some([16, 16]),
                hash: 1,
                data: Arc::new(()),
            }),
        )];
        c.time = time;
        Ok(c)
    }

    fn attribute(&mut self, _: &Stage, _: &PrimPath, _: &str, _: Time) -> Option<Value> {
        None
    }
}

#[test]
fn an_export_waits_for_what_a_frame_lacks() {
    let Some(gpu) = bae_gpu::testing::shared_context() else {
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let late = Arc::new(AtomicUsize::new(0));
    let rate = FrameRate::FPS_30;
    let times: Vec<_> = (0..3).map(|f| (Some(f), rate.frame_to_time(f))).collect();
    let export = |name: &str, missing: usize| {
        late.store(missing, Ordering::Relaxed);
        // One of its own: nothing drawn before is reused.
        let mut renderer = Renderer::new(gpu.clone());
        renderer
            .providers_mut()
            .register(Arc::new(Provider(late.clone())));
        export_frames(
            &mut renderer,
            &mut Bars,
            &ExportJob {
                stage: &Stage::new(),
                comp: &PrimPath::new("/comps/shot").unwrap(),
                times: &times,
                rate,
                request: &RenderRequest::default(),
                settings: &ExportSettings::new(
                    ExportFormat::Png,
                    dir.path().join(format!("{name}_####.png")),
                ),
                encoders: None,
                preview: None,
            },
            None,
            &mut |_| {},
        )
        .unwrap();
        assert_eq!(late.load(Ordering::Relaxed), 0, "{name}: asked again");
        [0, 1, 2].map(|n| {
            let file = dir.path().join(format!("{name}_{n:04}.png"));
            bae_render::png_out::read_rgba8(&file).unwrap().2
        })
    };
    let ready = export("ready", 0);
    assert!(ready[0].iter().any(|v| *v != 0));
    assert_eq!(export("late", 4), ready);
}
