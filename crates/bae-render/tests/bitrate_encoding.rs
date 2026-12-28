//! Bitrate Encoding ▸ CBR on an encoder without a constant bit rate: the
//! movie is written all the same, and the report says that it is VBR.

#![cfg(feature = "media")]

use std::sync::Arc;

use bae_media::{
    CpuFrame, EncodeOutput, EncodeSettings, Encoder, EncoderFormat, MediaEncoders, MediaError,
    VideoCodec,
};
use bae_model::{FrameRate, Time};
use bae_render::export::{ExportFormat, ExportJob, ExportSettings, export_frames};
use bae_render::fixture::SceneBuilder;
use bae_render::{AnimEvaluator, NO_CONSTANT_BIT_RATE, RenderPurpose, RenderRequest, Renderer};

/// An H.264 encoder as on a computer whose encoder varies the rate
/// whatever it is asked.
struct Variable;

struct Movie {
    settings: EncodeSettings,
    frames: u64,
}

impl EncoderFormat for Variable {
    fn id(&self) -> &str {
        "variable"
    }

    fn supports(&self, settings: &EncodeSettings) -> bool {
        settings.codec == VideoCodec::H264
    }

    fn create(&self, settings: &EncodeSettings) -> Result<Box<dyn Encoder>, MediaError> {
        std::fs::write(&settings.path, []).map_err(|e| MediaError::io(&settings.path, e))?;
        Ok(Box::new(Movie {
            settings: EncodeSettings {
                constant_bit_rate: false,
                ..settings.clone()
            },
            frames: 0,
        }))
    }
}

impl Encoder for Movie {
    fn settings(&self) -> &EncodeSettings {
        &self.settings
    }

    fn push_frame(&mut self, _: &CpuFrame) -> Result<(), MediaError> {
        self.frames += 1;
        Ok(())
    }

    fn frames_written(&self) -> u64 {
        self.frames
    }

    fn finish(self: Box<Self>) -> Result<EncodeOutput, MediaError> {
        Ok(EncodeOutput {
            files: vec![self.settings.path.clone()],
            frames: self.frames,
            stats: Default::default(),
        })
    }

    fn abort(self: Box<Self>) {}
}

#[test]
fn a_movie_that_could_not_be_cbr_says_so() {
    let Some(gpu) = bae_gpu::testing::shared_context() else {
        return;
    };
    let rate = FrameRate::FPS_24;
    let mut scene = SceneBuilder::new();
    let comp = scene
        .comp("main", 64, 36, rate, Time::from_seconds(1.0))
        .unwrap();
    scene
        .solid_layer(&comp, "grey", [0.5, 0.5, 0.5, 1.0], [64, 36], [0.0, 0.0])
        .unwrap();
    let dir = tempfile::tempdir().unwrap();
    let times: Vec<_> = (0..2).map(|f| (Some(f), rate.frame_to_time(f))).collect();
    let mut renderer = Renderer::new(gpu);
    let encoders = MediaEncoders::from_formats([Arc::new(Variable) as Arc<dyn EncoderFormat>]);
    for constant in [true, false] {
        let mut settings = ExportSettings::new(ExportFormat::H264, dir.path().join("a.mp4"));
        settings.bit_rate = Some(4_000_000);
        settings.constant_bit_rate = constant;
        let report = export_frames(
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
                encoders: Some(&encoders),
                preview: None,
            },
            None,
            &mut |_| {},
        )
        .unwrap();
        assert_eq!(report.frames.len(), 2);
        // Asked for and not there: said. VBR asked for: nothing to say.
        assert_eq!(report.no_constant_bit_rate, constant);
        assert_eq!(
            report.warnings.iter().any(|w| w == NO_CONSTANT_BIT_RATE),
            constant,
            "{:?}",
            report.warnings
        );
    }
}
