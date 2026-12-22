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
    if path.extension().is_some_and(|e| e == "ape") {
        assert_eq!(reader.info().codec, "ape");
    }
    let samples = reader.read(0, 2048).unwrap();
    assert!(samples.samples.iter().any(|s| s.abs() > 0.01), "{path:?}");
}

#[test]
#[ignore = "uses the locally generated codec matrix and an offline component"]
fn component_decodes_video_seeks_and_sound() {
    check_samples(&[
        "4444.mov",
        "4444xq.mov",
        "anim.gif",
        "animation.mov",
        "av1.mkv",
        "avc422.mp4",
        "cfhd.mov",
        "dnxhd.mov",
        "dnxhr.mov",
        "hevc422.mov",
        "hq.mov",
        "intra.mxf",
        "libx264-420-10.mp4",
        "libx264-420-8.mp4",
        "libx264-422-8.mp4",
        "libx264-444-10.mp4",
        "libx264-444-8.mp4",
        "libx265-420-10.mp4",
        "libx265-420-8.mp4",
        "libx265-422-10.mp4",
        "libx265-422-8.mp4",
        "libx265-444-10.mp4",
        "libx265-444-8.mp4",
        "lt.mov",
        "mjpeg.avi",
        "mpeg.mts",
        "png.mov",
        "proxy.mov",
        "standard.mov",
        "tone.aac",
        "tone.aiff",
        "tone.flac",
        "tone.m4a",
        "tone.mp3",
        "tone.ogg",
        "tone.wav",
        "tone.wma",
        "vp9.webm",
        "windows.wmv",
    ]);
}

#[test]
#[ignore = "requires the additional decoder samples"]
fn component_decodes_additional_formats() {
    check_samples(&[
        "dvd.vob",
        "ffv1.mkv",
        "h263.avi",
        "hap.mov",
        "lossless.avi",
        "magicyuv.avi",
        "movie.mpg",
        "ntsc.dv",
        "pal.dv",
        "sorenson.flv",
        "theora.ogv",
        "tone-alaw.wav",
        "tone-dolby.ac3",
        "tone-float.caf",
        "tone-lossless.ape",
        "tone-mulaw.wav",
        "tone-narrow.amr",
        "tone-pcm.w64",
        "tone-surround.dts",
        "tone-wide.awb",
        "utvideo.avi",
    ]);
}

fn check_samples(names: &[&str]) {
    let root = samples();
    #[cfg(windows)]
    bae_media::media_foundation::set_hardware_decoding(false);
    let formats = MediaFormats::builtin();
    for &name in names {
        let path = root.join(name);
        assert!(path.is_file(), "missing decoder fixture {name}");
        if name.starts_with("tone.") || name.starts_with("tone-") {
            assert!(bae_media::audio::file_info(&path).is_some(), "{name}");
            check_audio(&path);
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
    }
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

#[test]
#[ignore = "requires generated samples; run with or without the component"]
fn movie_decoder_selection_at_open() {
    let root = PathBuf::from(std::env::var_os("BAE_DECODER_SAMPLES").unwrap());
    let formats = MediaFormats::builtin();
    for name in ["cfhd.mov", "dnxhd.mov", "dnxhr.mov", "av1.mkv", "anim.gif"] {
        let result = formats.open(&root.join(name), &OpenOptions::default());
        if !component::installed() && result.is_err() {
            assert!(
                matches!(result, Err(bae_media::MediaError::DecoderComponentRequired)),
                "{name}"
            );
            continue;
        }
        let mut source = result.unwrap_or_else(|e| panic!("{name}: {e}"));
        println!("{name} via {}", source.info().format);
        for index in [0, 1, 4, 0] {
            source
                .decode_cpu(&FrameRequest::new(index))
                .unwrap_or_else(|e| panic!("{name} frame {index}: {e}"));
        }
    }
}

#[test]
#[ignore = "requires generated 10-bit AVC samples and a decoder component on Windows"]
fn h264_high_depth_survives_import() {
    let root = PathBuf::from(std::env::var_os("BAE_DECODER_SAMPLES").unwrap());
    #[cfg(windows)]
    bae_media::media_foundation::set_hardware_decoding(false);
    let formats = MediaFormats::builtin();
    for name in ["libx264-420-10.mp4", "avc422.mp4", "libx264-444-10.mp4"] {
        let mut src = formats
            .open(&root.join(name), &OpenOptions::default())
            .unwrap();
        let info = src.info();
        assert_eq!(info.video.as_ref().unwrap().bit_depth, 10, "{name}");
        #[cfg(target_os = "macos")]
        assert_eq!(info.format, "avfoundation", "{name}");
        println!("{name} via {}", info.format);
        let frame = src.decode_cpu(&FrameRequest::new(0)).unwrap();
        assert!(
            matches!(
                frame.format,
                bae_media::PixelFormat::Rgba16 | bae_media::PixelFormat::Rgba16Float
            ),
            "{name} {:?}",
            frame.format
        );
    }
}

#[test]
#[ignore = "requires generated samples and an offline component"]
fn library_uses_movie_decoder_in_sequence_modes() {
    use bae_media::{FrameCache, MediaLibrary, SequenceMode};
    let path = samples().join("avc422.mp4");
    let library = MediaLibrary::new(
        MediaFormats::builtin(),
        std::sync::Arc::new(FrameCache::new(1 << 20)),
    );
    for sequence in [
        SequenceMode::Single,
        SequenceMode::Sequence,
        SequenceMode::Alphabetical,
    ] {
        let options = OpenOptions {
            sequence,
            ..Default::default()
        };
        let info = library.info(&path, &options).unwrap();
        assert_eq!(info.video.as_ref().unwrap().bit_depth, 10);
    }
}
