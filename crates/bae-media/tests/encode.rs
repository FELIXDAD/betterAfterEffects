//! macOS movie encoding (AVAssetWriter / VideoToolbox), checked by decoding
//! the result with the AVFoundation decoder: frame order, codec, alpha, bit
//! depth, color tags, pixel aspect.

#![cfg(target_vendor = "apple")]

mod common;

use bae_media::{
    AlphaMode, ColorInfo, ColorPrimaries, CpuFrame, EncodeSettings, FrameRate, FrameRequest,
    MediaEncoders, MediaFormats, MediaSource, OpenOptions, PixelAspect, PixelFormat, ProResProfile,
    TransferFunction, VideoCodec,
};
use common::movie::{ALPHA, OPAQUE, code_pixel, descriptions, frame_of};

const W: u32 = 128;
const H: u32 = 64;

/// Frame `n` as bar code; `alpha` decides whether the 50 % alpha counts.
fn coded_frame(n: u32, alpha: AlphaMode) -> CpuFrame {
    let mut data = Vec::with_capacity((W * H * 4) as usize);
    for _y in 0..H {
        for x in 0..W {
            data.extend_from_slice(&code_pixel(n, x, W));
        }
    }
    CpuFrame {
        width: W,
        height: H,
        format: PixelFormat::Rgba8,
        data,
        alpha,
        color: ColorInfo::srgb(),
        pixel_aspect: PixelAspect::SQUARE,
    }
}

fn encode(settings: EncodeSettings, frames: u32, input_alpha: AlphaMode) -> Box<dyn MediaSource> {
    let path = settings.path.clone();
    let mut encoder = MediaEncoders::builtin().create(&settings).unwrap();
    for n in 0..frames {
        encoder
            .push_frame_owned(coded_frame(n, input_alpha))
            .unwrap();
    }
    let output = encoder.finish().unwrap();
    assert_eq!(output.files, std::slice::from_ref(&path));
    assert_eq!(output.frames, u64::from(frames));
    MediaFormats::builtin()
        .open(&path, &OpenOptions::default())
        .unwrap()
}

/// Checks a scrambled set of frames; `straight` reads the bars from straight
/// RGB (divides by alpha when the frame is premultiplied).
fn check_frames(source: &mut dyn MediaSource, frames: u32) {
    let mut index = 3_u32;
    for _ in 0..frames {
        index = (index * 7 + 5) % frames;
        let frame = source
            .decode_cpu(&FrameRequest::new(i64::from(index)))
            .unwrap();
        let decoded = frame_of(W, |x| {
            let [r, g, b, a] = frame.pixel_f32(x, H / 2);
            if frame.alpha == AlphaMode::Premultiplied && a > 0.0 {
                [r / a, g / a, b / a, a]
            } else {
                [r, g, b, a]
            }
        });
        assert_eq!(decoded, index, "frame {index}");
    }
}

#[cfg(all(target_vendor = "apple", target_arch = "aarch64"))]
#[test]
fn quicktime_codecs_prepare_on_apple_silicon() {
    use bae_gpu::WarmUp;
    if let Some(gpu) = common::gpu() {
        bae_media::apple::EncoderWarmUp.run(&gpu).unwrap();
    }
}

#[test]
fn h264_mp4_with_tags() {
    let dir = tempfile::tempdir().unwrap();
    let mut settings = EncodeSettings::new(
        dir.path().join("out.mp4"),
        VideoCodec::H264,
        W,
        H,
        FrameRate::FPS_25,
    );
    settings.keyframe_interval = Some(10);
    settings.bit_rate = Some(2_000_000);
    // Explicit HD tags (the SD-size default would be BT.601).
    settings.color.primaries = ColorPrimaries::Bt709;
    settings.color.matrix = bae_media::MatrixCoefficients::Bt709;
    let mut source = encode(settings, 30, AlphaMode::Opaque);
    let video = source.info().video.clone().unwrap();
    assert_eq!(video.codec, "h264");
    assert_eq!((video.width, video.height), (W, H));
    assert_eq!(video.frame_rate, Some(FrameRate::FPS_25));
    assert_eq!(video.frame_count, Some(30));
    assert_eq!(video.alpha, AlphaMode::Opaque);
    assert_eq!(video.color.primaries, ColorPrimaries::Bt709);
    assert_eq!(video.color.transfer, TransferFunction::Bt709);
    check_frames(source.as_mut(), 30);
}

