//! # bae-script — After Effects-style scripts on QuickJS
//!
//! Runs JavaScript written against the common subset of the AE scripting object
//! model (`app.project`, items, `CompItem`, layers, `property()` / `setValue` /
//! `setValueAtTime` / keyframes, `layers.addSolid` / `addText` / `addNull`,
//! `app.beginUndoGroup`) on the QuickJS engine the expression engine already
//! links (`bae-anim`), so the binary keeps one JS engine.
//!
//! - **Every change is a command.** The object model calls registered
//!   [`DynCommand`]s by id (`layer.create`, `attr.set_at`, `attr.set_animated`,
//!   `key.delete`, `effect.apply` …): the same commands menus, shortcuts and MCP
//!   tools run (ARCHITECTURE §2 rule 1). Scripts can also call any command with
//!   `bae.commands.invoke(id, params)`.
//! - **One run = one undo step.** A run is one `Stage` transaction, or, for a
//!   JSX file that waits for a modal dialog, `confirm` / `prompt` or the
//!   application (save, render, a file picker), one transaction per part in one
//!   [`bae_model::UndoGroup`]: one step all the same. Each event of a palette
//!   or panel is a step of its own, unless an `app.beginUndoGroup` is still
//!   open. The first `app.beginUndoGroup(name)` names the step (several groups
//!   in one run stay one step). Reads see the run's own changes.
//! - **Errors keep earlier changes** (like AE): the run stops, the error and its
//!   line are reported in [`ScriptReport::error`], and Edit ▸ Undo reverts the
//!   whole run.
//! - **Limits:** 2 GiB of memory, what a script hands to a command and its
//!   result included (128 MiB on QuickJS, a plug-in's scripts what its manifest
//!   says), and 30 s per run unless the user started it; scripts never render.
//!
//! The command [`RunScript`] (`script.run`) runs a script from menus (File ▸
//! Scripts), `bae --headless` and MCP agents; [`ScriptModule`] publishes it.
//! User documentation (Chinese): `docs/plugins/scripting.md`.

mod convert;
mod engine;
mod essential;
mod fonts;
mod host;
mod interactive;
pub mod jsxbin;
mod lists;
mod native;
mod panel_program;
mod sessions;
mod text_ranges;
pub use interactive::{ScriptWindow, ScriptWindows, TOO_MANY_TASKS, go_on};
#[doc(hidden)]
pub use native::COLLECT_ALWAYS;
pub use panel_program::PanelProgram;
pub use sessions::{ScriptSessions, target_engine};

pub use engine::{CompiledModule, prepare_module, prewarm};

use std::sync::{Arc, Mutex};

use bae_app::{AppBuilder, AppModule, Registry};
use bae_model::{
    AuthorId, CommandError, CommandRegistry, DynCommand, EffectDef, PrimPath, Stage, StageEvent,
    Time, Transaction,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// Id of [`RunScript`].
pub const RUN_SCRIPT: &str = "script.run";

/// What a script run produced.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ScriptReport {
    /// Script name (file name), for messages.
    pub name: String,
    /// `console.log` / `$.writeln` output, in order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub log: Vec<String>,
    /// `alert()` messages, in order (the app shows them after the run).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub alerts: Vec<String>,
    /// The error that stopped the script, with its line (`TypeError at line 3:
    /// …`). Changes made before it are kept.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    /// The script's completion value (its last expression) as JSON; layers and
    /// items as `{"layer"|"item": path, "name": …}`.
    #[serde(default)]
    pub result: serde_json::Value,
    /// The name passed to the first `app.beginUndoGroup`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub undo_group: Option<String>,
}

/// Looks up a command by id.
pub type CommandLookup<'a> = dyn Fn(&str) -> Option<Arc<dyn DynCommand>> + 'a;
/// Looks up an effect definition by match name (or display name).
pub type EffectLookup<'a> = dyn Fn(&str) -> Option<Arc<EffectDef>> + 'a;

/// What a script can reach besides the stage.
pub struct ScriptEnv<'a> {
    /// The commands scripts run.
    pub commands: &'a CommandLookup<'a>,
    /// Effect definitions (`layer.effect(...)`, `Effects.addProperty`).
    pub effects: &'a EffectLookup<'a>,
    /// `app.project.activeItem`.
    pub active_comp: Option<PrimPath>,
    /// `comp.selectedLayers`.
    pub selected_layers: Vec<PrimPath>,
    /// The current time (comp time): `comp.time`, `Property.value`.
    pub time: Time,
    /// How long the run may take (default [`TIME_LIMIT`]).
    pub time_limit: Option<std::time::Duration>,
    /// Timeline view for reading and moving composition playheads.
    pub view: Option<&'a dyn ScriptView>,
}

/// Default time limit of a run.
pub const TIME_LIMIT: std::time::Duration = std::time::Duration::from_secs(30);

/// Runs `source` inside the open transaction `tx` (its changes join that undo
/// step). `name` is used in messages.
pub fn run_in(
    tx: &mut Transaction<'_>,
    env: &ScriptEnv<'_>,
    name: &str,
    source: &str,
) -> ScriptReport {
    run_program(
        tx,
        env,
        name,
        engine::Program::File(source),
        ProjectAccess::Write,
    )
}

