//! An image sequence shows the frames its project recorded, whatever files
//! are in the folder now (AE 26.2.1).

#![cfg(feature = "media")]

use bae_gpu::transfer::ImageData;
use bae_gpu::wgpu::TextureFormat;
use bae_model::{FrameRate, Value};
use bae_render::fixture::SceneBuilder;
use bae_render::{AnimEvaluator, CompEvaluator, OutputAlpha, RenderRequest, Renderer};

const FPS: FrameRate = FrameRate::FPS_30;

#[test]
fn a_sequence_is_the_frames_the_project_recorded() {
    let Some(gpu) = bae_gpu::testing::shared_context() else {
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let file = |n: u8| dir.path().join(format!("s_{n:04}.png"));
    // Frame n is n × 25 red.
    let write = |n: u8| {
        let image = ImageData {
            width: 2,
            height: 2,
            format: TextureFormat::Rgba8Unorm,
            bytes_per_row: 8,
            data: [n * 25, 0, 0, 255].repeat(4),
        };
        bae_render::png_out::write_rgba8(&file(n), &image).unwrap();
    };
    (3..=6).for_each(write);
    let mut scene = SceneBuilder::new();
    let end = FPS.frame_to_time(4);
    let comp = scene.comp("main", 2, 2, FPS, end).unwrap();
    let asset = scene
        .footage_asset("s", &file(3), None, Some([2, 2]))
        .unwrap();
    for (attr, value) in [
        ("kind", Value::Enum("sequence".into())),
        ("frame_rate", Value::FrameRate(FPS)),
        ("duration", Value::Time(end)),
        ("sequence:first_frame", Value::Int(3)),
        ("sequence:pattern", Value::String("s_####.png".into())),
    ] {
        scene.set(&asset, attr, value).unwrap();
    }
    scene.layer(&comp, "s", "footage", Some(&asset)).unwrap();
    let shown = |what: &str| -> Vec<u8> {
        let mut renderer = Renderer::new(gpu.clone());
        let frames = (0..4).map(|f| {
            let time = FPS.frame_to_time(f);
            let frame = AnimEvaluator::new(None).evaluate(scene.stage(), &comp, time);
            let image = renderer.render_frame(&frame.unwrap(), &RenderRequest::default());
            let image = image.unwrap_or_else(|e| panic!("{what}: {e}"));
            assert!(image.warnings.is_empty(), "{what}: {:?}", image.warnings);
            renderer
                .read_rgba8(&image, OutputAlpha::Straight)
                .unwrap()
                .data[0]
                / 25
        });
        frames.collect()
    };
    assert_eq!(shown("as it was"), [3, 4, 5, 6]);
    [1, 2, 7, 8].into_iter().for_each(write);
    assert_eq!(shown("files before and after"), [3, 4, 5, 6]);
}
