//! `bae update`: for the command line and agents, and the only way of a program without a
//! window. It never does anything by itself.

use std::path::PathBuf;
use std::process::ExitCode;

use bae_app::{AppBuilder, AppModule};
use bae_i18n::tr;
use bae_platform::AppDirs;
use bae_platform::cli::{self, CliSubcommand};
use clap::{Arg, ArgAction};

use crate::{Problem, Product, Status, Then};

/// Implements `update` for a product.
pub struct UpdateCliModule(pub fn() -> Product);

impl AppModule for UpdateCliModule {
    fn name(&self) -> &str {
        "bae-update"
    }

    fn build(&self, app: &mut AppBuilder) {
        crate::register_words();
        bae_i18n::register(ZH);
        let product = self.0;
        let registry = app.registry::<CliSubcommand>();
        let update = CliSubcommand::new("update", "Look for a new version and install it")
            .with_args(|cmd| {
                cmd.arg(
                    Arg::new("check")
                        .long("check")
                        .action(ArgAction::SetTrue)
                        .help("Only say whether there is one"),
                )
            })
            .with_run(move |ctx| {
                let downloads = ctx.app.resource::<AppDirs>();
                let downloads = downloads.map_or_else(std::env::temp_dir, |d| d.cache.clone());
                let done = update(
                    &product(),
                    downloads.join("updates"),
                    ctx.matches.get_flag("check"),
                );
                done.map_err(|problem| anyhow::anyhow!(problem.sentence()))?;
                Ok(ExitCode::SUCCESS)
            });
        if let Err(error) = cli::implement(&registry, app.current_owner(), update) {
            tracing::warn!("update not registered: {error}");
        }
    }
}

fn update(product: &Product, downloads: PathBuf, check: bool) -> Result<(), Problem> {
    let say = |text: &str, version: crate::Version| {
        println!(
            "{}",
            tr(text)
                .replace("{name}", &product.name)
                .replace("{version}", &version.to_string())
                .replace("{page}", &product.page_of(Some(version)))
        );
    };
    let exe = std::env::current_exe().map_err(|e| Problem::Other(e.to_string()))?;
    let Some(version) = crate::newest(product, &exe)? else {
        say("{name} {version} is the newest version.", product.version);
        return Ok(());
    };
    say("{name} {version} is there. What is new: {page}", version);
    if check {
        return Ok(());
    }
    let shown = std::cell::Cell::new(None);
    let progress = |status: Status| {
        if let Status::Downloading { done, size, .. } = status
            && size > 0
        {
            // (Every tenth, on stderr: a line each, whoever reads it.)
            let tenth = done * 10 / size;
            if shown.replace(Some(tenth)) != Some(tenth) {
                eprintln!("{} / {} MB", done / 1_000_000, size.div_ceil(1_000_000));
            }
        }
    };
    let go_on = crate::Go::default();
    crate::ready(product, &exe, &downloads, version, &go_on, &progress)?;
    crate::install_now(product, &exe, &Then::Try)?;
    say(
        "It is checked. {name} {version} is in place in a moment, when this command has ended.",
        version,
    );
    Ok(())
}

const ZH: &[(&str, &str)] = &[
    (
        "{name} {version} is the newest version.",
        "{name} {version} 已经是最新版。",
    ),
    (
        "{name} {version} is there. What is new: {page}",
        "有新版 {name} {version}。更新了什么：{page}",
    ),
    (
        "It is checked. {name} {version} is in place in a moment, when this command has ended.",
        "已经核对好。这条命令结束后，马上换成 {name} {version}。",
    ),
];