/// Project access granted to one script invocation.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ProjectAccess {
    None,
    Read,
    Write,
}

/// The active composition, layer selection and playhead at invocation time.
#[derive(Default)]
pub struct ScriptSelection {
    pub comp: Option<PrimPath>,
    pub layers: Vec<PrimPath>,
    /// Layer contents selected in the Timeline (shape items, masks, effects,
    /// text animators and selectors).
    pub groups: Vec<PrimPath>,
    /// Properties selected in the Timeline (`path`, `attr`).
    pub props: Vec<(PrimPath, String)>,
    pub keys: Vec<bae_motion::keys::KeyRef>,
    /// Items selected in the Project panel.
    pub items: Vec<PrimPath>,
    pub time: Time,
}

/// Supplies view state without coupling the plugin host to a workspace.
pub trait ScriptView: std::fmt::Debug + Send + Sync {
    fn selection(&self) -> ScriptSelection;
    fn time(&self, comp: &PrimPath) -> Time;
    fn set_time(&self, comp: &bae_motion::query::CompInfo, time: Time);
    /// `comp.openInViewer()`: makes `comp` the active comp, in the viewer
    /// and the Timeline.
    fn open_comp(&self, comp: &PrimPath);
    /// A script changed the selection (`layer.selected`, `prop.selected`,
    /// `setSelectedAtKey`): the Timeline shows it, as in AE, and the next
    /// run (a CEP panel's next evalScript) reads it.
    fn set_selection(&self, selection: ScriptSelection);
    /// The app's clipboard of layers and layer contents (Edit ▸ Copy):
    /// `app.executeCommand` copies and pastes through it, as the menu does.
    fn clipboard(&self) -> ScriptClipboard;
    fn set_clipboard(&self, clipboard: ScriptClipboard);
}

/// What Edit ▸ Copy put on the app's clipboard, as scripts paste it.
#[derive(Clone, Debug, Default)]
pub enum ScriptClipboard {
    #[default]
    Empty,
    Content(Vec<bae_motion::CopiedContent>),
    Layers(Vec<bae_motion::CopiedLayer>),
}

/// Desktop services available to user-run JSX files, including the live queue
/// and the directory the user selected for script file I/O.
pub trait ScriptApplication: Send + Sync {
    /// The current UI language, including changes between script runs.
    fn locale(&self) -> &'static str;

    /// The preference Switches Affect Nested Comps (AE's default: on).
    fn switches_affect_nested_comps(&self) -> bool {
        true
    }

    /// No window, but somebody who puts another project in the open one's place
    /// and saves it for a script that waits for that ([`ScriptWindows::windows`]:
    /// an `application` tree), as the window would.
    fn serves_projects(&self) -> bool {
        false
    }

    /// `scope`: the run, to let go of what the script opens when it ends.
    fn call(
        &self,
        scope: &RunScope,
        stage: &Stage,
        operation: &str,
        args: &serde_json::Value,
    ) -> Result<serde_json::Value, String>;

    /// The script gave parameter `attr` of plug-in effect `effect` a value at
    /// `time` (of its comp): what the plug-in changes besides, a preset menu say,
    /// as edits of `attr.set_many`. AE asks before the script goes on, whether the
    /// value is a new one or not.
    fn parameter_set(
        &self,
        _stage: &Stage,
        _effect: &PrimPath,
        _attr: &str,
        _time: Time,
    ) -> Result<Vec<serde_json::Value>, String> {
        Ok(Vec::new())
    }

    /// Draws the layers whose pixels `sampleImage` asked for while a script
    /// evaluated expressions of `comp` at `time` (`valueAtTime(t, false)`)
    /// and stores them in `samples`: the app's renderer serves them as it
    /// does for the viewer and the render queue. `stage` is the running
    /// transaction's.
    fn render_samples(
        &self,
        stage: &Stage,
        run: RunChanges<'_>,
        comp: &PrimPath,
        time: Time,
        samples: &Arc<bae_anim::ImageSamples>,
    ) -> Result<(), String>;
}

/// As long as a script's engine: a run, with its windows; a panel until it is
/// closed; a session. Dropped when that ends, however it does.
pub struct RunScope {
    id: u64,
    ended: Mutex<Vec<Box<dyn FnOnce() + Send>>>,
}

impl RunScope {
    /// Its own among all runs of this process.
    pub fn id(&self) -> u64 {
        self.id
    }

    /// Calls `f` when the engine ends.
    pub fn on_end(&self, f: impl FnOnce() + Send + 'static) {
        self.ended.lock().unwrap().push(Box::new(f));
    }
}

impl Default for RunScope {
    fn default() -> Self {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        RunScope {
            id: NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
            ended: Mutex::default(),
        }
    }
}

impl std::fmt::Debug for RunScope {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RunScope")
            .field("id", &self.id)
            .finish_non_exhaustive()
    }
}

impl Drop for RunScope {
    fn drop(&mut self) {
        let ended = self.ended.get_mut().unwrap_or_else(|e| e.into_inner());
        for f in ended.drain(..) {
            f();
        }
    }
}

