//! macOS hardware video decoding: metadata, frame-accurate random access on the
//! CPU and GPU paths, alpha. Movies are generated with AVAssetWriter.

#![cfg(target_vendor = "apple")]

mod common;

use bae_media::{
    AlphaMode, FrameRate, FrameRequest, MediaError, MediaFormats, MediaKind, OpenOptions,
    PixelFormat, Time,
};
use common::movie::{ALPHA, Codec, Content, frame_of, write_movie, write_movie_with};

fn open(path: &std::path::Path) -> Box<dyn bae_media::MediaSource> {
    MediaFormats::builtin()
        .open(path, &OpenOptions::default())
        .unwrap()
}

#[test]
fn h264_metadata_and_random_access() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("count.mov");
    write_movie(
        &path,
        Codec::H264 { gop: 10 },
        64,
        48,
        FrameRate::FPS_25,
        40,
    );

    let mut source = open(&path);
    let info = source.info().clone();
    assert_eq!(info.kind, MediaKind::Movie);
    assert_eq!(info.format, "avfoundation");
    let video = info.video.unwrap();
    assert_eq!(video.codec, "h264");
    assert_eq!((video.width, video.height), (64, 48));
    assert_eq!(video.frame_rate, Some(FrameRate::FPS_25));
    assert_eq!(video.frame_count, Some(40));
    assert_eq!(video.alpha, AlphaMode::Opaque);
    assert_eq!(source.frame_at(Time::from_seconds(1.0)), 25);

    // Forward, repeated, backward, across GOPs, last frame.
    for index in [0_i64, 1, 2, 2, 13, 37, 5, 39, 20, 21, 0] {
        let frame = source.decode_cpu(&FrameRequest::new(index)).unwrap();
        assert_eq!(frame.format, PixelFormat::Bgra8);
        let decoded = frame_of(64, |x| frame.pixel_f32(x, 10));
        assert_eq!(decoded, index as u32, "frame {index}");
    }
    let err = source.decode_cpu(&FrameRequest::new(40)).unwrap_err();
    assert!(matches!(err, MediaError::FrameOutOfRange { .. }), "{err}");
}

/// Every frame, in a scrambled order (scrubbing), at 29.97 fps.
#[test]
fn ntsc_rate_scrubbing_is_frame_accurate() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("ntsc.mov");
    let frames = 48_u32;
    write_movie(
        &path,
        Codec::H264 { gop: 12 },
        64,
        16,
        FrameRate::FPS_29_97,
        frames,
    );
    let mut source = open(&path);
    let video = source.info().video.clone().unwrap();
    assert_eq!(video.frame_rate, Some(FrameRate::FPS_29_97));
    assert_eq!(video.frame_count, Some(u64::from(frames)));
    // Time → frame mapping agrees with the model's FrameRate.
    let t = FrameRate::FPS_29_97.frame_to_time(31);
    assert_eq!(source.frame_at(t), 31);
    // A full-period LCG visits every index once in a jumpy order.
    let mut index = 7_u32;
    for _ in 0..frames {
        index = (index * 29 + 11) % frames;
        let frame = source
            .decode_cpu(&FrameRequest::new(i64::from(index)))
            .unwrap();
        assert_eq!(
            frame_of(64, |x| frame.pixel_f32(x, 8)),
            index,
            "frame {index}"
        );
    }
}

#[test]
fn h264_decodes_to_gpu_frames() {
    let Some(ctx) = common::gpu() else { return };
    let media = bae_media::MediaGpu::new(ctx);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("gpu.mov");
    write_movie(&path, Codec::H264 { gop: 8 }, 96, 64, FrameRate::FPS_30, 24);
    let mut source = open(&path);
    for index in [3_i64, 4, 17, 0, 23] {
        let frame = source
            .decode_gpu(&FrameRequest::new(index), &media)
            .unwrap();
        assert_eq!((frame.width(), frame.height()), (96, 64));
        assert_eq!(frame.alpha, AlphaMode::Opaque);
        let pixels = media.read_back(&frame).unwrap();
        assert_eq!(
            frame_of(96, |x| pixels.pixel_f32(x, 30)),
            index as u32,
            "frame {index}"
        );
        assert!((pixels.pixel_f32(0, 0)[3] - 1.0).abs() < 1e-3);
    }
}

