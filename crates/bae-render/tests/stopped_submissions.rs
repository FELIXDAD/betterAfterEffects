//! Frames the system stopped the GPU on are drawn again, not written with a
//! part missing ([`bae_gpu::stopped_submissions`]).

#![cfg(feature = "media")]

use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

use bae_model::{FrameRate, PrimPath, Stage, Time, Value};
use bae_render::export::{ExportFormat, ExportJob, ExportSettings, export_frames};
use bae_render::source::{SourceProvider, SourceRequest};
use bae_render::{
    CompEvaluator, CustomContent, EncodeContext, GpuImage, IRect, LayerContent, LayerSource,
    RenderComp, RenderError, RenderLayer, RenderRequest, Renderer,
};

const RATE: FrameRate = FrameRate::FPS_30;

/// Colour bars, of which frame 2 loses the right half this many times.
struct Bars(Arc<AtomicU32>);

impl LayerSource for Bars {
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
        let mut request = *request;
        let less = |n: u32| n.checked_sub(1);
        if request.time == RATE.frame_to_time(2)
            && (self.0)
                .try_update(Ordering::Relaxed, Ordering::Relaxed, less)
                .is_ok()
        {
            request.roi = request.roi.intersect(&IRect::new(0, 0, 8, 16));
            bae_gpu::simulate_stopped_submission();
        }
        bae_render::bars::ColorBars::new([16, 16], None).render(ctx, &request)
    }
}

struct Provider(Arc<AtomicU32>);

impl SourceProvider for Provider {
    fn id(&self) -> &str {
        "test.bars"
    }

    fn source(&self, _: &CustomContent) -> Result<Arc<dyn LayerSource>, RenderError> {
        Ok(Arc::new(Bars(self.0.clone())))
    }
}

/// The bars on another colour each frame.
struct Shot;

impl CompEvaluator for Shot {
    fn evaluate(
        &mut self,
        _: &Stage,
        comp: &PrimPath,
        time: Time,
    ) -> Result<RenderComp, RenderError> {
        let mut c = RenderComp::new(comp.clone(), 24, 16);
        let layer = |name: &str, content| {
            let path = PrimPath::new(&format!("/comps/shot/layers/{name}")).unwrap();
            let mut layer = RenderLayer::new(path, content);
            layer.time = time;
            layer
        };
        c.layers = vec![
            layer(
                "bars",
                LayerContent::Custom(CustomContent {
                    provider: "test.bars".into(),
                    prim: PrimPath::new("/assets/bars").unwrap(),
                    size: Some([16, 16]),
                    hash: 1,
                    data: Arc::new(()),
                }),
            ),
            layer(
                "solid",
                LayerContent::Solid {
                    color: [RATE.time_to_frame(time) as f32 / 8.0, 0.5, 0.0, 1.0],
                    width: 24,
                    height: 16,
                },
            ),
        ];
        c.time = time;
        Ok(c)
    }

    fn attribute(&mut self, _: &Stage, _: &PrimPath, _: &str, _: Time) -> Option<Value> {
        None
    }
}

#[test]
fn an_export_draws_again_what_the_system_stopped() {
    let Some(gpu) = bae_gpu::testing::shared_context() else {
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let damaged = Arc::new(AtomicU32::new(0));
    let times: Vec<_> = (0..6).map(|f| (Some(f), RATE.frame_to_time(f))).collect();
    let export = |name: &str, damage: u32| {
        damaged.store(damage, Ordering::Relaxed);
        // One of its own: nothing drawn before is reused.
        let mut renderer = Renderer::new(gpu.clone());
        renderer
            .providers_mut()
            .register(Arc::new(Provider(damaged.clone())));
        export_frames(
            &mut renderer,
            &mut Shot,
            &ExportJob {
                stage: &Stage::new(),
                comp: &PrimPath::new("/comps/shot").unwrap(),
                times: &times,
                rate: RATE,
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
        )?;
        assert_eq!(damaged.load(Ordering::Relaxed), 0, "{name}");
        Ok::<_, RenderError>([0, 1, 2, 3, 4, 5].map(|n| {
            let file = dir.path().join(format!("{name}_{n:04}.png"));
            bae_render::png_out::read_rgba8(&file).unwrap().2
        }))
    };
    let whole = export("whole", 0).unwrap();
    assert!(whole.windows(2).all(|two| two[0] != two[1]));
    assert_eq!(export("again", 1).unwrap(), whole);
    assert_eq!(export("thrice", bae_gpu::DRAWN_AGAIN).unwrap(), whole);
    // Not for ever.
    let error = export("ever", u32::MAX).unwrap_err();
    assert!(
        matches!(error, RenderError::Gpu(bae_gpu::GpuError::Stopped)),
        "{error}"
    );
}
