//! # bae-aex — After Effects effect plug-ins in BAE
//!
//! The effects installed for AE (`.plugin` / `.bundle` on macOS, `.aex` on
//! Windows) are found in AE's plug-in folders, described once by
//! `bae-aex-runner` (their parameters), and registered in BAE's effect
//! registries like BAE's own effects: they appear in Effects & Presets and
//! the Effects menu, their parameters in Effect Controls. Each frame renders
//! in the runner process (docs/spec/aex-compat.md).

pub mod catalog;
pub mod effect;
pub mod gpu_frame;
mod input_reuse;
pub mod learned;
mod several;
mod sound;
mod tree;

use std::path::PathBuf;
use std::sync::Arc;

/// Environment variable naming the runner executable (development, tests).
pub const RUNNER_ENV: &str = "BAE_AEX_RUNNER";
/// Environment variable with more folders to find AE plug-ins in (a path
/// list, searched after AE's own folders).
pub const PLUGIN_PATH_ENV: &str = "BAE_AEX_PLUGIN_PATH";
/// Set to 1: only in those (tests on a computer with many plug-ins).
pub const ONLY_PLUGIN_PATH_ENV: &str = "BAE_AEX_ONLY_PLUGIN_PATH";

/// The folders AE plug-ins are found in: AE's, then [`PLUGIN_PATH_ENV`].
pub fn plugin_folders() -> Vec<PathBuf> {
    let only = std::env::var_os(ONLY_PLUGIN_PATH_ENV).is_some_and(|v| v == "1");
    let mut folders = match only {
        true => Vec::new(),
        false => bae_aex_host::scan::ae_folders(),
    };
    if let Some(extra) = std::env::var_os(PLUGIN_PATH_ENV) {
        folders.extend(std::env::split_paths(&extra).filter(|p| !p.as_os_str().is_empty()));
    }
    folders
}

/// The animation presets that come with the After Effects installed here: its
/// name and its Presets folder.
pub fn ae_presets() -> Option<(String, PathBuf)> {
    bae_aex_host::scan::ae_presets()
}

/// The `bae-aex-runner` executable: [`RUNNER_ENV`], or the one next to BAE.
pub fn runner_exe() -> Option<PathBuf> {
    if let Some(path) = std::env::var_os(RUNNER_ENV) {
        return Some(path.into());
    }
    let name = format!("bae-aex-runner{}", std::env::consts::EXE_SUFFIX);
    let path = std::env::current_exe().ok()?.parent()?.join(name);
    path.is_file().then_some(path)
}

/// Registers the installed AE effects: in the background for the app
/// (startup must not wait for plug-ins to be described), before returning
/// with `wait` (a command-line render needs them). Needs the plugin runtime
/// and the app's folders in the resources.
pub fn load_installed(app: &mut bae_app::App, wait: bool) {
    // The frame passes compile at startup, not on the first plug-in frame.
    let owner = bae_app::Owner::plugin(catalog::OWNER);
    let _ = app.registry::<dyn bae_gpu::warm_up::WarmUp>().register_arc(
        owner,
        "aex.frame",
        Arc::new(FrameWarmUp),
    );
    let (Some(runtime), Some(dirs)) = (
        app.resource::<bae_plugin::PluginRuntime>(),
        app.resource::<bae_platform::AppDirs>(),
    ) else {
        return;
    };
    let Some(runner) = runner_exe() else {
        tracing::info!("bae-aex-runner not found: AE plug-ins are not loaded");
        return;
    };
    let registries = runtime.registries().clone();
    let notices = runtime.with_host(|h| h.notices().clone());
    let cache = Arc::new(catalog::CacheFile::new(dirs.cache.join("aex-plugins.json")));
    if !wait {
        app.insert_resource(catalog::SaveOnExit(cache.clone()));
    }
    let (pending, registering) = bae_app::PendingRegistrations::start();
    let register = move || {
        let folders = plugin_folders();
        let done = catalog::register_installed(
            &registries,
            &notices,
            &runner,
            &cache,
            &folders,
            registering,
            !wait,
        );
        for p in &done.problems {
            tracing::info!("AE plug-in not loaded: {p}");
        }
        tracing::info!("AE plug-ins: {} effects", done.effects);
        if !done.from_ae.is_empty() {
            tracing::info!(
                "effects that come with AE and BAE does not have yet, run from AE's plug-in: {}",
                done.from_ae.join(", ")
            );
        }
    };
    if wait {
        register();
        return;
    }
    pending.publish();
    app.insert_resource(pending);
    if let Err(e) = std::thread::Builder::new()
        .name("bae-aex-scan".into())
        .spawn(register)
    {
        tracing::warn!("AE plug-ins are not loaded: {e}");
    }
}

/// Compiles the GPU passes that carry plug-in frames.
struct FrameWarmUp;

impl bae_gpu::warm_up::WarmUp for FrameWarmUp {
    fn name(&self) -> &str {
        "AE plug-in frames"
    }

    fn run(&self, gpu: &Arc<bae_gpu::GpuContext>) -> Result<(), String> {
        gpu_frame::FramePasses::get(gpu);
        gpu_frame::direct_frames(gpu);
        Ok(())
    }
}
