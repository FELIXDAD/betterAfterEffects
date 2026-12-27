//! Process startup: command line, directories, logging, crash reports, then the
//! GUI, headless runner or a subcommand.

use std::process::ExitCode;

use bae_app::App;
use bae_platform::cli::{self, CliSubcommand, Invocation};
use bae_platform::crash::{self, CrashConfig};
use bae_platform::logging::{self, LogOptions};
use bae_platform::{AppDirs, console};

/// Runs the assembled application and returns the process exit code.
pub fn run(mut app: App, dirs: AppDirs) -> ExitCode {
    // Windows GUI-subsystem binary started from a terminal: reconnect stdio.
    console::attach_parent_console();

    let registry = app.registry::<CliSubcommand>();
    let invocation = match cli::parse(std::env::args_os(), &registry) {
        Ok(invocation) => invocation,
        Err(error) => {
            // `--help` / `--version` are "errors" that print to stdout and exit 0.
            let _ = error.print();
            return if error.use_stderr() {
                ExitCode::from(2)
            } else {
                ExitCode::SUCCESS
            };
        }
    };
    if let Invocation::Subcommand { name, matches, .. } = &invocation
        && name == "plugin"
        && matches.subcommand_name() == Some("runner")
    {
        return bae_plugin::native::runner_main();
    }
    let global = invocation.global().clone();
    let is_subcommand = matches!(invocation, Invocation::Subcommand { .. });

    let dirs_ok = dirs.create_all();

    // Subcommands print results on stdout; keep stderr quiet unless asked, and do
    // not litter the log directory with one file per `bae gpu-info`.
    let quiet_default = is_subcommand
        && std::env::var_os(logging::LOG_ENV).is_none()
        && std::env::var_os("RUST_LOG").is_none();
    let log_options = LogOptions {
        filter: global
            .log
            .clone()
            .or_else(|| quiet_default.then(|| "warn".to_owned())),
        file_dir: (!is_subcommand && dirs_ok.is_ok()).then(|| dirs.logs.clone()),
        ..LogOptions::default()
    };
    let _log_guard = match logging::init(&log_options) {
        Ok(guard) => Some(guard),
        Err(error) => {
            eprintln!(
                "{}: logging disabled: {error}",
                bae_platform::product().binary
            );
            None
        }
    };
    if let Err(error) = dirs_ok {
        tracing::warn!("cannot create application directories: {error}");
    }
    tracing::info!("{}", bae_platform::version_line());

    crash::install(CrashConfig {
        build: env!("BAE_BUILD_SHA").to_owned(),
        ..CrashConfig::new(dirs.crash_reports.clone())
    });
    if !is_subcommand {
        crate::session::begin(&dirs);
        dirs.delete_old_caches();
    }
    if !is_subcommand && let Some(report) = crash::take_previous_crash(&dirs.crash_reports) {
        tracing::warn!("the previous session crashed; report: {}", report.display());
        app.insert_resource(crate::emergency::PreviousCrash {
            copy: crate::emergency::recovery_copy(&report),
        });
    }
    if !is_subcommand {
        bae_ui_panels::presets::register_preset_index(
            &mut app,
            dirs.data.join("Presets"),
            Box::new(bae_aex::ae_presets),
        );
        bae_ui_panels::presets::register_recent_presets(
            &mut app,
            dirs.state_file("recent-presets.json"),
        );
    }
    let prefs = std::sync::Arc::new(if global.smoke_test.is_some() {
        bae_prefs::PrefsStore::default()
    } else {
        let (store, status) = bae_prefs::PrefsStore::open(dirs.config_file(bae_prefs::FILE_NAME));
        // First launch: the scripting preferences come from After Effects.
        if status == bae_platform::settings::LoadStatus::Missing {
            crate::ae_prefs::import_scripting(&store);
        }
        // The name, the language, the fonts … are the same in all our programs.
        store.with_common(&dirs.common_config)
    });
    // Scripts run from the menus, `bae --headless` and MCP all write files
    // only with "Allow Scripts to Write Files and Access Network".
    if let Some(desktop) = app.resource::<bae_ui_motion::script_services::Desktop>() {
        desktop.use_preferences(&prefs);
    }
    // Preferences ▸ Memory & CPU ▸ Maximum GPU Memory Usage, also when it
    // changes.
    let gpu_percent = |p: &bae_prefs::Preferences| {
        p.int(bae_prefs::keys::MAX_GPU_MEMORY_PERCENT).clamp(0, 100) as u32
    };
    bae_media::memory::set_max_percent(gpu_percent(&prefs.current()));
    prefs.subscribe(move |p| bae_media::memory::set_max_percent(gpu_percent(p)));
    // RAM Reserved for Other Applications, likewise: a Mac's GPU takes its memory
    // from the same.
    if let Some(installed) = bae_platform::memory::total_bytes() {
        prefs.update_capacity(Some(installed), None);
        let ram = move |p: &bae_prefs::Preferences| {
            let reserved = p.int(bae_prefs::keys::RAM_RESERVED_GB).max(0) as u64;
            installed.saturating_sub(reserved << 30)
        };
        bae_media::memory::set_ram_for_bae(ram(&prefs.current()));
        prefs.subscribe(move |p| bae_media::memory::set_ram_for_bae(ram(p)));
    }
    // Preferences ▸ Previews ▸ Plug-ins: whose effects BAE draws itself.
    let draw = |p: &bae_prefs::Preferences| {
        for replacement in bae_aex::catalog::REPLACEMENTS {
            bae_aex::catalog::draw(replacement, p.bool(replacement.setting));
        }
    };
    draw(&prefs.current());
    prefs.subscribe(draw);
    #[cfg(windows)]
    bae_media::media_foundation::set_hardware_decoding(
        prefs
            .current()
            .bool("import.enable_hardware_accelerated_decoding"),
    );

    // Installed plugins (user, system, bundled, BAE_PLUGIN_PATH) and the AE
    // plug-ins installed for After Effects (in the background); problems are
    // logged. Not for subcommands that do not use them (`gpu-info`): a plugin
    // that hangs when read must not hold them up.
    if !global.safe_mode && cli::loads_plugins(&invocation, &registry) {
        bae_plugin::load_installed(&app);
        bae_aex::load_installed(&mut app, is_subcommand);
    }
    let packages = app
        .resource::<bae_plugin::PluginRuntime>()
        .map(|runtime| {
            runtime.with_host(|host| {
                host.plugins()
                    .filter_map(|plugin| {
                        Some((plugin.id().to_owned(), plugin.package.root.clone()?))
                    })
                    .collect()
            })
        })
        .unwrap_or_default();
    bae_ui_panels::effects::manager::configure(&mut app, packages);

    // Messages of subcommands (e.g. why `bae export-json` cannot open a file)
    // follow the UI language too.
    crate::i18n::init_from_env();
    match invocation {
        Invocation::Subcommand {
            name,
            matches,
            global,
        } => cli::dispatch(&mut app, &name, &matches, &global),
        Invocation::Headless(global) => crate::headless::run(&mut app, &global),
        Invocation::Gui(global) => crate::shell::run(app, &global, prefs),
    }
}

#[cfg(test)]
mod tests {
    /// What BAE draws for plug-ins can be given back to them: each has its setting, which
    /// is on.
    #[test]
    fn every_replacement_has_its_setting() {
        let prefs = bae_prefs::Preferences::default();
        for replacement in bae_aex::catalog::REPLACEMENTS {
            assert!(prefs.bool(replacement.setting), "{}", replacement.name);
        }
    }
}
