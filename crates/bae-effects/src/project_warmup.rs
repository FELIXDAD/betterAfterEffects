//! Prioritize the pipelines referenced by the open Windows project.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, OnceLock, mpsc};

use bae_gpu::{GpuContext, wgpu};
use bae_model::{PrimType, Stage};
use rayon::prelude::*;

use crate::{Implementation, Prewarm, gpu};

type ReadEffects = Box<dyn FnOnce() -> Option<Arc<[String]>> + Send>;

struct Project {
    generation: u64,
    gpu: Arc<GpuContext>,
    format: wgpu::TextureFormat,
    effects: ReadEffects,
}

static CURRENT: AtomicU64 = AtomicU64::new(0);

/// Build the common native pipelines that `cargo xtask dist` ships for Windows.
pub fn prepare_distribution(gpu: &Arc<GpuContext>) -> Result<(), bae_render::RenderError> {
    let rt = gpu::runtime(gpu);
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
        crate::effects::color::lumetri::prewarm(&rt, format)?;
        crate::blur::prewarm(&rt, format)?;
    }
    Ok(())
}

/// Snapshot the open project. All traversal and pipeline creation run off the UI
/// thread. Replacing the project discards its remaining work on the same pool.
pub fn prepare_project(gpu: Arc<GpuContext>, stage: &Stage, format: wgpu::TextureFormat) {
    let read = stage.snapshot_reader();
    enqueue(
        gpu,
        format,
        Box::new(move || {
            let stage = read().ok()?;
            let names = stage
                .traverse()
                .into_iter()
                .filter_map(|path| {
                    let prim = stage.prim(&path)?;
                    enabled_project_effect(&prim).map(str::to_owned)
                })
                .collect();
            Some(names)
        }),
    );
}

/// The pipeline name used by an enabled effect in a project index.
pub fn enabled_project_effect<'a>(prim: &bae_model::PrimView<'a>) -> Option<&'a str> {
    if !prim.is_a(&PrimType::EFFECT)
        || prim.value("enabled").and_then(|v| v.as_bool()) == Some(false)
    {
        return None;
    }
    prim.value("match_name").and_then(|v| v.as_str())
}

/// A desktop open already indexed the candidate document on its reader. Warm
/// those pipelines without taking a second Loro snapshot of the live project.
pub fn prepare_project_with_effects(
    gpu: Arc<GpuContext>,
    names: Arc<[String]>,
    format: wgpu::TextureFormat,
) {
    enqueue(gpu, format, Box::new(move || Some(names)));
}

fn enqueue(gpu: Arc<GpuContext>, format: wgpu::TextureFormat, effects: ReadEffects) {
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
        effects,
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
        let Some(effects) = (project.effects)() else {
            continue;
        };
        let mut native = Vec::<Prewarm>::new();
        let mut shaders = Vec::new();
        for name in effects.iter() {
            if !current() {
                break;
            }
            let Some(fx) = crate::get(name) else {
                continue;
            };
            if let Some(f) = fx.prepare {
                if !native.iter().any(|&known| std::ptr::fn_addr_eq(known, f)) {
                    native.push(f);
                }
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