/// Sources closing while the GPU still uses the decoder pictures they
/// wrapped (playheads closing, decoders evicted): wgpu releases each picture
/// once the GPU is done with it, on whichever thread submits or polls next,
/// here mostly another thread. A picture released while its source's Metal
/// texture cache was being finalized crashed CoreVideo
/// (`CVMetalTextureCache::bufferBackingNotInUse`, issue #249); without the
/// fix this test crashed within 1.2 s in 10 runs out of 10.
#[test]
fn gpu_frames_outlive_their_source() {
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::{Duration, Instant};

    let Some(ctx) = common::gpu() else { return };
    let media = bae_media::MediaGpu::new(ctx);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("closing.mov");
    write_movie(&path, Codec::H264 { gop: 4 }, 64, 16, FrameRate::FPS_30, 8);
    let deadline = Instant::now() + Duration::from_secs(2);
    let sources = AtomicU64::new(0);
    std::thread::scope(|scope| {
        for _ in 0..8 {
            let (path, media, sources) = (&path, &media, &sources);
            scope.spawn(move || {
                while Instant::now() < deadline {
                    let mut source = open(path);
                    // Several pictures, so the cache holds several surfaces.
                    for index in 0..4 {
                        let frame = source.decode_gpu(&FrameRequest::new(index), media).unwrap();
                        if index == 3 && sources.load(Ordering::Relaxed) % 16 == 0 {
                            let pixels = media.read_back(&frame).unwrap();
                            assert_eq!(frame_of(64, |x| pixels.pixel_f32(x, 8)), 3);
                        }
                    }
                    drop(source);
                    sources.fetch_add(1, Ordering::Relaxed);
                }
            });
        }
    });
    assert!(sources.into_inner() > 0);
}

/// One source, one thread, every request a seek (backwards or more than a
/// second ahead), as when scrubbing quickly. Repositioning a random-access
/// AVAssetReader corrupts AVFoundation's heap within seconds (issue #249);
/// each seek now starts a new reader. With repositioning on, this test
/// crashed within its 3 s in 5 to 6 runs out of 10.
#[test]
fn rapid_scrubbing_of_one_source() {
    use std::time::{Duration, Instant};

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("scrub.mov");
    write_movie(
        &path,
        Codec::H264 { gop: 10 },
        64,
        16,
        FrameRate::FPS_30,
        120,
    );
    let mut source = open(&path);
    let deadline = Instant::now() + Duration::from_secs(3);
    let (mut seed, mut current) = (0x9E37_79B9_u64, 60_i64);
    while Instant::now() < deadline {
        let index = loop {
            seed = seed
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            let index = ((seed >> 33) % 120) as i64;
            if index < current || index > current + 30 {
                break index;
            }
        };
        let frame = source.decode_cpu(&FrameRequest::new(index)).unwrap();
        // The bars show the frame number modulo 64.
        assert_eq!(
            i64::from(frame_of(64, |x| frame.pixel_f32(x, 8))),
            index % 64
        );
        current = index;
    }
}

/// Which frame a decoded picture of a test movie shows.
#[derive(Clone, Copy)]
enum Shows {
    /// [`frame_of`] bars in the top rows (generated movies).
    Bars,
    /// The multi-GOP fixtures: top row level `24 + 41 i mod 208`, bottom row
    /// its complement, for picture `i` shown from frame `i + offset` (the
    /// H.264 one starts after an empty edit, black until then).
    Levels(i64),
    /// The open-GOP fixtures: gray `24 + 7 i` below the top 40 rows.
    Ramp,
}

