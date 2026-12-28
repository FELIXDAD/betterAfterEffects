//! Samples of the `after-effects` crate (ports of the AE SDK's) found,
//! registered and rendered on the GPU like installed AE plug-ins. Runs when
//! the folder `BAE_AEX_TEST_PLUGINS` holds the bundles (`Simplest.plugin` /
//! `Simplest.aex`, …) and `BAE_AEX_RUNNER` names the runner executable; a
//! test whose sample is not there does not run.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use bae_aex::catalog::register_installed;
use bae_app::Registry;
use bae_gpu::GpuContext;
use bae_model::{PrimPath, Value};
use bae_plugin::{AppEffectRegistries, Notices};
use bae_render::effect::registry_id;
use bae_render::{Effect, EffectParams, IRect, RenderEffect, testing};

/// A folder with `sample` installed in it, and what registering it did.
struct Installed {
    folder: PathBuf,
    registries: AppEffectRegistries,
    runner: PathBuf,
    gpu: Arc<GpuContext>,
}

impl Installed {
    fn new(sample: &str) -> Option<Installed> {
        let ext = if cfg!(windows) { "aex" } else { "plugin" };
        let plugin = PathBuf::from(std::env::var_os("BAE_AEX_TEST_PLUGINS")?)
            .join(format!("{sample}.{ext}"));
        let runner = PathBuf::from(std::env::var_os(bae_aex::RUNNER_ENV)?);
        if !plugin.exists() {
            return None;
        }
        let gpu = bae_gpu::testing::shared_context()?;
        let folder =
            std::env::temp_dir().join(format!("bae-aex-test-{sample}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        let installed = folder.join(plugin.file_name().unwrap());
        #[cfg(unix)]
        std::os::unix::fs::symlink(&plugin, &installed).unwrap();
        #[cfg(windows)]
        std::fs::copy(&plugin, &installed).unwrap();
        let registries = registries();
        let done = register(&registries, &runner, &folder);
        assert_eq!(done.effects, 1, "{:?}", done.problems);
        Some(Installed {
            folder,
            registries,
            runner,
            gpu,
        })
    }

    fn effect(&self, match_name: &str) -> (Arc<dyn Effect>, Arc<bae_model::EffectDef>) {
        let id = registry_id(match_name);
        (
            self.registries.effects.get(&id).unwrap(),
            self.registries.definitions.get(&id).unwrap(),
        )
    }
}

impl Drop for Installed {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.folder);
    }
}

fn registries() -> AppEffectRegistries {
    AppEffectRegistries {
        definitions: Arc::new(Registry::default()),
        effects: Arc::new(Registry::default()),
    }
}

fn register(
    registries: &AppEffectRegistries,
    runner: &Path,
    folder: &Path,
) -> bae_aex::catalog::Registered {
    register_installed(
        registries,
        &Notices::default(),
        runner,
        &bae_aex::catalog::CacheFile::new(folder.join("cache.json")),
        &[folder.to_owned()],
        bae_app::PendingRegistrations::start().1,
        false,
    )
}

fn instance(match_name: &str, params: Vec<(u32, Value)>) -> RenderEffect {
    RenderEffect {
        path: PrimPath::new("/comp/layers/solid/effects/sample").unwrap(),
        effect: match_name.into(),
        enabled: true,
        params,
    }
}

#[test]
fn an_installed_plugin_is_registered_and_renders() {
    let Some(installed) = Installed::new("Simplest") else {
        return;
    };
    let (effect, def) = installed.effect("ADBE Simplest");
    assert_eq!(
        (def.name.as_str(), def.category.as_str()),
        ("Simplest", "Sample Plug-ins")
    );
    let opacity = def.params.iter().find(|p| p.name == "Opacity").unwrap().id;
    let gpu = &installed.gpu;
    let input =
        testing::upload(gpu, IRect::new(0, 0, 4, 2), 1.0, &[[0.2, 0.4, 0.6, 1.0]; 8]).unwrap();
    let instance = instance("ADBE Simplest", vec![(opacity, Value::Float(50.0))]);
    let params = EffectParams::new(&instance);
    let out = testing::render_effect(gpu, &*effect, &params, &input, input.rect).unwrap();
    let pixels = testing::read_pixels(gpu, &out).unwrap();
    let [r, g, b, a] = pixels[0];
    // 8 bits: alpha 255 → 127; the straight colour AE's worlds hold is left
    // as it was (premultiplied in BAE's image).
    assert!((a - 127.0 / 255.0).abs() < 1e-3, "{:?}", pixels[0]);
    assert!(
        (r / a - 0.2).abs() < 3e-3 && (g / a - 0.4).abs() < 3e-3 && (b / a - 0.6).abs() < 3e-3,
        "{:?}",
        pixels[0]
    );
    // The cache describes it on the next start without running it: the
    // cache is not written again.
    let cache = installed.folder.join("cache.json");
    let written = std::fs::metadata(&cache).unwrap().modified().unwrap();
    let done = register(&registries(), &installed.runner, &installed.folder);
    assert_eq!(done.effects, 1, "{:?}", done.problems);
    assert_eq!(
        std::fs::metadata(&cache).unwrap().modified().unwrap(),
        written
    );
}