/// What a script run has changed so far ([`ScriptApplication::render_samples`]).
pub struct RunChanges<'a> {
    /// Identifies the run: another one may have edited the project, or this
    /// one edited its layer stack, which has no changes.
    pub run: u64,
    /// The run's changes, oldest first, with those prims referencing them see.
    pub changes: &'a [bae_model::Change],
}

/// An exported function of an installed ES module.
pub struct ModuleEntry<'a> {
    pub module: &'a CompiledModule,
    pub export: &'a str,
    pub args: &'a serde_json::Value,
    pub heap_bytes: usize,
}

/// Executes an exported function in the caller's transaction.
pub fn run_entry(
    tx: &mut Transaction<'_>,
    env: &ScriptEnv<'_>,
    name: &str,
    entry: ModuleEntry<'_>,
    access: ProjectAccess,
) -> ScriptReport {
    run_program(tx, env, name, engine::Program::Module(entry), access)
}

fn run_program(
    tx: &mut Transaction<'_>,
    env: &ScriptEnv<'_>,
    name: &str,
    program: engine::Program<'_>,
    access: ProjectAccess,
) -> ScriptReport {
    let mut state = new_state(tx, env, name, access);
    match engine::execute(&mut state, program) {
        Ok(result) => state.report.result = result,
        Err(error) => state.report.error = Some(error),
    }
    state.report
}

fn new_state<'a, 'e, 't>(
    tx: &'a mut Transaction<'t>,
    env: &'a ScriptEnv<'e>,
    name: &str,
    access: ProjectAccess,
) -> host::RunState<'a, 'e, 't> {
    host::RunState {
        tx,
        env,
        access,
        sessions: None,
        engine_name: None,
        window: None,
        by_user: false,
        application: None,
        scope: Arc::default(),
        selected: env.selected_layers.clone(),
        selected_props: Vec::new(),
        selected_groups: Vec::new(),
        selected_keys: Vec::new(),
        selected_items: Vec::new(),
        selection_changed: false,
        effect_defs: None,
        opened: None,
        generation: 0,
        lists: Default::default(),
        playheads: Default::default(),
        evaluator: bae_anim::Evaluator::new(),
        seen: Default::default(),
        evaluated: 0,
        output_bytes: 0,
        report: ScriptReport {
            name: name.to_owned(),
            ..ScriptReport::default()
        },
        undo: host::UndoRun::default(),
        file: None,
    }
}

/// Runs `source` as one undo step by `author`, labelled with the first
/// `app.beginUndoGroup` name (else "Run Script: <name>").
pub fn run(
    stage: &mut Stage,
    author: &AuthorId,
    env: &ScriptEnv<'_>,
    name: &str,
    source: &str,
) -> Result<(ScriptReport, StageEvent), CommandError> {
    // The label is fixed when the step starts, so a literal group name is read
    // from the source.
    let label = undo_group_hint(source).unwrap_or_else(|| format!("Run Script: {name}"));
    stage.transact(author, &label, |tx| {
        Ok::<_, CommandError>(run_in(tx, env, name, source))
    })
}

/// Whether a script may open or save a project, itself or in a file it runs. The
/// others run where they are, in the engine that keeps what scripts define.
/// `folder`: where the files' names start.
fn minds_the_project(source: &str, folder: Option<&std::path::Path>) -> bool {
    const SIGNS: [&str; 6] = [
        "app.open(",
        "openFast(",
        "newProject(",
        ".save(",
        "CloseOptions",
        "@JSXBIN@",
    ];
    // How far files that run files are read, and how much of them.
    const FILES: usize = 64;
    let mut sources = vec![source.to_owned()];
    let (mut read, mut seen) = (std::collections::HashSet::new(), 0);
    while let Some(source) = sources.pop() {
        let dense: String = source.split_whitespace().collect();
        if SIGNS.iter().any(|sign| dense.contains(sign)) {
            return true;
        }
        let runs = ["evalFile", "#include", "@include"];
        if !runs.iter().any(|r| dense.contains(r)) {
            continue;
        }
        // The files it names. One whose name is put together may do anything.
        let before = seen;
        for name in source.split(['"', '\'']) {
            let path = folder.unwrap_or(std::path::Path::new("")).join(name);
            if name.is_empty() || !path.is_file() {
                continue;
            }
            seen += 1;
            if read.insert(path.clone()) {
                match std::fs::read(&path) {
                    Ok(bytes) if read.len() <= FILES => {
                        sources.push(String::from_utf8_lossy(&bytes).into_owned());
                    }
                    _ => return true,
                }
            }
        }
        if seen == before {
            return true;
        }
    }
    false
}

/// The literal name of the first `app.beginUndoGroup("…")` call, so the undo
/// step can carry it from the start.
fn undo_group_hint(source: &str) -> Option<String> {
    let at = source.find("beginUndoGroup(")? + "beginUndoGroup(".len();
    let rest = source[at..].trim_start();
    let quote = rest.chars().next().filter(|c| matches!(c, '"' | '\''))?;
    let body = &rest[1..];
    let end = body.find(quote)?;
    Some(body[..end].to_owned()).filter(|s| !s.is_empty())
}