fn assert_shows(frame: &bae_media::CpuFrame, shows: Shows, index: i64, name: &str) {
    let level = |x, y| {
        let [r, g, b, _] = frame.pixel_f32(x, y);
        (r + g + b) / 3.0 * 255.0
    };
    match shows {
        Shows::Bars => {
            let premultiplied = frame.alpha == AlphaMode::Premultiplied;
            let straight = |x| match frame.pixel_f32(x, 8) {
                [r, g, b, a] if premultiplied && a > 0.0 => [r / a, g / a, b / a, a],
                pixel => pixel,
            };
            assert_eq!(
                i64::from(frame_of(frame.width, straight)),
                index % 64,
                "{name}"
            );
        }
        Shows::Levels(offset) if index < offset => {
            assert!(
                level(2, 0) < 2.0,
                "{name} frame {index}: black before the edit"
            );
        }
        Shows::Levels(offset) => {
            let top = (24 + (index - offset) * 41 % 208) as f32;
            let (bottom, y) = (255.0 - top, frame.height - 1);
            assert!((level(2, 0) - top).abs() < 6.0, "{name} frame {index}: top");
            assert!(
                (level(2, y) - bottom).abs() < 6.0,
                "{name} frame {index}: bottom"
            );
        }
        Shows::Ramp => {
            let gray = (24 + 7 * index) as f32;
            assert!(
                (level(4, 100) - gray).abs() < 3.0,
                "{name} frame {index}: {}",
                level(4, 100)
            );
        }
    }
}

/// The largest difference of any sample of two same-sized frames (0 when
/// their bytes are equal).
fn max_difference(a: &bae_media::CpuFrame, b: &bae_media::CpuFrame) -> f32 {
    if a.data == b.data {
        return 0.0;
    }
    let mut worst = 0.0_f32;
    for y in 0..a.height {
        for x in 0..a.width {
            let (p, q) = (a.pixel_f32(x, y), b.pixel_f32(x, y));
            for c in 0..4 {
                worst = worst.max((p[c] - q[c]).abs());
            }
        }
    }
    // Equal values with different bytes (e.g. -0 and 0) still count.
    worst.max(f32::MIN_POSITIVE)
}

