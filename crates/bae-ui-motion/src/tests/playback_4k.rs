//! Run explicitly in release mode on a hardware adapter (see docs/perf.md).

use super::Harness;
use crate::gpu_preview::{GpuPreview, PreviewEffects, PreviewSources};
use bae_anim::Evaluator;
use bae_app::AppBuilder;
use bae_gpu::{
    GpuContext, GpuContextDescriptor, timer::GpuTimer, viewport::ViewportTextureRegistry,
};
use bae_model::{FrameRate, PrimPath};
use serde_json::json;
use std::sync::Arc;
use std::time::Instant;

pub(super) fn scene(count: usize, effects: bool) -> (Harness, PrimPath) {
    let mut h = Harness::new();
    let mut modules = AppBuilder::new();
    modules.add_module(bae_effects::EffectsModule);
    modules
        .register_arc::<dyn bae_render::SourceProvider>(
            bae_vector::SHAPE_PROVIDER,
            Arc::new(bae_vector::render::ShapeProvider::new()),
        )
        .unwrap();
    let mut app = modules.build();
    bae_motion::effect::register_effect_commands(&mut h.reg, app.registry());
    h.resources.insert(PreviewEffects(app.registry()));
    h.resources.insert(PreviewSources(app.registry()));
    let comp = h.run(
        "comp.create",
        json!({"name":"Playback","width":3840,"height":2160,"fps":60}),
    );
    let comp = PrimPath::new(comp["path"].as_str().unwrap()).unwrap();
    let cols = if count == 100 { 10 } else { 40 };
    let rows = count.div_ceil(cols);
    for i in 0..count {
        let position = [
            (i % cols * 3840 + 1920) / cols,
            (i / cols * 2160 + 1080) / rows,
        ];
        let layer = h.run(
            "layer.create",
            json!({"comp":comp,"name":format!("R{i:04}"),
            "kind":"shape","shape":"rect","position":position}),
        );
        let path = &layer["path"];
        h.run(
            "attr.set_expression",
            json!({"path":path,"attr":"transform:rotation","source":"time*1000"}),
        );
        if effects && i % 10 == 0 {
            for name in ["ADBE Gaussian Blur 2", "ADBE Glo2"] {
                h.run("effect.apply", json!({"layers":[path],"match_name":name}));
            }
        }
    }
    (h, comp)
}

// WDDM accumulates scheduled GPU-engine execution in 100 ns ticks. Query
// outside the measured loop, with the queue idle. The timestamp-query span
// also includes gaps between the many Vello submissions in the baseline.
#[cfg(windows)]
fn engine_ms() -> Option<f64> {
    use std::os::windows::process::CommandExt;
    let script = format!(
        "(Get-CimInstance Win32_PerfRawData_GPUPerformanceCounters_GPUEngine -Filter \"Name LIKE 'pid_{}_%'\" | Measure-Object RunningTime -Sum).Sum",
        std::process::id()
    );
    let out = std::process::Command::new("powershell.exe")
        .creation_flags(0x08000000)
        .args(["-NoProfile", "-NonInteractive", "-Command", &script])
        .output()
        .ok()?;
    out.status.success().then_some(())?;
    Some(
        std::str::from_utf8(&out.stdout)
            .ok()?
            .trim()
            .parse::<f64>()
            .ok()?
            / 10_000.0,
    )
}

#[cfg(not(windows))]
fn engine_ms() -> Option<f64> {
    None
}

/// A headless hardware adapter for the playback benchmarks.
pub(super) fn bench_gpu() -> Arc<GpuContext> {
    let gpu = GpuContext::new_headless(GpuContextDescriptor {
        validation: false,
        allow_software_fallback: false,
        panic_on_uncaptured_error: true,
        ..GpuContextDescriptor::default().with_env()
    })
    .unwrap();
    let info = gpu.adapter_info();
    println!(
        "adapter={} backend={:?} driver={} {}",
        info.name, info.backend, info.driver, info.driver_info
    );
    gpu
}

