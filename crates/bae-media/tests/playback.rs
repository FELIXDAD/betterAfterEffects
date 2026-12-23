//! Playback of one movie on several layers that start a second apart, many of
//! them about a quarter of one (the layers show different frames of the same
//! file at every comp frame).
//!
//! The benchmark plays each case twice through [`MediaLibrary::frame_at_ahead`]
//! (the path footage layers use): flat out (frames per second the decoders
//! deliver) and paced by the comp clock like the viewer (frames shown and
//! dropped). Run it in release:
//!
//! `cargo test -p bae-media --release --test playback -- --ignored --nocapture`
//!
//! `BAE_PLAYBACK_CASES=h264-1080,hevc-2160` limits the cases (also
//! `hevc10-2160`, 10-bit). The movies are written by the platform encoders
//! (`MediaEncoders`: AVFoundation, Media Foundation); a case whose movie the
//! platform cannot write (Media Foundation writes 8-bit only) is skipped
//! unless `BAE_PLAYBACK_<NAME>` names a movie to play for its 4K case
//! (`BAE_PLAYBACK_HEVC10=D:\clip10.mp4`, at least 6 s long). Each line ends with the
//! decoders' time per frame in each stage (`bae_media::timing`): decode,
//! readback to the CPU, upload (or wrapping the decoder's surface), and the
//! conversion to the working format. 4K also plays at Half resolution
//! (frames asked for downscaled, as footage layers do at Half). After each
//! case come the decoder setups the platform reported (Windows: transforms,
//! and whether frames were decoded on the GPU).

#![cfg(any(target_vendor = "apple", windows))]

mod common;

use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use bae_media::{
    AlphaMode, ColorInfo, CpuFrame, EncodeSettings, FrameCache, FrameRate, FrameRequest,
    MediaEncoders, MediaFormats, MediaGpu, MediaLibrary, OpenOptions, PixelAspect, PixelFormat,
    ProResProfile, Time, VideoCodec,
};
use common::pattern::{Content, frame_of, pixel};

const RATE: FrameRate = FrameRate::FPS_30;
/// Layer `k` starts `k` times so many frames in: a second, for more than five
/// about a quarter of one (16 of them fit in the movie).
fn stagger(layers: i64) -> i64 {
    if layers > 5 { 8 } else { 30 }
}

fn library() -> Arc<MediaLibrary> {
    Arc::new(MediaLibrary::new(
        MediaFormats::builtin(),
        Arc::new(FrameCache::new(1 << 30)),
    ))
}

