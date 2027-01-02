//! What the desktop programs have in common: window, menus, shortcuts, files
//! (new, open, save, auto-save, recovery), the document and working on it
//! together, history, exports, MCP, preferences, updates and crash reports. A
//! program (`apps/bae`, `apps/bai`, `apps/bpr`) is a [`Program`]: what it is
//! called and the modules with its own panels, menus and workspaces.
//!
//! Every feature lives in a crate that contributes an [`bae_app::AppModule`].
//! One that every program needs (drawing a project takes effects, text and
//! shapes, whoever made it) is an `add_module` line below; one with panels
//! belongs to a program. The shell itself (window, GPU,
//! egui, menus) is in [`shell`]; startup (logging, crash reports, command line)
//! in [`startup`]. See `docs/spec/app-shell.md`.

// 0.0.1 acceptance suite (macOS run): see `acceptance/mod.rs`. The harness
// builds everywhere: the AE shortcut sweep runs on both CI platforms.
#[cfg(test)]
mod acceptance;
mod agent_feed;
mod suite_drop;
pub use suite_drop::prepare_drop;
mod agent_host;
mod agent_render;
mod autosave;
mod cep;
mod collab;
mod document;
mod elsewhere;
mod emergency;
mod expr_corpus;
mod file_association;
mod files;
mod folders;
mod headless;
mod i18n;
mod illustrator_link;
mod last_line;
mod local_link;
mod mcp_cli;
mod misplaced;
mod model_cli;
mod pack_cli;
mod plugin_failures;
mod recent;
#[cfg(test)]
mod save_roundtrip;
mod session;
#[cfg(test)]
mod sharing_followups;
#[cfg(test)]
mod sharing_read_only;
#[cfg(test)]
mod sharing_safety;
mod shell;
mod startup;
#[cfg(test)]
mod testing;
mod ui;
#[cfg(test)]
mod ui_text;
mod view_state;
mod windowless;

use std::process::ExitCode;

use bae_app::AppBuilder;
/// Supply the program's photo compositor to the shared document footage provider.
pub fn photo_source(
    app: &mut AppBuilder,
    read: fn(
        &bae_model::Stage,
        &bae_model::PrimPath,
        &bae_blocks::Blocks,
    ) -> Result<bae_vector::VectorScene, String>,
) {
    if let Some(open) = app.resource::<bae_blocks::OpenBlocks>().cloned() {
        app.insert_resource(bae_interop_ai::render::PhotoRenderer(std::sync::Arc::new(
            move |stage, path| {
                let blocks = open.get().ok_or("Missing project image storage")?;
                read(stage, path, &blocks)
            },
        )));
    }
}
use bae_host::file_error;
use bae_platform::Product;

/// One of the desktop programs.
#[derive(Debug, Clone, Copy)]
pub struct Program {
    pub product: &'static Product,
    /// Adds the modules only this program has: its panels, tools, menus,
    /// shortcuts and workspaces.
    pub modules: fn(&mut AppBuilder),
}

/// Runs `program` until its window closes or its command is done.
pub fn main(program: Program) -> ExitCode {
    bae_platform::set_product(program.product);
    bae_ui::i18n::set_program(program.product.name);
    #[cfg(windows)]
    if let [flag, directory] = std::env::args_os().skip(1).collect::<Vec<_>>().as_slice()
        && flag == "--bake-fxc"
    {
        return bake_fxc(program, std::path::Path::new(directory));
    }
    if let [flag, directory] = std::env::args_os().skip(1).collect::<Vec<_>>().as_slice()
        && flag == "--expr-corpus"
    {
        return expr_corpus::run(std::path::Path::new(directory));
    }
    if std::env::args_os()
        .skip(1)
        .eq(["plugin", "runner"].map(std::ffi::OsString::from))
    {
        return bae_plugin::native::runner_main();
    }
    let dirs = match bae_platform::AppDirs::resolve() {
        Ok(dirs) => dirs,
        Err(error) => {
            eprintln!("{}: {error}", bae_platform::product().binary);
            return ExitCode::FAILURE;
        }
    };
    #[cfg(windows)]
    if bae_platform::is_suite() {
        // Set the per-process override before any WebView2 host is created.
        // SAFETY: this is Windows-only and runs during single-threaded startup.
        unsafe { std::env::set_var("WEBVIEW2_USER_DATA_FOLDER", dirs.cache.join("WebView2")) };
    }
    // Where footage is on this computer, which projects do not say. The same project
    // may be open in two of the programs.
    bae_model::asset::keep_in(&dirs.common_state.join("footage-places"));
    let mut builder = AppBuilder::new();
    builder.insert_resource(dirs.clone());
    let app = assemble(program, builder).build();
    if bae_platform::is_suite()
        && std::env::args_os()
            .nth(1)
            .is_some_and(|s| s == "--assemble-911")
    {
        return document::demo::link::run(&app, &dirs);
    }
    startup::run(app, dirs)
}

