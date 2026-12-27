//! `bae export-json`: print a project (or one sublayer / one prim) as readable JSON.
//! `bae export-aep`: save it as an After Effects project, for an older version too.
//!
//! Lives in the app because `bae-model` must not depend on `bae-platform` (where the
//! CLI registry is); the logic itself is `bae_model::export_*`.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use bae_app::{AppBuilder, AppModule};
use bae_interop_ae::aep::Older;
use bae_model::{PrimPath, Project, SublayerId};
use bae_platform::cli::{self, CliSubcommand};
use clap::{Arg, ArgAction};

pub struct ModelCliModule;

impl AppModule for ModelCliModule {
    fn build(&self, app: &mut AppBuilder) {
        let registry = app.registry::<CliSubcommand>();
        let export = CliSubcommand::new("export-json", "Export a project as readable JSON")
            .with_args(|cmd| {
                cmd.arg(
                    Arg::new("project")
                        .value_name("PROJECT")
                        .required(true)
                        .value_parser(clap::value_parser!(PathBuf))
                        .help("The project (.bae, .baez or .aep)"),
                )
                .arg(
                    Arg::new("sublayer")
                        .long("sublayer")
                        .value_name("ID")
                        .help("Export one sublayer's own opinions instead of the composed stage"),
                )
                .arg(
                    Arg::new("prim")
                        .long("prim")
                        .value_name("PATH")
                        .help("Export only this prim of the composed stage"),
                )
                .arg(
                    Arg::new("out")
                        .long("out")
                        .short('o')
                        .value_name("FILE")
                        .value_parser(clap::value_parser!(PathBuf))
                        .help("Write to FILE instead of stdout"),
                )
                .arg(
                    Arg::new("compact")
                        .long("compact")
                        .action(ArgAction::SetTrue)
                        .help("No indentation"),
                )
            })
            .uses_plugins_for(crate::windowless::is_of_ae)
            .with_run(|ctx| {
                let m = ctx.matches;
                let path = m.get_one::<PathBuf>("project").expect("required");
                let project = crate::windowless::open_named(path)?.project;
                let json = match (m.get_one::<String>("sublayer"), m.get_one::<String>("prim")) {
                    (Some(id), _) => {
                        bae_model::export_sublayer_json(&project.stage, &SublayerId::new(id)?)?
                    }
                    (None, Some(prim)) => {
                        bae_model::export_prim_json(&project.stage, &PrimPath::new(prim)?)?
                    }
                    (None, None) => bae_model::export_flattened_json(&project.stage),
                };
                let text = if m.get_flag("compact") {
                    serde_json::to_string(&json)?
                } else {
                    serde_json::to_string_pretty(&json)?
                };
                match m.get_one::<PathBuf>("out") {
                    Some(out) => std::fs::write(out, text + "\n")?,
                    None => println!("{text}"),
                }
                Ok(ExitCode::SUCCESS)
            });
        // Every entry point that opens a project explains a failure the same way
        // (issue #111): export-json, pack, mcp here; `bae render` (bae-render)
        // through this resource.
        app.insert_resource(cli::ProjectOpenError(std::sync::Arc::new(|path, error| {
            crate::file_error::describe_open(path, error)
        })));
        // `bae render` (bae-render) opens a shared folder with everyone's edits
        // since its last save, like export-json, pack and mcp here (sync spec
        // 4.9).
        // The effects are registered by then.
        let effects = app.registry::<bae_model::EffectDef>();
        app.insert_resource(bae_render::ProjectOpener(std::sync::Arc::new(
            move |path| {
                let crate::windowless::Opened {
                    mut project, lacks, ..
                } = crate::windowless::open(path)?;
                if let Some(lacks) = lacks {
                    tracing::warn!("{}: {lacks}", path.display());
                }
                bae_motion::renumber::renumber(&mut project.stage, &effects)?;
                Ok(project)
            },
        )));
        app.insert_resource(bae_render::FontCheck(std::sync::Arc::new(
            bae_ui_motion::fonts_used::missing_fonts,
        )));
        // Subcommands from other crates word their other messages in the UI
        // language through the app's translation table (`bae render --comp`,
        // #302).
        app.insert_resource(cli::Translator(std::sync::Arc::new(|en| {
            crate::i18n::tr(en).to_owned()
        })));
        for command in [export, export_aep()] {
            if let Err(error) = cli::implement(&registry, app.current_owner(), command) {
                tracing::warn!("not registered: {error}");
            }
        }
    }
}

fn export_aep() -> CliSubcommand {
    let versions = std::iter::once("26.x").chain(Older::ALL.map(Older::name));
    let versions: Vec<&str> = versions.collect();
    CliSubcommand::new("export-aep", "Save a project as an After Effects project")
        .with_args(move |cmd| {
            let path = clap::value_parser!(PathBuf);
            cmd.arg(
                Arg::new("project")
                    .value_name("PROJECT")
                    .required(true)
                    .value_parser(path.clone())
                    .help("The project (.bae, .baez or .aep)"),
            )
            .arg(
                Arg::new("out")
                    .long("out")
                    .short('o')
                    .value_name("FILE")
                    .required(true)
                    .value_parser(path)
                    .help("The .aep to write; it must not be there yet"),
            )
            .arg(
                Arg::new("for")
                    .long("for")
                    .value_name("VERSION")
                    .default_value("26.x")
                    .value_parser(versions.clone())
                    .help("The After Effects to save for (25.x, 24.x and 23.x: on trial)"),
            )
        })
        .uses_plugins_for(crate::windowless::is_of_ae)
        .with_run(|ctx| {
            let path = |name| ctx.matches.get_one::<PathBuf>(name).expect("required");
            let (project, out) = (path("project"), path("out"));
            anyhow::ensure!(
                crate::files::is_ae_project(out),
                "name a file with the extension .aep"
            );
            anyhow::ensure!(!out.exists(), "{} is there already", out.display());
            let mut opened = crate::windowless::open_named(project)?;
            let version = ctx.matches.get_one::<String>("for").expect("has a default");
            let lacks = match Older::named(version) {
                Some(older) => {
                    bae_host::aep::save_older_ae(&opened.project, opened.ae.as_ref(), out, older)?
                }
                None => crate::document::save_ae(&opened.project, &mut opened.ae, out)?,
            };
            for text in lacks {
                eprintln!("{text}");
            }
            Ok(ExitCode::SUCCESS)
        })
}

/// Opens a project for a command without a window. The fonts in its package go before installed
/// ones, as in the window.
pub(crate) fn open_with_fonts(path: &Path) -> Result<Project, bae_package::PackageError> {
    let opened = bae_package::open_project(path)?;
    bae_text::add_project_fonts(opened.font_data());
    Ok(opened.project)
}