/// The source time layer `layer` of `layers` shows at comp frame `frame`.
fn layer_time(frame: i64, layer: i64, layers: i64) -> Time {
    RATE.frame_to_time(frame - layer * stagger(layers))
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
    (layers, downscale): (i64, u8),
    frame: i64,
) {
    let open = OpenOptions::default();
    let request = FrameRequest {
        downscale,
        ..FrameRequest::new(0)
    };
    for layer in 0..layers {
        let time = layer_time(frame, layer, layers);
        library.prefetch(path, &open, &request, time, gpu);
    }
    for layer in 0..layers {
        library
            .frame_at_ahead(path, &open, &request, layer_time(frame, layer, layers), gpu)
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
    layers: (i64, u8),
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

/// Writes a benchmark movie: textured frames (the encoder spends bits like
/// on camera footage) at a camera-like bit rate, a keyframe every 2 s.
/// Fails when the platform's encoder cannot write it (Media Foundation
/// writes 8-bit only).
fn write_movie(
    path: &Path,
    codec: VideoCodec,
    bit_depth: u8,
    width: u32,
    height: u32,
    frames: u32,
) -> Result<(), bae_media::MediaError> {
    let mut settings = EncodeSettings::new(path, codec, width, height, RATE);
    settings.keyframe_interval = Some(60);
    settings.bit_depth = bit_depth;
    settings.bit_rate = Some(if height > 1080 {
        60_000_000
    } else {
        15_000_000
    });
    let mut writer = MediaEncoders::builtin().create(&settings)?;
    for i in 0..frames {
        let mut data = Vec::with_capacity(width as usize * height as usize * 4);
        for y in 0..height {
            for x in 0..width {
                let [r, g, b, _] = pixel(Content::Textured, i, x, y, width);
                data.extend_from_slice(&[b, g, r, 255]);
            }
        }
        writer
            .push_frame_owned(CpuFrame {
                width,
                height,
                format: PixelFormat::Bgra8,
                data,
                alpha: AlphaMode::Opaque,
                color: ColorInfo::srgb(),
                pixel_aspect: PixelAspect::SQUARE,
            })
            .unwrap();
    }
    writer.finish().unwrap();
    Ok(())
}

/// The decoders' time per frame in each stage since the last call.
fn stages() -> String {
    bae_media::timing::take()
        .iter()
        .filter(|(_, t)| t.count > 0)
        .map(|(stage, t)| format!("{} {:.2} ms", stage.name(), t.mean().as_secs_f64() * 1e3))
        .collect::<Vec<_>>()
        .join(", ")
}

/// Each staggered layer gets its own frame (not a neighbour's).
fn check_frames(library: &MediaLibrary, gpu: &Arc<MediaGpu>, path: &Path, width: u32, frame: i64) {
    for layer in 0..3 {
        let time = layer_time(frame, layer, 3);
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
    // Long enough for all: comp seconds 4..7 show source seconds 0..7.
    let seconds = 7;
    let frames = seconds * RATE.num / RATE.den;
    let (first, end) = (4 * 30, i64::from(frames));
    let mut report = Vec::new();
    let mut codecs = vec![
        ("h264", VideoCodec::H264, 8),
        ("hevc", VideoCodec::Hevc, 8),
        ("hevc10", VideoCodec::Hevc, 10),
    ];
    if cfg!(target_vendor = "apple") {
        codecs.push(("prores", VideoCodec::ProRes(ProResProfile::Standard), 10));
    }
    for (name, codec, bit_depth) in codecs {
        for (width, height) in [(1920, 1080), (3840, 2160)] {
            let case = format!("{name}-{height}");
            // 10-bit only when asked for.
            let asked = only
                .as_ref()
                .is_some_and(|o| o.split(',').any(|c| c == case));
            if (only.is_some() || name == "hevc10") && !asked {
                continue;
            }
            let ext = if cfg!(windows) { "mp4" } else { "mov" };
            // A movie of the user's (`BAE_PLAYBACK_HEVC10` for hevc10-2160,
            // say) instead of a written one: no frame check, played as far as
            // it goes.
            let given = std::env::var_os(format!("BAE_PLAYBACK_{}", name.to_uppercase()))
                .filter(|_| height > 1080)
                .map(std::path::PathBuf::from);
            let (path, end) = match given {
                Some(path) => {
                    let info = library().info(&path, &OpenOptions::default());
                    let count = info
                        .as_ref()
                        .ok()
                        .and_then(|i| i.video.as_ref()?.frame_count)
                        .unwrap_or(0) as i64;
                    if count <= first + 30 {
                        let why = info.err().map_or_else(
                            || format!("{count} frames, needs more than {}", first + 30),
                            |e| e.to_string(),
                        );
                        println!("{case:<12} skipped: {}: {why}", path.display());
                        continue;
                    }
                    (path, count.min(end))
                }
                None => {
                    let path = dir.path().join(format!("{case}.{ext}"));
                    if let Err(error) = write_movie(&path, codec, bit_depth, width, height, frames)
                    {
                        println!(
                            "{case:<12} skipped: cannot write the movie ({error}); set BAE_PLAYBACK_{} to a {bit_depth}-bit {name} movie of at least 6 s",
                            name.to_uppercase()
                        );
                        continue;
                    }
                    check_frames(&library(), &gpu, &path, width, first + 10);
                    (path, end)
                }
            };
            let mb = std::fs::metadata(&path).unwrap().len() as f64 / 1e6;
            // (layers, downscale): Half resolution asks for half-size frames.
            let counts: &[(i64, u8)] = if height > 1080 {
                &[(1, 1), (2, 1), (4, 1), (8, 1), (16, 1), (4, 2)]
            } else {
                &[(1, 1), (3, 1), (5, 1), (8, 1), (16, 1)]
            };
            for &layers in counts {
                bae_media::timing::take();
                let fast = play(&library(), &gpu, &ctx, &path, layers, first, end, false);
                let fps = f64::from(fast.shown) / fast.elapsed.as_secs_f64();
                let ms = fast.elapsed.as_secs_f64() * 1e3 / f64::from(fast.shown.max(1));
                let per_frame = stages();
                let paced = play(&library(), &gpu, &ctx, &path, layers, first, end, true);
                let (count, downscale) = layers;
                let at = if downscale == 2 { " Half" } else { "     " };
                report.push(format!(
                    "{case:<12} {mb:>5.0} MB  {count} layers{at}  flat out {fps:>6.1} fps ({ms:>5.1} ms)  | at {} fps: {:>3} shown, {:>3} dropped ({} in the first 0.5 s)  | {per_frame}",
                    RATE.num / RATE.den,
                    paced.shown,
                    paced.dropped,
                    paced.dropped_at_start,
                ));
                println!("{}", report.last().unwrap());
            }
            for decoder in bae_media::timing::decoders() {
                report.push(format!("    decoder: {decoder}"));
                println!("{}", report.last().unwrap());
            }
            if path.starts_with(dir.path()) {
                std::fs::remove_file(&path).unwrap();
            }
        }
    }
    println!("Staggered playback:\n  {}", report.join("\n  "));
}
