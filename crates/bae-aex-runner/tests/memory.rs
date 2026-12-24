//! How many processes a plug-in that takes much memory gets, with one of BAE's own
//! (`examples/takes_memory.rs`).

use std::path::{Path, PathBuf};
use std::sync::Arc;

use bae_aex::effect::FREE_ENV;
use bae_model::{PrimPath, Time, Value};
use bae_plugin::{AppEffectRegistries, Notices};
use bae_render::{EffectParams, IRect, RenderEffect, testing};

/// `examples/takes_memory.rs`, installed in `folder` as AE plug-ins are.
fn install(folder: &Path) {
    let runner = Path::new(env!("CARGO_BIN_EXE_bae-aex-runner"));
    let name = libloading::library_filename("takes_memory");
    let library = runner.with_file_name("examples").join(name);
    let to = if cfg!(windows) {
        folder.join("TakesMemory.aex")
    } else {
        folder.join("TakesMemory.plugin/Contents/MacOS/TakesMemory")
    };
    std::fs::create_dir_all(to.parent().unwrap()).unwrap();
    std::fs::copy(&library, &to).unwrap_or_else(|e| {
        let build = "`cargo test -p bae-aex-runner` builds it, `--test memory` does not";
        panic!("{}: {e} ({build})", library.display())
    });
}

/// A plug-in that takes one and a half gigabytes for a frame of 64 pixels, and gives them
/// back after, gets as many processes as there is memory for when all of them work: not by
/// what its picture is worth, nor by what they hold between two frames.
#[test]
fn processes_are_started_by_what_a_frame_takes() {
    let Some(gpu) = bae_gpu::testing::shared_context() else {
        return;
    };
    let folder: PathBuf =
        std::env::temp_dir().join(format!("bae-takes-memory-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    install(&folder);
    let log = folder.join("log");
    std::fs::write(&log, "").unwrap();
    // SAFETY: the only test here, and nothing else reads them yet.
    unsafe {
        std::env::set_var("BAE_TAKES_MEMORY_LOG", &log);
        std::env::set_var(bae_aex::effect::RUNNERS_ENV, "8");
        // Three stay free: there is room for one more. Between two frames there would be
        // for another, but not once all three work.
        std::env::set_var(FREE_ENV, "4700");
    }
    let registries = AppEffectRegistries {
        definitions: Arc::new(bae_app::Registry::default()),
        effects: Arc::new(bae_app::Registry::default()),
    };
    let done = bae_aex::catalog::register_installed(
        &registries,
        &Notices::default(),
        Path::new(env!("CARGO_BIN_EXE_bae-aex-runner")),
        &bae_aex::catalog::CacheFile::new(folder.join("cache.json")),
        std::slice::from_ref(&folder),
        bae_app::PendingRegistrations::start().1,
        false,
    );
    assert_eq!(done.effects, 1, "{:?}", done.problems);
    let id = bae_render::effect::registry_id("BAE Takes Memory");
    let effect = registries.effects.get(&id).unwrap();
    let megabytes = registries.definitions.get(&id).unwrap().params[0].id;

    let rect = IRect::new(0, 0, 64, 64);
    let pixels = vec![[0.2, 0.4, 0.6, 1.0]; 64 * 64];
    let input = testing::upload(&gpu, rect, 1.0, &pixels).unwrap();
    let instance = RenderEffect {
        path: PrimPath::new("/comp/layers/solid/effects/memory").unwrap(),
        effect: "BAE Takes Memory".into(),
        enabled: true,
        params: vec![(megabytes, Value::Int(1500))],
    };
    let ahead: Vec<Time> = (1..9)
        .map(|f| Time::from_seconds(f as f64 / 30.0))
        .collect();
    let params = EffectParams {
        ahead: &ahead,
        ..EffectParams::new(&instance)
    };
    for _ in 0..12 {
        let out = testing::render_effect(&gpu, &*effect, &params, &input, rect).unwrap();
        let pixel = testing::read_pixels(&gpu, &out).unwrap()[0];
        assert!((pixel[0] - 0.2).abs() < 1e-2, "{pixel:?}");
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    assert!(bae_render::effect::take_effect_failures().is_empty());
    let drew = std::fs::read_to_string(&log).unwrap();
    let mut processes: Vec<&str> = drew.lines().collect();
    processes.sort_unstable();
    processes.dedup();
    assert_eq!(processes.len(), 2, "{drew}");
    drop(effect);
    let _ = std::fs::remove_dir_all(&folder);
}
