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

pub use bae_aex_host::windows;

use std::path::PathBuf;
use std::sync::Arc;

/// Environment variable naming the runner executable (development, tests).
pub const RUNNER_ENV: &str = "BAE_AEX_RUNNER";
/// Environment variable with more folders to find AE plug-ins in (a path
/// list, searched after all others).
pub const PLUGIN_PATH_ENV: &str = "BAE_AEX_PLUGIN_PATH";
/// Set to 1: only in those (tests on a computer with many plug-ins).
pub const ONLY_PLUGIN_PATH_ENV: &str = "BAE_AEX_ONLY_PLUGIN_PATH";

/// The folders the user added in the preferences.
static ADDED: parking_lot::Mutex<Vec<PathBuf>> = parking_lot::Mutex::new(Vec::new());

/// Folders of the user's to look for plug-ins, scripts and presets in, from now on
/// ([`Again::search`] looks). Each is a folder of such, or an After Effects' own.
pub fn set_added_folders(folders: Vec<PathBuf>) {
    *ADDED.lock() = folders;
}

pub fn added_folders() -> Vec<PathBuf> {
    ADDED.lock().clone()
}

/// Whose a folder of plug-ins or scripts is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Whose {
    /// BAE's own: beside the program, the user's, everybody's.
    Bae,
    /// After Effects': what is there is used where it is.
    AfterEffects,
    /// One the user added in the preferences.
    Added,
    /// Named in [`PLUGIN_PATH_ENV`].
    Environment,
}

/// How long the folders the user added may take to say that they are there. (A disk of a server
/// that sleeps takes some seconds; one that is away half a minute, each time it is asked.)
const ANSWERS: std::time::Duration = std::time::Duration::from_secs(10);

/// What of each folder in `added` to look in: `inside` it, where it is an After Effects' own,
/// else the folder itself. One that does not answer is left out this time.
fn inside(added: &[PathBuf], inside: &'static str) -> Vec<(Whose, PathBuf)> {
    let look = |folder: &PathBuf| {
        let folder = folder.clone();
        move || {
            let ae = bae_aex_host::scan::ae_in_folder(&folder);
            ae.map_or(folder, |ae| ae.join(inside))
        }
    };
    let answers = in_time(added.iter().map(look), ANSWERS);
    let folders = answers
        .into_iter()
        .zip(added)
        .filter_map(|(answer, folder)| {
            if answer.is_none() {
                tracing::warn!("{} does not answer: passed over", folder.display());
            }
            Some((Whose::Added, answer?))
        });
    folders.collect()
}

/// What each of `questions` says, asked at the same time; `None` where it takes longer than
/// `time`.
fn in_time<T: Send + 'static>(
    questions: impl Iterator<Item = impl FnOnce() -> T + Send + 'static>,
    time: std::time::Duration,
) -> Vec<Option<T>> {
    let asked = questions.map(|question| {
        let (tell, told) = std::sync::mpsc::channel();
        let thread = std::thread::Builder::new().name("bae-added-folder".into());
        let asked = thread.spawn(move || drop(tell.send(question())));
        asked.ok().map(|_| told)
    });
    let asked: Vec<_> = asked.collect();
    let end = std::time::Instant::now() + time;
    let left = || end.saturating_duration_since(std::time::Instant::now());
    let answer = |told: Option<std::sync::mpsc::Receiver<T>>| told?.recv_timeout(left()).ok();
    asked.into_iter().map(answer).collect()
}

/// How many plug-in files are in `folder`.
pub fn count_plugins(folder: &std::path::Path) -> usize {
    bae_aex_host::scan::count(folder)
}

/// The folders AE plug-ins are found in: BAE's own (which it shares with BAE's plug-ins, each
/// passing over the other's), AE's, those `added` in the preferences, then
/// [`PLUGIN_PATH_ENV`]. An effect found twice in the same version is that of the earlier
/// folder.
pub fn plugin_folders(dirs: &bae_platform::AppDirs, added: &[PathBuf]) -> Vec<(Whose, PathBuf)> {
    let mut folders = Vec::new();
    if std::env::var_os(ONLY_PLUGIN_PATH_ENV).is_none_or(|v| v != "1") {
        let own = dirs.own_folders(bae_platform::OwnFolder::PlugIns);
        let ae = bae_aex_host::scan::ae_folders();
        folders.extend(own.into_iter().map(|f| (Whose::Bae, f)));
        folders.extend(ae.into_iter().map(|f| (Whose::AfterEffects, f)));
        folders.extend(inside(added, "Plug-ins"));
    }
    if let Some(extra) = std::env::var_os(PLUGIN_PATH_ENV) {
        let extra = std::env::split_paths(&extra).filter(|p| !p.as_os_str().is_empty());
        folders.extend(extra.map(|f| (Whose::Environment, f)));
    }
    folders
}

/// The folders scripts are found in, the first first: BAE's own, After Effects', those
/// `added` in the preferences.
pub fn script_folders(dirs: &bae_platform::AppDirs, added: &[PathBuf]) -> Vec<(Whose, PathBuf)> {
    let own = dirs.own_folders(bae_platform::OwnFolder::Scripts);
    let ae = bae_aex_host::scan::ae_script_folders();
    let own = own.into_iter().map(|f| (Whose::Bae, f));
    let ae = ae.into_iter().map(|f| (Whose::AfterEffects, f));
    own.chain(ae).chain(inside(added, "Scripts")).collect()
}