/// `BAE_BENCH_FRAMES` (default 24).
pub(super) fn bench_frames() -> u32 {
    let frames: u32 = std::env::var("BAE_BENCH_FRAMES").map_or(24, |v| v.parse().unwrap());
    assert!((1..=240).contains(&frames));
    frames
}

/// What one group measured: throughput over `frames` new frames, then the
/// same again timed for the CPU, the GPU queue and the texture pool.
pub(super) struct Measured {
    pub fps: f64,
    pub cpu_ms: f64,
    pub eval_ms: f64,
    pub queue_ms: String,
    pub engine_ms: Option<f64>,
    pub new_textures: f64,
    pub pool_textures: usize,
    pub pool_mib: f64,
    pub stopped_pool_textures: usize,
    pub stopped_pool_mib: f64,
    /// Frames the viewer could not show complete (something still
    /// preparing): they cost less, so the numbers are not comparable.
    pub incomplete: u32,
    /// Frames in the viewer's frame cache at the end (what the GPU budget
    /// left it).
    pub cached_frames: usize,
    pub layers: usize,
}

impl std::fmt::Display for Measured {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "layers={} cpu_ms={:.3} eval_ms={:.3} gpu_queue_ms={} engine_ms={:?} fps={:.2} new_textures_per_frame={:.2} pool_textures={} pool_mib={:.1} stopped_pool_textures={} stopped_pool_mib={:.1} incomplete={} cached_frames={}",
            self.layers,
            self.cpu_ms,
            self.eval_ms,
            self.queue_ms,
            self.engine_ms,
            self.fps,
            self.new_textures,
            self.pool_textures,
            self.pool_mib,
            self.stopped_pool_textures,
            self.stopped_pool_mib,
            self.incomplete,
            self.cached_frames
        )
    }
}