/// Seeks decoded without a reader (issue #1079) deliver exactly what a new
/// reader per seek delivers: frame, pixel format, color, alpha, pixels (10-bit
/// HEVC within VideoToolbox's own variation, see below), on the CPU and the
/// GPU path. The movies cover B-frames, an edit list (the
/// H.264 fixture's video starts after its audio), open GOPs with pictures
/// presented before their CRA, 10-bit HEVC (also tagged PQ), HEVC with
/// premultiplied alpha, ProRes 422 and 4444 with alpha,
/// and a long GOP where forward seeks continue the decoder's run. Every
/// picture is also checked against what the movie shows, including the open
/// GOPs' leading pictures (9, 17–19), which a single-frame reader cannot
/// start at.
/// The movies both comparisons use, written into `dir`, with what their
/// pictures show.
fn comparison_movies(dir: &std::path::Path) -> Vec<(std::path::PathBuf, Shows)> {
    let fixtures = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    let mut movies: Vec<(std::path::PathBuf, Shows)> = [
        ("h264-192x128.mp4", Shows::Levels(15)),
        ("hevc-192x128.mp4", Shows::Levels(0)),
        ("hevc10-192x128.mp4", Shows::Levels(0)),
        ("hevc-open-gop.mp4", Shows::Ramp),
        ("hevc10-open-gop.mp4", Shows::Ramp),
    ]
    .iter()
    .map(|&(name, shows)| (fixtures.join(name), shows))
    .collect();
    for (name, codec, frames) in [
        ("h264.mov", Codec::H264 { gop: 10 }, 24),
        ("hevc.mov", Codec::Hevc { gop: 10 }, 24),
        ("long-gop.mov", Codec::H264 { gop: 64 }, 64),
        ("prores422.mov", Codec::ProRes422, 12),
        ("prores4444.mov", Codec::ProRes4444, 12),
    ] {
        let path = dir.join(name);
        write_movie_with(
            &path,
            codec,
            120,
            72,
            FrameRate::FPS_30,
            frames,
            Content::Textured,
        );
        movies.push((path, Shows::Bars));
    }
    // HEVC with premultiplied alpha, and 10-bit HEVC tagged Display P3 / PQ,
    // through BAE's encoder.
    for (name, bit_depth, alpha) in [
        ("hevc-alpha.mov", 8, AlphaMode::Premultiplied),
        ("hevc-pq.mov", 10, AlphaMode::Opaque),
    ] {
        use bae_media::{EncodeSettings, MediaEncoders, VideoCodec};
        let path = dir.join(name);
        let mut settings = EncodeSettings::new(&path, VideoCodec::Hevc, 128, 64, FrameRate::FPS_30);
        settings.bit_depth = bit_depth;
        if bit_depth > 8 {
            settings.color.primaries = bae_media::ColorPrimaries::Bt2020;
            settings.color.transfer = bae_media::TransferFunction::Pq;
        }
        if alpha.has_alpha() {
            settings = settings.with_alpha(alpha);
        }
        let mut encoder = MediaEncoders::builtin().create(&settings).unwrap();
        for n in 0..24 {
            let data = (0..64)
                .flat_map(|_| (0..128).flat_map(move |x| common::movie::code_pixel(n, x, 128)))
                .collect();
            encoder
                .push_frame_owned(bae_media::CpuFrame {
                    width: 128,
                    height: 64,
                    format: PixelFormat::Rgba8,
                    data,
                    alpha: if alpha.has_alpha() {
                        AlphaMode::Straight
                    } else {
                        AlphaMode::Opaque
                    },
                    color: bae_media::ColorInfo::srgb(),
                    pixel_aspect: bae_media::PixelAspect::SQUARE,
                })
                .unwrap();
        }
        encoder.finish().unwrap();
        movies.push((path, Shows::Bars));
    }
    movies
}

#[test]
fn direct_seeks_match_new_readers() {
    use bae_media::MediaSource as _;
    use bae_media::apple::AvSource;

    let dir = tempfile::tempdir().unwrap();
    let movies = comparison_movies(dir.path());
    let gpu = common::gpu().map(bae_media::MediaGpu::new);
    let reader_misses = std::sync::Mutex::new(Vec::new());
    std::thread::scope(|scope| {
        for &(ref path, shows) in &movies {
            let (gpu, reader_misses) = (gpu.as_ref(), &reader_misses);
            scope.spawn(move || {
                let name = path.file_name().unwrap().to_string_lossy().into_owned();
                let mut direct = AvSource::open(path).unwrap();
                let mut reader = AvSource::open(path).unwrap();
                reader.set_direct_seeks(false);
                let video = direct.info().video.clone().unwrap();
                let count = video.frame_count.unwrap() as i64;
                // VideoToolbox's conversion of 10-bit HEVC to half floats
                // returns one of two results under heavy load, on both paths:
                // two new readers disagreed by up to 0.0044 in every RGB value
                // (alpha equal) while the direct path matched one of them.
                // Everything else must be identical to the byte.
                let tolerance = if video.codec == "hevc" && video.bit_depth > 8 {
                    0.005
                } else {
                    0.0
                };
                // Every request a seek: each frame backwards, then forward
                // jumps of more than a second (in one GOP of the long one).
                let order = (0..count).rev().chain((0..count).step_by(31));
                for index in order {
                    let request = FrameRequest::new(index);
                    let a = direct.decode_cpu(&request).unwrap();
                    assert_shows(&a, shows, index, &name);
                    let Ok(b) = reader.decode_cpu(&request) else {
                        reader_misses
                            .lock()
                            .unwrap()
                            .push(format!("{name}:{index}"));
                        // The failed seek left no reader; the next one starts anew.
                        continue;
                    };
                    assert_eq!(
                        (a.width, a.height, a.format, a.alpha, &a.color),
                        (b.width, b.height, b.format, b.alpha, &b.color),
                        "{name} frame {index}"
                    );
                    let worst = max_difference(&a, &b);
                    assert!(
                        worst <= tolerance,
                        "{name} frame {index}: pixels differ by {worst}"
                    );
                }
                assert!(direct.seeks_decode_directly(), "{name}");
                if let Some(gpu) = gpu {
                    for index in [count - 1, 0, count / 2] {
                        let request = FrameRequest::new(index);
                        let (a, b) = (
                            direct.decode_gpu(&request, gpu).unwrap(),
                            reader.decode_gpu(&request, gpu).unwrap(),
                        );
                        assert_eq!(a.alpha, b.alpha);
                        let (a, b) = (gpu.read_back(&a).unwrap(), gpu.read_back(&b).unwrap());
                        let worst = max_difference(&a, &b);
                        assert!(worst <= tolerance, "{name} GPU frame {index}: {worst}");
                    }
                }
            });
        }
    });
    let mut misses = reader_misses.into_inner().unwrap();
    misses.sort();
    // A single-frame reader cannot start at the open GOPs' leading pictures
    // (presented before the CRAs at 10 and 20); the reader path reads them on
    // from an earlier frame instead, so both paths deliver every frame.
    assert!(misses.is_empty(), "{misses:?}");
}

