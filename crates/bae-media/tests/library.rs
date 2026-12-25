//! MediaLibrary: shared footage access with time mapping, caching, content
//! hashes, invalidation and concurrent use.

mod common;

use std::sync::Arc;

use bae_media::{
    AlphaMode, ColorInfo, CpuFrame, FrameCache, FrameRate, FrameRequest, MediaError, MediaFormat,
    MediaFormats, MediaGpu, MediaKind, MediaLibrary, MediaSource, OpenOptions, PixelAspect,
    PixelFormat, Time,
};
use common::{assert_close, write_solid_png};

const RATE: FrameRate = FrameRate::FPS_25;

fn library() -> MediaLibrary {
    MediaLibrary::new(
        MediaFormats::builtin(),
        Arc::new(FrameCache::new(256 << 20)),
    )
}

/// `shot_0001.png …` with red = frame number × 20.
fn sequence(dir: &std::path::Path, prefix: &str, frames: u8) -> std::path::PathBuf {
    for n in 1..=frames {
        write_solid_png(
            &dir.join(format!("{prefix}_{n:04}.png")),
            8,
            8,
            [n * 20, 0, 0, 255],
        );
    }
    dir.join(format!("{prefix}_0001.png"))
}

#[test]
fn alphabetical_sequences_decode_in_filename_order_without_frame_numbers() {
    let dir = tempfile::tempdir().unwrap();
    let first = dir.path().join("apple.png");
    let second = dir.path().join("zebra.png");
    write_solid_png(&second, 2, 2, [200, 0, 0, 255]);
    write_solid_png(&first, 2, 2, [0, 100, 0, 255]);
    let open = OpenOptions {
        sequence: bae_media::SequenceMode::Alphabetical,
        ..OpenOptions::sequence(RATE)
    };
    let library = library();
    let info = library.info(&second, &open).unwrap();
    assert_eq!(info.path, first);
    assert_eq!(info.sequence.unwrap().pattern, "*.png");
    let pixels = |i| {
        library
            .frame_cpu(&second, &open, &FrameRequest::new(i))
            .unwrap()
            .pixel(0, 0)
            .to_vec()
    };
    assert_eq!(pixels(0), [0, 100, 0, 255]);
    assert_eq!(pixels(1), [200, 0, 0, 255]);
}

#[test]
fn time_mapping_hashes_and_end_hold() {
    let dir = tempfile::tempdir().unwrap();
    let first = sequence(dir.path(), "shot", 5);
    let library = library();
    let open = OpenOptions::sequence(RATE);
    let request = FrameRequest::new(0);
    assert_eq!(
        library
            .info(&first, &open)
            .unwrap()
            .video
            .unwrap()
            .frame_count,
        Some(5)
    );

    let at = |frame: i64| RATE.frame_to_time(frame);
    assert_eq!(library.frame_index(&first, &open, at(3)).unwrap(), 3);
    // Just before the next frame still shows this one.
    assert_eq!(
        library
            .frame_index(&first, &open, at(4) - Time::from_flicks(1))
            .unwrap(),
        3
    );
    // Held at both ends.
    assert_eq!(library.frame_index(&first, &open, at(40)).unwrap(), 4);
    assert_eq!(library.frame_index(&first, &open, at(-3)).unwrap(), 0);

    let h = |t| library.content_hash(&first, &open, &request, t).unwrap();
    assert_eq!(h(at(2)), h(at(2) + Time::from_flicks(1000)));
    assert_ne!(h(at(2)), h(at(3)));
    assert_eq!(h(at(9)), h(at(4)), "held frames share the hash");
    let straight = library
        .content_hash(&first, &open, &request.straight(), at(2))
        .unwrap();
    assert_ne!(straight, h(at(2)), "delivery is part of the hash");

    // The same file opened as a still is a different source.
    let still = library
        .content_hash(&first, &OpenOptions::default(), &request, at(2))
        .unwrap();
    assert_ne!(still, h(at(2)));
    assert_eq!(library.open_count(), 2);

    let cpu = library
        .frame_cpu(&first, &open, &FrameRequest::new(2))
        .unwrap();
    assert_eq!(cpu.pixel(0, 0), [60, 0, 0, 255]);
}

