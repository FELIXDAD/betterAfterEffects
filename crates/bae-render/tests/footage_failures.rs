//! Footage drawn as colour bars because it could not be read says so
//! ([`footage_failed`]): the rendered frame lists the file, the layer and
//! why, and only that frame; an export sums it up by file with the frames.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use bae_model::{PrimPath, Time};
use bae_render::footage::footage_failed;
use bae_render::source::{SourceProvider, SourceRequest};
use bae_render::{
    CustomContent, EncodeContext, GpuImage, LayerContent, LayerSource, RenderComp, RenderError,
    RenderLayer, RenderRequest, Renderer, RendererConfig,
};

/// A movie whose decoder fails on some frames: colour bars then, and the
/// failure noted (as `FootageSource` does).
struct Flaky {
    fail: Arc<AtomicBool>,
}

impl LayerSource for Flaky {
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
        if self.fail.load(Ordering::Relaxed) {
            footage_failed(
                "/Volumes/shoot/A001.mov",
                "CopyDecodedFrame failed (0x80004005)",
            );
        }
        bae_render::bars::ColorBars::new([16, 16], None).render(ctx, request)
    }
}

struct Movies(Arc<AtomicBool>);

impl SourceProvider for Movies {
    fn id(&self) -> &str {
        "test.movie"
    }

    fn source(&self, _: &CustomContent) -> Result<Arc<dyn LayerSource>, RenderError> {
        Ok(Arc::new(Flaky {
            fail: self.0.clone(),
        }))
    }
}

fn p(s: &str) -> PrimPath {
    PrimPath::new(s).unwrap()
}

fn comp(t: i64) -> RenderComp {
    let layer = RenderLayer::new(
        p("/comps/shot/layers/clip"),
        LayerContent::Custom(CustomContent {
            provider: "test.movie".into(),
            prim: p("/assets/clip"),
            size: Some([16, 16]),
            hash: 1,
            data: Arc::new(()),
        }),
    );
    let mut c = RenderComp::new(p("/comps/shot"), 16, 16);
    c.layers = vec![layer];
    c.time = Time::from_flicks(t);
    c
}

#[test]
fn a_frame_lists_the_footage_drawn_as_bars() {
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
    r.providers_mut().register(Arc::new(Movies(fail.clone())));
    let frame = r.render_frame(&comp(0), &RenderRequest::default()).unwrap();
    assert_eq!(
        frame.footage_failures.len(),
        1,
        "{:?}",
        frame.footage_failures
    );
    let f = &frame.footage_failures[0];
    assert_eq!(f.file, "/Volumes/shoot/A001.mov");
    assert_eq!(f.layer, Some(p("/comps/shot/layers/clip")));
    assert_eq!(f.message, "CopyDecodedFrame failed (0x80004005)");
    // The next frame decodes: nothing carried over.
    fail.store(false, Ordering::Relaxed);
    let frame = r.render_frame(&comp(1), &RenderRequest::default()).unwrap();
    assert!(frame.footage_failures.is_empty());
}

/// A file that cannot be opened at all (a missing codec, a damaged movie):
/// the same, named by the layer it was drawn for.
#[cfg(feature = "media")]
#[test]
fn an_unreadable_file_is_listed_with_its_layer() {
    let Some(gpu) = bae_gpu::testing::shared_context() else {
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("damaged.mov");
    std::fs::write(&file, b"not a movie at all").unwrap();
    let mut r = Renderer::with_config(
        gpu,
        RendererConfig {
            frame_cache_bytes: 0,
            layer_cache: false,
            ..RendererConfig::default()
        },
    );
    let mut c = RenderComp::new(p("/comps/shot"), 16, 16);
    c.layers = vec![RenderLayer::new(
        p("/comps/shot/layers/clip"),
        LayerContent::Footage(bae_render::FootageRef {
            asset: p("/assets/damaged"),
            name: "damaged.mov".into(),
            psd_layer: None,
            file_revision: 0,
            file: Some(file.clone()),
            size: Some([16, 16]),
            alphabetical: false,
            source_time: Time::ZERO,
            sequence: None,
            blend: None,
            proxy_of: None,
            color: Default::default(),
        }),
    )];
    let frame = r.render_frame(&c, &RenderRequest::default()).unwrap();
    assert_eq!(
        frame.footage_failures.len(),
        1,
        "{:?}",
        frame.footage_failures
    );
    let f = &frame.footage_failures[0];
    assert_eq!(f.file, file.display().to_string());
    assert_eq!(f.layer, Some(p("/comps/shot/layers/clip")));
    assert!(!f.message.is_empty());
}

/// The export's warning names the file, the layers, the frames (runs as
/// ranges) and why.
#[test]
fn a_failed_footage_warning_names_the_file_layers_and_frames() {
    let f = bae_render::FailedFootage {
        file: "/Volumes/shoot/A001.mov".into(),
        layers: vec![p("/comps/shot/layers/clip")],
        message: "CopyDecodedFrame failed (0x80004005)".into(),
        frames: vec![0, 1, 2, 15],
    };
    assert_eq!(
        f.warning(),
        "footage “/Volumes/shoot/A001.mov” (layer /comps/shot/layers/clip) could not be read \
         on frames 0–2, 15 and colour bars were drawn: CopyDecodedFrame failed (0x80004005)"
    );
}

/// A placeholder larger than a texture can be, and one a damaged project
/// claims: bars all the same, with nothing like that much memory.
#[test]
fn bars_of_any_size_are_drawn() {
    let Some(gpu) = bae_gpu::testing::shared_context() else {
        return;
    };
    struct Large([u32; 2]);
    impl SourceProvider for Large {
        fn id(&self) -> &str {
            "test.movie"
        }
        fn source(&self, _: &CustomContent) -> Result<Arc<dyn LayerSource>, RenderError> {
            Ok(Arc::new(bae_render::bars::ColorBars::new(self.0, None)))
        }
    }
    for size in [[20_000, 40], [9000, 9000], [u32::MAX, u32::MAX]] {
        let mut r = Renderer::new(gpu.clone());
        r.providers_mut().register(Arc::new(Large(size)));
        let mut c = comp(0);
        if let LayerContent::Custom(content) = &mut c.layers[0].content {
            content.size = Some(size);
        }
        let frame = r.render_frame(&c, &RenderRequest::default()).unwrap();
        let pixels = r
            .read_rgba8(&frame, bae_render::OutputAlpha::Straight)
            .unwrap();
        if size[0] == u32::MAX {
            continue;
        }
        // Inside the first bar, light grey.
        let at = (6 * pixels.width as usize + 6) * 4;
        assert_eq!(pixels.data[at..at + 4], [204, 204, 204, 255], "{size:?}");
    }
}
