//! The `simplest` sample of the `after-effects` crate (one Opacity slider
//! that scales alpha) found, registered and rendered on the GPU like an
//! installed AE plug-in. Runs when `BAE_AEX_TEST_PLUGIN` names its bundle /
//! `.aex` and `BAE_AEX_RUNNER` the runner executable.

use std::path::PathBuf;
use std::sync::Arc;

use bae_aex::catalog::register_installed;
use bae_app::Registry;
use bae_model::{PrimPath, Value};
use bae_plugin::{AppEffectRegistries, Notices};
use bae_render::effect::registry_id;
use bae_render::{EffectParams, IRect, RenderEffect, testing};

#[test]
fn an_installed_plugin_is_registered_and_renders() {
    let (Some(plugin), Some(runner)) = (
        std::env::var_os("BAE_AEX_TEST_PLUGIN").map(PathBuf::from),
        std::env::var_os(bae_aex::RUNNER_ENV).map(PathBuf::from),
    ) else {
        return;
    };
    let Some(gpu) = bae_gpu::testing::shared_context() else {
        return;
    };
    let folder = std::env::temp_dir().join(format!("bae-aex-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    let installed = folder.join(plugin.file_name().unwrap());
    #[cfg(unix)]
    std::os::unix::fs::symlink(&plugin, &installed).unwrap();
    #[cfg(windows)]
    std::fs::copy(&plugin, &installed).unwrap();
    let registries = AppEffectRegistries {
        definitions: Arc::new(Registry::default()),
        effects: Arc::new(Registry::default()),
    };
    let done = register_installed(
        &registries,
        &Notices::default(),
        &runner,
        &folder.join("cache.json"),
        std::slice::from_ref(&folder),
    );
    assert_eq!(done.effects, 1, "{:?}", done.problems);
    let id = registry_id("ADBE Simplest");
    let def = registries.definitions.get(&id).unwrap();
    assert_eq!(
        (def.name.as_str(), def.category.as_str()),
        ("Simplest", "Sample Plug-ins")
    );
    let opacity = def.params.iter().find(|p| p.name == "Opacity").unwrap().id;
    let effect = registries.effects.get(&id).unwrap();

    let input = testing::upload(
        &gpu,
        IRect::new(0, 0, 4, 2),
        1.0,
        &[[0.2, 0.4, 0.6, 1.0]; 8],
    )
    .unwrap();
    let instance = RenderEffect {
        path: PrimPath::new("/comp/layers/solid/effects/simplest").unwrap(),
        effect: "ADBE Simplest".into(),
        enabled: true,
        params: vec![(opacity, Value::Float(50.0))],
    };
    let params = EffectParams::new(&instance);
    let out = testing::render_effect(&gpu, &*effect, &params, &input, input.rect).unwrap();
    let pixels = testing::read_pixels(&gpu, &out).unwrap();
    let [r, g, b, a] = pixels[0];
    // 8 bits: alpha 255 → 127; the colour is left as it was.
    assert!((a - 127.0 / 255.0).abs() < 1e-3, "{:?}", pixels[0]);
    assert!(
        (r - 0.2).abs() < 3e-3 && (g - 0.4).abs() < 3e-3 && (b - 0.6).abs() < 3e-3,
        "{:?}",
        pixels[0]
    );
    // The cache describes it on the next start without running it: the
    // cache is not written again.
    let cache = folder.join("cache.json");
    let written = std::fs::metadata(&cache).unwrap().modified().unwrap();
    let again = AppEffectRegistries {
        definitions: Arc::new(Registry::default()),
        effects: Arc::new(Registry::default()),
    };
    let done = register_installed(
        &again,
        &Notices::default(),
        &runner,
        &cache,
        std::slice::from_ref(&folder),
    );
    assert_eq!(done.effects, 1, "{:?}", done.problems);
    assert_eq!(
        std::fs::metadata(&cache).unwrap().modified().unwrap(),
        written
    );
    std::fs::remove_dir_all(&folder).unwrap();
}
