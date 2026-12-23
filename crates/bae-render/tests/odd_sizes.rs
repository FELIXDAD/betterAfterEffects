//! Compositions with an odd width or height export as movies: ProRes and
//! Animation at their size, H.264 and HEVC (even sizes only) without the last
//! column or row, as AE's.

#![cfg(all(feature = "media", target_os = "macos"))]

use bae_model::{FrameRate, Time};
use bae_render::export::{ExportFormat, ExportJob, ExportSettings, export_frames};
use bae_render::fixture::SceneBuilder;
use bae_render::{AnimEvaluator, RenderPurpose, RenderRequest, Renderer};

const SIZE: [u32; 2] = [161, 91];

#[test]
fn movies_of_odd_sizes() {
    let Some(gpu) = bae_gpu::testing::shared_context() else {
        return;
    };
    let rate = FrameRate::FPS_24;
    let mut scene = SceneBuilder::new();
    let comp = scene
        .comp("Odd", SIZE[0], SIZE[1], rate, Time::from_seconds(1.0))
        .unwrap();
    // Grey, but for a white border at the right and bottom edges
    // (the first layer is on top).
    let [w, h] = SIZE;
    scene
        .solid_layer(
            &comp,
            "grey",
            [0.5, 0.5, 0.5, 1.0],
            [w - 9, h - 9],
            [0.0, 0.0],
        )
        .unwrap();
    scene
        .solid_layer(&comp, "white", [1.0; 4], SIZE, [0.0, 0.0])
        .unwrap();
    let dir = tempfile::tempdir().unwrap();
    let times: Vec<_> = (0..3).map(|f| (Some(f), rate.frame_to_time(f))).collect();
    let mut renderer = Renderer::new(gpu);
    let formats = bae_media::MediaFormats::builtin();
    for (format, size) in [
        (ExportFormat::ProRes422, SIZE),
        (ExportFormat::ProRes, SIZE),
        (ExportFormat::ProRes4444, SIZE),
        (ExportFormat::QuickTimeAnimation, SIZE),
        (ExportFormat::H264, [160, 90]),
        (ExportFormat::QuickTimeHevc, [160, 90]),
    ] {
        let name = format.name();
        let path = dir.path().join(format!("{name}.{}", format.extension()));
        export_frames(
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
                settings: &ExportSettings::new(format, &path),
                encoders: None,
                preview: None,
            },
            None,
            &mut |_| {},
        )
        .unwrap_or_else(|e| panic!("{name}: {e}"));
        let mut source = formats.open(&path, &Default::default()).unwrap();
        let video = source.info().video.clone().unwrap();
        assert_eq!([video.width, video.height], size, "{name}");
        assert_eq!(video.frame_count, Some(3), "{name}");
        let frame = source.decode_cpu(&bae_media::FrameRequest::new(2)).unwrap();
        // The border's outer pixels are there, and the picture is in place.
        for (x, y, white) in [
            (size[0] - 1, 5, true),
            (5, size[1] - 1, true),
            (size[0] - 1, size[1] - 1, true),
            (0, 0, false),
            (w - 13, h - 13, false),
        ] {
            let [r, ..] = frame.pixel_f32(x, y);
            let want = if white { 1.0 } else { 0.5 };
            assert!((r - want).abs() < 0.04, "{name} at {x},{y}: {r}");
        }
    }
}

#[test]
fn only_codecs_that_need_it_lose_a_column() {
    let size = |format, rendered| {
        ExportSettings::new(format, "a")
            .final_size(rendered)
            .unwrap()
    };
    assert_eq!(size(ExportFormat::H264, [641, 359]), [640, 358]);
    assert_eq!(size(ExportFormat::H264, [640, 359]), [640, 358]);
    assert_eq!(size(ExportFormat::Hevc, [1080, 1350]), [1080, 1350]);
    assert_eq!(size(ExportFormat::ProRes, [641, 359]), [641, 359]);
    let mut cropped = ExportSettings::new(ExportFormat::QuickTimeH264, "a.mov");
    cropped.crop = [1, 0, 0, 0];
    assert_eq!(cropped.final_size([640, 360]), Some([640, 358]));
}
