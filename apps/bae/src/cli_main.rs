//! `bae-cli`: BAE without a window, for agents. MCP (stdin/stdout) and the command line
//! (`render`, `pack`, `export-json`, `plugin`, `gpu-info`) with the arguments of `bae`.
//!
//! First step (docs/headless.md): it shares the modules of `bae` in this folder, whatever
//! is only for the window is not reached and so not linked.
#![allow(dead_code, unused_imports)]

mod ae_prefs;
mod agent_feed;
mod agent_host;
mod agent_render;
mod autosave;
mod cep;
mod collab;
mod document;
mod emergency;
mod file_association;
mod file_error;
mod files;
mod headless;
mod i18n;
mod illustrator_link;
mod last_line;
mod mcp_cli;
mod model_cli;
mod pack_cli;
mod plugin_failures;
mod recent;
mod session;
mod shell;
mod ui;
mod unlike_illustrator;
mod view_state;
mod windowless;

use std::process::ExitCode;
use std::sync::Arc;

use bae_app::{App, AppBuilder};
use bae_platform::cli::{self, CliSubcommand, Invocation};
use bae_platform::crash::{self, CrashConfig};
use bae_platform::logging::{self, LogOptions};
use bae_platform::{AppDirs, BINARY_NAME};

fn main() -> ExitCode {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    #[cfg(windows)]
    if let [flag, directory] = args.as_slice()
        && flag == "--bake-fxc"
    {
        return bake_fxc(std::path::Path::new(directory));
    }
    if args == ["plugin", "runner"] {
        return bae_plugin::native::runner_main();
    }
    let dirs = match AppDirs::resolve() {
        Ok(dirs) => dirs,
        Err(error) => {
            eprintln!("{BINARY_NAME}: {error}");
            return ExitCode::FAILURE;
        }
    };
    // Where footage is on this computer, which projects do not say.
    bae_model::asset::keep_in(&dirs.state.join("footage-places"));
    let mut builder = AppBuilder::new();
    builder.insert_resource(dirs.clone());
    run(assemble(builder).build(), dirs)
}

fn assemble(mut builder: AppBuilder) -> AppBuilder {
    builder
        .add_module(bae_platform::PlatformModule)
        .add_module(bae_gpu::GpuModule)
        .add_module(model_cli::ModelCliModule)
        .add_module(mcp_cli::McpCliModule)
        .add_module(pack_cli::PackCliModule)
        .add_module(bae_render::RenderModule)
        .add_module(bae_effects::EffectsModule)
        .add_module(bae_motion::MotionModule)
        .add_module(bae_plugin::PluginModule)
        .add_module(bae_ui_motion::WindowlessModule);
    let text = bae_text::render::TextProvider::shared();
    // Expressions' `sourceRectAtTime` measures text and shapes with it.
    text.measure_expressions();
    for (id, source) in [
        (
            bae_vector::SHAPE_PROVIDER,
            Arc::new(bae_vector::render::ShapeProvider::new())
                as Arc<dyn bae_render::SourceProvider>,
        ),
        (
            bae_render::VECTOR_FOOTAGE_PROVIDER,
            Arc::new(bae_interop_ai::render::VectorFootageProvider::new()),
        ),
        (bae_text::TEXT_PROVIDER, text),
        // AE's colour bars, with the item's name, for footage that cannot be shown.
        (
            bae_render::PLACEHOLDER_PROVIDER,
            bae_text::render::PlaceholderProvider::shared(),
        ),
    ] {
        if let Err(error) = builder.register_arc::<dyn bae_render::SourceProvider>(id, source) {
            tracing::warn!("layer source {id} not registered: {error}");
        }
    }
    builder
}

