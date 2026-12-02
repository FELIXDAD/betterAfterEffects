//! Playback of one movie on several layers that start a second apart (the
//! layers show different frames of the same file at every comp frame).
//!
//! The benchmark plays each case twice through [`MediaLibrary::frame_at_ahead`]
//! (the path footage layers use): flat out (frames per second the decoders
//! deliver) and paced by the comp clock like the viewer (frames shown and
//! dropped). Run it in release:
//!
//! `cargo test -p bae-media --release --test playback -- --ignored --nocapture`
//!
//! `BAE_PLAYBACK_CASES=h264-1080,hevc-2160` limits the cases.

#![cfg(target_vendor = "apple")]

mod common;

use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use bae_media::{
    FrameCache, FrameRate, FrameRequest, MediaFormats, MediaGpu, MediaLibrary, OpenOptions, Time,
};
use common::movie::{Codec, Content, frame_of, write_movie_with};

const RATE: FrameRate = FrameRate::FPS_30;
/// Layer `k` starts at `k` seconds.
const STAGGER_SECONDS: i64 = 1;

fn library() -> Arc<MediaLibrary> {
    Arc::new(MediaLibrary::new(
        MediaFormats::builtin(),
        Arc::new(FrameCache::new(bae_media::DEFAULT_CACHE_BUDGET)),
    ))
}

/// The source time layer `layer` shows at comp frame `frame`.
fn layer_time(frame: i64, layer: i64) -> Time {
    RATE.frame_to_time(frame - layer * STAGGER_SECONDS * i64::from(RATE.num) / i64::from(RATE.den))
}

struct Run {
    shown: u32,
    dropped: u32,
    /// Of `dropped`, in the first half second.
    dropped_at_start: u32,
    elapsed: Duration,
}

/// Frames of one comp frame: prefetch all (what the renderer does before
/// drawing the first), take each, wait for the GPU.
fn show(
    library: &Arc<MediaLibrary>,
    gpu: &Arc<MediaGpu>,
    ctx: &bae_gpu::GpuContext,
    path: &Path,
    layers: i64,
    frame: i64,
) {
    let (open, request) = (OpenOptions::default(), FrameRequest::new(0));
    for layer in 0..layers {
        library.prefetch(path, &open, &request, layer_time(frame, layer), gpu);
    }
    for layer in 0..layers {
        library
            .frame_at_ahead(path, &open, &request, layer_time(frame, layer), gpu)
            .unwrap();
    }
    ctx.wait_idle().unwrap();
}

/// Plays comp frames `first..end` with `layers` staggered layers, starting
/// on the frame shown before (like the viewer: playback starts from the
/// frame on screen). Paced: the comp clock runs in real time and late frames
/// are skipped (the viewer shows the newest frame due); flat out: every
/// frame, back to back.
#[allow(clippy::too_many_arguments)]
fn play(
    library: &Arc<MediaLibrary>,
    gpu: &Arc<MediaGpu>,
    ctx: &bae_gpu::GpuContext,
    path: &Path,
    layers: i64,
    first: i64,
    end: i64,
    paced: bool,
) -> Run {
    let frame_time = RATE.frame_to_time(1).as_seconds();
    show(library, gpu, ctx, path, layers, first);
    let first = first + 1;
    let start = Instant::now();
    let (mut shown, mut dropped, mut dropped_at_start, mut last) = (0, 0, 0, first - 1);
    loop {
        let frame = if paced {
            let due = first + (start.elapsed().as_secs_f64() / frame_time) as i64;
            if due <= last {
                let next = (last + 1 - first) as f64 * frame_time;
                std::thread::sleep(Duration::from_secs_f64(next).saturating_sub(start.elapsed()));
                continue;
            }
            due
        } else {
            last + 1
        };
        if frame >= end {
            break;
        }
        dropped += (frame - last - 1) as u32;
        if frame - first < 15 {
            dropped_at_start += (frame - last - 1) as u32;
        }
        show(library, gpu, ctx, path, layers, frame);
        shown += 1;
        last = frame;
    }
    Run {
        shown,
        dropped,
        dropped_at_start,
        elapsed: start.elapsed(),
    }
}

/// Each staggered layer gets its own frame (not a neighbour's).
fn check_frames(library: &MediaLibrary, gpu: &Arc<MediaGpu>, path: &Path, width: u32, frame: i64) {
    for layer in 0..3 {
        let time = layer_time(frame, layer);
        let got = library
            .frame_at_ahead(
                path,
                &OpenOptions::default(),
                &FrameRequest::new(0),
                time,
                gpu,
            )
            .unwrap();
        let pixels = gpu.read_back(&got).unwrap();
        let code = frame_of(width, |x| pixels.pixel_f32(x, 4));
        let want = RATE.time_to_frame(time) % 64;
        assert_eq!(i64::from(code), want, "layer {layer} at comp frame {frame}");
    }
}

#[test]
#[ignore = "benchmark: writes 1080p and 4K movies"]
fn staggered_layers_of_one_movie() {
    let Some(ctx) = common::gpu() else { return };
    let gpu = Arc::new(MediaGpu::new(ctx.clone()));
    let dir = tempfile::tempdir().unwrap();
    let only = std::env::var("BAE_PLAYBACK_CASES").ok();
    // Long enough for 5 layers: comp seconds 4..7 show source seconds 0..7.
    let seconds = 7;
    let frames = seconds * RATE.num / RATE.den;
    let (first, end) = (4 * 30, i64::from(frames));
    let mut report = Vec::new();
    for (name, codec) in [
        ("h264", Codec::H264 { gop: 60 }),
        ("hevc", Codec::Hevc { gop: 60 }),
        ("prores", Codec::ProRes422),
    ] {
        for (width, height) in [(1920, 1080), (3840, 2160)] {
            let case = format!("{name}-{height}");
            if only
                .as_ref()
                .is_some_and(|o| !o.split(',').any(|c| c == case))
            {
                continue;
            }
            let path = dir.path().join(format!("{case}.mov"));
            write_movie_with(&path, codec, width, height, RATE, frames, Content::Textured);
            let mb = std::fs::metadata(&path).unwrap().len() as f64 / 1e6;
            check_frames(&library(), &gpu, &path, width, first + 10);
            for layers in [1, 3, 5] {
                let fast = play(&library(), &gpu, &ctx, &path, layers, first, end, false);
                let paced = play(&library(), &gpu, &ctx, &path, layers, first, end, true);
                let fps = f64::from(fast.shown) / fast.elapsed.as_secs_f64();
                report.push(format!(
                    "{case:<12} {mb:>6.0} MB  {layers} layers  flat out {fps:>6.1} fps  | at {} fps: {:>3} shown, {:>3} dropped ({} in the first 0.5 s)",
                    RATE.num / RATE.den,
                    paced.shown,
                    paced.dropped,
                    paced.dropped_at_start,
                ));
                println!("{}", report.last().unwrap());
            }
            std::fs::remove_file(&path).unwrap();
        }
    }
    println!(
        "Staggered playback ({STAGGER_SECONDS} s apart):\n  {}",
        report.join("\n  ")
    );
}