/// Packaging runs the same shader generators and FXC path as the desktop app. One
/// that does not compile here does not on any computer, where only its effect or
/// the whole picture would be missing: there is no package then.
#[cfg(windows)]
fn bake_fxc(program: Program, directory: &std::path::Path) -> ExitCode {
    use bae_gpu::WarmUp;
    let _log = bae_platform::logging::init(&bae_platform::logging::LogOptions {
        filter: Some("warn".into()),
        ..Default::default()
    });
    let build = || -> anyhow::Result<()> {
        bae_gpu::bake_fxc_into(directory.to_owned());
        // The packaging machine draws in software; users' do not.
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
        let app = assemble(program, AppBuilder::new()).build();
        if let Some(own) = app.get_registry::<dyn WarmUp>() {
            for entry in own.snapshot().iter() {
                entry.item().for_distribution(&gpu);
            }
        }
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

/// The names in the installed fonts' files, which a text with a font that is not installed waits
/// for: seconds where Windows reads the files for the first time. On a thread of its own, the
/// others do not wait for it.
struct FontNames;

impl bae_gpu::WarmUp for FontNames {
    fn name(&self) -> &str {
        "font names"
    }
    fn priority(&self) -> u8 {
        0
    }
    fn run(&self, _: &std::sync::Arc<bae_gpu::GpuContext>) -> Result<(), String> {
        let read = || {
            let began = std::time::Instant::now();
            let count = bae_text::read_font_names();
            tracing::info!("the names of {count} fonts read in {:.0?}", began.elapsed());
            // Texts that were drawn with other fonts so far are drawn again.
            bae_gpu::warm_up::request_redraw();
        };
        let thread = std::thread::Builder::new().name("font names".into());
        thread.spawn(read).map_err(|e| e.to_string())?;
        bae_text::fonts_may_come_later();
        Ok(())
    }
}

/// The AE scripting prelude's bytecode, otherwise compiled by the first script
/// or plugin run. `bae-script` stays free of GPU types, so the task lives here.
/// (`None`: a program whose scripts have no windows.)
struct ScriptPrelude(Option<bae_script::ScriptWindows>);

impl bae_gpu::WarmUp for ScriptPrelude {
    fn name(&self) -> &str {
        "script prelude"
    }

    fn run(&self, _gpu: &std::sync::Arc<bae_gpu::GpuContext>) -> Result<(), String> {
        bae_script::prewarm()?;
        if let Some(windows) = &self.0 {
            windows.prewarm_panels();
        }
        Ok(())
    }
}

/// BAE as `apps/bae` has it, for the tests here: they see the same commands,
/// panels and translation tables.
#[cfg(test)]
const BAE: Program = Program {
    product: &bae_platform::BAE,
    modules: |app| {
        app.add_module(bae_ui_motion::MotionUiModule);
    },
};

#[cfg(test)]
fn app_builder() -> AppBuilder {
    assemble_modules(AppBuilder::new())
}

#[cfg(test)]
fn assemble_modules(builder: AppBuilder) -> AppBuilder {
    assemble(BAE, builder)
}

/// Every module of `program`, in order.
fn assemble(program: Program, mut builder: AppBuilder) -> AppBuilder {
    builder
        .add_module(bae_platform::PlatformModule)
        .add_module(bae_gpu::GpuModule)
        .add_module(model_cli::ModelCliModule)
        .add_module(mcp_cli::McpCliModule)
        // `bae pack`: one self-contained .baez (bae-package).
        .add_module(pack_cli::PackCliModule)
        .add_module(bae_render::RenderModule)
        // Built-in effects (07) in the effect registries renderers and the UI read.
        .add_module(bae_effects::EffectsModule)
        // Motion commands (comp.create, layer.create, key.ease …) for menus and agents.
        .add_module(bae_motion::MotionModule)
        // `script.run`: AE-style scripts (File > Scripts, `bae --headless`, MCP).
        // Plugin host: `bae plugin check|list`; plugin effects in the app registries.
        .add_module(bae_plugin::PluginModule)
        .add_module(shell::ShellModule);
    (program.modules)(&mut builder);
    if bae_platform::is_suite() {
        bae_motion::placement::install(&mut builder);
    }
    builder
        .add_module(bae_script::ScriptModule)
        // Window ▸ Version History, File ▸ Save Version….
        .add_module(bae_ui_collab::CollabUiModule);
    // Layer sources drawn by other workstreams (05: shape and text layers), used by the
    // renderer and `bae render`.
    if let Err(error) = builder.register_arc::<dyn bae_render::SourceProvider>(
        bae_vector::SHAPE_PROVIDER,
        std::sync::Arc::new(bae_vector::render::ShapeProvider::new()),
    ) {
        tracing::warn!("shape layer source not registered: {error}");
    }
    if let Err(error) = builder.register_arc::<dyn bae_render::SourceProvider>(
        bae_render::VECTOR_FOOTAGE_PROVIDER,
        std::sync::Arc::new(
            bae_interop_ai::render::VectorFootageProvider::new().with_photos(
                builder
                    .resource::<bae_interop_ai::render::PhotoRenderer>()
                    .cloned(),
            ),
        ),
    ) {
        tracing::warn!("vector footage source not registered: {error}");
    }
    let text = bae_text::render::TextProvider::shared();
    // Expressions' `sourceRectAtTime` measures text and shapes with it.
    text.measure_expressions();
    if let Err(error) = builder
        .register_arc::<dyn bae_render::SourceProvider>(bae_text::TEXT_PROVIDER, text.clone())
    {
        tracing::warn!("text layer source not registered: {error}");
    }
    // AE's colour bars, with the item's name, for footage that cannot be shown.
    if let Err(error) = builder.register_arc::<dyn bae_render::SourceProvider>(
        bae_render::PLACEHOLDER_PROVIDER,
        bae_text::render::PlaceholderProvider::shared(),
    ) {
        tracing::warn!("missing footage source not registered: {error}");
    }
    // First-use work done in the background at startup (shell `warm_up`).
    for (id, task) in [
        (
            "bae.vector.renderer",
            std::sync::Arc::new(bae_vector::render::VectorWarmUp)
                as std::sync::Arc<dyn bae_gpu::WarmUp>,
        ),
        (
            "bae.text.vertical",
            std::sync::Arc::new(bae_text::render::VerticalGlyphWarmUp(text.clone())),
        ),
        ("bae.text.fonts", text),
        ("bae.text.font-names", std::sync::Arc::new(FontNames)),
        (
            "bae.anim.expressions",
            std::sync::Arc::new(ExpressionWarmUp),
        ),
        (
            "bae.script.prelude",
            std::sync::Arc::new(ScriptPrelude(
                builder.resource::<bae_script::ScriptWindows>().cloned(),
            )),
        ),
    ] {
        if let Err(error) = builder.register_arc::<dyn bae_gpu::WarmUp>(id, task) {
            tracing::warn!("warm-up task {id} not registered: {error}");
        }
    }
    // Feature modules from other workstreams are added here.
    builder
}

/// Builds an expression engine (runtime, context, prelude) on the warm-up
/// thread, so the first expression evaluated does not build one while the
/// user waits.
struct ExpressionWarmUp;

impl bae_gpu::WarmUp for ExpressionWarmUp {
    fn name(&self) -> &str {
        "expressions"
    }

    fn priority(&self) -> u8 {
        20
    }

    fn run(&self, _gpu: &std::sync::Arc<bae_gpu::GpuContext>) -> Result<(), String> {
        bae_anim::prewarm_expressions();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use bae_ui::action::ids;
    use bae_ui::{MenuItemSpec, PanelKind, WorkspacePreset};

    use super::*;

    /// A program without the Motion workspace is put together (it was not, once: a start-up
    /// task insisted on something of Motion's), has nothing of it, and no menu item that
    /// opens what it does not have.
    #[test]
    fn a_program_without_compositions_has_nothing_of_them() {
        let bare = Program {
            product: &bae_platform::BAI,
            modules: |_| {},
        };
        let mut app = assemble(bare, AppBuilder::new()).build();
        let workspaces = app.registry::<WorkspacePreset>();
        assert_eq!(workspaces.snapshot().iter().count(), 0);
        let panels = app.registry::<PanelKind>();
        for panel in ["composition", "timeline", "effect_controls", "render_queue"] {
            assert!(!panels.contains(panel), "{panel}");
        }
        for e in app.registry::<MenuItemSpec>().snapshot().iter() {
            let item = e.item();
            assert!(!item.action.starts_with("motion."), "{}", e.id());
            let id = item.params["id"].as_str().unwrap_or_default();
            if item.action == ids::OPEN_PANEL {
                assert!(panels.contains(id), "{} opens {id}", e.id());
            }
            assert_ne!(item.action, ids::SWITCH_WORKSPACE, "{}", e.id());
        }
    }
}