fn run(mut app: App, dirs: AppDirs) -> ExitCode {
    let registry = app.registry::<CliSubcommand>();
    let invocation = match cli::parse(std::env::args_os(), &registry) {
        Ok(invocation) => invocation,
        Err(error) => {
            // `--help` / `--version` are "errors" that print to stdout and exit 0.
            let _ = error.print();
            return match error.use_stderr() {
                true => ExitCode::from(2),
                false => ExitCode::SUCCESS,
            };
        }
    };
    let global = invocation.global().clone();
    let dirs_ok = dirs.create_all();
    // Results go to stdout; stderr is quiet unless asked.
    let quiet =
        std::env::var_os(logging::LOG_ENV).is_none() && std::env::var_os("RUST_LOG").is_none();
    let _log_guard = logging::init(&LogOptions {
        filter: global
            .log
            .clone()
            .or_else(|| quiet.then(|| "warn".to_owned())),
        ..LogOptions::default()
    })
    .inspect_err(|error| eprintln!("{BINARY_NAME}: logging disabled: {error}"))
    .ok();
    if let Err(error) = dirs_ok {
        tracing::warn!("cannot create application directories: {error}");
    }
    crash::install(CrashConfig {
        build: env!("BAE_BUILD_SHA").to_owned(),
        ..CrashConfig::new(dirs.crash_reports.clone())
    });
    use_preferences(&app, &dirs);
    if !global.safe_mode && cli::loads_plugins(&invocation, &registry) {
        bae_plugin::load_installed(&app);
        bae_aex::load_installed(&mut app, true);
    }
    bae_ui_motion::effects::manager::configure(&mut app, Default::default());
    i18n::init_from_env();
    match invocation {
        Invocation::Subcommand {
            name,
            matches,
            global,
        } => cli::dispatch(&mut app, &name, &matches, &global),
        Invocation::Headless(global) | Invocation::Gui(global) => look_at(&global.open),
    }
}

/// `bae-cli <project>`: whether it opens, and what is in it.
fn look_at(projects: &[std::path::PathBuf]) -> ExitCode {
    let Some(path) = projects.first() else {
        eprintln!("{BINARY_NAME}: no window in this version; see --help");
        return ExitCode::from(2);
    };
    match windowless::open_named(path) {
        Ok(opened) => {
            let stage = &opened.project.stage;
            println!(
                "opened {}: {} sublayer(s), {} prim(s)",
                path.display(),
                stage.layer_stack().len(),
                stage.sublayers().map(|l| l.len()).sum::<usize>()
            );
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("{BINARY_NAME}: {error}");
            ExitCode::FAILURE
        }
    }
}

fn use_preferences(app: &App, dirs: &AppDirs) {
    let (store, status) = bae_prefs::PrefsStore::open(dirs.config_file(bae_prefs::FILE_NAME));
    // First launch: the scripting preferences come from After Effects.
    if status == bae_platform::settings::LoadStatus::Missing {
        ae_prefs::import_scripting(&store);
    }
    let store = Arc::new(store);
    if let Some(desktop) = app.resource::<bae_ui_motion::script_services::Desktop>() {
        desktop.use_preferences(&store);
    }
    if let Some(installed) = bae_platform::memory::total_bytes() {
        store.update_capacity(Some(installed), None);
        let reserved = store.current().int(bae_prefs::keys::RAM_RESERVED_GB).max(0) as u64;
        bae_media::memory::set_ram_for_bae(installed.saturating_sub(reserved << 30));
    }
    let prefs = store.current();
    let gpu = prefs.int(bae_prefs::keys::MAX_GPU_MEMORY_PERCENT);
    bae_media::memory::set_max_percent(gpu.clamp(0, 100) as u32);
    for replacement in bae_aex::catalog::REPLACEMENTS {
        bae_aex::catalog::draw(replacement, prefs.bool(replacement.setting));
    }
    #[cfg(windows)]
    bae_media::media_foundation::set_hardware_decoding(
        prefs.bool("import.enable_hardware_accelerated_decoding"),
    );
    // The scripts' desktop holds it weakly.
    std::mem::forget(store);
}

/// The shaders this program draws with, compiled by the packaging machine.
#[cfg(windows)]
fn bake_fxc(directory: &std::path::Path) -> ExitCode {
    use bae_gpu::WarmUp;
    let build = || -> anyhow::Result<()> {
        bae_gpu::bake_fxc_into(directory.to_owned());
        let gpu = bae_gpu::GpuContext::new_headless(bae_gpu::GpuContextDescriptor {
            load_edge_texels: Some(false),
            ..Default::default()
        })?;
        bae_render::CompositorWarmUp::Full
            .run(&gpu)
            .map_err(anyhow::Error::msg)?;
        bae_vector::render::VelloRenderer::prepare_distribution(&gpu)?;
        let effects = bae_effects::prepare_distribution(&gpu);
        bae_aex::gpu_frame::FramePasses::get(&gpu);
        effects?;
        let errors = gpu.uncaptured_error_count();
        anyhow::ensure!(errors == 0, "{errors} GPU errors");
        Ok(())
    };
    match build() {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("Windows shader packaging: {err}");
            ExitCode::FAILURE
        }
    }
}