/// The paths of [`plugin_folders`] with the folders added as they are now.
fn searched(dirs: &bae_platform::AppDirs) -> Vec<PathBuf> {
    let folders = plugin_folders(dirs, &added_folders());
    folders.into_iter().map(|(_, folder)| folder).collect()
}

pub use bae_aex_host::scan::PresetFolder;

/// The folders with animation presets of After Effects (`.ffx`): those of every
/// After Effects of this machine, the newest first, then the folders `added` in
/// the preferences.
pub fn preset_folders(added: &[PathBuf]) -> Vec<(Whose, PresetFolder)> {
    let ae = bae_aex_host::scan::ae_preset_folders().into_iter();
    let added = inside(added, "Presets")
        .into_iter()
        .filter_map(|(whose, path)| {
            // (`…/After Effects/Support Files/Presets`: named after what was added.)
            let named = path.ancestors().find(|p| added.iter().any(|a| a == p))?;
            let app = named.file_name()?.to_string_lossy().into_owned();
            Some((
                whose,
                PresetFolder {
                    app,
                    path,
                    own: false,
                },
            ))
        });
    ae.map(|f| (Whose::AfterEffects, f)).chain(added).collect()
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

/// The plug-ins that were found and are not used, with the search `again` that found them;
/// without, that none can be where the program that runs them is gone.
pub fn unused(again: Option<&Again>) -> Vec<catalog::Unused> {
    match again {
        Some(again) => again.known.unused(),
        None if runner_exe().is_none() => vec![no_runner()],
        None => Vec::new(),
    }
}

/// What is said where the program that runs plug-ins is not next to BAE.
fn no_runner() -> catalog::Unused {
    let name = format!("bae-aex-runner{}", std::env::consts::EXE_SUFFIX);
    let path = std::env::current_exe().map(|bae| bae.with_file_name(&name));
    catalog::Unused {
        path: path.unwrap_or_else(|_| name.into()),
        why: format!("{}: it is not there", bae_aex_host::ipc::NO_RUNNER),
    }
}

/// Looks for plug-ins again while the app runs (Preferences).
#[derive(Clone)]
pub struct Again {
    /// BAE's own plug-ins.
    packages: bae_plugin::PluginRuntime,
    registries: bae_plugin::AppEffectRegistries,
    notices: bae_plugin::Notices,
    runner: PathBuf,
    dirs: bae_platform::AppDirs,
    known: catalog::Known,
    /// One search at a time; the first one is that of the start.
    turn: Arc<parking_lot::Mutex<()>>,
}

impl Again {
    /// Registers what is new or another version and takes away what is gone; the rest is left as
    /// it is, the open project goes on with it. Reads new plug-ins: off the UI thread.
    pub fn search(&self) -> catalog::Changes {
        let _turn = self.turn.lock();
        let (found, gone) = (self.packages).search_again(&bae_plugin::plugin_dirs(&self.dirs));
        let cache = catalog::CacheFile::new(self.dirs.cache.join("aex-plugins.json"));
        let folders = searched(&self.dirs);
        let changes = catalog::search_again(
            &self.registries,
            &self.notices,
            &self.runner,
            &cache,
            &folders,
            &self.known,
        );
        catalog::Changes {
            found: found + changes.found,
            gone: gone + changes.gone,
        }
    }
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
    let registries = runtime.registries().clone();
    let notices = runtime.with_host(|h| h.notices().clone());
    let Some(runner) = runner_exe() else {
        // (An antivirus program may have taken it away.)
        notices.post(no_runner().notice());
        return;
    };
    bae_aex_host::ipc::keep_preferences_in(&dirs.data.join("AE plug-ins/preferences.json"));
    let to = notices.clone();
    bae_aex_host::ipc::on_message(move |plugin, message| {
        let name = plugin.file_stem().unwrap_or_default().to_string_lossy();
        to.post(bae_plugin::Notice {
            kind: bae_plugin::NoticeKind::Says,
            plugin: name.into_owned(),
            detail: message.to_owned(),
        });
    });
    let cache = Arc::new(catalog::CacheFile::new(dirs.cache.join("aex-plugins.json")));
    let dirs = dirs.clone();
    let again = Again {
        packages: runtime.clone(),
        registries: registries.clone(),
        notices: notices.clone(),
        runner: runner.clone(),
        dirs: dirs.clone(),
        known: catalog::Known::default(),
        turn: Arc::default(),
    };
    app.insert_resource(again.clone());
    if !wait {
        app.insert_resource(catalog::SaveOnExit(cache.clone()));
    }
    let (pending, registering) = bae_app::PendingRegistrations::start();
    let register = move || {
        let _turn = again.turn.lock();
        let folders = searched(&dirs);
        let done = catalog::register_first(
            &registries,
            &notices,
            &runner,
            &cache,
            &folders,
            registering,
            !wait,
            &again.known,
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
    bae_aex_host::windows::watch(bae_gpu::warm_up::request_redraw);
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
        gpu_frame::FramePasses::get(gpu).warm_up(gpu);
        gpu_frame::direct_frames(gpu);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    /// A folder on a server that is away holds the others up no longer than it may.
    #[test]
    fn a_folder_that_does_not_answer_is_passed_over() {
        let (answer, answered) = std::sync::mpsc::channel();
        let mut answered = Some(answered);
        let questions = (1..=3).map(|n| {
            let waits = answered.take_if(|_| n == 2);
            move || waits.map_or(n, |answer| answer.recv().unwrap_or(0))
        });
        let answers = in_time(questions, Duration::from_millis(300));
        assert_eq!(answers, [Some(1), None, Some(3)]);
        drop(answer);
    }
}