/// Every built-in command a script can use outside the app: the model commands
/// and the motion commands, with the effect commands over `defs`.
pub fn standard_commands(defs: Arc<Registry<EffectDef>>) -> CommandRegistry {
    let mut r = CommandRegistry::with_builtins();
    bae_motion::register_commands(&mut r);
    for cmd in bae_motion::effect::effect_commands(defs) {
        let _ = r.register_dyn(cmd);
    }
    r
}

/// Looks up an effect definition by match name, else by display name (AE's
/// `addProperty` and `layer.effect()` accept both).
pub fn find_effect(defs: &Registry<EffectDef>, name: &str) -> Option<Arc<EffectDef>> {
    let snapshot = defs.snapshot();
    let all = || snapshot.iter().map(|e| e.item());
    let known = bae_model::effect::registered_name(name);
    all()
        .find(|d| d.match_name == known)
        .or_else(|| all().find(|d| d.name.eq_ignore_ascii_case(name)))
        .cloned()
}

/// The last report of a `script.run` from the UI, for the app to show (alerts,
/// errors). Shared by [`RunScript`] and the UI as an app resource.
#[derive(Clone, Debug, Default)]
pub struct ScriptConsole(Arc<Mutex<Option<ScriptReport>>>);

impl ScriptConsole {
    /// Takes the last report.
    pub fn take(&self) -> Option<ScriptReport> {
        self.0.lock().unwrap().take()
    }

    fn put(&self, report: ScriptReport) {
        *self.0.lock().unwrap() = Some(report);
    }
}

/// Parameters of `script.run`.
#[derive(Debug, Deserialize, JsonSchema)]
pub struct RunScriptParams {
    /// JavaScript source using the After Effects scripting object model (app.project,
    /// items, layers, property(), setValue, setValueAtTime, layers.addSolid/addText/addNull …).
    #[serde(default)]
    pub source: String,
    /// Run with ScriptUI windows and synchronous user dialogs.
    #[serde(default)]
    pub interactive: bool,
    /// Dockable ScriptUI panel that owns the run.
    pub panel: Option<String>,
    /// Resume a waiting ScriptUI window with a control event.
    pub window: Option<u64>,
    pub event: Option<serde_json::Value>,
    /// Run in this persistent session (CEP panels' `evalScript`): what the
    /// script defines stays for the session's next run. AE's scripts share
    /// "main"; see [`target_engine`].
    #[serde(default)]
    pub session: Option<String>,
    /// Script name for messages, e.g. the file name.
    #[serde(default)]
    pub name: Option<String>,
    /// The script file: `$.fileName`, and where `#include` and relative
    /// `$.evalFile` paths start.
    #[serde(default)]
    pub file: Option<String>,
    /// The comp `app.project.activeItem` returns.
    #[serde(default)]
    pub active_comp: Option<PrimPath>,
    /// Selected layers. When omitted, uses the current view selection.
    #[serde(default)]
    pub selected_layers: Option<Vec<PrimPath>>,
    /// Composition time in seconds. Defaults to its playhead, or zero without a view.
    #[serde(default)]
    pub time: Option<f64>,
    /// How long the run may take, in seconds (default [`TIME_LIMIT`]).
    #[serde(default)]
    pub time_limit: Option<f64>,
    /// The user started it, in the application's window: it takes as long as it
    /// takes, unless `time_limit` says more. The window tells which script runs
    /// and lets the user stop it.
    #[serde(default)]
    #[schemars(skip)]
    pub by_user: bool,
}

/// `script.run`: runs a script as one undo step. The report (log, alerts, the
/// error and its line, the completion value) is the command's output; a script
/// error does not fail the command, so changes made before it are kept.
pub struct RunScript {
    application: Option<Arc<dyn ScriptApplication>>,
    windows: Option<ScriptWindows>,
    sessions: ScriptSessions,
    commands: ScriptRegistry,
    defs: Arc<Registry<EffectDef>>,
    console: ScriptConsole,
    view: Option<Arc<dyn ScriptView>>,
}

enum ScriptRegistry {
    Application(std::sync::Weak<Registry<dyn DynCommand>>),
    Standalone(CommandRegistry),
}

impl RunScript {
    /// `script.run` with the standard commands only ([`standard_commands`]).
    pub fn standalone(defs: Arc<Registry<EffectDef>>) -> Self {
        RunScript {
            application: None,
            windows: None,
            sessions: ScriptSessions::default(),
            commands: ScriptRegistry::Standalone(standard_commands(defs.clone())),
            defs,
            console: ScriptConsole::default(),
            view: None,
        }
    }

    /// Reports go to `console` (the UI's).
    pub fn with_console(mut self, console: ScriptConsole) -> Self {
        self.console = console;
        self
    }

    fn command(&self, id: &str) -> Option<Arc<dyn DynCommand>> {
        match &self.commands {
            ScriptRegistry::Application(app) => app.upgrade()?.get(id),
            ScriptRegistry::Standalone(registry) => registry.get(id).cloned(),
        }
    }
}

impl bae_model::Command for RunScript {
    type Params = RunScriptParams;
    type Output = ScriptReport;
    const ID: &'static str = RUN_SCRIPT;
    const TITLE: &'static str = "Run Script";
    const DESCRIPTION: &'static str = "Run a JavaScript using the After Effects scripting object model (app.project.activeItem, comp.layers, layer.property(\"Position\").setValue / setValueAtTime, layers.addSolid / addText / addNull, bae.commands.invoke(id, params) …) as one undo step. Every change goes through BAE commands. Returns the log, alert texts, the error with its line (changes made before an error are kept) and the script's last expression value.";

