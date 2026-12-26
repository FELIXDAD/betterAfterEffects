//! Prioritize the pipelines referenced by the open Windows project.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, OnceLock, mpsc};

use bae_gpu::{GpuContext, wgpu};
use bae_model::{PrimType, Stage};
use rayon::prelude::*;

use crate::{Implementation, Prewarm, gpu};

struct Project {
    generation: u64,
    gpu: Arc<GpuContext>,
    format: wgpu::TextureFormat,
    read: Box<dyn FnOnce() -> bae_model::Result<Stage> + Send>,
}

static CURRENT: AtomicU64 = AtomicU64::new(0);

/// Builds every effect's pipelines, which `cargo xtask dist` ships compiled for
/// Windows: there the compiler takes a minute for layer styles, 5 to 20 s for
/// Brightness & Contrast, Turbulent Displace or the CC distortions, and the
/// first one to use them would wait for it.
pub fn prepare_distribution(gpu: &Arc<GpuContext>) -> Result<(), bae_render::RenderError> {
    let mut all = Ok(());
    let threads = std::thread::available_parallelism().map_or(4, std::num::NonZero::get);
    for format in [
        wgpu::TextureFormat::Rgba16Float,
        wgpu::TextureFormat::Rgba32Float,
    ] {
        if format == wgpu::TextureFormat::Rgba32Float
            && !gpu
                .features()
                .contains(wgpu::Features::FLOAT32_FILTERABLE | wgpu::Features::FLOAT32_BLENDABLE)
        {
            continue;
        }
        all = all.and(crate::compile_all(gpu, format, threads, false));
    }
    all
}

/// Snapshot the open project. All traversal and pipeline creation run off the UI
/// thread. Replacing the project discards its remaining work on the same pool.
pub fn prepare_project(gpu: Arc<GpuContext>, stage: &Stage, format: wgpu::TextureFormat) {
    static QUEUE: OnceLock<mpsc::Sender<Project>> = OnceLock::new();
    let queue = QUEUE.get_or_init(|| {
        let (tx, rx) = mpsc::channel();
        if let Err(err) = std::thread::Builder::new()
            .name("bae-project-effects".into())
            .spawn(move || prepare_projects(rx))
        {
            tracing::warn!("project effect worker: {err}");
        }
        tx
    });
    let generation = CURRENT.fetch_add(1, Ordering::AcqRel) + 1;
    let _ = queue.send(Project {
        generation,
        gpu,
        format,
        read: stage.snapshot_reader(),
    });
}

fn prepare_projects(rx: mpsc::Receiver<Project>) {
    let workers =
        std::thread::available_parallelism().map_or(1, |n| n.get().saturating_sub(2).max(1));
    let pool = rayon::ThreadPoolBuilder::new()
        .num_threads(workers)
        .thread_name(|i| format!("bae-project-kernel-{i}"))
        .start_handler(|_| bae_gpu::warm_up::lower_priority())
        .build();
    let pool = match pool {
        Ok(pool) => pool,
        Err(err) => {
            tracing::warn!("project effect pool: {err}");
            return;
        }
    };
    for project in rx {
        let current = || CURRENT.load(Ordering::Acquire) == project.generation;
        if !current() {
            continue;
        }
        let Ok(stage) = (project.read)() else {
            continue;
        };
        let mut native = Vec::<Prewarm>::new();
        let mut shaders = Vec::new();
        for path in stage.traverse() {
            if !current() {
                break;
            }
            let Some(prim) = stage.prim(&path) else {
                continue;
            };
            if !prim.is_a(&PrimType::EFFECT)
                || prim.value("enabled").and_then(|v| v.as_bool()) == Some(false)
            {
                continue;
            }
            let name = prim.value("match_name").and_then(|v| v.as_str());
            let mut add = |f: Prewarm| {
                if !native.iter().any(|&known| std::ptr::fn_addr_eq(known, f)) {
                    native.push(f);
                }
            };
            // (Drawn here where those plug-ins are installed.)
            match name {
                Some("PEDG2") => add(crate::effects::deep_glow::prewarm),
                Some("PC_CratesLongShadow") => add(crate::effects::long_shadow::prewarm),
                _ => {}
            }
            let Some(fx) = name.and_then(crate::get) else {
                continue;
            };
            if let Some(f) = fx.prepare {
                add(f);
            } else if let Implementation::Declarative(shader) = &fx.implementation
                && !shaders.iter().any(|known| Arc::ptr_eq(known, shader))
            {
                shaders.push(shader.clone());
            }
        }
        if !current() || native.is_empty() && shaders.is_empty() {
            continue;
        }
        let rt = gpu::runtime(&project.gpu);
        pool.install(|| {
            (0..native.len() + shaders.len())
                .into_par_iter()
                .for_each(|i| {
                    if !current() {
                        return;
                    }
                    let result = if let Some(f) = native.get(i) {
                        f(&rt, project.format)
                    } else {
                        shaders[i - native.len()].prewarm(&project.gpu, project.format)
                    };
                    if let Err(err) = result {
                        tracing::warn!("project effect pipeline: {err}");
                    }
                    bae_gpu::warm_up::request_redraw();
                });
        });
    }
}