/// A movie the direct path does not read (Photo-JPEG) seeks with a new
/// reader each time, as before.
#[test]
fn other_codecs_seek_with_new_readers() {
    use bae_media::MediaSource as _;
    use bae_media::apple::AvSource;

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("jpeg.mov");
    write_movie(&path, Codec::Jpeg, 64, 16, FrameRate::FPS_30, 12);
    let mut source = AvSource::open(&path).unwrap();
    assert_eq!(source.info().video.as_ref().unwrap().codec, "jpeg");
    for index in (0..12).rev() {
        let frame = source.decode_cpu(&FrameRequest::new(index)).unwrap();
        assert_eq!(i64::from(frame_of(64, |x| frame.pixel_f32(x, 8))), index);
    }
    assert!(!source.seeks_decode_directly());
}

/// Playback decoded without a reader (H.264, HEVC, ProRes) delivers what a
/// reader delivers, frame by frame, on the comparison movies (B-frames
/// reordered, open GOPs, an edit list, 10-bit, alpha): every frame from the
/// first, every second frame, and playing on from a seek into a GOP
/// (including the open GOPs' leading pictures). No reader runs.
#[test]
fn direct_playback_matches_readers() {
    use bae_media::MediaSource as _;
    use bae_media::apple::AvSource;

    let dir = tempfile::tempdir().unwrap();
    let movies = comparison_movies(dir.path());
    std::thread::scope(|scope| {
        for &(ref path, shows) in &movies {
            scope.spawn(move || {
                let name = path.file_name().unwrap().to_string_lossy().into_owned();
                let probe = AvSource::open(path).unwrap();
                let video = probe.info().video.clone().unwrap();
                let count = video.frame_count.unwrap() as i64;
                let tolerance = if video.codec == "hevc" && video.bit_depth > 8 {
                    0.005
                } else {
                    0.0
                };
                let mid = (count / 2 + 3).min(count - 1);
                let plays: [Vec<i64>; 3] = [
                    (0..count).collect(),
                    (0..count).step_by(2).collect(),
                    std::iter::once(mid).chain(mid + 1..count).collect(),
                ];
                for play in &plays {
                    let mut direct = AvSource::open(path).unwrap();
                    let mut reader = AvSource::open(path).unwrap();
                    reader.set_direct_seeks(false);
                    for &index in play {
                        let request = FrameRequest::new(index);
                        let a = direct.decode_cpu(&request).unwrap();
                        assert_shows(&a, shows, index, &name);
                        let b = reader.decode_cpu(&request).unwrap();
                        assert_eq!(
                            (a.width, a.height, a.format, a.alpha, &a.color),
                            (b.width, b.height, b.format, b.alpha, &b.color),
                            "{name} frame {index}"
                        );
                        let worst = max_difference(&a, &b);
                        assert!(worst <= tolerance, "{name} frame {index}: {worst}");
                    }
                    // The H.264 fixture's first frames lie before its edit and
                    // need a reader; everything after plays without one.
                    if !name.starts_with("h264-192x128") || play[0] >= 15 {
                        assert!(!direct.reader_running(), "{name}: a reader played");
                    }
                    assert!(direct.seeks_decode_directly(), "{name}");
                }
            });
        }
    });
}

