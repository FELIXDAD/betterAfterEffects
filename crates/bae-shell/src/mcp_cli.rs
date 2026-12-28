//! `bae mcp`: serve a project to an agent over MCP (stdio), or with `--attach`
//! connect the agent to the running BAE (its MCP endpoint, `agent_host`).
//!
//! Lives in the app (like `export-json`) because `bae-agent` defines commands and so
//! must not depend on `bae-platform`, where the CLI registry is. The server itself is
//! `bae_agent::run_stdio`.

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;

use bae_agent::{AuditLog, BaeMcpServer, InstructionsLang, McpOptions, Permission, Workspace};
use bae_app::{AppBuilder, AppModule};
use bae_model::DynCommand;
use bae_platform::AppDirs;
use bae_platform::cli::{self, CliSubcommand};
use clap::{Arg, ArgAction};

use crate::i18n::tr;
use crate::windowless::{self, Opened};

/// Said when `bae mcp` ends with edits that are in no file.
pub const LOST: &str = "The project had changes that were not saved: they are gone. A script saves it: app.project.save(new File(path)).";

pub struct McpCliModule;

/// A new BAE project at `path`, as it is in `opened`.
fn create(path: &Path, mut opened: Opened) -> anyhow::Result<Opened> {
    anyhow::ensure!(
        !crate::files::is_ae_project(path),
        "--create makes a .bae or .baez project, not {}",
        path.display()
    );
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    bae_package::embed::save_as(&mut opened.project, path)
        .map_err(|error| anyhow::anyhow!(crate::file_error::describe_save_error(path, &error)))?;
    opened.ae = None;
    Ok(opened)
}

/// The empty file in the place of a project that is being made.
struct Placeholder(PathBuf);

impl Drop for Placeholder {
    fn drop(&mut self) {
        // The project was not made.
        if self.0.metadata().is_ok_and(|m| m.is_file() && m.len() == 0) {
            let _ = std::fs::remove_file(&self.0);
        }
    }
}

/// If the project at `path` is this process's to make: its place. Of two
/// sessions that start on a new project at the same moment one makes it, and
/// the other opens that: both would write an empty one, the second over the
/// first.
fn ours_to_make(path: &Path) -> anyhow::Result<Option<Placeholder>> {
    let ours = || Ok(Some(Placeholder(path.to_owned())));
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let mut new = std::fs::OpenOptions::new();
    match new.write(true).create_new(true).open(path) {
        Ok(_) => return ours(),
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
        Err(e) => {
            let error = bae_model::ProjectError::Io {
                path: path.to_owned(),
                source: e,
            };
            let said = crate::file_error::describe_save_error(path, &error);
            return Err(anyhow::anyhow!(said));
        }
    }
    // Empty until whoever makes it has written it. (Or for good, if that one is gone.)
    let is_empty = || path.metadata().is_ok_and(|m| m.is_file() && m.len() == 0);
    for _ in 0..200 {
        if !is_empty() {
            return Ok(None);
        }
        std::thread::sleep(std::time::Duration::from_millis(25));
    }
    ours()
}

