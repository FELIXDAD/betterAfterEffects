// (No test uses all of it.)
#![allow(dead_code)]
//! BAE's own test plug-in (`examples/takes_memory.rs`), installed as AE plug-ins are.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use bae_gpu::GpuContext;
use bae_model::{PrimPath, Value};
use bae_plugin::{AppEffectRegistries, Notices};
use bae_render::{Effect, EffectParams, GpuImage, IRect, RenderEffect, testing};

pub const RUNNER: &str = env!("CARGO_BIN_EXE_bae-aex-runner");

/// It in a folder of its own.
pub struct Installed {
    pub folder: PathBuf,
    pub plugin: PathBuf,
    pub effect: Arc<dyn Effect>,
    pub notices: Notices,
    pub registries: AppEffectRegistries,
    megabytes: u32,
    log: PathBuf,
}

impl Installed {
    /// Only one test of a program may: it sets environment variables, `more` too.
    pub fn new(more: &[(&str, &str)]) -> Self {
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
        Self::in_folder(folder, log)
    }

    /// Once more, where nothing is known of it.
    pub fn again(&self) -> Self {
        let folder = self.folder.with_extension("again");
        let _ = std::fs::remove_dir_all(&folder);
        Self::in_folder(folder, self.log.clone())
    }

    fn in_folder(folder: PathBuf, log: PathBuf) -> Self {
        let plugin = install(&folder);
        let registries = AppEffectRegistries {
            definitions: Arc::new(bae_app::Registry::default()),
            effects: Arc::new(bae_app::Registry::default()),
        };
        let notices = Notices::default();
        let done = bae_aex::catalog::register_installed(
            &registries,
            &notices,
            Path::new(RUNNER),
            &bae_aex::catalog::CacheFile::new(folder.join("cache.json")),
            std::slice::from_ref(&folder),
            bae_app::PendingRegistrations::start().1,
            false,
        );
        assert_eq!(done.effects, 1, "{:?}", done.problems);
        let id = bae_render::effect::registry_id("BAE Takes Memory");
        Installed {
            effect: registries.effects.get(&id).unwrap(),
            megabytes: registries.definitions.get(&id).unwrap().params[0].id,
            folder,
            plugin,
            notices,
            registries,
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

    /// A frame of it on a small layer: the picture, which is the layer's.
    pub fn draw(&self, gpu: &Arc<GpuContext>, params: &EffectParams<'_>) -> GpuImage {
        let rect = IRect::new(0, 0, 64, 64);
        let pixels = vec![[0.2, 0.4, 0.6, 1.0]; 64 * 64];
        let input = testing::upload(gpu, rect, 1.0, &pixels).unwrap();
        let out = testing::render_effect(gpu, &*self.effect, params, &input, rect).unwrap();
        let pixel = testing::read_pixels(gpu, &out).unwrap()[0];
        assert!((pixel[0] - 0.2).abs() < 1e-2, "{pixel:?}");
        out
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

fn install(folder: &Path) -> PathBuf {
    let name = libloading::library_filename("takes_memory");
    let library = Path::new(RUNNER).with_file_name("examples").join(name);
    let (plugin, to) = if cfg!(windows) {
        ("TakesMemory.aex", "TakesMemory.aex")
    } else {
        (
            "TakesMemory.plugin",
            "TakesMemory.plugin/Contents/MacOS/TakesMemory",
        )
    };
    let to = folder.join(to);
    std::fs::create_dir_all(to.parent().unwrap()).unwrap();
    std::fs::copy(&library, &to).unwrap_or_else(|e| {
        let build = "`cargo test -p bae-aex-runner` builds it, `--test` does not";
        panic!("{}: {e} ({build})", library.display())
    });
    folder.join(plugin)
}