    fn run(
        &self,
        tx: &mut Transaction<'_>,
        p: RunScriptParams,
    ) -> Result<ScriptReport, CommandError> {
        let commands = |id: &str| self.command(id);
        let effects = |name: &str| find_effect(&self.defs, name);
        let selection = self
            .view
            .as_ref()
            .map(|v| v.selection())
            .unwrap_or_default();
        let comp = p.active_comp.or(selection.comp.clone());
        let same_comp = comp == selection.comp;
        let time = if let Some(t) = p.time {
            Time::from_seconds(t)
        } else if comp == selection.comp {
            selection.time
        } else {
            comp.as_ref()
                .zip(self.view.as_ref())
                .map_or(Time::ZERO, |(comp, view)| view.time(comp))
        };
        let env = ScriptEnv {
            commands: &commands,
            effects: &effects,
            selected_layers: p.selected_layers.unwrap_or_else(|| {
                if comp == selection.comp {
                    selection.layers
                } else {
                    Vec::new()
                }
            }),
            active_comp: comp,
            time,
            view: self.view.as_deref(),
            time_limit: p.time_limit.map(std::time::Duration::from_secs_f64),
        };
        let name = p.name.unwrap_or_else(|| "script".to_owned());
        let mut state = new_state(tx, &env, &name, ProjectAccess::Write);
        if same_comp {
            state.selected_props = selection.props;
            state.selected_groups = selection.groups;
            state.selected_keys = selection.keys;
        }
        state.selected_items = selection.items;
        state.application = self.application.as_deref();
        state.sessions = Some(&self.sessions);
        state.engine_name = p.session.as_deref();
        state.effect_defs = Some(self.defs.clone());
        state.file = p.file;
        state.by_user = p.by_user;
        let result = if let Some(session) = &p.session {
            self.sessions.run(&mut state, session, p.source)
        } else if let Some(windows) = self
            .windows
            .as_ref()
            .filter(|_| p.interactive || p.window.is_some())
        {
            if let Some(id) = p.window {
                windows.resume(&mut state, id, p.event.unwrap_or_default())
            } else {
                windows.start(&mut state, p.source, p.panel, true)
            }
        } else if let Some(windows) = (self.windows.as_ref()).filter(|_| {
            let served = |a: &Arc<dyn ScriptApplication>| a.serves_projects();
            let file = state.file.as_deref().map(std::path::Path::new);
            let folder = file.and_then(|f| f.parent());
            self.application.as_ref().is_some_and(served) && minds_the_project(&p.source, folder)
        }) {
            windows.start(&mut state, p.source, None, false)
        } else {
            engine::execute(&mut state, engine::Program::File(&p.source))
        };
        match result {
            Ok(v) => state.report.result = v,
            Err(e) => state.report.error = Some(e),
        }
        if state.selection_changed
            && let Some(view) = &self.view
        {
            let comp = state.active_comp().cloned();
            view.set_selection(ScriptSelection {
                layers: state.selection(comp.as_ref()),
                comp,
                props: state.selected_props,
                groups: state.selected_groups,
                keys: state.selected_keys,
                items: state.selected_items,
                time: env.time,
            });
        }
        let report = state.report;
        self.console.put(report.clone());
        Ok(report)
    }
}

/// App module: publishes `script.run` in `Registry<dyn DynCommand>` (so menus,
/// `bae --headless` and MCP agents can run scripts) and the [`ScriptConsole`]
/// resource the UI reads reports from.
#[derive(Debug, Default)]
pub struct ScriptModule;

impl AppModule for ScriptModule {
    fn name(&self) -> &str {
        "bae-script"
    }

    fn build(&self, app: &mut AppBuilder) {
        if app.resource::<ScriptConsole>().is_none() {
            app.insert_resource(ScriptConsole::default());
        }
        if app.resource::<ScriptSessions>().is_none() {
            app.insert_resource(ScriptSessions::default());
        }
    }

    fn finish(&self, app: &mut AppBuilder) {
        let console = app
            .resource::<ScriptConsole>()
            .expect("script console")
            .clone();
        let owner = app.current_owner();
        let defs = app.registry::<EffectDef>();
        let commands = app.registry::<dyn DynCommand>();
        // Through a command registry: it builds the type-erased command and
        // its parameter schema (the MCP tool definition).
        let mut r = CommandRegistry::with_builtins();
        let run = RunScript {
            application: app.resource::<Arc<dyn ScriptApplication>>().cloned(),
            windows: app.resource::<ScriptWindows>().cloned(),
            sessions: app
                .resource::<ScriptSessions>()
                .expect("script sessions")
                .clone(),
            commands: ScriptRegistry::Application(Arc::downgrade(&commands)),
            defs,
            console,
            view: app.resource::<Arc<dyn ScriptView>>().cloned(),
        };
        r.register(run).expect("unique script.run");
        commands.batch(|tx| {
            for info in r.infos() {
                if !tx.contains(&info.id) {
                    let cmd = r.get(&info.id).expect("registered command").clone();
                    tx.register_arc(owner.clone(), info.id.as_str(), cmd)
                        .expect("unique model command");
                }
            }
        });
    }
}