#[test]
fn sd_defaults_match_ae_tags() {
    // AE tags SD-sized H.264 as SMPTE-C primaries, BT.709 transfer, BT.601 matrix.
    let dir = tempfile::tempdir().unwrap();
    let settings = EncodeSettings::new(
        dir.path().join("sd.mp4"),
        VideoCodec::H264,
        W,
        H,
        FrameRate::FPS_24,
    );
    let source = encode(settings, 2, AlphaMode::Opaque);
    let color = source.info().video.clone().unwrap().color;
    assert_eq!(color.primaries, ColorPrimaries::Bt601Ntsc);
    assert_eq!(color.transfer, TransferFunction::Bt709);
    assert_eq!(color.matrix, bae_media::MatrixCoefficients::Bt601);
}

#[test]
fn hevc_ten_bit_display_p3_pq() {
    let dir = tempfile::tempdir().unwrap();
    let mut settings = EncodeSettings::new(
        dir.path().join("hdr.mov"),
        VideoCodec::Hevc,
        W,
        H,
        FrameRate::FPS_29_97,
    );
    settings.bit_depth = 10;
    settings.color.primaries = ColorPrimaries::Bt2020;
    settings.color.transfer = TransferFunction::Pq;
    let mut source = encode(settings, 12, AlphaMode::Opaque);
    let video = source.info().video.clone().unwrap();
    assert_eq!(video.codec, "hevc");
    assert_eq!(video.bit_depth, 10);
    assert_eq!(video.frame_rate, Some(FrameRate::FPS_29_97));
    assert_eq!(video.color.primaries, ColorPrimaries::Bt2020);
    assert_eq!(video.color.transfer, TransferFunction::Pq);
    check_frames(source.as_mut(), 12);
}

#[test]
fn prores_422_hq_with_pixel_aspect() {
    let dir = tempfile::tempdir().unwrap();
    let mut settings = EncodeSettings::new(
        dir.path().join("master.mov"),
        VideoCodec::ProRes(ProResProfile::Hq),
        W,
        H,
        FrameRate::FPS_24,
    );
    settings.pixel_aspect = PixelAspect::new(2, 1);
    let mut source = encode(settings, 10, AlphaMode::Opaque);
    let video = source.info().video.clone().unwrap();
    assert_eq!(video.codec, "prores422hq");
    assert_eq!(video.pixel_aspect, PixelAspect::new(2, 1));
    check_frames(source.as_mut(), 10);
}

/// Preferences ▸ Export ▸ Enable Hardware Accelerated Encoding for ProRes:
/// the media engine (or software where there is none) writes the same
/// frames.
#[test]
fn hardware_prores_writes_the_frames() {
    let dir = tempfile::tempdir().unwrap();
    let mut settings = EncodeSettings::new(
        dir.path().join("engine.mov"),
        VideoCodec::ProRes(ProResProfile::Hq),
        W,
        H,
        FrameRate::FPS_24,
    );
    settings.hardware_prores = true;
    let mut source = encode(settings, 10, AlphaMode::Opaque);
    assert_eq!(source.info().video.clone().unwrap().codec, "prores422hq");
    check_frames(source.as_mut(), 10);
}

/// Software and hardware ProRes 422 HQ at 1080p (`--ignored --nocapture`).
#[test]
#[ignore = "ProRes encoding benchmark"]
fn prores_hardware_bench() {
    let (w, h, frames) = (1920u32, 1080u32, 120u32);
    // The renderer's read-back in the encoder's own format: no conversion.
    let frame = CpuFrame {
        width: w,
        height: h,
        format: PixelFormat::Rgba16Float,
        data: (0..w * h * 8).map(|i| (i % 251) as u8 & 0x3b).collect(),
        alpha: AlphaMode::Opaque,
        color: ColorInfo::srgb(),
        pixel_aspect: PixelAspect::SQUARE,
    };
    let dir = tempfile::tempdir().unwrap();
    for hardware in [false, true, false, true] {
        let mut settings = EncodeSettings::new(
            dir.path().join(format!("bench_{hardware}.mov")),
            VideoCodec::ProRes(ProResProfile::Hq),
            w,
            h,
            FrameRate::FPS_30,
        );
        settings.hardware_prores = hardware;
        let started = std::time::Instant::now();
        let mut encoder = MediaEncoders::builtin().create(&settings).unwrap();
        assert_eq!(
            encoder.input_format().map(|f| f.0),
            Some(PixelFormat::Rgba16Float)
        );
        for _ in 0..frames {
            encoder.push_frame(&frame).unwrap();
        }
        encoder.finish().unwrap();
        let took = started.elapsed().as_secs_f64();
        println!(
            "ProRes 422 HQ 1080p, hardware {hardware}: {frames} frames {:.0} ms ({:.0} fps)",
            took * 1000.0,
            f64::from(frames) / took
        );
    }
}

