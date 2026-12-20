//! Compare one ordered, uncached export with and without frame lookahead.
use bae_model::{FrameRate, Time};
use bae_render::export::{ExportFormat, ExportJob, ExportSettings, export_frames};
use bae_render::fixture::SceneBuilder;
use bae_render::{AnimEvaluator, RenderPurpose, RenderRequest, Renderer};

#[test]
fn independent_frame_evaluation_keeps_pixels_and_order() {
    let Some(gpu) = bae_gpu::testing::shared_context() else {
        return;
    };
    let rate = FrameRate::FPS_60;
    let mut scene = SceneBuilder::new();
    let comp = scene
        .comp("Many", 256, 128, rate, Time::from_seconds(3.))
        .unwrap();
    for i in 0..200 {
        let layer = scene
            .solid_layer(
                &comp,
                &format!("s{i}"),
                [0.8, 0.45, 0.2, 1.],
                [7, 9],
                [(i % 20) as f64 * 12., (i / 20) as f64 * 12.],
            )
            .unwrap();
        scene
            .expression(&layer, "transform:rotation", "time * 301 + 13")
            .unwrap();
        scene
            .expression(&layer, "transform:opacity", "25 + time * 30")
            .unwrap();
    }
    let times: Vec<_> = (0..7).map(|f| (Some(f), rate.frame_to_time(f))).collect();
    let render = |depth| {
        let dir = tempfile::tempdir().unwrap();
        let mut settings = ExportSettings::new(ExportFormat::Png, dir.path().join("out-####.png"));
        settings.frames_in_flight = depth;
        let job = ExportJob {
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
        };
        let mut order = Vec::new();
        let report = export_frames(
            &mut Renderer::new(gpu.clone()),
            &mut AnimEvaluator::new(None),
            &job,
            None,
            &mut |frame| order.push(frame.time),
        )
        .unwrap();
        assert!(report.warnings.is_empty(), "{:?}", report.warnings);
        assert_eq!(order, times.iter().map(|row| row.1).collect::<Vec<_>>());
        let mut files: Vec<_> = std::fs::read_dir(dir.path())
            .unwrap()
            .map(|f| f.unwrap().path())
            .collect();
        files.sort();
        assert_eq!(files.len(), times.len());
        files
            .iter()
            .map(|f| bae_render::png_out::read_rgba8(f).unwrap().2)
            .collect::<Vec<_>>()
    };
    let reference = render(1);
    let parallel = render(3);
    assert!(reference[0] != reference[6]);
    for (i, (a, b)) in reference.iter().zip(parallel).enumerate() {
        assert!(a == &b, "frame {i} differs");
    }
}