impl AppModule for McpCliModule {
    fn build(&self, app: &mut AppBuilder) {
        let registry = app.registry::<CliSubcommand>();
        let mcp = CliSubcommand::new(
            "mcp",
            "Run the MCP server for agents on stdin/stdout",
        )
        .with_args(|cmd| {
            cmd.arg(
                Arg::new("project")
                    .value_name("PROJECT")
                    .value_parser(clap::value_parser!(PathBuf))
                    .help("The project: .bae, .baez or .aep (omitted: an unsaved, empty project)"),
            )
            .arg(
                Arg::new("create")
                    .long("create")
                    .action(ArgAction::SetTrue)
                    .help("Create PROJECT if it does not exist"),
            )
            .arg(
                Arg::new("from")
                    .long("from")
                    .value_name("FILE")
                    .requires_all(["project", "create"])
                    .value_parser(clap::value_parser!(PathBuf))
                    .help("With --create: the After Effects project (.aep) the new one starts from, with its settings"),
            )
            .arg(
                Arg::new("name")
                    .long("name")
                    .value_name("NAME")
                    .help("Agent name: writes go to sublayer agent/NAME (default: from the MCP client)"),
            )
            .arg(
                Arg::new("permission")
                    .long("permission")
                    .value_name("LEVEL")
                    .default_value("own-layer")
                    .value_parser(["read-only", "own-layer", "any-layer"])
                    .help("What the agent may write"),
            )
            .arg(
                Arg::new("audit-log")
                    .long("audit-log")
                    .value_name("FILE")
                    .value_parser(clap::value_parser!(PathBuf))
                    .help("Append the audit log here (default: agent-audit.jsonl in the log directory)"),
            )
            .arg(
                Arg::new("no-autosave")
                    .long("no-autosave")
                    .action(ArgAction::SetTrue)
                    .help("Do not save the project after every edit: scripts save it (app.project.save())"),
            )
            .arg(
                Arg::new("attach")
                    .long("attach")
                    .action(ArgAction::SetTrue)
                    .conflicts_with_all(["project", "create", "from", "name", "audit-log", "no-autosave"])
                    .help("Connect to the running BAE instead: the agent edits the project open there, as you (relays stdin/stdout to its MCP endpoint)"),
            )
            .arg(
                Arg::new("instructions")
                    .long("instructions")
                    .value_name("LANG")
                    .default_value("en")
                    .value_parser(["en", "zh"])
                    .help("Language of the operating rules sent to the agent"),
            )
        })
        .uses_plugins()
        .with_run(|ctx| {
            let m = ctx.matches;
            if m.get_flag("attach") {
                let dirs = ctx
                    .app
                    .resource::<AppDirs>()
                    .ok_or_else(|| anyhow::anyhow!("no state folder"))?;
                attach(&dirs.state)?;
                return Ok(ExitCode::SUCCESS);
            }
            let path = m.get_one::<PathBuf>("project");
            let makes = m.get_flag("create");
            let makes = path.filter(|path| makes && !crate::files::is_ae_project(path));
            let place = makes.map(|path| ours_to_make(path)).transpose()?.flatten();
            let existed = place.is_none() && path.is_some_and(|path| path.exists());
            // (With the named versions a shared folder's logs hold; the workspace
            // reads only `history.loro` otherwise.)
            let Opened {
                mut project,
                history,
                ae,
                ..
            } = match (path, m.get_one::<PathBuf>("from")) {
                (Some(path), Some(from)) => {
                    anyhow::ensure!(
                        !existed,
                        "{} is there already: --from starts a new project",
                        path.display()
                    );
                    anyhow::ensure!(
                        crate::files::opens_as_ae(from),
                        "--from takes an After Effects project, not {}",
                        from.display()
                    );
                    create(path, windowless::open_named(from)?)?
                }
                (Some(path), None) if !existed && m.get_flag("create") => {
                    create(path, Opened::new())?
                }
                (Some(path), None) => windowless::open_named(path)?,
                (None, _) => {
                    tracing::warn!("no project given: serving an unsaved, empty project");
                    Opened::new()
                }
            };
            if ae.is_some() {
                tracing::warn!(
                    "an After Effects project is not saved by itself: a script does it \
                     (app.project.save()), or start with NEW.bae --create --from FILE.aep"
                );
            }
            // Somebody else may have it open, another agent too: a save takes in
            // what they wrote, and two new layers of one name would become one.
            // (Of a project made here the server tells when somebody comes.)
            if existed && ae.is_none() {
                project.stage.set_names_apart(true);
            }
            let permission: Permission = m
                .get_one::<String>("permission")
                .expect("has default")
                .parse()
                .map_err(anyhow::Error::msg)?;
            let lang: InstructionsLang = m
                .get_one::<String>("instructions")
                .expect("has default")
                .parse()
                .map_err(anyhow::Error::msg)?;
            let audit_path = m.get_one::<PathBuf>("audit-log").cloned().or_else(|| {
                ctx.app
                    .resource::<AppDirs>()
                    .map(|d| d.logs.join("agent-audit.jsonl"))
            });
            let audit = match &audit_path {
                Some(path) => AuditLog::with_file(path).unwrap_or_else(|e| {
                    tracing::warn!("audit log {} unavailable: {e}", path.display());
                    AuditLog::new()
                }),
                None => AuditLog::new(),
            };
            let options = McpOptions {
                agent_name: m.get_one::<String>("name").cloned(),
                permission,
                autosave: !m.get_flag("no-autosave"),
                lang,
                ..McpOptions::default()
            };
            if let Some(name) = &options.agent_name {
                bae_agent::AgentIdentity::new(name)?;
            }
            // Domain commands that app modules published (bae-motion's comp.create,
            // layer.create …), on top of the model, agent and packaging commands.
            let module_commands: Vec<Arc<dyn DynCommand>> = ctx
                .app
                .registry::<dyn DynCommand>()
                .snapshot()
                .iter()
                .map(|e| e.item().clone())
                .collect();
            // Real frames for render_frame (a headless GPU made on first use).
            let frames = Arc::new(crate::agent_render::GpuFrames::headless(ctx.app, &project));
            // Scripts draw with it too (`sampleImage`, `saveFrameToPng`).
            let desktop = ctx
                .app
                .resource::<bae_ui_motion::script_services::Desktop>();
            if let Some(desktop) = desktop {
                let frames = frames.clone();
                desktop.use_gpu_source(move || frames.gpu().map_err(|e| e.to_string()));
            }
            // And open and save projects.
            let windows = ctx.app.resource::<bae_script::ScriptWindows>();
            let projects = desktop.zip(windows).map(|(desktop, windows)| {
                Arc::new(windowless::Projects::new(
                    desktop.clone(),
                    windows.clone(),
                    frames.clone(),
                    options.autosave,
                    &project,
                    ae,
                ))
            });
            let mut workspace = Workspace::with_commands(project, module_commands);
            if let Some(history) = history {
                workspace.history = history;
            }
            let workspace = workspace.shared();
            let tracks = crate::agent_track::AgentTracks::new(ctx.app, frames.clone(), false);
            let effects = bae_effects::registries::ae_effect_lookup(ctx.app.resources());
            let mut server = BaeMcpServer::new(workspace.clone(), options)
                .with_renderer(frames)
                .with_effects(bae_agent::EffectLookup::new(move |name| {
                    effects(name).map(Arc::new)
                }))
                .with_analyses(Arc::new(tracks))
                .with_audit_log(Arc::new(audit))
                .with_footage_reader(Arc::new(bae_ui_motion::import::read_footage))
                // Autosave failures in the app's words (issue #111).
                .with_save_error_text(Arc::new(|path, error| {
                    crate::file_error::describe_save_error(path, error)
                }));
            if let Some(projects) = &projects {
                server = server.with_script_host(projects.clone());
            }
            let served = bae_agent::run_stdio(server);
            let stage = &workspace.lock().project.stage;
            if projects.is_some_and(|p| p.unsaved(stage)) {
                eprintln!("{} mcp: {}", bae_platform::product().binary, tr(LOST));
            }
            served?;
            Ok(ExitCode::SUCCESS)
        });
        if let Err(error) = cli::implement(&registry, app.current_owner(), mcp) {
            tracing::warn!("mcp not registered: {error}");
        }
    }
}

