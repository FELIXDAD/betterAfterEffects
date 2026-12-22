//! Synthetic media only. Point BAE_DECODER_SAMPLES at the directory made by
//! tools/media/generate-decoder-samples.py. Install the component in a private
//! BAE_HOME first. These tests do not download anything.
use bae_media::{AudioSource, FileAudio, FrameRequest, MediaFormats, OpenOptions, component};
use std::path::{Path, PathBuf};

fn samples() -> PathBuf {
    assert!(
        component::installed(),
        "Install the optional decoder in the test data directory"
    );
    std::env::var_os("BAE_DECODER_SAMPLES")
        .expect("Set BAE_DECODER_SAMPLES")
        .into()
}

fn check_audio(path: &Path) {
    let mut reader = FileAudio::open(path).unwrap();
    let samples = reader.read(0, 2048).unwrap();
    assert!(samples.samples.iter().any(|s| s.abs() > 0.01), "{path:?}");
}

#[test]
#[ignore = "uses the locally generated codec matrix and an offline component"]
fn component_decodes_video_seeks_and_sound() {
    let root = samples();
    #[cfg(windows)]
    bae_media::media_foundation::set_hardware_decoding(false);
    let formats = MediaFormats::builtin();
    let (mut pictures, mut sounds) = (0, 0);
    for file in std::fs::read_dir(root).unwrap() {
        let path = file.unwrap().path();
        let name = path.file_name().unwrap().to_str().unwrap();
        if name.starts_with("tone.") {
            check_audio(&path);
            sounds += 1;
            continue;
        }
        let mut source = formats
            .open(&path, &OpenOptions::default())
            .unwrap_or_else(|e| panic!("{name}: {e}"));
        let info = source.info();
        let video = info.video.as_ref().unwrap();
        let size = (video.width, video.height);
        let tracks = match name {
            "hq.mov" | "4444.mov" | "4444xq.mov" | "hevc422.mov" => 2,
            "vp9.webm" | "av1.mkv" => 1,
            _ => 0,
        };
        if tracks != 0 {
            assert_eq!(info.audio.len(), tracks, "{name}");
            check_audio(&path);
        }
        println!(
            "{name} {} {}-bit {}",
            info.format, video.bit_depth, video.codec
        );
        let mut original = None;
        for index in [0, 1, 4, 0] {
            let frame = source
                .decode_cpu(&FrameRequest::new(index))
                .unwrap_or_else(|e| panic!("{name} frame {index}: {e}"));
            assert_eq!((frame.width, frame.height), size);
            assert!(frame.data.iter().any(|v| *v != 0));
            if index == 0
                && let Some(first) = original.replace(frame.data)
            {
                assert!(first == *original.as_ref().unwrap(), "seek changed {name}");
            }
        }
        pictures += 1;
    }
    assert_eq!((pictures, sounds), (31, 8));
}

#[test]
#[ignore = "requires a GPU and the generated decoder samples"]
fn decoder_planes_match_cpu() {
    let root = samples();
    let ctx = bae_gpu::testing::shared_context().unwrap();
    let media = bae_media::MediaGpu::new(ctx);
    for name in [
        "avc422.mp4",
        "hevc422.mov",
        "libx264-444-10.mp4",
        "libx264-422-8.mp4",
        "libx265-420-10.mp4",
        "vp9.webm",
    ] {
        let mut src = MediaFormats::builtin()
            .open(&root.join(name), &OpenOptions::default())
            .unwrap();
        let request = FrameRequest::new(0);
        let rgb = src.decode_cpu(&request).unwrap();
        let frame = src.decode_gpu(&request, &media).unwrap();
        let image = media.read_back(&frame).unwrap();
        let mut peak = 0f32;
        for y in 0..rgb.height {
            for x in 0..rgb.width {
                let a = rgb.pixel_f32(x, y);
                let b = image.pixel_f32(x, y);
                for k in 0..4 {
                    peak = peak.max((a[k] - b[k]).abs());
                }
            }
        }
        assert!(peak < 0.003, "{name} max error {peak}");
    }
}
