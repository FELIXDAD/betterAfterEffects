//! Preferences ▸ Output ▸ Segment Video-Only Movies At: a movie without sound
//! goes on in a new file once its file is full, named as AE 26.2 names them
//! (measured: `Seg.mov`, `Seg (2).mov` … `Seg (60).mov` for 60 frames of
//! 4 MB at a 1 MB limit; a frame is never split).

#![cfg(all(feature = "media", target_os = "macos"))]

use bae_model::{FrameRate, Time};
use bae_render::export::{ExportFormat, ExportJob, ExportSettings, export_frames};
use bae_render::fixture::SceneBuilder;
use bae_render::{AnimEvaluator, RenderPurpose, RenderRequest, Renderer};

#[test]
fn video_only_movies_split_at_the_size_limit() {
    let Some(gpu) = bae_gpu::testing::shared_context() else {
        return;
    };
    let rate = FrameRate::FPS_30;
    let mut scene = SceneBuilder::new();
    let comp = scene
        .comp("Seg", 1920, 1080, rate, Time::from_seconds(1.0))
        .unwrap();
    scene
        .solid_layer(&comp, "s", [0.3, 0.6, 0.9, 1.0], [1920, 1080], [0.0, 0.0])
        .unwrap();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("Seg.mov");
    let times: Vec<_> = (0..12).map(|f| (Some(f), rate.frame_to_time(f))).collect();
    let mut settings = ExportSettings::new(ExportFormat::ProRes4444, &path);
    settings.segment_bytes = Some(64 << 10);
    let mut renderer = Renderer::new(gpu);
    let out = export_frames(
        &mut renderer,
        &mut AnimEvaluator::new(None),
        &ExportJob {
            stage: scene.stage(),
            comp: &comp,
            times: &times,
            rate,
            request: &RenderRequest {
                purpose: RenderPurpose::Final,
                ..Default::default()
            },
            settings: &settings,
            encoders: None,
            preview: None,
        },
        None,
        &mut |_| {},
    )
    .unwrap();
    let mut names: Vec<String> = std::fs::read_dir(dir.path())
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort_by_key(|n| (n.len(), n.clone()));
    assert!(names.len() > 1, "not split: {names:?}");
    assert_eq!(names[0], "Seg.mov");
    assert_eq!(names[1], "Seg (2).mov");
    assert_eq!(out.stats.files, names.len());
    // Every frame is in exactly one of the files.
    let formats = bae_media::MediaFormats::builtin();
    let frames: u64 = names
        .iter()
        .map(|n| {
            let source = formats
                .open(&dir.path().join(n), &Default::default())
                .unwrap();
            source.info().video.as_ref().unwrap().frame_count.unwrap()
        })
        .sum();
    assert_eq!(frames, 12);
}
