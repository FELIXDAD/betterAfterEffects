//! Memory of footage playback with several renderers on one GPU, as in the
//! app: the viewer, the playback worker and the live preview each render a
//! comp of 4K movies (two layers a second apart per movie) at their own
//! times. After each step it prints the process's memory (macOS: the
//! footprint and its GPU part, IOAccelerator + IOSurface; Windows: DXGI's
//! count of the process's video memory), the open movie decoders and the
//! decoded frames cached.
//!
//! `cargo test -p bae-render --release --test footage_memory -- --ignored --nocapture`
//!
//! `BAE_FOOTAGE_MEMORY=separate` gives each renderer a library of its own
//! without a decoder budget, as renderers had before 12-03 (each opened its
//! own decoders, up to six per movie, and kept a gigabyte of frames).
//! `BAE_FOOTAGE_MEMORY_FILES=a.mp4;b.mp4` plays those movies instead of
//! writing four (Windows writes 8-bit HEVC only; give real 10-bit files);
//! `BAE_FOOTAGE_MEMORY_DIR=<dir>` keeps the written movies there for the
//! next run; `BAE_FOOTAGE_MEMORY_LOOPS=<n>` adds n rounds of playback and
//! drags (does memory level off?).

#![cfg(all(feature = "media", any(target_vendor = "apple", windows)))]

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use bae_media::{
    AlphaMode, ColorInfo, CpuFrame, DecoderLimits, EncodeSettings, FrameCache, FrameRate,
    MediaEncoders, MediaFormats, MediaLibrary, PixelAspect, PixelFormat, VideoCodec,
};
use bae_model::PrimPath;
use bae_render::{FootageRef, LayerContent, RenderComp, RenderLayer, RenderRequest, Renderer};

const RATE: FrameRate = FrameRate::FPS_30;
const SECONDS: u32 = 6;
/// The second layer of a movie starts this many frames later.
const STAGGER: i64 = 60;

fn p(s: &str) -> PrimPath {
    PrimPath::new(s).unwrap()
}

/// A 4K HEVC movie of flat frames whose gray level changes every frame.
fn write_movie(path: &Path, bits: u8) {
    let (w, h) = (3840, 2160);
    let mut settings = EncodeSettings::new(path, VideoCodec::Hevc, w, h, RATE);
    settings.bit_depth = bits;
    settings.keyframe_interval = Some(30);
    let mut writer = MediaEncoders::builtin().create(&settings).unwrap();
    for i in 0..SECONDS * RATE.num / RATE.den {
        writer
            .push_frame_owned(CpuFrame {
                width: w,
                height: h,
                format: PixelFormat::Bgra8,
                data: vec![(i * 7 % 256) as u8; (w * h * 4) as usize],
                alpha: AlphaMode::Opaque,
                color: ColorInfo::srgb(),
                pixel_aspect: PixelAspect::SQUARE,
            })
            .unwrap();
    }
    writer.finish().unwrap();
}

/// The comp at `frame`: two layers per movie, the second `STAGGER` frames
/// behind.
fn comp_at(movies: &[PathBuf], frame: i64) -> RenderComp {
    let mut comp = RenderComp::new(p("/comps/main"), 3840, 2160);
    for (i, path) in movies.iter().enumerate() {
        for (k, offset) in [0, STAGGER].into_iter().enumerate() {
            comp.layers.push(RenderLayer::new(
                p(&format!("/comps/main/layers/m{i}_{k}")),
                LayerContent::Footage(FootageRef {
                    asset: p(&format!("/assets/m{i}")),
                    name: format!("m{i}"),
                    exr_root_rgba: false,
                    psd_layer: None,
                    file_revision: 0,
                    file: Some(path.clone()),
                    size: None,
                    alphabetical: false,
                    source_time: RATE.frame_to_time((frame - offset).max(0)),
                    sequence: None,
                    blend: None,
                    proxy_of: None,
                }),
            ));
        }
    }
    comp
}

/// "1.2 GB", "340 MB", "16 KB" → bytes.
#[cfg(target_vendor = "apple")]
fn bytes(value: &str, unit: &str) -> u64 {
    let scale: f64 = match unit {
        "GB" => 1e9,
        "MB" => 1e6,
        "KB" => 1e3,
        _ => 1.0,
    };
    (value.parse::<f64>().unwrap_or(0.0) * scale) as u64
}

/// The process's memory: (whole footprint, GPU part) in MB.
#[cfg(target_vendor = "apple")]
fn memory() -> String {
    let out = std::process::Command::new("footprint")
        .arg(std::process::id().to_string())
        .output()
        .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
        .unwrap_or_default();
    let mut total = 0;
    let mut gpu = 0;
    for line in out.lines() {
        let words: Vec<&str> = line.split_whitespace().collect();
        if let Some(at) = words.iter().position(|w| *w == "Footprint:") {
            total = bytes(words[at + 1], words[at + 2]);
        } else if line.contains("IOAccelerator") || line.contains("IOSurface") {
            gpu += words.get(..2).map_or(0, |w| bytes(w[0], w[1]));
        }
    }
    format!(
        "footprint {:>6} MB, GPU {:>6} MB",
        total / 1_000_000,
        gpu / 1_000_000
    )
}

#[cfg(windows)]
fn memory() -> String {
    match bae_media::gpu_memory() {
        Some(m) => format!(
            "GPU memory {:>6} of {:>6} MiB",
            m.used >> 20,
            m.budget >> 20
        ),
        None => "GPU memory unknown".into(),
    }
}