#[test]
fn preview_opens_on_demand_and_retains_timing_after_eviction() {
    let dir = tempfile::tempdir().unwrap();
    let a = sequence(dir.path(), "a", 3);
    let b = sequence(dir.path(), "b", 2);
    let library = Arc::new(library().with_open_limit(1));
    let options = OpenOptions::sequence(RATE);
    let poll = |path: &std::path::Path| {
        let start = std::time::Instant::now();
        loop {
            if let Some(info) = library.preview_info(path, &options).unwrap() {
                return info;
            }
            assert!(start.elapsed() < std::time::Duration::from_secs(5));
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    };
    assert!(library.preview_info(&a, &options).unwrap().is_none());
    let descriptor = poll(&a);
    assert_eq!(descriptor.info.video.as_ref().unwrap().frame_count, Some(3));
    assert_eq!(poll(&b).info.video.unwrap().frame_count, Some(2));
    assert_eq!(library.open_count(), 1);
    std::fs::remove_file(&a).unwrap();
    // The descriptor used for planning does not re-open an evicted source.
    let request = FrameRequest::new(0);
    assert_ne!(
        descriptor.content_hash(&request, Time::ZERO),
        descriptor.content_hash(&request, RATE.frame_to_time(1))
    );
    assert_eq!(library.open_count(), 1);
    assert!(library.preview_info(&b, &options).unwrap().is_some());
}

#[test]
fn preview_retries_after_a_failed_file_is_replaced() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("unreadable.png");
    std::fs::write(&path, b"unreadable").unwrap();
    let library = Arc::new(library());
    let options = OpenOptions::default();
    let poll = || {
        let start = std::time::Instant::now();
        loop {
            let status = library.preview_info(&path, &options);
            if !matches!(status, Ok(None)) {
                return status;
            }
            assert!(start.elapsed() < std::time::Duration::from_secs(5));
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    };
    assert!(poll().is_err());
    write_solid_png(&path, 2, 2, [8, 9, 10, 255]);
    library.invalidate(&path);
    assert_eq!(poll().unwrap().unwrap().info.video.unwrap().width, 2);
}

#[test]
fn open_limit_closes_least_recently_used() {
    let dir = tempfile::tempdir().unwrap();
    let files: Vec<_> = (0..3)
        .map(|i| {
            let path = dir.path().join(format!("still{i}.png"));
            write_solid_png(&path, 2, 2, [i, 0, 0, 255]);
            path
        })
        .collect();
    let library = library().with_open_limit(2);
    for file in &files {
        library.info(file, &OpenOptions::default()).unwrap();
    }
    assert_eq!(library.open_count(), 2);
}

#[test]
fn gpu_frames_cache_and_invalidate() {
    let Some(ctx) = common::gpu() else { return };
    let media = MediaGpu::new(ctx);
    let dir = tempfile::tempdir().unwrap();
    let first = sequence(dir.path(), "g", 4);
    let library = library();
    let open = OpenOptions::sequence(RATE);
    let request = FrameRequest::new(0);

    let frame = library
        .frame_at(&first, &open, &request, RATE.frame_to_time(2), &media)
        .unwrap();
    let again = library
        .frame_at(&first, &open, &request, RATE.frame_to_time(2), &media)
        .unwrap();
    assert_eq!(
        frame.texture, again.texture,
        "second request comes from the cache"
    );
    let pixels = media.read_back(&frame).unwrap();
    assert_close(pixels.pixel_f32(1, 1), [60.0 / 255.0, 0.0, 0.0, 1.0], 1e-3);
    let stats = library.cache().stats();
    assert_eq!((stats.hits, stats.misses), (1, 1));

    // Re-render frame 3 on disk (the first file is untouched); invalidating
    // that frame's file reopens the sequence with new pixels and hashes.
    let file3 = dir.path().join("g_0003.png");
    let before = library
        .content_hash(&first, &open, &request, RATE.frame_to_time(2))
        .unwrap();
    write_solid_png(&file3, 16, 8, [0, 200, 0, 255]);
    library.invalidate(&dir.path().join("unrelated_0003.png"));
    assert_eq!(library.open_count(), 1, "other files keep their sources");
    library.invalidate(&file3);
    assert_eq!(library.open_count(), 0);
    assert_eq!(library.cache().stats().frames, 0);
    let frame = library
        .frame_at(&first, &open, &request, RATE.frame_to_time(2), &media)
        .unwrap();
    assert_eq!(frame.width(), 16);
    let after = library
        .content_hash(&first, &open, &request, RATE.frame_to_time(2))
        .unwrap();
    assert_ne!(before, after, "a new file version changes the hash");
}

#[test]
fn concurrent_requests_from_threads() {
    let Some(ctx) = common::gpu() else { return };
    let media = Arc::new(MediaGpu::new(ctx));
    let dir = tempfile::tempdir().unwrap();
    let firsts: Vec<_> = ["a", "b", "c"]
        .iter()
        .map(|p| sequence(dir.path(), p, 6))
        .collect();
    let library = Arc::new(library());
    let open = OpenOptions::sequence(RATE);
    std::thread::scope(|scope| {
        for t in 0..6 {
            let (library, media, firsts) = (library.clone(), media.clone(), &firsts);
            scope.spawn(move || {
                for i in 0..12_i64 {
                    let first = &firsts[(t + i as usize) % 3];
                    let index = (i * 5 + t as i64) % 6;
                    let frame = library
                        .frame_at(
                            first,
                            &open,
                            &FrameRequest::new(0),
                            RATE.frame_to_time(index),
                            &media,
                        )
                        .unwrap();
                    let pixels = media.read_back(&frame).unwrap();
                    let red = (index + 1) as f32 * 20.0 / 255.0;
                    assert_close(pixels.pixel_f32(0, 0), [red, 0.0, 0.0, 1.0], 1e-3);
                }
            });
        }
    });
    assert_eq!(library.open_count(), 3);
}

#[cfg(target_vendor = "apple")]
#[test]
fn movie_frames_by_time() {
    use common::movie::{Codec, frame_of, write_movie};

    let Some(ctx) = common::gpu() else { return };
    let media = MediaGpu::new(ctx);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("lib.mov");
    write_movie(
        &path,
        Codec::H264 { gop: 8 },
        64,
        16,
        FrameRate::FPS_29_97,
        24,
    );
    let library = library();
    let open = OpenOptions::default();
    for index in [5_i64, 6, 20, 2, 23] {
        let time = FrameRate::FPS_29_97.frame_to_time(index);
        let frame = library
            .frame_at(&path, &open, &FrameRequest::new(0), time, &media)
            .unwrap();
        let pixels = media.read_back(&frame).unwrap();
        assert_eq!(i64::from(frame_of(64, |x| pixels.pixel_f32(x, 8))), index);
    }
}

/// Graph prefetch can overlap a consecutive read, but speculative visits to
/// distant playheads or different movies cannot acquire a decoder or seek.
#[cfg(target_vendor = "apple")]
#[test]
fn prefetch_only_continues_an_admitted_movie() {
    use common::movie::{Codec, write_movie};
    use std::time::{Duration, Instant};

    let Some(ctx) = common::gpu() else { return };
    let gpu = Arc::new(MediaGpu::new(ctx));
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("active.mov");
    let other = dir.path().join("other.mov");
    let rate = FrameRate::FPS_30;
    write_movie(&path, Codec::H264 { gop: 30 }, 64, 16, rate, 60);
    std::fs::copy(&path, &other).unwrap();
    let lib = Arc::new(library());
    let open = OpenOptions::default();
    let req = FrameRequest::new(0);
    lib.frame_at(&path, &open, &req, rate.frame_to_time(20), &gpu)
        .unwrap();
    for (file, index) in [(&other, 0), (&path, 0), (&path, 21)] {
        lib.prefetch(file, &open, &req, rate.frame_to_time(index), &gpu);
    }
    let started = Instant::now();
    while lib.cache().stats().frames < 2 {
        assert!(started.elapsed() < Duration::from_secs(5));
        std::thread::sleep(Duration::from_millis(2));
    }
    assert_eq!(lib.decoder_count(&other, &open), 0);
    assert_eq!(lib.decoder_count(&path, &open), 1);
    let misses = lib.cache().stats().misses;
    lib.frame_at(&path, &open, &req, rate.frame_to_time(21), &gpu)
        .unwrap();
    assert_eq!(lib.cache().stats().misses, misses);
}

/// Adjacent layers request precisely the same native picture at two sizes.
/// The small delivery may start read-ahead before the full-size layer runs.
#[cfg(any(target_vendor = "apple", target_os = "windows"))]
#[test]
fn sequential_movie_sizes_share_the_native_picture() {
    let Some(ctx) = common::gpu() else { return };
    let gpu = Arc::new(MediaGpu::new(ctx));
    let path =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/h264-192x128.mp4");
    let lib = library();
    let open = OpenOptions::default();
    let rate = FrameRate::FPS_29_97;
    let mut reference = MediaFormats::builtin().open(&path, &open).unwrap();
    for index in 20..31 {
        let time = rate.frame_to_time(index);
        for downscale in [2, 1] {
            let request = FrameRequest {
                downscale,
                ..FrameRequest::new(index)
            };
            let before = bae_media::timing::thread_events();
            let frame = lib
                .frame_at_ahead(&path, &open, &request, time, &gpu)
                .unwrap();
            let after = bae_media::timing::thread_events();
            if downscale == 1 || index >= 22 {
                assert_eq!(
                    after.seeks, before.seeks,
                    "repeat seek at {index}/{downscale}"
                );
                assert_eq!(
                    after.passed, before.passed,
                    "repeat preroll at {index}/{downscale}"
                );
            }
            // Compare against the decoder's native conversion for each size.
            // Reading both images back also gives speculative jobs time to run.
            let expected = reference.decode_gpu(&request, &gpu).unwrap();
            assert_eq!(
                (frame.width(), frame.height()),
                (expected.width(), expected.height())
            );
            assert_eq!(
                gpu.read_back(&frame).unwrap().data,
                gpu.read_back(&expected).unwrap().data
            );
        }
    }
    assert_eq!(lib.decoder_count(&path, &open), 1);
    assert!(lib.cache().stats().bytes <= lib.cache().stats().budget);
}

/// Nine layers showing one movie a third of a second apart: each gets its own
/// frame and its own decoder (reading on), instead of some of them seeking the
/// decoders of the others back and forth.
#[cfg(target_vendor = "apple")]
#[test]
fn staggered_playheads_get_their_own_decoders() {
    use common::movie::{Codec, frame_of, write_movie};

    let Some(ctx) = common::gpu() else { return };
    let media = Arc::new(MediaGpu::new(ctx));
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("staggered.mov");
    let rate = FrameRate::FPS_30;
    write_movie(&path, Codec::H264 { gop: 100 }, 64, 16, rate, 100);
    let library = library();
    let open = OpenOptions::default();
    for frame in 80..90_i64 {
        for layer in 0..9 {
            let index = frame - layer * 10;
            let got = library
                .frame_at_ahead(
                    &path,
                    &open,
                    &FrameRequest::new(0),
                    rate.frame_to_time(index),
                    &media,
                )
                .unwrap();
            let pixels = media.read_back(&got).unwrap();
            assert_eq!(
                i64::from(frame_of(64, |x| pixels.pixel_f32(x, 8))),
                index % 64
            );
        }
    }
    assert_eq!(library.decoder_count(&path, &open), 9);
}

/// Plays the frames `asked`, up to a file's last one, until reading ahead has
/// gone on with the next pass: more frames are there than were asked for. (One
/// job may just have ended with the last frame, and none has begun since.)
#[track_caller]
fn reads_on(library: &MediaLibrary, asked: std::ops::Range<i64>, show: impl Fn(i64)) {
    use std::time::{Duration, Instant};
    for _ in 0..40 {
        library.cache().clear();
        for index in asked.clone() {
            show(index);
        }
        let started = Instant::now();
        while started.elapsed() < Duration::from_millis(200) {
            if library.cache().stats().frames > asked.clone().count() {
                return;
            }
            std::thread::sleep(Duration::from_millis(2));
        }
    }
    panic!("nothing was read past the last frame");
}

/// A sequence that loops is read ahead over its end, in playback's order.
#[test]
fn a_sequence_that_loops_reads_on_with_its_first_files() {
    use bae_media::sequence::SequencePlayback;

    let Some(ctx) = common::gpu() else { return };
    let gpu = Arc::new(MediaGpu::new(ctx));
    let dir = tempfile::tempdir().unwrap();
    let path = sequence(dir.path(), "loop", 12);
    let library = Arc::new(library());
    let rate = FrameRate::FPS_24;
    let open = OpenOptions::sequence(rate);
    library.info(&path, &open).unwrap();
    library.looped(&path, &open);
    let request = FrameRequest::new(0);
    reads_on(&library, 8..12, |index| {
        let time = rate.frame_to_time(index);
        let schedule = SequencePlayback {
            at: time,
            fps: 24.0,
            speed: 1.0,
            upcoming: (1..=6).map(|n| rate.frame_to_time(n)).collect(),
        };
        let wanted = [(path.clone(), open, request, time)];
        library.prepare_frame(&gpu, wanted, Some(&schedule));
        library
            .frame_at_ahead(&path, &open, &request, time, &gpu)
            .unwrap();
    });
}

/// Footage that loops: near its end the first frames of the next pass are
/// decoded ahead, on the same decoder, and the next pass finds all of its frames.
#[cfg(target_vendor = "apple")]
#[test]
fn a_movie_that_loops_reads_on_with_its_first_frames() {
    use common::movie::{Codec, frame_of, write_movie};

    let Some(ctx) = common::gpu() else { return };
    let media = Arc::new(MediaGpu::new(ctx));
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("loops.mov");
    let rate = FrameRate::FPS_30;
    write_movie(&path, Codec::H264 { gop: 30 }, 64, 16, rate, 60);
    let library = library();
    let open = OpenOptions::default();
    let show = |index: i64| {
        let (request, time) = (FrameRequest::new(0), rate.frame_to_time(index));
        let got = library.frame_at_ahead(&path, &open, &request, time, &media);
        let pixels = media.read_back(&got.unwrap()).unwrap();
        assert_eq!(i64::from(frame_of(64, |x| pixels.pixel_f32(x, 8))), index);
    };
    library.info(&path, &open).unwrap();
    library.looped(&path, &open);
    reads_on(&library, 50..60, show);
    let decoders = library.decoder_count(&path, &open);
    let misses = library.cache().stats().misses;
    show(0);
    assert_eq!(library.cache().stats().misses, misses);
    // Two passes and a bit, the second from the cache.
    for index in 1..60 {
        show(index);
    }
    let misses = library.cache().stats().misses;
    for index in (0..60).chain(0..12) {
        show(index);
    }
    assert_eq!(library.cache().stats().misses, misses);
    assert_eq!(library.decoder_count(&path, &open), decoders);
}

/// Movie decoders hold pools of decoded pictures (GPU memory for hardware
/// decoders): many playheads stay within the decoder budget, decoders
/// unused for a while close (also with nobody asking the library), and a
/// movie whose decoders closed opens one again.
#[cfg(target_vendor = "apple")]
#[test]
fn movie_decoders_stay_within_their_budget_and_close_when_idle() {
    use bae_media::DecoderLimits;
    use common::movie::{Codec, frame_of, write_movie};
    use std::time::{Duration, Instant};

    let Some(ctx) = common::gpu() else { return };
    let media = Arc::new(MediaGpu::new(ctx));
    let dir = tempfile::tempdir().unwrap();
    let rate = FrameRate::FPS_30;
    let (w, h) = (64, 16);
    let paths: Vec<_> = (0..2)
        .map(|i| {
            let path = dir.path().join(format!("budget{i}.mov"));
            write_movie(&path, Codec::H264 { gop: 30 }, w, h, rate, 240);
            path
        })
        .collect();
    let limits = DecoderLimits {
        budget: 4 * u64::from(w * h),
        extra_idle: Duration::from_millis(300),
        idle: Duration::from_millis(600),
    };
    let library = library().with_decoder_limits(limits);
    let open = OpenOptions::default();
    let check = |index: i64, path| {
        let got = library
            .frame_at_ahead(
                path,
                &open,
                &FrameRequest::new(0),
                rate.frame_to_time(index),
                &media,
            )
            .unwrap();
        let pixels = media.read_back(&got).unwrap();
        assert_eq!(
            i64::from(frame_of(64, |x| pixels.pixel_f32(x, 8))),
            index % 64
        );
    };
    // Six playheads 40 frames apart on each movie: twelve decoders without a
    // budget (six per movie); across both movies only four fit.
    for frame in 0..6_i64 {
        for path in &paths {
            for start in 0..6 {
                check(start * 40 + frame, path);
            }
        }
        let (count, load) = library.decoders();
        assert!(
            count <= 4 && load <= limits.budget,
            "{count} decoders, {load}"
        );
    }
    // Left alone: the janitor closes them all (the extra ones after 0.3 s,
    // each movie's last after 0.6 s).
    let started = Instant::now();
    // (A read-ahead job may still hold a closed decoder for a moment.)
    while library.decoders() != (0, 0) && started.elapsed() < Duration::from_secs(10) {
        std::thread::sleep(Duration::from_millis(100));
    }
    assert_eq!(library.decoders(), (0, 0));
    for path in &paths {
        assert_eq!(library.decoder_count(path, &open), 0);
    }
    check(100, &paths[0]);
    assert_eq!(library.decoders().0, 1);
}

/// Many movies (a scrub across a project, layers coming and going): a movie
/// needing its first decoder closes decoders other movies stopped using, so
/// the open decoders stay within the budget instead of one per movie seen;
/// concurrent first reads must stay within it too.
/// Requests for the same new playhead at once open one decoder.
#[cfg(target_vendor = "apple")]
#[test]
fn decoders_of_many_movies_stay_within_the_budget() {
    use bae_media::DecoderLimits;
    use common::movie::{Codec, write_movie};
    use std::time::Duration;

    let Some(ctx) = common::gpu() else { return };
    let media = Arc::new(MediaGpu::new(ctx));
    let dir = tempfile::tempdir().unwrap();
    let rate = FrameRate::FPS_30;
    let (w, h) = (64, 16);
    let paths: Vec<_> = (0..6)
        .map(|i| {
            let path = dir.path().join(format!("many{i}.mov"));
            write_movie(&path, Codec::H264 { gop: 30 }, w, h, rate, 90);
            path
        })
        .collect();
    let cost = u64::from(w * h);
    let library = Arc::new(library().with_decoder_limits(DecoderLimits {
        budget: 3 * cost,
        extra_idle: Duration::from_secs(60),
        idle: Duration::from_secs(60),
    }));
    let open = OpenOptions::default();
    let frame = |path: &std::path::Path, index: i64| {
        library
            .frame_at_ahead(
                path,
                &open,
                &FrameRequest::new(0),
                rate.frame_to_time(index),
                &media,
            )
            .unwrap();
    };
    for path in &paths {
        library.info(path, &open).unwrap();
    }
    assert_eq!(library.decoders(), (0, 0));
    let barrier = std::sync::Barrier::new(paths.len());
    std::thread::scope(|scope| {
        for path in &paths {
            scope.spawn(|| {
                barrier.wait();
                for index in [3, 10, 24] {
                    frame(path, index);
                    let (count, load) = library.decoders();
                    assert!(load <= 3 * cost, "{count} decoders, {load} samples");
                }
            });
        }
    });
    assert!(library.decoders().0 <= 3);
    // A new playhead asked for by several threads at once: one decoder.
    let path = &paths[0];
    frame(path, 0);
    std::thread::scope(|scope| {
        for _ in 0..4 {
            scope.spawn(|| frame(path, 60));
        }
    });
    assert!(library.decoder_count(path, &open) <= 2);
}

/// Builds a container: junk, then each file stored as-is; returns locations.
fn pack(
    container: &std::path::Path,
    files: &[(&str, std::path::PathBuf)],
) -> Vec<bae_media::MediaLocation> {
    let mut bytes = b"PK-ish header junk".to_vec();
    let mut locations = Vec::new();
    for (name, path) in files {
        let data = std::fs::read(path).unwrap();
        locations.push(bae_media::MediaLocation::Embedded {
            container: container.to_owned(),
            offset: bytes.len() as u64,
            len: data.len() as u64,
            name: (*name).to_owned(),
        });
        bytes.extend_from_slice(&data);
        bytes.extend_from_slice(b"--trailer between entries--");
    }
    std::fs::write(container, bytes).unwrap();
    locations
}

#[test]
fn embedded_entries_resolve_to_extracted_files() {
    let src = tempfile::tempdir().unwrap();
    let cache = tempfile::tempdir().unwrap();
    let still = src.path().join("logo.png");
    write_solid_png(&still, 4, 4, [9, 8, 7, 255]);
    let frames: Vec<_> = (1..=3_u8)
        .map(|n| {
            let p = src.path().join(format!("seq_{n:04}.png"));
            write_solid_png(&p, 4, 4, [n * 30, 0, 0, 255]);
            p
        })
        .collect();
    let container = src.path().join("project.baez");
    let mut files = vec![("assets/logo.png", still)];
    let names: Vec<String> = (1..=3)
        .map(|n| format!("assets/shots/seq_{n:04}.png"))
        .collect();
    for (name, path) in names.iter().zip(&frames) {
        files.push((name.as_str(), path.clone()));
    }
    let locations = pack(&container, &files);
    let library = library().with_extract_dir(cache.path());

    let logo = library.resolve(&locations[0]).unwrap();
    assert!(logo.starts_with(cache.path()) && logo.ends_with("assets/logo.png"));
    let frame = library
        .frame_cpu(&logo, &OpenOptions::default(), &FrameRequest::new(0))
        .unwrap();
    assert_eq!(frame.pixel(0, 0), [9, 8, 7, 255]);

    // A sequence: resolve every frame, open the first as a sequence.
    let paths: Vec<_> = locations[1..]
        .iter()
        .map(|l| library.resolve(l).unwrap())
        .collect();
    let open = OpenOptions::sequence(RATE);
    assert_eq!(
        library
            .info(&paths[0], &open)
            .unwrap()
            .video
            .unwrap()
            .frame_count,
        Some(3)
    );
    let frame = library
        .frame_cpu(&paths[0], &open, &FrameRequest::new(2))
        .unwrap();
    assert_eq!(frame.pixel(0, 0), [90, 0, 0, 255]);

    // Resolving again reuses the extraction; files stay as they are.
    let modified = std::fs::metadata(&logo).unwrap().modified().unwrap();
    assert_eq!(library.resolve(&locations[0]).unwrap(), logo);
    assert_eq!(
        std::fs::metadata(&logo).unwrap().modified().unwrap(),
        modified
    );

    // A different container version extracts into a new place.
    std::thread::sleep(std::time::Duration::from_millis(1100));
    let locations = pack(&container, &files);
    let again = library.resolve(&locations[0]).unwrap();
    assert_ne!(again, logo);

    // Disk files pass through; out-of-range entries are refused.
    let disk = bae_media::MediaLocation::File(src.path().join("logo.png"));
    assert_eq!(library.resolve(&disk).unwrap(), src.path().join("logo.png"));
    let bad = bae_media::MediaLocation::Embedded {
        container: container.clone(),
        offset: 10,
        len: 1 << 40,
        name: "assets/huge.mov".into(),
    };
    assert!(library.resolve(&bad).is_err());
}

#[cfg(target_vendor = "apple")]
#[test]
fn embedded_movie_decodes() {
    use common::movie::{Codec, frame_of, write_movie};

    let src = tempfile::tempdir().unwrap();
    let movie = src.path().join("clip.mov");
    write_movie(&movie, Codec::ProRes422, 64, 16, RATE, 6);
    let container = src.path().join("p.baez");
    let locations = pack(&container, &[("assets/footage/clip.mov", movie)]);
    let library = library().with_extract_dir(src.path().join("cache"));
    let path = library.resolve(&locations[0]).unwrap();
    let frame = library
        .frame_cpu(&path, &OpenOptions::default(), &FrameRequest::new(4))
        .unwrap();
    assert_eq!(frame_of(64, |x| frame.pixel_f32(x, 8)), 4);
}

/// Pictures and movies that say how often they were decoded.
#[derive(Clone, Default)]
struct Counted(Arc<std::sync::Mutex<std::collections::BTreeMap<(std::path::PathBuf, i64), u32>>>);

struct CountedSource(Counted, bae_media::MediaInfo);

impl bae_media::MediaFormat for Counted {
    fn id(&self) -> &str {
        "counted"
    }

    fn extensions(&self) -> &[&str] {
        &["movie", "picture"]
    }

    fn sniff(&self, _: &[u8]) -> bool {
        false
    }

    fn is_image(&self) -> bool {
        false
    }

    fn open(&self, path: &std::path::Path) -> Result<Box<dyn MediaSource>, MediaError> {
        let movie = path.extension().is_some_and(|e| e == "movie");
        let info = bae_media::MediaInfo {
            path: path.to_owned(),
            kind: if movie {
                MediaKind::Movie
            } else {
                MediaKind::Still
            },
            format: "counted".into(),
            video: Some(bae_media::VideoInfo {
                width: 640,
                height: 360,
                pixel_aspect: PixelAspect::SQUARE,
                frame_rate: movie.then_some(FrameRate::FPS_30),
                frame_count: movie.then_some(100),
                bit_depth: 8,
                sample_type: bae_media::SampleType::UInt,
                color: ColorInfo::srgb(),
                alpha: AlphaMode::Straight,
                alpha_unlabeled: false,
                matte: [0; 3],
                codec: "counted".into(),
            }),
            audio: Vec::new(),
            timecode: None,
            sequence: None,
        };
        Ok(Box::new(CountedSource(self.clone(), info)))
    }
}

impl MediaSource for CountedSource {
    fn info(&self) -> &bae_media::MediaInfo {
        &self.1
    }

    fn decode_cpu(&mut self, request: &FrameRequest) -> Result<CpuFrame, MediaError> {
        let frame = (self.1.path.clone(), request.index);
        *self.0.0.lock().unwrap().entry(frame).or_default() += 1;
        Ok(CpuFrame {
            width: 640,
            height: 360,
            format: PixelFormat::Rgba8,
            data: vec![200; 640 * 360 * 4],
            alpha: AlphaMode::Straight,
            color: ColorInfo::srgb(),
            pixel_aspect: PixelAspect::SQUARE,
        })
    }
}

/// 31 pictures of 3840 x 2160 took 24 MiB more than the cache had: each of them
/// was decoded and uploaded again for every frame that played.
#[test]
fn a_frame_of_more_pictures_than_the_cache_holds_decodes_each_once() {
    let Some(gpu) = bae_gpu::testing::shared_context() else {
        return;
    };
    let gpu = Arc::new(MediaGpu::new(gpu));
    let counted = Counted::default();
    let formats = MediaFormats::from_formats([Arc::new(counted.clone()) as Arc<dyn MediaFormat>]);
    // Room for 38 of 40 pictures and two movies.
    let cache = Arc::new(FrameCache::new(38 * 640 * 360 * 8));
    let library = Arc::new(MediaLibrary::new(formats, cache));
    let dir = tempfile::tempdir().unwrap();
    let files: Vec<_> = (0..42)
        .map(|i| {
            let kind = if i < 2 { "movie" } else { "picture" };
            let path = dir.path().join(format!("{i:02}.{kind}"));
            std::fs::write(&path, b"counted").unwrap();
            library.source_info(&path, &OpenOptions::default()).unwrap();
            path
        })
        .collect();
    let options = OpenOptions::default();
    for frame in 0..30 {
        let time = FrameRate::FPS_30.frame_to_time(frame);
        let request = FrameRequest::new(0);
        let requests = files.iter().map(|f| (f.clone(), options, request, time));
        library.prepare_frame(&gpu, requests, None);
        for file in &files {
            library
                .frame_at_ahead(file, &options, &request, time, &gpu)
                .unwrap();
        }
    }
    let decoded = counted.0.lock().unwrap();
    let again: Vec<_> = decoded.iter().filter(|(_, n)| **n != 1).collect();
    assert!(again.is_empty(), "decoded more than once: {again:?}");
    assert!(decoded.len() >= 40 + 2 * 30);
}

/// A picture the card has no room for is uploaded for every frame, from memory after the
/// first: it says where it has anything each time, and that is known from then on.
#[test]
fn a_picture_from_memory_still_says_where_it_has_anything() {
    let Some(gpu) = bae_gpu::testing::shared_context() else {
        return;
    };
    let gpu = Arc::new(MediaGpu::new(gpu));
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("margins.png");
    let ink = [20, 8, 30, 20];
    let data: Vec<u8> = (0..32)
        .flat_map(|y| (0..64).map(move |x| (x, y)))
        .flat_map(|(x, y)| {
            let there = (ink[0]..ink[2]).contains(&x) && (ink[1]..ink[3]).contains(&y);
            // (What is transparent has a colour, too.)
            [90, 120, 40, if there { 200 } else { 0 }]
        })
        .collect();
    common::write_png(&path, 64, 32, png::ColorType::Rgba, &data);
    let small = 64 * 32 * 8 / 2;
    let cache = Arc::new(FrameCache::new(small).at_most(small));
    let library = Arc::new(MediaLibrary::new(MediaFormats::builtin(), cache));
    let (options, request) = (OpenOptions::default(), FrameRequest::new(0));
    let source = library.source_info(&path, &options).unwrap();
    assert_eq!(library.picture_ink(&source, &request), None);
    for round in 0..3 {
        let time = FrameRate::FPS_30.frame_to_time(round);
        library.prepare_frame(&gpu, [(path.clone(), options, request, time)], None);
        let frame = library
            .frame_at_ahead(&path, &options, &request, time, &gpu)
            .unwrap();
        assert_eq!(frame.ink, Some(ink), "upload {round}");
        assert_eq!(library.cache().stats().frames, 0);
        let known = library.picture_ink(&source, &request);
        assert_eq!(known, Some((Some(ink), [64, 32])));
        // It is not read from its file again.
        let _ = std::fs::remove_file(&path);
    }
}