#[test]
fn prores_4444_keeps_straight_alpha() {
    let dir = tempfile::tempdir().unwrap();
    let settings = EncodeSettings::new(
        dir.path().join("alpha.mov"),
        VideoCodec::ProRes(ProResProfile::P4444),
        W,
        H,
        FrameRate::FPS_24,
    )
    .with_alpha(AlphaMode::Straight);
    let mut source = encode(settings, 8, AlphaMode::Straight);
    let video = source.info().video.clone().unwrap();
    assert_eq!(video.codec, "prores4444");
    assert_eq!(video.alpha, AlphaMode::Straight);
    let frame = source.decode_cpu(&FrameRequest::new(5)).unwrap();
    let a = frame.pixel_f32(3, 3)[3];
    assert!((a - f32::from(ALPHA) / 255.0).abs() < 0.02, "alpha {a}");
    check_frames(source.as_mut(), 8);
}

/// Premiere and After Effects open a movie only when its pictures have one
/// description, and Apple's ProRes 4444 encoder makes two for frames that are
/// opaque and frames that are not.
#[test]
fn opaque_and_transparent_frames_have_one_description() {
    const FRAMES: u32 = 8;
    let dir = tempfile::tempdir().unwrap();
    let write = |name: &str, codec, alpha, of: &dyn Fn(u32) -> bool| {
        let path = dir.path().join(name);
        let settings = EncodeSettings::new(path.clone(), codec, W, H, FrameRate::FPS_25);
        let mut encoder = MediaEncoders::builtin()
            .create(&settings.with_alpha(alpha))
            .unwrap();
        for n in 0..FRAMES {
            let mut frame = coded_frame(n, AlphaMode::Straight);
            let opaque = frame.data.as_chunks_mut::<4>().0.iter_mut();
            opaque.filter(|_| of(n)).for_each(|p| p[3] = 255);
            encoder.push_frame_owned(frame).unwrap();
        }
        encoder.finish().unwrap();
        path
    };
    let pictures = |path: &std::path::Path| -> Vec<CpuFrame> {
        let mut movie = MediaFormats::builtin()
            .open(path, &OpenOptions::default())
            .unwrap();
        let frame = |n| movie.decode_cpu(&FrameRequest::new(n)).unwrap();
        (0..i64::from(FRAMES)).map(frame).collect()
    };
    for profile in [ProResProfile::P4444, ProResProfile::P4444Xq] {
        let codec = VideoCodec::ProRes(profile);
        let straight = AlphaMode::Straight;
        let opaque = write("opaque.mov", codec, straight, &|_| true);
        let clear = write("clear.mov", codec, straight, &|_| false);
        let mixed = write("mixed.mov", codec, straight, &|n| n < OPAQUE);
        for path in [&opaque, &clear, &mixed] {
            assert_eq!(descriptions(path), 1, "{profile:?} {}", path.display());
        }
        // Every frame stands alone: the same bytes as in the other two.
        let (opaque, clear) = (pictures(&opaque), pictures(&clear));
        for (n, own) in pictures(&mixed).iter().enumerate() {
            let same = if n < OPAQUE as usize { &opaque } else { &clear };
            let alpha = own.pixel_f32(3, 3)[3];
            let wanted = same[n].pixel_f32(3, 3)[3];
            assert_eq!(alpha, wanted, "{profile:?} frame {n}");
            assert!(own.data == same[n].data, "{profile:?} frame {n}");
        }
    }
    // The others never made two.
    let hevc = write(
        "alpha_hevc.mov",
        VideoCodec::Hevc,
        AlphaMode::Straight,
        &|n| n < OPAQUE,
    );
    let h264 = write("h264.mov", VideoCodec::H264, AlphaMode::Opaque, &|n| {
        n < OPAQUE
    });
    assert_eq!([descriptions(&hevc), descriptions(&h264)], [1, 1]);
}

#[test]
fn hevc_with_premultiplied_alpha() {
    let dir = tempfile::tempdir().unwrap();
    let settings = EncodeSettings::new(
        dir.path().join("alpha_hevc.mov"),
        VideoCodec::Hevc,
        W,
        H,
        FrameRate::FPS_30,
    )
    .with_alpha(AlphaMode::Premultiplied);
    let mut source = encode(settings, 6, AlphaMode::Straight);
    let video = source.info().video.clone().unwrap();
    assert_eq!(video.codec, "hevc");
    assert_eq!(video.alpha, AlphaMode::Premultiplied);
    let frame = source.decode_cpu(&FrameRequest::new(2)).unwrap();
    assert!((frame.pixel_f32(3, 3)[3] - f32::from(ALPHA) / 255.0).abs() < 0.03);
    check_frames(source.as_mut(), 6);
}