/// `bae mcp --attach`: relay stdin/stdout to the endpoint of the BAE running for
/// this user.
fn attach(state_dir: &std::path::Path) -> anyhow::Result<()> {
    let not_running = || {
        anyhow::anyhow!("BAE is not running, or Preferences do not allow agents to connect (MCP)")
    };
    let info = crate::agent_host::read_endpoint_file(state_dir).map_err(|error| {
        tracing::debug!("endpoint file: {error}");
        not_running()
    })?;
    std::net::TcpStream::connect(("127.0.0.1", info.port)).map_err(|_| not_running())?;
    bae_agent::http::relay(
        info.port,
        &info.token,
        std::io::stdin().lock(),
        std::io::stdout().lock(),
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use bae_model::DynCommand;

    /// A release build has what agents read about the parameters as text; a test of
    /// `bae-agent` compares it with the types of the commands it knows. That is all of them.
    #[test]
    fn no_command_of_the_app_is_without_its_schema() {
        let text = include_str!("../../../crates/bae-model/command-schemas.txt");
        let mut app = crate::app_builder().build();
        let commands = app.registry::<dyn DynCommand>().snapshot();
        let all = bae_agent::agent_registry(commands.iter().map(|e| e.item().clone()));
        let without: Vec<&str> = all
            .infos()
            .filter(|info| info.owner.is_none())
            .map(|info| info.id.as_str())
            .filter(|id| !text.lines().any(|line| line.split('\t').next() == Some(id)))
            .collect();
        assert!(
            without.is_empty(),
            "Name the crate of {without:?} in crates/bae-agent/tests/command_schemas.rs, \
             then run: cargo xtask schemas"
        );
    }
}
