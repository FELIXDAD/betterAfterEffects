//! An export never writes over a file its composition reads.

#![cfg(feature = "media")]

use std::path::Path;

use bae_model::{FrameRate, PrimPath, Value};
use bae_render::export::{ExportFormat, ExportJob, ExportSettings, export_frames};
use bae_render::fixture::{SceneBuilder, write_label_png};
use bae_render::{AnimEvaluator, RenderError, RenderRequest, Renderer};

const FPS: FrameRate = FrameRate::FPS_30;

#[test]
fn footage_of_the_composition_is_kept() {
    let Some(gpu) = bae_gpu::testing::shared_context() else {
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let at = |name: &str| dir.path().join(name);
    for name in ["still.png", "shot_0000.png", "shot_0001.png"] {
        write_label_png(&at(name), 16, 16, 0.3).unwrap();
    }
    let mut scene = SceneBuilder::new();
    let end = FPS.frame_to_time(2);
    let inner = scene.comp("inner", 16, 16, FPS, end).unwrap();
    let outer = scene.comp("outer", 16, 16, FPS, end).unwrap();
    let still = scene
        .footage_asset("still", &at("still.png"), None, Some([16, 16]))
        .unwrap();
    let shot = scene
        .footage_asset("shot", &at("shot_0000.png"), None, Some([16, 16]))
        .unwrap();
    for (attr, value) in [
        ("kind", Value::Enum("sequence".into())),
        ("frame_rate", Value::FrameRate(FPS)),
        ("sequence:pattern", Value::String("shot_####.png".into())),
    ] {
        scene.set(&shot, attr, value).unwrap();
    }
    scene
        .layer(&inner, "still", "footage", Some(&still))
        .unwrap();
    scene.layer(&inner, "shot", "footage", Some(&shot)).unwrap();
    scene
        .layer(&outer, "inner", "pre_comp", Some(&inner))
        .unwrap();

    let mut renderer = Renderer::new(gpu);
    let mut export = |comp: &PrimPath, frames: i64, name: &str| {
        let times: Vec<_> = (0..frames)
            .map(|f| (Some(f), FPS.frame_to_time(f)))
            .collect();
        export_frames(
            &mut renderer,
            &mut AnimEvaluator::new(None),
            &ExportJob {
                stage: scene.stage(),
                comp,
                times: &times,
                rate: FPS,
                request: &RenderRequest::default(),
                settings: &ExportSettings::new(ExportFormat::Png, at(name)),
                encoders: None,
                preview: None,
            },
            None,
            &mut |_| {},
        )
    };
    let read = |name: &str| std::fs::read(at(name)).unwrap();
    let before = ["still.png", "shot_0000.png", "shot_0001.png"].map(read);
    // The still and the sequence, directly and through a nested comp; also a
    // number the sequence does not have yet.
    for (comp, frames, name) in [
        (&inner, 1, "still.png"),
        (&outer, 1, "still.png"),
        (&inner, 2, "shot_####.png"),
        (&outer, 2, "shot_[####].png"),
        (&outer, 1, "shot_0007.png"),
    ] {
        match export(comp, frames, name) {
            Err(RenderError::OutputIsSource { path }) => {
                assert_eq!(path.parent(), Some(dir.path()), "{name}");
            }
            other => panic!("{name}: {:?}", other.map(|r| r.stats.files)),
        }
    }
    assert_eq!(
        before,
        ["still.png", "shot_0000.png", "shot_0001.png"].map(read)
    );
    assert!(!Path::new(&at("shot_0007.png")).exists());
    // Names next to them are fine, also over an earlier export.
    for _ in 0..2 {
        assert_eq!(export(&outer, 2, "shot2_####.png").unwrap().stats.files, 2);
        assert_eq!(export(&outer, 1, "still2.png").unwrap().stats.files, 1);
    }
}