#[test]
fn abort_deletes_the_movie_and_bad_settings_fail_early() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("partial.mov");
    let settings = EncodeSettings::new(&path, VideoCodec::H264, W, H, FrameRate::FPS_24);
    let mut encoder = MediaEncoders::builtin().create(&settings).unwrap();
    for n in 0..4 {
        encoder
            .push_frame_owned(coded_frame(n, AlphaMode::Opaque))
            .unwrap();
    }
    encoder.abort();
    assert!(!path.exists());

    // ProRes cannot go into MP4; H.264 cannot carry alpha.
    let encoders = MediaEncoders::builtin();
    let prores_mp4 = EncodeSettings::new(
        dir.path().join("x.mp4"),
        VideoCodec::ProRes(ProResProfile::Standard),
        W,
        H,
        FrameRate::FPS_24,
    );
    assert!(encoders.create(&prores_mp4).is_err());
    let h264_alpha = EncodeSettings::new(
        dir.path().join("x.mov"),
        VideoCodec::H264,
        W,
        H,
        FrameRate::FPS_24,
    )
    .with_alpha(AlphaMode::Straight);
    assert!(encoders.create(&h264_alpha).is_err());
}

/// Colours survive, whatever matrix the file is tagged with: movies below
/// 720 lines are BT.601, larger ones BT.709. (Frames were once converted with
/// BT.709 in both, which moved saturated colours of the small ones by 22 of
/// 255 levels.) Mid tones are not darker either.
#[cfg(target_arch = "aarch64")]
#[test]
fn colours_come_back_at_every_size() {
    let dir = tempfile::tempdir().unwrap();
    let colours: [[u8; 3]; 9] = [
        [255, 0, 0],
        [0, 255, 0],
        [0, 0, 255],
        [255, 255, 0],
        [0, 255, 255],
        [255, 0, 255],
        [128, 128, 128],
        [40, 60, 30],
        [180, 90, 200],
    ];
    let (bar, mut worst) = (64, 0.0_f32);
    for (height, bits, codec, limit) in [
        (480, 8, VideoCodec::H264, 1.6),
        (720, 8, VideoCodec::H264, 1.6),
        (480, 8, VideoCodec::Hevc, 1.6),
        (720, 8, VideoCodec::Hevc, 1.6),
        (480, 10, VideoCodec::Hevc, 1.0),
        (720, 10, VideoCodec::Hevc, 1.0),
        (480, 10, VideoCodec::ProRes(ProResProfile::Hq), 1.0),
        (720, 10, VideoCodec::ProRes(ProResProfile::Hq), 1.0),
        (480, 10, VideoCodec::ProRes(ProResProfile::P4444), 1.0),
        (720, 10, VideoCodec::ProRes(ProResProfile::P4444), 1.0),
    ] {
        let width = bar * colours.len() as u32;
        let path = dir.path().join("c.mov");
        let mut settings = EncodeSettings::new(&path, codec, width, height, FrameRate::FPS_24)
            .with_alpha(AlphaMode::Opaque);
        settings.bit_depth = bits;
        settings.bit_rate = Some(40_000_000);
        let mut data = Vec::new();
        for _ in 0..height {
            for x in 0..width {
                let [r, g, b] = colours[(x / bar) as usize];
                data.extend_from_slice(&[r, g, b, 255]);
            }
        }
        let frame = CpuFrame {
            width,
            height,
            format: PixelFormat::Rgba8,
            data,
            alpha: AlphaMode::Opaque,
            color: ColorInfo::srgb(),
            pixel_aspect: PixelAspect::SQUARE,
        };
        let mut encoder = MediaEncoders::builtin().create(&settings).unwrap();
        for _ in 0..3 {
            encoder.push_frame(&frame).unwrap();
        }
        encoder.finish().unwrap();
        let mut source = MediaFormats::builtin()
            .open(&path, &OpenOptions::default())
            .unwrap();
        let out = source.decode_cpu(&FrameRequest::new(1)).unwrap();
        let mut bias = 0.0;
        for (i, colour) in colours.iter().enumerate() {
            let at = out.pixel_f32(i as u32 * bar + bar / 2, height / 2);
            for k in 0..3 {
                let off = at[k] * 255.0 - f32::from(colour[k]);
                bias += off / 27.0;
                worst = worst.max(off.abs());
                assert!(
                    off.abs() <= limit,
                    "{codec:?} {bits} bit, {height} lines, {colour:?}: {:?}",
                    at.map(|v| v * 255.0)
                );
            }
        }
        println!("{codec:?} {bits} bit {height}: worst {worst:.2}, bias {bias:+.2}");
        worst = 0.0;
        assert!(bias.abs() < 0.2, "{codec:?} {bits} bit, {height}: {bias}");
    }
}