#[cfg(test)]
mod callbacks;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn undo_group_names_are_found() {
        assert_eq!(
            undo_group_hint("app.beginUndoGroup(\"Bounce\");"),
            Some("Bounce".into())
        );
        assert_eq!(
            undo_group_hint("app.beginUndoGroup( 'x' )"),
            Some("x".into())
        );
        assert_eq!(undo_group_hint("app.beginUndoGroup(name)"), None);
        assert_eq!(undo_group_hint("var a = 1;"), None);
    }

    /// Those that open or save a project, themselves or in a file they run.
    #[test]
    fn scripts_that_mind_the_project() {
        let dir = std::env::temp_dir().join(format!("bae-minds-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("lib.jsx"), "function f() {}").unwrap();
        std::fs::write(
            dir.join("save.jsx"),
            "#include 'lib.jsx'\napp.project . save();",
        )
        .unwrap();
        let minds = |source: &str| minds_the_project(source, Some(&dir));
        for source in [
            "app.open(new File('a.aep'))",
            "app.project.save()",
            "app.project.close(CloseOptions.DO_NOT_SAVE_CHANGES)",
            "$.evalFile('save.jsx')",
            "#include \"save.jsx\"",
            "var name = 'x' + '.jsx'; $.evalFile(name)",
        ] {
            assert!(minds(source), "{source}");
        }
        for source in [
            "var f = new File('a.txt'); f.open('r'); f.read(); f.close();",
            "$.evalFile('lib.jsx'); f();",
        ] {
            assert!(!minds(source), "{source}");
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// Somebody who opens and saves projects, but no window.
    struct Serves;

    impl ScriptApplication for Serves {
        fn locale(&self) -> &'static str {
            "en_US"
        }
        fn serves_projects(&self) -> bool {
            true
        }
        fn render_samples(
            &self,
            _: &Stage,
            _: RunChanges<'_>,
            _: &PrimPath,
            _: Time,
            _: &Arc<bae_anim::ImageSamples>,
        ) -> Result<(), String> {
            Err("no pictures here".into())
        }
        fn call(
            &self,
            _: &RunScope,
            _: &Stage,
            op: &str,
            _: &serde_json::Value,
        ) -> Result<serde_json::Value, String> {
            Err(format!("no {op} here"))
        }
    }

    /// Without a window a script waits for another project, and for a save, and goes on
    /// in the project it is given. It has no windows of its own.
    #[test]
    fn a_script_goes_on_in_another_project() {
        let defs = Arc::new(Registry::<EffectDef>::new());
        let windows = ScriptWindows::default();
        let mut reg = standard_commands(defs.clone());
        reg.register(RunScript {
            windows: Some(windows.clone()),
            application: Some(Arc::new(Serves)),
            ..RunScript::standalone(defs)
        })
        .unwrap();
        let author = AuthorId::new("user:test").unwrap();
        let run = |stage: &mut Stage, params: serde_json::Value| -> ScriptReport {
            let out = reg.execute(stage, &author, RUN_SCRIPT, params).unwrap();
            serde_json::from_value(out.output).unwrap()
        };
        let waits_for = || {
            let mut waiting = windows.windows();
            assert_eq!(waiting.len(), 1);
            let script = waiting.remove(0);
            assert_eq!(script.tree["type"], "application");
            (script.id, script.tree["op"].clone())
        };
        let (mut first, mut second) = (Stage::new(), Stage::new());
        let source = r#"app.project.items.addComp("A", 9, 9, 1, 1, 24); $.writeln("one");
            app.newProject(); var before = app.project.numItems;
            app.project.items.addComp("B", 9, 9, 1, 1, 24); app.project.save(); $.writeln("two");
            var no = ""; try { new Window("dialog", "W").show(); } catch (e) { no = e.message; }
            var full = ""; try { app.project.save(); } catch (e) { full = e.message; }
            [before, app.project.numItems, no, full]"#;
        let report = run(&mut first, serde_json::json!({"source": source}));
        assert_eq!((report.log, report.error), (vec!["one".into()], None));
        let (id, op) = waits_for();
        assert_eq!(op, "replaceProject");
        let go_on = |value: serde_json::Value| serde_json::json!({"window": id, "event": value});
        run(&mut second, go_on(serde_json::json!({"value": true})));
        assert_eq!(waits_for(), (id, "save".into()));
        let report = run(&mut second, go_on(serde_json::json!({"value": ""})));
        assert_eq!(report.log, ["two"]);
        assert_eq!(waits_for(), (id, "save".into()));
        let report = run(
            &mut second,
            go_on(serde_json::json!({"error": "disk full"})),
        );
        assert_eq!(report.error, None);
        assert!(windows.windows().is_empty());
        let no = "ScriptUI needs an interactive script host";
        assert_eq!(report.result, serde_json::json!([0, 1, no, "disk full"]));
        let comps = |stage: &Stage| bae_motion::query::comps(stage).len();
        assert_eq!((comps(&first), comps(&second)), (1, 1));
    }

    /// Hears of parameter 1 of an effect and then gives parameter 2 the value 5 (as an
    /// effect with a preset menu does); what it heard.
    struct Watches(Mutex<Vec<(String, f64)>>);

    impl ScriptApplication for Watches {
        fn locale(&self) -> &'static str {
            "en_US"
        }
        fn parameter_set(
            &self,
            stage: &Stage,
            effect: &PrimPath,
            attr: &str,
            time: Time,
        ) -> Result<Vec<serde_json::Value>, String> {
            if attr != "param:0001" {
                return Ok(Vec::new());
            }
            // The value is there already.
            assert!(stage.prim(effect).unwrap().attr(attr).is_some());
            self.0
                .lock()
                .unwrap()
                .push((attr.into(), time.as_seconds()));
            Ok(vec![
                serde_json::json!({"path": effect, "attr": "param:0002", "time": time, "value": bae_model::Value::Float(5.0)}),
            ])
        }
        fn render_samples(
            &self,
            _: &Stage,
            _: RunChanges<'_>,
            _: &PrimPath,
            _: Time,
            _: &Arc<bae_anim::ImageSamples>,
        ) -> Result<(), String> {
            Err("no pictures here".into())
        }
        fn call(
            &self,
            _: &RunScope,
            _: &Stage,
            op: &str,
            _: &serde_json::Value,
        ) -> Result<serde_json::Value, String> {
            Err(format!("no {op} here"))
        }
    }

    /// An AE plug-in hears of a parameter a script sets before the script goes on (AE
    /// 26.2.1): whether the value is new or not, at the time of a keyframe, of several at
    /// once twice; not of an expression or of a keyframe that is removed.
    #[test]
    fn a_plug_in_hears_of_what_a_script_sets() {
        let defs = Arc::new(Registry::<EffectDef>::new());
        let number = |id: u32| bae_model::EffectParamDef {
            id,
            name: format!("P{id}"),
            match_name: Some(format!("TEST Glow-000{id}")),
            kind: bae_model::ParamKind::Slider {
                valid_min: 0.0,
                valid_max: 1000.0,
                slider_min: 0.0,
                slider_max: 50.0,
                precision: 1,
                integer: false,
                display: "none".into(),
            },
            default: Some(bae_model::Value::Float(0.0)),
            flags: Default::default(),
        };
        let glow = EffectDef {
            match_name: "TEST Glow".into(),
            name: "Glow".into(),
            category: "Test".into(),
            plugin: None,
            params: vec![number(1), number(2)],
            thread_safe: true,
            gpu: false,
        };
        defs.register(bae_app::Owner::Core, "TEST%20Glow", glow)
            .unwrap();
        let heard = Arc::new(Watches(Mutex::default()));
        let mut reg = standard_commands(defs.clone());
        reg.register(RunScript {
            application: Some(heard.clone()),
            ..RunScript::standalone(defs)
        })
        .unwrap();
        let author = AuthorId::new("user:test").unwrap();
        let source = r#"var c = app.project.items.addComp("C", 9, 9, 1, 9, 24), seen = [];
            var e = c.layers.addSolid([0, 0, 0], "S", 9, 9, 1).effect.addProperty("TEST Glow");
            var a = e.property(1), b = e.property(2);
            c.time = 3;
            a.setValue(7); seen.push(b.value);
            b.setValue(1); a.setValue(7); seen.push(b.value);
            a.expression = "8"; a.expression = "";
            a.setValueAtTime(1, 2); a.setValueAtKey(1, 4); a.addKey(2); a.removeKey(1);
            a.setValuesAtTimes([4, 5, 6], [1, 2, 3]);
            seen"#;
        let mut stage = Stage::new();
        let out = reg
            .execute(
                &mut stage,
                &author,
                RUN_SCRIPT,
                serde_json::json!({"source": source}),
            )
            .unwrap();
        let report: ScriptReport = serde_json::from_value(out.output).unwrap();
        assert_eq!(
            (report.error, report.result),
            (None, serde_json::json!([5, 5]))
        );
        let times: Vec<f64> = heard.0.lock().unwrap().iter().map(|(_, t)| *t).collect();
        assert_eq!(times, [3.0, 3.0, 1.0, 1.0, 2.0, 4.0, 3.0]);
    }

    #[test]
    fn scriptui_callbacks_survive_errors_and_edits_commit_on_change() {
        let defs = Arc::new(Registry::<EffectDef>::new());
        let windows = ScriptWindows::default();
        let mut reg = standard_commands(defs.clone());
        reg.register(RunScript {
            windows: Some(windows.clone()),
            ..RunScript::standalone(defs)
        })
        .unwrap();
        let mut stage = Stage::new();
        let author = AuthorId::new("user:test").unwrap();
        let mut run = |params: serde_json::Value| -> ScriptReport {
            let out = reg
                .execute(&mut stage, &author, RUN_SCRIPT, params)
                .unwrap();
            serde_json::from_value(out.output).unwrap()
        };
        let source = r#"alert("ready");
            var w = new Window("palette", "T");
            var go = w.add("button", undefined, "Go");
            var field = w.add("edittext", undefined, "");
            var clicks = 0;
            go.onClick = function () {
                if (++clicks === 1) throw new Error("no comp");
                app.project.items.addComp("Pass " + clicks, 64, 64, 1, 1, 24);
            };
            field.onChange = function () {
                app.project.items.addComp("Field " + this.text, 64, 64, 1, 1, 24);
            };
            w.show();"#;
        let first = run(serde_json::json!({"source": source, "interactive": true}));
        assert_eq!((first.alerts, first.error), (vec!["ready".into()], None));
        let window = windows.windows().remove(0);
        let ids: Vec<u64> = window.tree["children"]
            .as_array()
            .unwrap()
            .iter()
            .map(|c| c["id"].as_u64().unwrap())
            .collect();
        let mut event = |id: u64, kind: &str, value: serde_json::Value| {
            run(serde_json::json!({"window": window.id,
                "event": {"id": id, "kind": kind, "value": value}}))
        };
        let failed = event(ids[0], "onClick", serde_json::Value::Null);
        assert_eq!(failed.error.as_deref(), Some("Error at line 7: no comp"));
        assert_eq!(
            event(ids[0], "onClick", serde_json::Value::Null).error,
            None
        );
        event(ids[1], "onChanging", "1.".into());
        event(ids[1], "onChange", "1.5".into());
        let names: Vec<String> = bae_motion::query::comps(&stage)
            .iter()
            .map(|p| bae_motion::query::display_name_of(&stage, p))
            .collect();
        assert_eq!(names, ["Pass 2", "Field 1.5"]);
    }

    /// A run that waits in `confirm` is one undo step named after its first
    /// undo group; each palette click is a step of its own, unless the
    /// script left an undo group open.
    #[test]
    fn a_run_across_dialogs_is_one_undo_step() {
        let defs = Arc::new(Registry::<EffectDef>::new());
        let windows = ScriptWindows::default();
        let mut reg = standard_commands(defs.clone());
        reg.register(RunScript {
            windows: Some(windows.clone()),
            ..RunScript::standalone(defs)
        })
        .unwrap();
        let mut stage = Stage::new();
        let author = AuthorId::new("user:test").unwrap();
        let run = |stage: &mut Stage, params: serde_json::Value| -> ScriptReport {
            let out = reg.execute(stage, &author, RUN_SCRIPT, params).unwrap();
            serde_json::from_value(out.output).unwrap()
        };
        let comps = |stage: &Stage| {
            bae_motion::query::comps(stage)
                .iter()
                .map(|p| bae_motion::query::display_name_of(stage, p))
                .collect::<Vec<_>>()
        };
        let source = r#"app.beginUndoGroup("Two Comps");
            app.project.items.addComp("A", 64, 64, 1, 1, 24);
            if (confirm("More?")) app.project.items.addComp("B", 64, 64, 1, 1, 24);
            app.endUndoGroup();
            var w = new Window("palette", "T");
            var add = w.add("button", undefined, "Add");
            var open = w.add("button", undefined, "Open");
            var n = 0;
            add.onClick = function () { app.project.items.addComp("C" + (++n), 64, 64, 1, 1, 24); };
            open.onClick = function () {
                app.beginUndoGroup("Held");
                app.project.items.addComp("H" + (++n), 64, 64, 1, 1, 24);
            };
            w.show();"#;
        let first = run(
            &mut stage,
            serde_json::json!({"source": source, "interactive": true}),
        );
        assert_eq!(first.error, None);
        let window = |kind: &str| {
            windows
                .windows()
                .into_iter()
                .find(|w| w.tree["type"] == kind)
                .unwrap()
        };
        let child = |w: &ScriptWindow, path: &[usize]| {
            let mut node = &*w.tree;
            for &i in path {
                node = &node["children"][i];
            }
            node["id"].as_u64().unwrap()
        };
        // OK in the confirm dialog (its second row's first button).
        let dialog = window("dialog");
        let ok = child(&dialog, &[1, 0]);
        run(
            &mut stage,
            serde_json::json!({"window": dialog.id, "event": {"id": ok, "kind": "onClick"}}),
        );
        let author = AuthorId::new("user:test").unwrap();
        assert_eq!(comps(&stage), ["A", "B"]);
        assert_eq!(stage.undo_label(&author), Some("Two Comps"));
        let palette = window("palette");
        let click = |stage: &mut Stage, button: usize| {
            run(
                stage,
                serde_json::json!({"window": palette.id,
                    "event": {"id": child(&palette, &[button]), "kind": "onClick"}}),
            )
        };
        click(&mut stage, 0);
        click(&mut stage, 0);
        // Each click is a step: undo removes C2 only.
        stage.undo(&author).unwrap();
        assert_eq!(comps(&stage), ["A", "B", "C1"]);
        // A group left open joins the next click to it.
        click(&mut stage, 1);
        click(&mut stage, 0);
        assert_eq!(stage.undo_label(&author), Some("Held"));
        stage.undo(&author).unwrap();
        assert_eq!(comps(&stage), ["A", "B", "C1"]);
        // The run before the palette is one step.
        stage.undo(&author).unwrap();
        stage.undo(&author).unwrap();
        assert!(comps(&stage).is_empty(), "{:?}", comps(&stage));
    }
}
