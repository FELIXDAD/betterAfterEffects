//! The same encoded frame must be presented in display coordinates on both paths.
#![cfg(any(windows, target_vendor = "apple"))]
mod common;

use bae_media::{CpuFrame, FrameRequest, MediaFormats, MediaGpu, OpenOptions};

fn check_rotation(original: &CpuFrame, display: &CpuFrame) {
    assert_eq!(
        (display.width, display.height),
        (original.height, original.width)
    );
    for y in 0..display.height {
        for x in 0..display.width {
            assert_eq!(
                display.pixel_f32(x, y),
                original.pixel_f32(y, original.height - 1 - x)
            );
        }
    }
}

#[test]
fn track_orientation_on_cpu_and_gpu() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("quarter-turn.mp4");
    let movie =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/h264-192x128.mp4");
    write_matrix(&movie, &path, [0, 1, 0, -1, 0, 0, 128, 0]);
    let formats = MediaFormats::builtin();
    let mut original = formats.open(&movie, &OpenOptions::default()).unwrap();
    let mut display = formats.open(&path, &OpenOptions::default()).unwrap();
    let info = display.info().video.as_ref().unwrap();
    assert_eq!((info.width, info.height), (128, 192));
    let mut request = FrameRequest::new(1);
    check_rotation(
        &original.decode_cpu(&request).unwrap(),
        &display.decode_cpu(&request).unwrap(),
    );
    let Some(ctx) = common::gpu() else { return };
    let gpu = MediaGpu::new(ctx);
    for scale in [1, 2] {
        request.downscale = scale;
        let a = original.decode_gpu(&request, &gpu).unwrap();
        let b = display.decode_gpu(&request, &gpu).unwrap();
        check_rotation(&gpu.read_back(&a).unwrap(), &gpu.read_back(&b).unwrap());
    }
}

#[test]
fn hevc_upside_down_track() {
    let path =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/hevc-192x128.mp4");
    let formats = MediaFormats::builtin();
    let mut source = match formats.open(&path, &OpenOptions::default()) {
        Ok(source) => source,
        Err(bae_media::MediaError::HevcDecoderUnavailable) => return,
        Err(error) => panic!("{error}"),
    };
    let mut bytes = std::fs::read(&path).unwrap();
    let start = bytes.windows(4).position(|v| v == b"tkhd").unwrap() + 4;
    assert_eq!(bytes[start], 0);
    for at in [start + 40, start + 56] {
        bytes[at..at + 4].copy_from_slice(&(-65536_i32).to_be_bytes());
    }
    let dir = tempfile::tempdir().unwrap();
    let rotated = dir.path().join("half-turn.mp4");
    std::fs::write(&rotated, bytes).unwrap();
    let mut dst = formats.open(&rotated, &OpenOptions::default()).unwrap();
    let req = FrameRequest::new(1);
    let a = source.decode_cpu(&req).unwrap();
    let b = dst.decode_cpu(&req).unwrap();
    assert_ne!(a.data, b.data);
    let stride = a.format.bytes_per_pixel() as usize;
    assert!(
        a.data
            .chunks_exact(stride)
            .rev()
            .eq(b.data.chunks_exact(stride))
    );
}

fn write_matrix(movie: &std::path::Path, path: &std::path::Path, matrix: [i32; 8]) {
    let mut bytes = std::fs::read(movie).unwrap();
    // First track in the fixture is video. Matrix starts at byte 40 in v0.
    let start = bytes.windows(4).position(|v| v == b"tkhd").unwrap() + 4;
    assert_eq!(bytes[start], 0);
    for (index, value) in matrix.iter().enumerate() {
        let at = start + 40 + index * 4;
        bytes[at..at + 4].copy_from_slice(&(value << 16).to_be_bytes());
    }
    std::fs::write(path, bytes).unwrap();
}

#[test]
fn movie_trims_keep_track_orientation() {
    use bae_media::{Time, TimeRange, TrimMode, TrimRequest};
    let dir = tempfile::tempdir().unwrap();
    let original =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/h264-192x128.mp4");
    let formats = MediaFormats::builtin();
    for (degrees, matrix) in [
        (90, [0, 1, 0, -1, 0, 0, 128, 0]),
        (180, [-1, 0, 0, 0, -1, 0, 192, 128]),
    ] {
        let source = dir.path().join(format!("in-{degrees}.mp4"));
        write_matrix(&original, &source, matrix);
        let mut input = formats.open(&source, &OpenOptions::default()).unwrap();
        let video = input.info().video.clone().unwrap();
        let trimmer = bae_media::builtin_trimmers()
            .into_iter()
            .find(|t| t.supports(input.info()))
            .unwrap();
        let rate = video.frame_rate.unwrap();
        for mode in [TrimMode::Passthrough, TrimMode::Reencode] {
            let ext = if cfg!(target_vendor = "apple") && mode == TrimMode::Reencode {
                "mov"
            } else {
                "mp4"
            };
            let output = dir.path().join(format!("out-{degrees}-{mode:?}.{ext}"));
            let result = trimmer
                .trim(&TrimRequest {
                    source: source.clone(),
                    output: output.clone(),
                    mode,
                    handles: Time::from_flicks(0),
                    range: TimeRange::new(rate.frame_to_time(20), rate.frame_to_time(30)),
                    reencode_codec: None,
                })
                .unwrap();
            let mut clip = formats.open(&output, &OpenOptions::default()).unwrap();
            let v = clip.info().video.as_ref().unwrap();
            assert_eq!(
                (v.width, v.height, v.pixel_aspect),
                (video.width, video.height, video.pixel_aspect)
            );
            for index in [0, 2] {
                let a = input
                    .decode_cpu(&FrameRequest::new(result.first_frame + index))
                    .unwrap();
                let b = clip.decode_cpu(&FrameRequest::new(index)).unwrap();
                assert_eq!((a.width, a.height), (b.width, b.height));
                // Re-encoding can change RGB codes. Compare each pixel in
                // display coordinates, allowing quantization only on that path.
                let mut error = 0.0;
                for y in 0..a.height {
                    for x in 0..a.width {
                        let left = a.pixel_f32(x, y);
                        let right = b.pixel_f32(x, y);
                        for c in 0..3 {
                            error += (left[c] - right[c]).abs();
                        }
                    }
                }
                let mean = error / (a.width * a.height * 3) as f32;
                if result.passthrough {
                    assert_eq!(mean, 0.0)
                } else {
                    assert!(mean < 0.025, "{degrees} frame {index} mean {mean}")
                }
            }
        }
    }
}