#[test]
fn prores4444_keeps_alpha_and_precision() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("alpha.mov");
    write_movie(&path, Codec::ProRes4444, 64, 32, FrameRate::FPS_24, 12);
    let mut source = open(&path);
    let video = source.info().video.clone().unwrap();
    assert_eq!(video.codec, "prores4444");
    assert_eq!(video.alpha, AlphaMode::Straight);
    assert!(video.bit_depth > 8);

    let frame = source.decode_cpu(&FrameRequest::new(7)).unwrap();
    assert_eq!(frame.format, PixelFormat::Rgba16Float);
    assert_eq!(frame_of(64, |x| frame.pixel_f32(x, 5)), 7);
    let a = frame.pixel_f32(5, 5)[3];
    assert!((a - f32::from(ALPHA) / 255.0).abs() < 0.02, "alpha {a}");

    let Some(ctx) = common::gpu() else { return };
    let media = bae_media::MediaGpu::new(ctx);
    let frame = source.decode_gpu(&FrameRequest::new(3), &media).unwrap();
    assert_eq!(frame.alpha, AlphaMode::Premultiplied);
    let pixels = media.read_back(&frame).unwrap();
    // Premultiplied: divide by alpha to read the code.
    let straight = |x| {
        let [r, g, b, a] = pixels.pixel_f32(x, 5);
        [r / a, g / a, b / a, a]
    };
    assert_eq!(frame_of(64, straight), 3);
    assert!((pixels.pixel_f32(5, 5)[3] - f32::from(ALPHA) / 255.0).abs() < 0.02);
}

/// BAE's own ProRes decoder (Windows reads ProRes with it) against
/// VideoToolbox: every profile, 4444 and 4444 XQ with alpha, written by
/// AVFoundation at a size that is not a multiple of 16, decodes to the same
/// pixels (measured: under 0.15/255 apart at worst).
#[test]
fn prores_decoder_matches_videotoolbox() {
    let dir = tempfile::tempdir().unwrap();
    for codec in [
        Codec::ProRes422Proxy,
        Codec::ProRes422Lt,
        Codec::ProRes422,
        Codec::ProRes422Hq,
        Codec::ProRes4444,
        Codec::ProRes4444Xq,
    ] {
        let path = dir.path().join("prores.mov");
        let _ = std::fs::remove_file(&path);
        write_movie_with(
            &path,
            codec,
            120,
            72,
            FrameRate::FPS_24,
            3,
            Content::Textured,
        );
        let mut system = open(&path);
        use bae_media::MediaSource as _;
        let mut ours = bae_media::mov_animation::AnimationSource::open(&path).unwrap();
        let (a, b) = (
            system.info().video.clone().unwrap(),
            ours.info().video.clone().unwrap(),
        );
        assert_eq!(
            (&a.codec, a.alpha, a.width, a.height, a.frame_count),
            (&b.codec, b.alpha, b.width, b.height, b.frame_count)
        );
        for index in 0..3 {
            let request = FrameRequest::new(index);
            let (a, b) = (
                system.decode_cpu(&request).unwrap(),
                ours.decode_cpu(&request).unwrap(),
            );
            assert_eq!(b.format, PixelFormat::Rgba16);
            let (mut worst, mut total) = (0.0_f32, 0.0_f64);
            for y in 0..72 {
                for x in 0..120 {
                    let (p, q) = (a.pixel_f32(x, y), b.pixel_f32(x, y));
                    for c in 0..4 {
                        let d = (p[c] - q[c]).abs();
                        worst = worst.max(d);
                        total += f64::from(d);
                    }
                }
            }
            let mean = total / (120.0 * 72.0 * 4.0);
            assert!(
                worst < 0.5 / 255.0 && mean < 0.05 / 255.0,
                "{codec:?} frame {index}: worst {worst}, mean {mean}"
            );
        }
    }
}

