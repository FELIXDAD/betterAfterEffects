//! macOS movie trimming for packaging: keyframe index, GOP-aligned
//! passthrough, exact re-encode. Output frame `i` must show source frame
//! `first_frame + i` (bar code).

#![cfg(target_vendor = "apple")]

mod common;

use bae_media::trim::Trimmer;
use bae_media::{
    FrameRate, FrameRequest, MediaFormats, MediaSource, OpenOptions, Time, TimeRange, TrimMode,
    TrimRequest,
};
use common::movie::{
    Codec, Content, OPAQUE, descriptions, frame_of, write_movie, write_movie_with,
};

const RATE: FrameRate = FrameRate::FPS_25;

fn open(path: &std::path::Path) -> Box<dyn MediaSource> {
    MediaFormats::builtin()
        .open(path, &OpenOptions::default())
        .unwrap()
}

fn request(
    source: &std::path::Path,
    output: &std::path::Path,
    frames: std::ops::Range<i64>,
    mode: TrimMode,
) -> TrimRequest {
    TrimRequest {
        source: source.to_owned(),
        output: output.to_owned(),
        range: TimeRange::new(
            RATE.frame_to_time(frames.start),
            RATE.frame_to_time(frames.end),
        ),
        handles: Time::from_flicks(0),
        mode,
        reencode_codec: None,
    }
}

fn check_offset(output: &std::path::Path, first: i64, count: u64) {
    let mut clip = open(output);
    let video = clip.info().video.clone().unwrap();
    assert_eq!(video.frame_count, Some(count), "{}", output.display());
    for i in [0, 1, count as i64 / 2, count as i64 - 1] {
        let frame = clip.decode_cpu(&FrameRequest::new(i)).unwrap();
        assert_eq!(
            i64::from(frame_of(64, |x| frame.pixel_f32(x, 8))),
            first + i,
            "output frame {i}"
        );
    }
}

#[test]
fn keyframes_come_from_the_sample_table() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("gop.mov");
    write_movie(&path, Codec::H264 { gop: 10 }, 64, 16, RATE, 40);
    let mut source = open(&path);
    // VideoToolbox treats the interval as a maximum (it picks 9 here).
    let sync = source.sync_frames().unwrap();
    assert_eq!(sync[0], 0);
    assert!(sync.len() >= 4, "{sync:?}");
    assert!(
        sync.windows(2).all(|w| w[1] - w[0] <= 10 && w[1] > w[0]),
        "{sync:?}"
    );
    // That these really are sync samples is proven by the passthrough test: a
    // copy starting at one decodes correctly from its first frame.

    let intra = dir.path().join("intra.mov");
    write_movie(&intra, Codec::ProRes422, 64, 16, RATE, 6);
    assert_eq!(open(&intra).sync_frames(), Some((0..6).collect()));
}

#[test]
fn passthrough_copies_whole_gops() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("src.mov");
    write_movie(&source, Codec::H264 { gop: 10 }, 64, 16, RATE, 40);
    let sync = open(&source).sync_frames().unwrap();
    let first = bae_media::trim::gop_start(&sync, 13).unwrap();
    let end = bae_media::trim::next_gop_start(&sync, 26).unwrap();
    assert!(first <= 13 && end > 26);
    let output = dir.path().join("clip.mov");
    let result = bae_media::apple::AvTrimmer
        .trim(&request(&source, &output, 13..27, TrimMode::Passthrough))
        .unwrap();
    assert!(result.passthrough);
    assert_eq!(
        (result.first_frame, result.frame_count),
        (first, (end - first) as u64)
    );
    assert_eq!(
        result.source_range,
        TimeRange::new(RATE.frame_to_time(first), RATE.frame_to_time(end))
    );
    check_offset(&output, first, (end - first) as u64);
    // The copy starts on a keyframe, and its keyframes are the source's.
    let clip_sync = open(&output).sync_frames().unwrap();
    let expected: Vec<i64> = sync
        .iter()
        .filter(|&&k| k >= first && k < end)
        .map(|k| k - first)
        .collect();
    assert_eq!(clip_sync, expected);
}

#[test]
fn reencode_is_frame_exact() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("src.mov");
    write_movie(&source, Codec::H264 { gop: 10 }, 64, 16, RATE, 40);
    let output = dir.path().join("exact.mov");
    let result = bae_media::apple::AvTrimmer
        .trim(&request(&source, &output, 13..27, TrimMode::Reencode))
        .unwrap();
    assert!(!result.passthrough);
    assert_eq!((result.first_frame, result.frame_count), (13, 14));
    assert_eq!(
        open(&output).info().video.as_ref().unwrap().codec,
        "prores422hq"
    );
    check_offset(&output, 13, 14);
}

#[test]
fn intra_codecs_trim_exactly_without_reencoding() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("intra.mov");
    write_movie(&source, Codec::ProRes422, 64, 16, RATE, 20);
    let output = dir.path().join("intra_clip.mov");
    let result = bae_media::apple::AvTrimmer
        .trim(&request(
            &source,
            &output,
            5..9,
            TrimMode::PreferPassthrough,
        ))
        .unwrap();
    assert!(result.passthrough);
    assert_eq!((result.first_frame, result.frame_count), (5, 4));
    check_offset(&output, 5, 4);
}