#[test]
#[ignore = "benchmark: writes four 4K movies"]
fn footage_memory_with_several_renderers() {
    let Some(gpu) = bae_gpu::testing::shared_context() else {
        return;
    };
    let separate = std::env::var("BAE_FOOTAGE_MEMORY").is_ok_and(|v| v == "separate");
    let dir = tempfile::tempdir().unwrap();
    let keep = std::env::var_os("BAE_FOOTAGE_MEMORY_DIR").map(PathBuf::from);
    let movies: Vec<PathBuf> = match std::env::var("BAE_FOOTAGE_MEMORY_FILES") {
        Ok(list) => list.split(';').map(PathBuf::from).collect(),
        Err(_) => (0..4)
            .map(|i| {
                let ext = if cfg!(windows) { "mp4" } else { "mov" };
                let path = keep
                    .as_deref()
                    .unwrap_or(dir.path())
                    .join(format!("m{i}.{ext}"));
                if !path.exists() {
                    write_movie(&path, if cfg!(windows) { 8 } else { 10 });
                }
                path
            })
            .collect(),
    };
    // As in the app's viewer (gpu_preview), playback and live preview.
    let config = |frame_cache_bytes| bae_render::RendererConfig {
        frame_cache_bytes,
        pool_idle_bytes: 128 << 20,
    };
    let mut renderers: Vec<Renderer> = [512 << 20, 0, 0]
        .into_iter()
        .map(|cache| Renderer::with_config(gpu.clone(), config(cache)))
        .collect();
    if separate {
        for r in &mut renderers {
            let library = MediaLibrary::new(
                MediaFormats::builtin(),
                Arc::new(FrameCache::new(bae_media::DEFAULT_CACHE_BUDGET)),
            )
            .with_decoder_limits(DecoderLimits {
                budget: u64::MAX / 4,
                extra_idle: Duration::from_secs(3),
                idle: Duration::from_secs(365 * 86_400),
            });
            r.set_media_library(Arc::new(library));
        }
    }
    let report = |step: &str, renderers: &[Renderer]| {
        gpu.wait_idle().unwrap();
        let mut libraries: Vec<&Arc<MediaLibrary>> = Vec::new();
        for r in renderers {
            if !libraries.iter().any(|l| Arc::ptr_eq(l, r.media_library())) {
                libraries.push(r.media_library());
            }
        }
        let decoders: usize = libraries.iter().map(|l| l.decoders().0).sum();
        let cached: u64 = libraries.iter().map(|l| l.cache().stats().bytes).sum();
        let rendered: u64 = renderers
            .iter()
            .map(|r| r.frame_cache().stats().bytes)
            .sum();
        let pooled: u64 = renderers.iter().map(|r| r.pool_stats().bytes).sum();
        println!(
            "{step:<24} {}  | {} libraries, {decoders:>2} movie decoders, {:>5} MiB decoded frames | renderers: {:>4} MiB frames, {:>4} MiB pools",
            memory(),
            libraries.len(),
            cached >> 20,
            rendered >> 20,
            pooled >> 20,
        );
    };
    let full = RenderRequest::full();
    let half = RenderRequest {
        resolution: bae_render::Resolution::Half,
        ..RenderRequest::full()
    };
    println!(
        "{} movies, {} layers, {}",
        movies.len(),
        movies.len() * 2,
        if separate {
            "a library per renderer (as before)"
        } else {
            "one library for all renderers"
        }
    );
    report("start", &renderers);
    let (viewer, playback, live) = (0, 1, 2);
    let render = |renderers: &mut [Renderer], r: usize, frame: i64, request: &RenderRequest| {
        let frame = renderers[r]
            .render_frame(&comp_at(&movies, frame), request)
            .unwrap();
        assert!(frame.warnings.is_empty(), "{:?}", frame.warnings);
    };
    render(&mut renderers, viewer, 70, &full);
    report("viewer: first frame", &renderers);
    for frame in 70..130 {
        render(&mut renderers, playback, frame, &half);
    }
    report("playback: 2 s at Half", &renderers);
    for frame in [80, 150, 100, 170, 90, 120] {
        render(&mut renderers, live, frame, &full);
    }
    report("live preview: 6 drags", &renderers);
    for frame in [175, 75, 140, 95, 160, 110] {
        render(&mut renderers, viewer, frame, &full);
    }
    report("viewer: 6 scrubs", &renderers);
    for frame in 100..160 {
        render(&mut renderers, playback, frame, &half);
    }
    report("playback: 2 s again", &renderers);
    // Longer use: does memory level off?
    let loops = std::env::var("BAE_FOOTAGE_MEMORY_LOOPS")
        .ok()
        .and_then(|n| n.parse().ok())
        .unwrap_or(0);
    for round in 0..loops {
        let start = 60 + round % 4 * 25;
        for frame in start..start + 60 {
            render(&mut renderers, playback, frame, &half);
        }
        for frame in [start + 70, start + 5, start + 40] {
            render(&mut renderers, live, frame, &full);
            render(&mut renderers, viewer, frame + 3, &full);
        }
        report(&format!("round {}", round + 1), &renderers);
    }
    std::thread::sleep(Duration::from_secs(12));
    report("left alone for 12 s", &renderers);
    #[cfg(target_vendor = "apple")]
    if std::env::var_os("BAE_FOOTAGE_MEMORY_CATEGORIES").is_some() {
        let out = std::process::Command::new("footprint")
            .arg(std::process::id().to_string())
            .output()
            .unwrap();
        for line in String::from_utf8_lossy(&out.stdout).lines().take(16) {
            println!("  {line}");
        }
    }
}