/// Plays `path` of `h` in the viewer's renderer at 60 fps: `warm_up` frames,
/// `frames` frames for throughput, `frames` more timed. `size` is the comp's.
pub(super) fn measure(
    gpu: &Arc<GpuContext>,
    h: &Harness,
    path: &PrimPath,
    size: [u32; 2],
    warm_up: u32,
    frames: u32,
    shot: Option<&std::path::Path>,
) -> Measured {
    let mut timer = GpuTimer::new(gpu, frames).expect("GPU timestamps required");
    let queue_timestamps = timer.supports_encoder_timestamps();
    let registry = Arc::new(ViewportTextureRegistry::new());
    let mut preview = GpuPreview::with(gpu.clone(), registry.clone());
    registry.set_display_handle(preview.viewport(), Some(1));
    let mut eval = Evaluator::new();
    let mut cpu_ms = 0.0;
    let mut eval_ms = 0.0;
    let mut layers = 0;
    let mut incomplete = 0;
    // The viewer renderer's texture pool after the last frame.
    let stats = std::cell::Cell::new(bae_render::PoolStats::default());
    let mut render = |frame: u32, timed: bool, timer: &mut GpuTimer| {
        let start = Instant::now();
        let time = FrameRate::FPS_60.frame_to_time(i64::from(frame));
        let comp = eval.evaluate_comp(&h.stage, path, time).unwrap();
        let evaluation = start.elapsed();
        layers = comp.layers.len();
        assert!(comp.errors.is_empty(), "{:?}", comp.errors);
        let scope = (timed && queue_timestamps).then(|| {
            let scope = timer.scope("preview queue").unwrap();
            let mut encoder = gpu.device().create_command_encoder(&Default::default());
            timer.write_begin(&mut encoder, scope);
            gpu.queue().submit([encoder.finish()]);
            scope
        });
        let encode = Instant::now();
        // `BAE_BENCH_FACTOR`: the viewer's resolution (3: Third, as Auto
        // gives a 4K comp in a 1080p viewer).
        let factor: u32 = std::env::var("BAE_BENCH_FACTOR").map_or(1, |v| v.parse().unwrap());
        preview
            .frame(&h.resources, &h.stage, &comp, [factor; 2], None, false)
            .expect("published preview");
        if frame >= warm_up && preview.preparing {
            incomplete += 1;
        }
        stats.set(preview.pool_stats());
        if timed {
            cpu_ms += (evaluation + encode.elapsed()).as_secs_f64() * 1000.0;
            eval_ms += evaluation.as_secs_f64() * 1000.0;
        }
        if let Some(scope) = scope {
            let mut encoder = gpu.device().create_command_encoder(&Default::default());
            timer.write_end(&mut encoder, scope);
            gpu.queue().submit([encoder.finish()]);
        }
    };
    for f in 0..warm_up {
        render(f, false, &mut timer);
        // Let decoders and background compiles catch up between warm-up frames.
        if f + 1 < warm_up {
            gpu.wait_idle().unwrap();
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    }
    gpu.wait_idle().unwrap();
    let engine_start = engine_ms();
    let wall = Instant::now();
    for f in warm_up..warm_up + frames {
        render(f, false, &mut timer);
    }
    gpu.wait_idle().unwrap();
    let fps = f64::from(frames) / wall.elapsed().as_secs_f64();
    let busy = engine_start
        .zip(engine_ms())
        .map(|(a, b)| (b - a) / f64::from(frames));
    timer.reset();
    let created = stats.get().created;
    for f in warm_up + frames..warm_up + frames * 2 {
        render(f, true, &mut timer);
    }
    let pool = stats.get();
    let cached_frames = preview.cached_frames();
    let new_textures = (pool.created - created) as f64 / f64::from(frames);
    let n = f64::from(frames);
    let queue_ms = if queue_timestamps {
        let mut encoder = gpu.device().create_command_encoder(&Default::default());
        timer.resolve(&mut encoder);
        gpu.queue().submit([encoder.finish()]);
        let samples = timer.read(gpu).unwrap();
        let ms = samples.iter().map(|s| s.millis()).sum::<f64>() / n;
        format!("{ms:.3}")
    } else {
        gpu.wait_idle().unwrap();
        "unavailable".into()
    };
    assert_eq!(registry.get(preview.viewport()).unwrap().size, size);
    // The last frame as a PNG (to check what was drawn).
    if let Some(file) = shot
        && let Some((texture, _)) = preview.output()
    {
        let image = bae_gpu::transfer::read_texture(gpu, &texture).unwrap();
        let mut rgba = Vec::with_capacity((image.width * image.height * 4) as usize);
        for y in 0..image.height {
            for x in 0..image.width {
                rgba.extend_from_slice(&image.pixel(x, y)[..4]);
            }
        }
        let out = std::io::BufWriter::new(std::fs::File::create(file).unwrap());
        let mut encoder = png::Encoder::new(out, image.width, image.height);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        encoder
            .write_header()
            .unwrap()
            .write_image_data(&rgba)
            .unwrap();
    }
    // Stopped: the pool goes back to its budgets.
    std::thread::sleep(std::time::Duration::from_millis(300));
    preview.end_continuous_if_idle();
    let stopped = preview.pool_stats();
    let mib = |bytes: u64| bytes as f64 / f64::from(1 << 20);
    Measured {
        fps,
        cpu_ms: cpu_ms / n,
        eval_ms: eval_ms / n,
        queue_ms,
        engine_ms: busy,
        new_textures,
        pool_textures: pool.textures,
        pool_mib: mib(pool.bytes),
        stopped_pool_textures: stopped.textures,
        stopped_pool_mib: mib(stopped.bytes),
        incomplete,
        cached_frames,
        layers,
    }
}

#[test]
#[ignore = "4K hardware playback benchmark"]
fn playback_4k() {
    let frames = bench_frames();
    let gpu = bench_gpu();
    for (layers, effects) in [(100, false), (1000, false), (100, true)] {
        let (h, path) = scene(layers, effects);
        let m = measure(&gpu, &h, &path, [3840, 2160], 3, frames, None);
        assert_eq!(m.layers, layers);
        println!("effects={effects} frames={frames} {m}");
    }
}
