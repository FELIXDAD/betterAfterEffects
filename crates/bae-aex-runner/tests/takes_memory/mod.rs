//! BAE's own test plug-in (`examples/takes_memory.rs`), installed as AE plug-ins are.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use bae_model::{PrimPath, Value};
use bae_plugin::{AppEffectRegistries, Notices};
use bae_render::RenderEffect;

pub const RUNNER: &str = env!("CARGO_BIN_EXE_bae-aex-runner");
/// What it is called, in the folder it is installed in.
pub const PLUGIN: &str = match cfg!(windows) {
    true => "TakesMemory.aex",
    false => "TakesMemory.plugin",
};

/// It in a folder of its own.
pub struct Installed {
    pub folder: PathBuf,
    /// It is the one effect there.
    pub registries: AppEffectRegistries,
    megabytes: u32,
    pub log: PathBuf,
}

impl Installed {
    /// Only one test of a program may: it sets environment variables, `more` too. What
    /// goes wrong with it goes into `notices`.
    pub fn new(more: &[(&str, &str)], notices: &Notices) -> Self {
        let name = format!("bae-takes-memory-{}", std::process::id());
        let folder = std::env::temp_dir().join(name);
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        let log = folder.join("log");
        std::fs::write(&log, "").unwrap();
        // SAFETY: nothing else reads them yet.
        unsafe {
            std::env::set_var("BAE_TAKES_MEMORY_LOG", &log);
            for (name, value) in more {
                std::env::set_var(name, value);
            }
        }
        Self::in_folder(folder, log, notices)
    }

    /// In `folder`, where nothing is known of it yet.
    pub fn in_folder(folder: PathBuf, log: PathBuf, notices: &Notices) -> Self {
        install(&folder);
        let registries = AppEffectRegistries {
            definitions: Arc::new(bae_app::Registry::default()),
            effects: Arc::new(bae_app::Registry::default()),
        };
        let done = bae_aex::catalog::register_installed(
            &registries,
            notices,
            Path::new(RUNNER),
            &bae_aex::catalog::CacheFile::new(folder.join("cache.json")),
            std::slice::from_ref(&folder),
            bae_app::PendingRegistrations::start().1,
            false,
        );
        assert_eq!(done.effects, 1, "{:?}", done.problems);
        let id = bae_render::effect::registry_id("BAE Takes Memory");
        Installed {
            megabytes: registries.definitions.get(&id).unwrap().params[0].id,
            registries,
            folder,
            log,
        }
    }

    /// The effect on a layer, taking so much for a frame.
    pub fn taking(&self, megabytes: i64) -> RenderEffect {
        RenderEffect {
            path: PrimPath::new("/comp/layers/solid/effects/memory").unwrap(),
            effect: "BAE Takes Memory".into(),
            enabled: true,
            params: vec![(self.megabytes, Value::Int(megabytes))],
        }
    }

    /// The processes that drew, one entry a frame.
    pub fn drew(&self) -> Vec<String> {
        let drew = std::fs::read_to_string(&self.log).unwrap();
        drew.lines().map(str::to_owned).collect()
    }
}

impl Drop for Installed {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.folder);
    }
}

fn install(folder: &Path) {
    let name = libloading::library_filename("takes_memory");
    let library = Path::new(RUNNER).with_file_name("examples").join(name);
    let to = match cfg!(windows) {
        true => folder.join(PLUGIN),
        false => folder.join(PLUGIN).join("Contents/MacOS/TakesMemory"),
    };
    std::fs::create_dir_all(to.parent().unwrap()).unwrap();
    std::fs::copy(&library, &to).unwrap_or_else(|e| {
        let build = "`cargo test -p bae-aex-runner` builds it, `--test` does not";
        panic!("{}: {e} ({build})", library.display())
    });
}