/// A ProRes 4444 movie as Apple's encoder leaves it, opaque at first and then
/// not: two descriptions of its pictures. The part has one.
#[test]
fn a_part_of_a_movie_with_two_descriptions_has_one() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("two.mov");
    let changing = Content::Changing;
    write_movie_with(&source, Codec::ProRes4444, 64, 16, RATE, 12, changing);
    assert_eq!(descriptions(&source), 2);
    let output = dir.path().join("part.mov");
    let first = i64::from(OPAQUE) - 2;
    let mode = TrimMode::PreferPassthrough;
    let result =
        bae_media::apple::AvTrimmer.trim(&request(&source, &output, first..first + 6, mode));
    assert!(result.unwrap().passthrough);
    assert_eq!(descriptions(&output), 1);
    let (mut whole, mut part) = (open(&source), open(&output));
    for i in 0..6 {
        let own = part.decode_cpu(&FrameRequest::new(i)).unwrap();
        let there = whole.decode_cpu(&FrameRequest::new(first + i)).unwrap();
        assert!(own.data == there.data, "frame {i}");
    }
}

/// How far the decoded pixels of `a` are from `b`: mean and largest
/// difference per RGB channel, in 0–255.
fn difference(a: &bae_media::CpuFrame, b: &bae_media::CpuFrame) -> (f32, f32) {
    assert_eq!((a.width, a.height), (b.width, b.height));
    let (mut sum, mut max, mut n) = (0.0_f32, 0.0_f32, 0.0_f32);
    for y in 0..a.height {
        for x in 0..a.width {
            let (p, q) = (a.pixel_f32(x, y), b.pixel_f32(x, y));
            for c in 0..3 {
                let d = (p[c] - q[c]).abs() * 255.0;
                sum += d;
                max = max.max(d);
                n += 1.0;
            }
        }
    }
    (sum / n, max)
}

/// An exact re-encode keeps the picture: the clip's decoded pixels are the
/// source's, within the noise of one more encode. 8-bit H.264 is handed
/// to the encoder as the decoder's own 4:2:0, without a round trip through
/// RGB; the untagged source (BT.601 at this size) gives the clip its matrix.
#[test]
fn reencode_keeps_the_source_colors() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("src.mov");
    write_movie_with(
        &source,
        Codec::H264 { gop: 10 },
        128,
        64,
        RATE,
        30,
        Content::Textured,
    );
    let output = dir.path().join("exact.mov");
    bae_media::apple::AvTrimmer
        .trim(&request(&source, &output, 5..15, TrimMode::Reencode))
        .unwrap();
    let (mut src, mut clip) = (open(&source), open(&output));
    // The matrix itself: on this pale texture BT.709 read as BT.601 (or the
    // reverse) moves pixels by 0.5–1.4 / 255 on average, at most 2.8, less
    // than the noise of the encode, so the pixels cannot tell.
    let matrix = clip.info().video.as_ref().unwrap().color.matrix;
    assert_eq!(matrix, bae_media::MatrixCoefficients::Bt601);
    for i in 0_i64..10 {
        let a = src.decode_cpu(&FrameRequest::new(5 + i)).unwrap();
        let b = clip.decode_cpu(&FrameRequest::new(i)).unwrap();
        let (mean, max) = difference(&a, &b);
        println!("frame {i}: mean {mean:.2}, max {max:.1} (of 255)");
        // Noise of one more encode of the grain, which grows from P frame to
        // P frame until the next keyframe: on CI's VideoToolbox from 0.65 to
        // 1.04 / 255 on average within six frames and up to 7.9 at single
        // pixels (less here). Video range read as full range moves this pale
        // texture by 6 on average, the code bars' 20 and 235 by 13 and
        // 17.
        assert!(
            mean < 2.0 && max < 12.0,
            "frame {i}: mean {mean}, max {max}"
        );
    }
}

/// `BAE_TRIM_BENCH=<4K H.264 movie>`: seconds to re-encode 2 s of it
/// exactly (frames 30–89 at 30 fps).
#[test]
#[ignore = "set BAE_TRIM_BENCH to a 4K H.264 movie of at least 3 s"]
fn reencode_4k_throughput() {
    let Some(path) = std::env::var_os("BAE_TRIM_BENCH") else {
        return;
    };
    let source = std::path::PathBuf::from(path);
    let rate = open(&source)
        .info()
        .video
        .as_ref()
        .unwrap()
        .frame_rate
        .unwrap();
    let dir = tempfile::tempdir().unwrap();
    let output = dir.path().join("exact.mov");
    let request = TrimRequest {
        source,
        output,
        range: TimeRange::new(rate.frame_to_time(30), rate.frame_to_time(90)),
        handles: Time::from_flicks(0),
        mode: TrimMode::Reencode,
        reencode_codec: None,
    };
    let started = std::time::Instant::now();
    let result = bae_media::apple::AvTrimmer.trim(&request).unwrap();
    let seconds = started.elapsed().as_secs_f64();
    println!(
        "4K exact trim: {} frames in {seconds:.2} s ({:.1} ms a frame)",
        result.frame_count,
        seconds * 1000.0 / result.frame_count as f64
    );
}