/// In a 32-bpc project a float-aware SmartFX effect gets float pixels:
/// brighter than white survives SDK_Noise without noise (a copy).
#[test]
fn smartfx_effects_render_float_pixels_in_32_bpc_projects() {
    let Some(installed) = Installed::new("SDKNoise") else {
        return;
    };
    let (effect, def) = installed.effect("ADBE SDK_Noise");
    let noise = def.params[0].id;
    let gpu = &installed.gpu;
    let input = testing::upload(
        gpu,
        IRect::new(0, 0, 4, 2),
        1.0,
        &[[2.0, 0.5, 0.25, 1.0]; 8],
    )
    .unwrap();
    let instance = instance("ADBE SDK_Noise", vec![(noise, Value::Float(0.0))]);
    let mut params = EffectParams::new(&instance);
    params.float = true;
    let out = testing::render_effect(gpu, &*effect, &params, &input, input.rect).unwrap();
    let pixels = testing::read_pixels(gpu, &out).unwrap();
    assert_eq!(pixels[0], [2.0, 0.5, 0.25, 1.0]);
}

/// A SmartFX effect that grows the layer (Resizer's border) reports its
/// bounds to BAE and renders all of them.
#[test]
fn smartfx_effects_grow_the_layer() {
    let Some(installed) = Installed::new("Resizer") else {
        return;
    };
    let (effect, _) = installed.effect("ADBE Resizer");
    let gpu = &installed.gpu;
    let layer = IRect::new(0, 0, 4, 2);
    let input = testing::upload(gpu, layer, 1.0, &[[0.2, 0.4, 0.6, 1.0]; 8]).unwrap();
    let instance = instance("ADBE Resizer", Vec::new());
    let params = EffectParams::new(&instance);
    let bounds = effect.output_bounds(&params, layer);
    assert!(bounds.x0 < 0 && bounds.y0 < 0, "{bounds:?}");
    let out = testing::render_effect(gpu, &*effect, &params, &input, bounds).unwrap();
    assert_eq!(out.rect, bounds);
    let pixels = testing::read_pixels(gpu, &out).unwrap();
    let at =
        |x: i32, y: i32| pixels[((y - bounds.y0) * bounds.width() as i32 + x - bounds.x0) as usize];
    let [r, g, b, a] = at(0, 0);
    assert!(
        (r - 0.2).abs() < 3e-3 && (g - 0.4).abs() < 3e-3 && (b - 0.6).abs() < 3e-3 && a == 1.0,
        "{:?}",
        at(0, 0)
    );
    // Resizer's default border colour (128, 255, 255).
    let [r, g, b, _] = at(bounds.x0, bounds.y0);
    assert!(
        (r - 128.0 / 255.0).abs() < 3e-3 && g == 1.0 && b == 1.0,
        "{:?}",
        at(bounds.x0, bounds.y0)
    );
}

/// An AE plug-in's arbitrary data is a bytes parameter in BAE (the
/// plug-in's flattened form, as `.aep` files keep it): ColorGrid's default
/// colours are its default value, and other bytes are what it draws.
#[test]
fn arbitrary_data_parameters_hold_the_plugins_flattened_data() {
    let Some(installed) = Installed::new("ColorGrid") else {
        return;
    };
    let (effect, def) = installed.effect("ADBE ColorGrid");
    let grid = &def.params[0];
    let Some(Value::Bytes(default)) = &grid.default else {
        panic!("{:?}", grid.default);
    };
    let floats = |v: [f32; 4]| v.iter().flat_map(|f| f.to_le_bytes()).collect::<Vec<u8>>();
    // The first box, ARGB: orange.
    assert_eq!(&default[..16], floats([1.0, 1.0, 0.5, 0.0]));
    let mut blue = default.to_vec();
    blue[..16].copy_from_slice(&floats([1.0, 0.0, 0.0, 1.0]));
    let gpu = &installed.gpu;
    let layer = IRect::new(0, 0, 30, 30);
    let input = testing::upload(gpu, layer, 1.0, &[[0.5, 0.5, 0.5, 1.0]; 900]).unwrap();
    let instance = instance("ADBE ColorGrid", vec![(grid.id, Value::Bytes(blue.into()))]);
    let params = EffectParams::new(&instance);
    let out = testing::render_effect(gpu, &*effect, &params, &input, layer).unwrap();
    let [r, g, b, _] = testing::read_pixels(gpu, &out).unwrap()[0];
    // Half the input, half the box's blue (8 bits).
    assert!(
        (r - 64.0 / 255.0).abs() < 2e-2 && (g - 64.0 / 255.0).abs() < 2e-2 && b > 0.7,
        "{:?}",
        [r, g, b]
    );
}
