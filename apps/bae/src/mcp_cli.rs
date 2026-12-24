//! `bae mcp`: serve a project to an agent over MCP (stdio), or with `--attach`
//! connect the agent to the running BAE (its MCP endpoint, `agent_host`).
//!
//! Lives in the app (like `export-json`) because `bae-agent` defines commands and so
//! must not depend on `bae-platform`, where the CLI registry is. The server itself is
//! `bae_agent::run_stdio`.

use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;

use bae_agent::{AuditLog, BaeMcpServer, InstructionsLang, McpOptions, Permission, Workspace};
use bae_app::{AppBuilder, AppModule};
use bae_model::{DynCommand, Project};
use bae_platform::AppDirs;
use bae_platform::cli::{self, CliSubcommand};
use clap::{Arg, ArgAction};

pub struct McpCliModule;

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
                    .help("The project, .bae or .baez (omitted: an unsaved, empty project)"),
            )
            .arg(
                Arg::new("create")
                    .long("create")
                    .action(ArgAction::SetTrue)
                    .help("Create PROJECT if it does not exist"),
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
                    .help("Do not save the project after every edit"),
            )
            .arg(
                Arg::new("attach")
                    .long("attach")
                    .action(ArgAction::SetTrue)
                    .conflicts_with_all(["project", "create", "name", "audit-log", "no-autosave"])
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
            // The named versions too when a shared folder's logs hold some
            // (the workspace reads only `history.loro` otherwise).
            let existed = (m.get_one::<PathBuf>("project")).is_some_and(|path| path.exists());
            let (mut project, history) = match m.get_one::<PathBuf>("project") {
                Some(path) if !path.exists() && m.get_flag("create") => {
                    let mut project = Project::new();
                    if let Some(parent) = path.parent() {
                        std::fs::create_dir_all(parent)?;
                    }
                    project.save_as(path)?;
                    (project, None)
                }
                Some(path) => {
                    let mut project = crate::model_cli::open_with_fonts(path).map_err(|error| {
                        anyhow::anyhow!(crate::file_error::describe_open(path, &error.into()))
                    })?;
                    // A shared folder with everyone's edits since its last
                    // save (sync spec 4.9). A history that does not read is
                    // left to the workspace, which says so and keeps it.
                    let mut history = bae_agent::load_named_versions(&project).ok();
                    crate::collab::read_shared(path, &mut project.stage, history.as_mut())
                        .map_err(|error| {
                            anyhow::anyhow!(crate::file_error::describe_open(path, &error.into()))
                        })?;
                    (project, history)
                }
                None => {
                    tracing::warn!("no project given: serving an unsaved, empty project");
                    (Project::new(), None)
                }
            };
            bae_model::asset::project_is_at(project.location().map(bae_model::asset::Place::of));
            // Somebody else may have it open, another agent too: a save takes in
            // what they wrote, and two new layers of one name would become one.
            // (Of a project made here the server tells when somebody comes.)
            if existed {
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
            if let Some(desktop) = ctx
                .app
                .resource::<bae_ui_motion::script_services::Desktop>()
            {
                let frames = frames.clone();
                desktop.use_gpu_source(move || frames.gpu().map_err(|e| e.to_string()));
            }
            let mut workspace = Workspace::with_commands(project, module_commands);
            if let Some(history) = history {
                workspace.history = history;
            }
            let server = BaeMcpServer::new(workspace.shared(), options)
                .with_renderer(frames)
                .with_audit_log(Arc::new(audit))
                // Autosave failures in the app's words (issue #111).
                .with_save_error_text(Arc::new(|path, error| {
                    crate::file_error::describe_save_error(path, error)
                }));
            bae_agent::run_stdio(server)?;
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
