//! An export has the footage of its coming frames ready before it draws them.

#![cfg(feature = "media")]

use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use bae_media::{FrameCache, FrameRequest, MediaFormats, MediaLibrary, OpenOptions};
use bae_model::{FrameRate, PrimPath, Value};
use bae_render::export::{ExportFormat, ExportJob, ExportSettings, export_frames};
use bae_render::fixture::{SceneBuilder, write_label_png};
use bae_render::{
    AnimEvaluator, CompEvaluator, ExportedFrame, LayerContent, RenderRequest, Renderer, Resolution,
};

const FPS: FrameRate = FrameRate::FPS_30;

fn export(
    renderer: &mut Renderer,
    scene: &SceneBuilder,
    comp: &PrimPath,
    (format, path): (ExportFormat, &Path),
    frames: std::ops::Range<i64>,
    request: &RenderRequest,
    on_frame: &mut dyn FnMut(&ExportedFrame),
) {
    let times: Vec<_> = frames.map(|f| (Some(f), FPS.frame_to_time(f))).collect();
    let job = ExportJob {
        stage: scene.stage(),
        comp,
        times: &times,
        rate: FPS,
        request,
        settings: &ExportSettings::new(format, path),
        encoders: None,
        preview: None,
    };
    let mut evaluator = AnimEvaluator::new(None);
    let report = export_frames(renderer, &mut evaluator, &job, None, on_frame).unwrap();
    assert!(report.warnings.is_empty(), "{:?}", report.warnings);
}

#[test]
fn pictures_and_movies_are_decoded_before_their_first_frame() {
    let Some(gpu) = bae_gpu::testing::shared_context() else {
        return;
    };
    // (Frames are not evaluated ahead with one core for it.)
    if std::thread::available_parallelism().map_or(1, usize::from) < 3 {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let at = |name: &str| dir.path().join(name);
    let mut scene = SceneBuilder::new();
    let end = FPS.frame_to_time(30);
    let shot = scene.comp("shot", 64, 48, FPS, end).unwrap();
    scene
        .solid_layer(&shot, "square", [0.9, 0.2, 0.1, 1.0], [20, 20], [4.0, 4.0])
        .unwrap();
    let (still, movie) = (at("still.png"), at("movie.mov"));
    write_label_png(&still, 32, 32, 0.4).unwrap();
    let format = ExportFormat::QuickTimeAnimation;
    export(
        &mut Renderer::new(gpu.clone()),
        &scene,
        &shot,
        (format, &movie),
        0..12,
        &RenderRequest::default(),
        &mut |_| {},
    );

    // The picture shows from frame 10 on, the movie, cut by 3 frames, from 11 on: in a
    // comp that is a layer itself.
    let main = scene.comp("main", 64, 48, FPS, end).unwrap();
    let time = |frame| Value::Time(FPS.frame_to_time(frame));
    let layer = scene.layer(&main, "pre", "pre_comp", None).unwrap();
    let inner = scene.comp("inner", 64, 48, FPS, end).unwrap();
    scene
        .set(&layer, "source", Value::PrimRef(inner.clone()))
        .unwrap();
    for (name, file, start, shows) in [("still", &still, 0, 10), ("movie", &movie, 8, 11)] {
        let asset = scene.footage_asset(name, file, None, None).unwrap();
        let layer = scene.layer(&inner, name, "footage", Some(&asset)).unwrap();
        scene.set(&layer, "start_time", time(start)).unwrap();
        scene.set(&layer, "in_point", time(shows)).unwrap();
    }

    // The files as the renderer hears of them.
    let shown = AnimEvaluator::new(None)
        .evaluate(scene.stage(), &main, FPS.frame_to_time(12))
        .unwrap();
    let LayerContent::Comp(inner) = &shown.layers[0].content else {
        panic!("a comp");
    };
    let [still, movie] = [0, 1].map(|i| match &inner.layers[i].content {
        LayerContent::Footage(footage) => footage.file.clone().unwrap(),
        other => panic!("{other:?}"),
    });

    for resolution in [Resolution::Full, Resolution::Half] {
        let library = Arc::new(MediaLibrary::new(
            MediaFormats::builtin(),
            Arc::new(FrameCache::new(256 << 20)),
        ));
        let mut renderer = Renderer::new(gpu.clone());
        renderer.set_media_library(library.clone());
        let request = RenderRequest {
            resolution,
            ..RenderRequest::default()
        };
        let decoded = |path: &Path, frame: i64, request: FrameRequest| {
            let (options, time) = (OpenOptions::default(), FPS.frame_to_time(frame));
            library.is_decoded(path, &options, &request, time)
        };
        let compact = FrameRequest {
            compact: true,
            ..FrameRequest::new(0)
        };
        let moving = FrameRequest {
            downscale: resolution.factor() as u8,
            ..FrameRequest::new(0)
        };
        let mut looked = false;
        export(
            &mut renderer,
            &scene,
            &main,
            (ExportFormat::Png, &at("out_####.png")),
            0..20,
            &request,
            // Frame 1 is written: nothing after 5 is drawn while this waits.
            &mut |frame| {
                if frame.index != 1 {
                    return;
                }
                looked = true;
                let started = Instant::now();
                let ready = || (decoded(&still, 0, compact), decoded(&movie, 3, moving));
                while ready() != (true, true) {
                    assert!(
                        started.elapsed() < Duration::from_secs(20),
                        "picture and movie are ready: {:?} at {resolution:?}; {:?}",
                        ready(),
                        library.cache().stats()
                    );
                    std::thread::sleep(Duration::from_millis(5));
                }
                assert!(
                    !decoded(&movie, 0, moving),
                    "it begins with its fourth frame"
                );
            },
        );
        assert!(looked);
        // One decoder for it, that read on.
        assert_eq!(library.decoder_count(&movie, &OpenOptions::default()), 1);
        // Nothing was decoded another way than it was drawn: the picture and nine frames.
        assert_eq!(library.cache().stats().frames, 10, "at {resolution:?}");
        for frame in 3..12 {
            assert!(decoded(&movie, frame, moving), "{frame} at {resolution:?}");
        }
    }
}