/// BAE's ProRes decoder at 4K (the CPU part of Windows' ProRes playback):
/// `cargo test -p bae-media --release --test video -- --ignored --nocapture
/// prores_decoder_throughput_4k`.
#[test]
#[ignore = "benchmark: writes 4K movies"]
fn prores_decoder_throughput_4k() {
    use bae_media::MediaSource as _;
    let dir = tempfile::tempdir().unwrap();
    for codec in [Codec::ProRes422Hq, Codec::ProRes4444] {
        let path = dir.path().join("bench.mov");
        let _ = std::fs::remove_file(&path);
        write_movie_with(
            &path,
            codec,
            3840,
            2160,
            FrameRate::FPS_30,
            30,
            Content::Textured,
        );
        let mut ours = bae_media::mov_animation::AnimationSource::open(&path).unwrap();
        ours.decode_cpu(&FrameRequest::new(0)).unwrap();
        let start = std::time::Instant::now();
        for index in 1..30 {
            ours.decode_cpu(&FrameRequest::new(index)).unwrap();
        }
        let ms = start.elapsed().as_secs_f64() * 1e3 / 29.0;
        eprintln!("{codec:?} 4K: {ms:.1} ms a frame ({:.0} fps)", 1e3 / ms);
    }
}

/// 4K decode throughput, decoder → working texture (GPU work included):
/// `cargo test -p bae-media --release --test video -- --ignored --nocapture`.
#[test]
#[ignore = "benchmark: writes 4K movies"]
fn decode_throughput_4k() {
    use std::time::Instant;

    let Some(ctx) = common::gpu() else { return };
    let media = bae_media::MediaGpu::new(ctx.clone());
    let dir = tempfile::tempdir().unwrap();
    let frames = 90_u32;
    for (name, codec) in [
        ("H.264", Codec::H264 { gop: 30 }),
        ("ProRes 422", Codec::ProRes422),
        ("ProRes 4444", Codec::ProRes4444),
    ] {
        let path = dir.path().join("bench.mov");
        let _ = std::fs::remove_file(&path);
        write_movie(&path, codec, 3840, 2160, FrameRate::FPS_30, frames);
        let mut source = open(&path);
        source.decode_gpu(&FrameRequest::new(0), &media).unwrap();
        ctx.wait_idle().unwrap();

        let start = Instant::now();
        for index in 1..i64::from(frames) {
            let frame = source
                .decode_gpu(&FrameRequest::new(index), &media)
                .unwrap();
            drop(frame);
            ctx.poll();
        }
        ctx.wait_idle().unwrap();
        let fps = f64::from(frames - 1) / start.elapsed().as_secs_f64();

        // The first seek leaves open-ended playback (new reader); the rest
        // are scrubbing (the reader is repositioned).
        let seeks = [70_i64, 10, 55, 25, 85, 5, 40, 62];
        let mut times = Vec::new();
        for index in seeks {
            let start = Instant::now();
            source
                .decode_gpu(&FrameRequest::new(index), &media)
                .unwrap();
            ctx.wait_idle().unwrap();
            times.push(start.elapsed().as_secs_f64() * 1000.0);
        }
        let scrub = times[1..].iter().sum::<f64>() / (times.len() - 1) as f64;
        eprintln!(
            "4K {name}: sequential {fps:.1} fps, seek from playback {:.1} ms, scrubbing {scrub:.1} ms/frame",
            times[0]
        );
    }
}
