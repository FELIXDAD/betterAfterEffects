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
    let mut bytes = std::fs::read(&movie).unwrap();
    // First track in the fixture is video. Matrix starts at byte 40 in v0.
    let start = bytes.windows(4).position(|v| v == b"tkhd").unwrap() + 4;
    assert_eq!(bytes[start], 0);
    for (index, value) in [0i32, 1, 0, -1, 0, 0, 128, 0].iter().enumerate() {
        let at = start + 40 + index * 4;
        bytes[at..at + 4].copy_from_slice(&(value << 16).to_be_bytes());
    }
    std::fs::write(&path, bytes).unwrap();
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
