//! The MCP server: one connection = one agent session. The JSON-RPC layer is in
//! [`crate::protocol`].

use std::sync::Arc;
use std::time::Instant;

use bae_model::{Change, PrimPath, Stage, StageEvent, SublayerId, Time};
use parking_lot::Mutex;
use serde::de::DeserializeOwned;
use serde_json::{Value as Json, json};

use crate::audit::{AuditEntry, AuditLog, AuditOutcome, clip_params, unix_ms_now};
use crate::describe::{
    self, AgentContext, DescribeContext, DescribeParams, FindParams, PrimGetParams,
};
use crate::identity::{AgentIdentity, Permission};
use crate::render::{
    self, FrameRenderer, FrameRequest, PlaceholderRenderer, RenderError, RgbaImage,
};
use crate::session::{AgentError, AgentSession, ExecOutcome, Step};
use crate::tools::{self, ToolEntry, ToolKind};
use crate::track::{Analyses, TrackCancelParams, TrackStartParams, TrackStatusParams};
use crate::workspace::{HistoryError, Host, SharedWorkspace, WorkspaceMut};

/// Operating rules from the agent guide (workstream 18), English (default).
pub const GUIDE_INSTRUCTIONS_EN: &str =
    include_str!("../../../docs/agent-guide/mcp-instructions/en.md");
/// The same rules in Chinese.
pub const GUIDE_INSTRUCTIONS_ZH: &str =
    include_str!("../../../docs/agent-guide/mcp-instructions/zh.md");

/// Server-specific notes appended to the guide text: the actual tool naming and the
/// guide tools this server does not offer yet.
const SERVER_NOTE_EN: &str = "\n\nServer notes (bae mcp)\n- Tool names use _ instead of . (stage.describe -> stage_describe, attr.set -> attr_set).\n- Instead of transaction.begin / transaction.commit, send the steps of one change in a single command_batch call: one undo step, all or nothing.\n- attribute_evaluate gives the final value at frames (expressions, layer time); prim_get shows what is authored.\n- Not available yet: proposal.describe and comment.add (summarize your proposal in your reply instead).\n- schema_get lists attribute names, value types and defaults; sublayer_diff shows your whole proposal.\n- Times: wherever a command takes a time, you may pass a frame number {\"frame\": 12} or \"12f\", or timecode \"0:00:00:12\"; integers are flicks. Frames count at the comp's frame rate, in the parameter's own time base (layer time for keyframes on layers, the same frames prim_get reports).\n- Commands with a project parameter (package_*, asset_relink) get the open project filled in.\n- Scripts (script_run) open and save projects: app.open(new File(path)), app.project.save(), app.project.save(new File(path)); .bae, .baez and .aep. Not in a command_batch. An .aep and a session without autosave are only saved this way.\n- Named versions: history_checkpoint saves one, history_list / history_diff compare (history_list with kind auto or all also lists the automatic snapshots), stage_describe and prim_get take a checkpoint to look at an old version, history_revert goes back (with own-layer permission, give sublayer agent/<you>).\n";
const SERVER_NOTE_ZH: &str = "\n\n本服务器说明（bae mcp）\n- 工具名用 _ 代替 .（stage.describe -> stage_describe，attr.set -> attr_set）。\n- 不用 transaction.begin / transaction.commit：一个修改的所有步骤放进一次 command_batch 调用，是一个撤销单元，要么全部生效，要么全部不生效。\n- attribute_evaluate 给出某几帧的最终值（含表达式、图层时间）；prim_get 显示写入的内容。\n- 暂未提供：proposal.describe 和 comment.add（在回复里写提案说明）。\n- schema_get 列出属性名、值类型和默认值；sublayer_diff 显示你的完整提案。\n- 时间参数可以直接写帧号 {\"frame\": 12} 或 \"12f\"，或者时码 \"0:00:00:12\"；整数仍是 flicks。帧号按合成帧速率计算，时间基准跟参数本身一致（图层上的关键帧用图层时间，和 prim_get 返回的帧号一致）。\n- 带 project 参数的命令（package_*、asset_relink）由服务器自动填入当前工程。\n- 脚本（script_run）能打开和保存工程：app.open(new File(路径))、app.project.save()、app.project.save(new File(路径))，.bae、.baez、.aep 都行；不能放进 command_batch。打开的是 .aep、或者关了自动保存时，只有这样才会存盘。\n- 命名版本：history_checkpoint 保存一个版本，history_list / history_diff 列出和比较（history_list 的 kind 为 auto 或 all 时也列出自动快照），stage_describe 和 prim_get 传 checkpoint 可以查看旧版本，history_revert 回到某个版本（只写自己层的权限下请指定 sublayer agent/<你>）。\n";

/// Language of the built-in instructions.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum InstructionsLang {
    #[default]
    En,
    Zh,
}

impl std::str::FromStr for InstructionsLang {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.to_ascii_lowercase().as_str() {
            "en" | "english" => Ok(InstructionsLang::En),
            "zh" | "zh-cn" | "chinese" => Ok(InstructionsLang::Zh),
            _ => Err(format!("unknown instructions language {s:?} (en or zh)")),
        }
    }
}

/// The built-in `instructions` text: the guide's rules plus server notes.
/// Appended in the desktop app, where agents act as the user (no proposal layer).
const APP_NOTE_EN: &str = "\n\nIn the BAE app\n- You edit the project open in BAE as the user: your changes go to the user's current edit target and onto the user's undo stack, labelled \"<you>: <command>\" in History and Edit > Undo. There is no proposal sublayer here, so rule 2 does not apply and sublayer_diff does not show your work (check with render_frame and prim_get).\n- The user sees each change at once and may keep working meanwhile. history_undo undoes only your own last step; when the user's step is on top, ask them.\n- selection_get tells what the user has selected (comp, current frame, layers, properties, keyframes): start there when they say \"this layer\" or \"here\".\n- Nothing is saved for you: the user saves the project. When they ask you to save, run app.project.save() or app.project.save(new File(path)) with script_run (.bae, .baez or .aep); \"saved\" in the reply is true, or tells what an .aep file has no place for, or why it was not saved: tell the user.\n- Branches: branch_list, branch_create, branch_switch and branch_merge work on the project's lines (a branch is a separate line of work, merged back later); the user's view switches with you, and history_list / history_checkpoint are about the line being edited.\n";
const APP_NOTE_ZH: &str = "\n\n在 BAE 应用里\n- 你以用户身份修改 BAE 里打开的工程：修改写入用户当前的编辑目标和用户的撤销栈，历史面板和 编辑 > 撤消 里显示为 \"<你>: 命令名\"。这里没有提案子层，所以第 2 条不适用，sublayer_diff 也看不到你的修改（用 render_frame 和 prim_get 检查）。\n- 用户实时看到每个修改，也可能同时在操作。history_undo 只撤销你自己的最后一步；最上面是用户的步骤时，请让用户处理。\n- selection_get 告诉你用户选中了什么（合成、当前帧、图层、属性、关键帧）：用户说“这个图层”“这里”时先调用它。\n- 不会替你保存：工程由用户保存。用户要你保存时，用 script_run 运行 app.project.save() 或 app.project.save(new File(路径))（.bae、.baez 或 .aep）；返回里的 \"saved\" 是 true，或者写着 .aep 里放不下的内容，或者没存成的原因，请转告用户。\n- 分支：branch_list、branch_create、branch_switch、branch_merge 操作工程的各条线（分支是单独的一条工作线，之后合并回来）；用户的画面跟着你切换，history_list / history_checkpoint 针对正在编辑的那条线。\n";

pub fn instructions(lang: InstructionsLang) -> String {
    match lang {
        InstructionsLang::En => format!("{}{SERVER_NOTE_EN}", GUIDE_INSTRUCTIONS_EN.trim_end()),
        InstructionsLang::Zh => format!("{}{SERVER_NOTE_ZH}", GUIDE_INSTRUCTIONS_ZH.trim_end()),
    }
}

/// Server settings.
#[derive(Clone, Debug)]
pub struct McpOptions {
    /// Agent name (`agent/<name>` sublayer, `agent:<name>` author). `None` derives it
    /// from the MCP client's name (e.g. "claude-code").
    pub agent_name: Option<String>,
    pub permission: Permission,
    /// Save the project after every successful edit (only if it has a location).
    pub autosave: bool,
    /// Language of the built-in instructions.
    pub lang: InstructionsLang,
    /// Replace the built-in instructions entirely.
    pub instructions: Option<String>,
    /// In the desktop app: agents with [`Permission::AnyLayer`] write as the user
    /// (their undo stack, steps labelled "<agent>: …") instead of a proposal.
    pub as_user: bool,
}

impl Default for McpOptions {
    fn default() -> Self {
        McpOptions {
            agent_name: None,
            permission: Permission::OwnLayer,
            autosave: true,
            lang: InstructionsLang::En,
            instructions: None,
            as_user: false,
        }
    }
}

const MAX_RENDER_SIDE: u32 = 2048;
const MAX_SHEET_FRAMES: usize = 48;
const MAX_CHANGED_PATHS: usize = 50;
/// How long a tool call waits for the host (the app's UI thread) to run it.
const HOST_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(120);

/// The BAE MCP server. Cheap to clone; clones share the session.
#[derive(Clone)]
pub struct BaeMcpServer {
    host: Arc<dyn Host>,
    session: Arc<Mutex<Option<AgentSession>>>,
    effects: Option<crate::EffectLookup>,
    options: Arc<McpOptions>,
    audit: Arc<AuditLog>,
    renderer: Arc<dyn FrameRenderer>,
    save_error_text: Option<SaveErrorText>,
    scripts: Option<Arc<dyn ScriptHost>>,
    footage: Option<crate::ReadFootage>,
    analyses: Option<Arc<dyn Analyses>>,
}

/// Does what scripts wait for that the workspace alone cannot give them: another
/// project in the open one's place, a save. For `bae mcp`, which has no window that
/// would.
pub trait ScriptHost: Send + Sync {
    /// Does what the next script waits for. `None`: none waits.
    fn serve(&self, ws: &mut WorkspaceMut<'_>) -> Option<Served>;
    /// Ends the scripts that wait; whether any did.
    fn dismiss(&self) -> bool;
    /// The project was saved as it is now.
    fn saved(&self, ws: &WorkspaceMut<'_>);
    /// A call changed the project, and it was not saved after it.
    fn changed(&self, ws: &WorkspaceMut<'_>);
}

/// What [`ScriptHost::serve`] did.
pub struct Served {
    /// The parameters of the `script.run` the script goes on with.
    pub go_on: Json,
    /// Another project is open.
    pub replaced: bool,
    /// What to tell of it, for the script's log.
    pub told: Option<String>,
}

/// How the host application words a failed save (which file, what is wrong, in
/// its UI language); the autosave reports it instead of the system's text.
pub type SaveErrorText =
    Arc<dyn Fn(&std::path::Path, &(dyn std::error::Error + 'static)) -> String + Send + Sync>;

impl std::fmt::Debug for BaeMcpServer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("BaeMcpServer")
            .field("options", &self.options)
            .field("session", &self.session.lock())
            .finish_non_exhaustive()
    }
}

/// One content block of a tool result.
#[derive(Clone, Debug, PartialEq)]
pub enum Content {
    Text(String),
    /// Base64-encoded image data.
    Image {
        data: String,
        mime_type: String,
    },
}

/// The result of a tool call (MCP `CallToolResult`).
#[derive(Clone, Debug, PartialEq)]
pub struct ToolResult {
    pub content: Vec<Content>,
    /// Machine-readable result (also serialized into the text content).
    pub structured: Option<Json>,
    /// The call failed; the text says why (the agent reads it).
    pub is_error: bool,
}

impl ToolResult {
    pub fn text(text: impl Into<String>) -> Self {
        ToolResult {
            content: vec![Content::Text(text.into())],
            structured: None,
            is_error: false,
        }
    }

    pub fn json(value: Json) -> Self {
        ToolResult {
            content: vec![Content::Text(value.to_string())],
            structured: Some(value),
            is_error: false,
        }
    }

    pub fn error(message: impl Into<String>) -> Self {
        ToolResult {
            is_error: true,
            ..ToolResult::text(message)
        }
    }

    /// MCP JSON shape: `{content, structuredContent?, isError}`.
    pub fn to_json(&self) -> Json {
        let content: Vec<Json> = self
            .content
            .iter()
            .map(|c| match c {
                Content::Text(t) => json!({ "type": "text", "text": t }),
                Content::Image { data, mime_type } => {
                    json!({ "type": "image", "data": data, "mimeType": mime_type })
                }
            })
            .collect();
        let mut out = json!({ "content": content, "isError": self.is_error });
        if let Some(s) = &self.structured {
            out["structuredContent"] = s.clone();
        }
        out
    }
}

/// Successful tool result before conversion to MCP content.
enum Reply {
    Text(String),
    Json(Json),
    Image {
        png: Vec<u8>,
        meta: Json,
    },
    /// Work to finish after the host job, on the calling thread (rendering from
    /// a stage snapshot: the app's UI thread does not wait for the GPU).
    Later(Box<dyn FnOnce() -> Result<Reply, AgentError> + Send>),
}

struct Done {
    reply: Reply,
    event: Option<StageEvent>,
}

/// Two parts of a script's report as one: what it said, and how it ended.
fn join_reports(report: &mut Json, mut next: Json) {
    for list in ["log", "alerts"] {
        let mut all = Vec::new();
        for part in [&mut *report, &mut next] {
            let said = part.as_object_mut().and_then(|r| r.remove(list));
            if let Some(Json::Array(said)) = said {
                all.extend(said);
            }
        }
        if !all.is_empty() {
            next[list] = all.into();
        }
    }
    if let Some(first) = report.get("undo_group").filter(|g| !g.is_null()) {
        next["undo_group"] = first.clone();
    }
    *report = next;
}

/// Waits for the saves of a script and says how they went: `true`, or what is
/// not in the file, or why there is none.
fn saved(saves: &crate::SaveResults) -> Json {
    use std::sync::mpsc::RecvTimeoutError;
    let mut said = Vec::new();
    let mut any = false;
    loop {
        match saves.recv_timeout(HOST_TIMEOUT) {
            Ok(Ok(lacks)) => said.extend((!lacks.is_empty()).then_some(lacks)),
            Ok(Err(why)) => said.push(format!("save failed: {why}")),
            Err(RecvTimeoutError::Disconnected) if any => break,
            Err(RecvTimeoutError::Disconnected) => {
                said.push("not saved: BAE is closing".to_owned());
                break;
            }
            Err(RecvTimeoutError::Timeout) => {
                said.push("not saved yet: BAE is busy".to_owned());
                break;
            }
        }
        any = true;
    }
    match said.is_empty() {
        true => json!(true),
        false => json!(said.join("\n")),
    }
}

impl Done {
    /// With `more` said in its reply, whenever that comes.
    fn told(self, more: Json) -> Self {
        fn join(reply: &mut Reply, more: Json) {
            if let (Reply::Json(Json::Object(reply)), Json::Object(more)) = (reply, more) {
                reply.extend(more);
            }
        }
        let reply = match self.reply {
            Reply::Later(later) => Reply::Later(Box::new(move || {
                let mut reply = later()?;
                join(&mut reply, more);
                Ok(reply)
            })),
            mut reply => {
                join(&mut reply, more);
                reply
            }
        };
        Done {
            reply,
            event: self.event,
        }
    }
}

impl From<Reply> for Done {
    fn from(reply: Reply) -> Self {
        Done { reply, event: None }
    }
}

fn parse<P: DeserializeOwned>(tool: &ToolEntry, args: &Json) -> Result<P, AgentError> {
    let schema = Json::Object((*tool.input_schema).clone());
    crate::unknown::check(&schema, args)
        .map_err(|e| AgentError::Invalid(format!("{}: {e}", tool.name)))?;
    serde_json::from_value(args.clone()).map_err(|e| {
        AgentError::Invalid(format!(
            "invalid arguments for {}: {e}. Expected schema: {schema}",
            tool.name,
        ))
    })
}

/// The version a `history_revert` or `version_revert` call goes back to.
fn revert_target(
    ws: &WorkspaceMut<'_>,
    tool: &ToolEntry,
    args: &Json,
) -> Option<bae_sync::ProjectVersion> {
    if tool.id == tools::HISTORY_REVERT {
        let id = args.get("checkpoint")?.as_str()?;
        return ws
            .history
            .checkpoint(&bae_sync::CheckpointId(id.to_owned()))
            .map(|c| c.version);
    }
    if tool.kind == ToolKind::Command && tool.id == bae_sync::REVERT_COMMAND {
        let json: bae_sync::history::VersionJson =
            serde_json::from_value(args.get("version")?.clone()).ok()?;
        return bae_sync::ProjectVersion::from_json(&json).ok();
    }
    None
}

/// What was written in the place of numbers that cannot be, in words.
fn adjusted(notes: &[bae_model::EditNote]) -> Vec<String> {
    /// A script may give a thousand of them.
    const MOST: usize = 20;
    let mut said: Vec<String> = notes.iter().filter_map(|n| n.adjusted()).collect();
    if said.len() > MOST {
        let more = said.len() - MOST;
        said.truncate(MOST);
        said.push(format!("… and {more} more"));
    }
    said
}

fn changed_paths(event: &StageEvent) -> Vec<&PrimPath> {
    let mut paths: Vec<&PrimPath> = Vec::new();
    for c in &event.changes {
        let p = match c {
            Change::PrimMoved { to, .. } => to,
            other => other.path(),
        };
        if !paths.contains(&p) {
            paths.push(p);
        }
    }
    paths
}

impl BaeMcpServer {
    /// A server over `workspace` with an in-memory audit log and the placeholder
    /// renderer.
    pub fn new(workspace: SharedWorkspace, options: McpOptions) -> Self {
        Self::with_host(workspace, options)
    }

    /// A server whose tool calls run on `host` (the desktop app's UI thread).
    pub fn with_host(host: Arc<dyn Host>, options: McpOptions) -> Self {
        BaeMcpServer {
            host,
            session: Arc::new(Mutex::new(None)),
            effects: None,
            options: Arc::new(options),
            audit: Arc::new(AuditLog::new()),
            renderer: Arc::new(PlaceholderRenderer),
            save_error_text: None,
            scripts: None,
            footage: None,
            analyses: None,
        }
    }

    /// Files that agents only name are looked into: `read` does it.
    pub fn with_footage_reader(mut self, read: crate::ReadFootage) -> Self {
        self.footage = Some(read);
        self
    }

    /// Agents can track motion: `analyses` does it.
    pub fn with_analyses(mut self, analyses: Arc<dyn Analyses>) -> Self {
        self.analyses = Some(analyses);
        self
    }

    /// Scripts can open and save projects: `scripts` does it.
    pub fn with_script_host(mut self, scripts: Arc<dyn ScriptHost>) -> Self {
        self.scripts = Some(scripts);
        self
    }

    /// The effects there are: what is set of their parameters is within the limits
    /// these say.
    pub fn with_effects(mut self, effects: crate::EffectLookup) -> Self {
        self.effects = Some(effects);
        self
    }

    /// Word autosave failures like the host application (`bae mcp` passes the
    /// desktop app's messages); the system's error goes to the debug log.
    pub fn with_save_error_text(mut self, text: SaveErrorText) -> Self {
        self.save_error_text = Some(text);
        self
    }

    pub fn with_audit_log(mut self, audit: Arc<AuditLog>) -> Self {
        self.audit = audit;
        self
    }

    pub fn with_renderer(mut self, renderer: Arc<dyn FrameRenderer>) -> Self {
        self.renderer = renderer;
        self
    }

    /// The connected agent's name, once it has introduced itself.
    pub fn agent_name(&self) -> Option<String> {
        self.session
            .lock()
            .as_ref()
            .map(|s| s.identity().name().to_owned())
    }

    /// Bind the session to an agent (on `initialize`; later calls keep the first).
    /// `client_name` is used when no agent name was configured.
    pub fn bind_agent(&self, client_name: Option<&str>) -> Result<AgentIdentity, AgentError> {
        let mut slot = self.session.lock();
        if let Some(s) = slot.as_ref() {
            return Ok(s.identity().clone());
        }
        let identity = match &self.options.agent_name {
            Some(n) => AgentIdentity::new(n).map_err(|e| AgentError::Invalid(e.to_string()))?,
            None => AgentIdentity::from_client_name(client_name.unwrap_or("agent")),
        };
        tracing::info!(
            "agent {} connected ({} permission)",
            identity.name(),
            self.options.permission
        );
        *slot = Some(
            AgentSession::new(identity.clone(), self.options.permission)
                .with_as_user(self.options.as_user)
                .with_effects(self.effects.clone()),
        );
        Ok(identity)
    }

    /// For `history_revert` and `version_revert`: starts making the version
    /// the call goes back to on another thread (`prepare_revert`) and waits
    /// for it here, on the server's thread, not the host's.
    fn prepare_revert(&self, name: &str, args: &Json) -> Option<bae_sync::history::PreparedRevert> {
        let revert = [tools::HISTORY_REVERT, bae_sync::REVERT_COMMAND]
            .iter()
            .any(|id| name == *id || name == tools::tool_name(id));
        if !revert {
            return None;
        }
        let (name, args) = (name.to_owned(), args.clone());
        let prepared = self
            .with_ws(move |ws| {
                let tool = tools::resolve(ws.registry, &name)?;
                let to = revert_target(ws, &tool, &args)?;
                Some(bae_sync::history::prepare_revert(&ws.project.stage, &to))
            })
            .ok()
            .flatten()?;
        prepared.wait(HOST_TIMEOUT);
        Some(prepared)
    }

    /// `args` with what is in the files they only name: read here, on the
    /// server's thread, not the host's (a file on a share takes its time).
    fn read_footage(&self, name: &str, mut args: Json) -> Result<Json, AgentError> {
        let Some(read) = &self.footage else {
            return Ok(args);
        };
        if !crate::footage::may_name_files(&args) {
            return Ok(args);
        }
        // The command called, and those of a batch: which, and with what.
        let mut commands = vec![name.to_owned()];
        let batch = args.get("commands").and_then(Json::as_array);
        commands.extend(batch.into_iter().flatten().map(|step| {
            let command = step.get("command").and_then(Json::as_str);
            command.unwrap_or_default().to_owned()
        }));
        let schemas = self.with_ws(move |ws| {
            let schema = |command: &String| {
                let id = tools::resolve_command(ws.registry, command)?;
                Some(ws.registry.get(&id)?.info().params_schema.clone())
            };
            commands.iter().map(schema).collect::<Vec<_>>()
        })?;
        for (i, schema) in schemas.iter().enumerate() {
            let params = match i.checked_sub(1) {
                None => Some(&mut args),
                Some(step) => args.pointer_mut(&format!("/commands/{step}/params")),
            };
            if let (Some(schema), Some(params)) = (schema, params) {
                crate::footage::complete(schema, params, read).map_err(AgentError::Invalid)?;
            }
        }
        Ok(args)
    }

    /// Run `f` with the workspace on the host and wait for its result.
    fn with_ws<R: Send + 'static>(
        &self,
        f: impl FnOnce(&mut WorkspaceMut<'_>) -> R + Send + 'static,
    ) -> Result<R, AgentError> {
        let (tx, rx) = std::sync::mpsc::sync_channel(1);
        self.host
            .run(Box::new(move |ws| {
                let _ = tx.send(f(ws));
            }))
            .map_err(|e| AgentError::Invalid(e.to_string()))?;
        rx.recv_timeout(HOST_TIMEOUT).map_err(|_| {
            AgentError::Invalid(
                "BAE did not run the call (busy for too long, or closing); try again".into(),
            )
        })
    }

    /// The tools this session offers.
    pub fn tool_entries(&self) -> Vec<ToolEntry> {
        let permission = self
            .session
            .lock()
            .as_ref()
            .map_or(self.options.permission, AgentSession::permission);
        let tracks = self.analyses.is_some();
        self.with_ws(move |ws| Self::entries(ws, permission, tracks))
            .unwrap_or_default()
    }

    fn entries(ws: &WorkspaceMut<'_>, permission: Permission, tracks: bool) -> Vec<ToolEntry> {
        let mut entries = tools::catalog(ws.registry, permission);
        if !tracks {
            entries.retain(|t| !tools::TRACK_TOOLS.contains(&t.id.as_str()));
        }
        if ws.user.is_none() {
            // Only the desktop app has a user who selects things.
            entries.retain(|t| t.id != tools::SELECTION_GET);
        }
        if !ws.user.as_ref().is_some_and(|u| u.branches.is_some()) {
            // Only the desktop app keeps the project's lines.
            entries.retain(|t| !tools::BRANCH_TOOLS.contains(&t.id.as_str()));
        }
        if ws.project.location().is_some() {
            for t in &mut entries {
                if t.kind == ToolKind::Command
                    && tools::takes_project(&Json::Object((*t.input_schema).clone()))
                {
                    let mut schema = (*t.input_schema).clone();
                    tools::note_project_default(&mut schema);
                    t.input_schema = Arc::new(schema);
                }
            }
        }
        entries
    }

    /// The `instructions` text sent on `initialize`.
    pub fn instructions(&self) -> String {
        if let Some(text) = &self.options.instructions {
            return text.clone();
        }
        let mut text = instructions(self.options.lang);
        if self.options.as_user && self.options.permission == Permission::AnyLayer {
            text.push_str(match self.options.lang {
                InstructionsLang::En => APP_NOTE_EN,
                InstructionsLang::Zh => APP_NOTE_ZH,
            });
        }
        text
    }

    /// Handle one tool call (transport independent). Every call is audited.
    pub fn call(&self, name: &str, args: Json) -> ToolResult {
        let started = Instant::now();
        let unix_ms = unix_ms_now();
        if self.session.lock().is_none() {
            let _ = self.bind_agent(None);
        }
        let args = if args.is_null() {
            Json::Object(Default::default())
        } else {
            args
        };
        // A rollback's version is made on another thread first, so the host
        // (the app's UI thread) replays no history running it (#1248); held
        // until the call is done.
        let prepared = self.prepare_revert(name, &args);
        let server = self.clone();
        let wanted = name.to_owned();
        let call = self.read_footage(name, args.clone()).and_then(|call_args| {
            self.with_ws(move |ws| {
                let tool = tools::resolve(ws.registry, &wanted);
                let result = match &tool {
                    Some(t) => server.dispatch(ws, t, &call_args),
                    None => Err(AgentError::Invalid(format!(
                        "unknown tool {wanted}; call tools/list for the available tools"
                    ))),
                };
                (tool, result)
            })
        });
        let (tool, result) = call.unwrap_or_else(|e| (None, Err(e)));
        let result = result.and_then(|done| match done.reply {
            Reply::Later(finish) => finish().map(|reply| Done {
                reply,
                event: done.event,
            }),
            _ => Ok(done),
        });

        drop(prepared);
        let (author, agent) = {
            let s = self.session.lock();
            let s = s.as_ref().expect("bound above");
            (
                s.identity().author().clone(),
                s.identity().name().to_owned(),
            )
        };
        let (outcome, sublayers, changes) = match &result {
            Ok(done) => (
                AuditOutcome::Ok,
                done.event
                    .as_ref()
                    .map(|e| e.sublayers.clone())
                    .unwrap_or_default(),
                done.event.as_ref().map_or(0, |e| e.changes.len()),
            ),
            Err(e @ AgentError::Denied(_)) => (
                AuditOutcome::Denied {
                    message: e.to_string(),
                },
                vec![],
                0,
            ),
            Err(e) => (
                AuditOutcome::Error {
                    message: e.to_string(),
                },
                vec![],
                0,
            ),
        };
        self.audit.record(AuditEntry {
            seq: 0,
            unix_ms,
            agent,
            author,
            tool: tool
                .as_ref()
                .map_or_else(|| name.to_owned(), |t| t.id.clone()),
            params: clip_params(&args),
            outcome,
            sublayers,
            changes,
            duration_us: started.elapsed().as_micros() as u64,
        });

        match result {
            Ok(Done { reply, .. }) => match reply {
                Reply::Text(text) => ToolResult::text(text),
                Reply::Json(j) => ToolResult::json(j),
                Reply::Image { png, meta } => ToolResult {
                    content: vec![
                        Content::Image {
                            data: render::base64(&png),
                            mime_type: "image/png".into(),
                        },
                        Content::Text(meta.to_string()),
                    ],
                    structured: None,
                    is_error: false,
                },
                Reply::Later(_) => unreachable!("finished above"),
            },
            Err(e) => ToolResult::error(e.to_string()),
        }
    }

    fn analyses(&self) -> Result<&Arc<dyn Analyses>, AgentError> {
        let missing = || AgentError::Invalid("this BAE cannot track motion".into());
        self.analyses.as_ref().ok_or_else(missing)
    }

    /// Fails for a read-only agent: it may not `what`.
    fn writable(&self, what: &str) -> Result<(), AgentError> {
        let session = self.session.lock();
        let session = session.as_ref().expect("bound");
        if session.permission().can_write() {
            Ok(())
        } else {
            Err(AgentError::Denied(format!(
                "agent {} is read-only; it cannot {what}",
                session.identity().name()
            )))
        }
    }

    /// Branch work: queued for the app, which runs it once this call's
    /// workspace is released; the reply waits for it.
    fn branch_call(
        ws: &WorkspaceMut<'_>,
        op: impl FnOnce(&mut dyn crate::Branches) -> Result<Json, String> + Send + 'static,
    ) -> Result<Done, AgentError> {
        let queue = ws.user.as_ref().and_then(|u| u.branches).ok_or_else(|| {
            AgentError::Invalid("branches need the BAE app (bae mcp --attach)".into())
        })?;
        let (tx, rx) = std::sync::mpsc::sync_channel(1);
        queue(Box::new(move |b| {
            let _ = tx.send(op(b));
        }));
        Ok(Reply::Later(Box::new(move || {
            rx.recv_timeout(HOST_TIMEOUT)
                .map_err(|_| AgentError::Invalid("BAE did not do it (busy, or closing)".into()))?
                .map(Reply::Json)
                .map_err(AgentError::Invalid)
        }))
        .into())
    }

    fn dispatch(
        &self,
        ws: &mut WorkspaceMut<'_>,
        tool: &ToolEntry,
        args: &Json,
    ) -> Result<Done, AgentError> {
        if tool.kind == ToolKind::Command {
            let step = Step {
                command: tool.id.clone(),
                params: args.clone(),
            };
            return self.run_steps(ws, None, vec![step]);
        }
        match tool.id.as_str() {
            tools::STAGE_DESCRIBE => {
                let p: DescribeParams = parse(tool, args)?;
                let session = self.session.lock();
                let ctx = DescribeContext {
                    location: ws.project.location().map(|l| l.display().to_string()),
                    agent: session
                        .as_ref()
                        .map(|s| AgentContext::of(s, &ws.project.stage)),
                };
                let Some(id) = &p.checkpoint else {
                    return Ok(
                        Reply::Text(describe::describe_stage(&ws.project.stage, &p, &ctx)?).into(),
                    );
                };
                let (cp, view) = checkpoint_view(ws, id)?;
                let what = if cp.is_auto() {
                    format!("Automatic snapshot (created_ms {})", cp.created_ms)
                } else {
                    format!("Named version {:?}", cp.name)
                };
                let mut text = format!(
                    "{what} ({}), saved by {} — read-only view; edits always go to the current project.\n",
                    cp.id.0, cp.author
                );
                if !view.missing().is_empty() {
                    text.push_str(&format!(
                        "Sublayers missing from this project now (not shown): {:?}\n",
                        view.missing()
                    ));
                }
                text.push_str(&describe::describe_stage(view.stage(), &p, &ctx)?);
                Ok(Reply::Text(text).into())
            }
            tools::PRIM_GET => {
                let p: PrimGetParams = parse(tool, args)?;
                match &p.checkpoint {
                    None => Ok(Reply::Json(describe::prim_json(&ws.project.stage, &p)?).into()),
                    Some(id) => {
                        let (cp, view) = checkpoint_view(ws, id)?;
                        let mut j = describe::prim_json(view.stage(), &p)?;
                        j["checkpoint"] = json!({ "id": cp.id.0, "name": cp.name });
                        Ok(Reply::Json(j).into())
                    }
                }
            }
            tools::HISTORY_LIST => {
                let p: tools::HistoryListParams = parse(tool, args)?;
                // What is saved in the folder, also when it could not be read
                // at open; the agent learns when it still cannot.
                let unread = ws.reload_history().err();
                let list: Vec<Json> = ws
                    .history
                    .checkpoints_where(&ws.line(), |c| match p.kind {
                        tools::HistoryKind::Named => !c.is_auto(),
                        tools::HistoryKind::Auto => c.is_auto(),
                        tools::HistoryKind::All => true,
                    })
                    .iter()
                    .map(checkpoint_json)
                    .collect();
                let mut reply = json!({ "checkpoints": list });
                if let Some(e) = unread {
                    reply["history_error"] = json!(format!(
                        "{e}; the list may lack versions saved in that file"
                    ));
                }
                Ok(Reply::Json(reply).into())
            }
            tools::HISTORY_DIFF => {
                let p: tools::HistoryDiffParams = parse(tool, args)?;
                let from = bae_sync::CheckpointId(p.from);
                let to = p.to.map(bae_sync::CheckpointId);
                let diffs = ws.history.diff(&ws.project.stage, &from, to.as_ref())?;
                let limit = p.limit.unwrap_or(200).clamp(1, 5000);
                let listed: Vec<Json> = diffs.iter().take(limit).map(prim_diff_json).collect();
                Ok(Reply::Json(json!({
                    "changes": listed,
                    "total": diffs.len(),
                    "truncated": diffs.len() > limit,
                }))
                .into())
            }
            tools::HISTORY_CHECKPOINT => {
                let p: tools::CheckpointParams = parse(tool, args)?;
                let session = self.session.lock();
                let session = session.as_ref().expect("bound");
                if !session.permission().can_write() {
                    return Err(AgentError::Denied(format!(
                        "agent {} is read-only; it cannot save named versions",
                        session.identity().name()
                    )));
                }
                ws.read_only()?;
                let cp = ws.history.create_checkpoint(
                    &ws.line(),
                    &ws.project.stage,
                    session.identity().author(),
                    &p.name,
                    &p.note,
                )?;
                let saved = match ws.save_history() {
                    Ok(true) => json!(true),
                    Ok(false) => json!("in memory only (the project is not saved yet)"),
                    // In the app, the app saves its named versions itself
                    // (after this call too): no promise about the file there.
                    Err(e @ HistoryError::Unreadable { .. }) if ws.user.is_some() => {
                        json!(format!(
                            "not saved: {e}. Tell the user; the BAE app may save its named versions over that file"
                        ))
                    }
                    Err(e @ HistoryError::Unreadable { .. }) => json!(format!(
                        "not saved: {e}. The file is left as it is; this version is kept in \
                         memory and saved with the first named version saved after the file \
                         can be read again"
                    )),
                    Err(e) => json!(format!("save failed: {e}")),
                };
                Ok(
                    Reply::Json(json!({ "checkpoint": checkpoint_json(&cp), "saved": saved }))
                        .into(),
                )
            }
            tools::HISTORY_REVERT => {
                let p: tools::HistoryRevertParams = parse(tool, args)?;
                let (label, version) = {
                    let cp = ws
                        .history
                        .checkpoint(&bae_sync::CheckpointId(p.checkpoint.clone()))
                        .ok_or_else(|| {
                            AgentError::Invalid(format!(
                                "no version or snapshot {}; see history_list",
                                p.checkpoint
                            ))
                        })?;
                    (cp.revert_label(), cp.version.to_json())
                };
                let mut params = json!({ "version": version });
                if let Some(s) = p.sublayer {
                    params["sublayer"] = json!(s);
                }
                if let Some(prim) = p.prim {
                    params["prim"] = json!(prim);
                }
                self.run_steps(
                    ws,
                    Some(&label),
                    vec![Step {
                        command: "version.revert".into(),
                        params,
                    }],
                )
            }
            tools::PRIM_FIND => {
                let p: FindParams = parse(tool, args)?;
                Ok(Reply::Json(describe::find_prims(&ws.project.stage, &p)?).into())
            }
            tools::SUBLAYER_LIST => {
                let session = self.session.lock();
                Ok(
                    Reply::Json(describe::sublayer_list(&ws.project.stage, session.as_ref()))
                        .into(),
                )
            }
            tools::SUBLAYER_DIFF => {
                let p: tools::SublayerDiffParams = parse(tool, args)?;
                let session = self.session.lock();
                let id: SublayerId = match p.sublayer {
                    Some(id) => id,
                    None => session
                        .as_ref()
                        .map(|s| s.edit_target().clone())
                        .unwrap_or_else(SublayerId::root),
                };
                if ws.project.stage.sublayer(&id).is_none() {
                    return Ok(Reply::Json(json!({
                        "sublayer": id,
                        "prims": [],
                        "note": "this sublayer does not exist yet (your proposal layer is created on your first edit)",
                    }))
                    .into());
                }
                Ok(Reply::Json(bae_model::export_sublayer_json(&ws.project.stage, &id)?).into())
            }
            tools::SCHEMA_GET => {
                let p: tools::SchemaGetParams = parse(tool, args)?;
                let all = bae_model::schema::to_json();
                let Some(want) = p.prim_type else {
                    return Ok(Reply::Json(all).into());
                };
                let found = all["prim_types"]
                    .as_array()
                    .and_then(|v| {
                        v.iter().find(|t| {
                            t["prim_type"]
                                .as_str()
                                .is_some_and(|n| n.eq_ignore_ascii_case(&want))
                        })
                    })
                    .cloned();
                match found {
                    Some(t) => Ok(Reply::Json(t).into()),
                    None => Err(AgentError::Invalid(format!(
                        "no schema for prim type {want}; omit prim_type to list all"
                    ))),
                }
            }
            tools::ATTRIBUTE_EVALUATE => {
                let p: tools::AttributeEvaluateParams = parse(tool, args)?;
                attribute_evaluate(ws, p).map(Done::from)
            }
            tools::BRANCH_LIST => Self::branch_call(ws, |b| Ok(b.branches())),
            tools::BRANCH_CREATE => {
                let p: tools::BranchCreateParams = parse(tool, args)?;
                self.writable("make branches")?;
                Self::branch_call(ws, move |b| {
                    b.create_branch(&p.name, &p.note, p.from.as_deref())
                })
            }
            tools::BRANCH_SWITCH => {
                let p: tools::BranchSwitchParams = parse(tool, args)?;
                self.writable("switch branches")?;
                Self::branch_call(ws, move |b| b.switch_branch(&p.line))
            }
            tools::BRANCH_MERGE => {
                let p: tools::BranchMergeParams = parse(tool, args)?;
                self.writable("merge branches")?;
                let keep = match p.keep {
                    tools::Keep::Source => bae_sync::Prefer::Source,
                    tools::Keep::Target => bae_sync::Prefer::Target,
                };
                Self::branch_call(ws, move |b| {
                    b.merge_branch(&p.source, p.target.as_deref(), keep)
                })
            }
            tools::SELECTION_GET => {
                let Some(user) = &ws.user else {
                    return Err(AgentError::Invalid(
                        "selection_get needs the BAE app (connect with bae mcp --attach)".into(),
                    ));
                };
                Ok(Reply::Json(selection_json(&ws.project.stage, &(user.selection)())).into())
            }
            tools::RENDER_FRAME => {
                let p: tools::RenderFrameParams = parse(tool, args)?;
                self.render_frame(ws, &p).map(Done::from)
            }
            tools::RENDER_CONTACT_SHEET => {
                let p: tools::ContactSheetParams = parse(tool, args)?;
                self.render_contact_sheet(ws, &p).map(Done::from)
            }
            tools::TRACK_START => {
                let p: TrackStartParams = parse(tool, args)?;
                self.writable("track motion")?;
                let analyses = self.analyses()?;
                let started = analyses.start(&ws.project.stage, &p);
                Ok(Reply::Json(started.map_err(AgentError::Invalid)?).into())
            }
            tools::TRACK_STATUS => {
                let p: TrackStatusParams = parse(tool, args)?;
                let analyses = self.analyses()?.clone();
                let found = analyses.found(&ws.project.stage, p.job);
                let Some(found) = found.map_err(AgentError::Invalid)? else {
                    let wait = p.wait();
                    return Ok(Reply::Later(Box::new(move || {
                        let status = analyses.status(p.job, wait);
                        status.map(Reply::Json).map_err(AgentError::Invalid)
                    }))
                    .into());
                };
                let step = Step {
                    command: found.command,
                    params: found.params,
                };
                let done = self.run_steps(ws, Some("Analyze Motion"), vec![step])?;
                analyses.kept(p.job);
                Ok(done.told(found.told))
            }
            tools::TRACK_CANCEL => {
                let p: TrackCancelParams = parse(tool, args)?;
                let ended = self.analyses()?.cancel(p.job, p.keep);
                Ok(Reply::Json(ended.map_err(AgentError::Invalid)?).into())
            }
            tools::COMMAND_BATCH => {
                let p: tools::BatchParams = parse(tool, args)?;
                let steps = {
                    p.commands
                        .into_iter()
                        .map(|s| {
                            let command = tools::resolve_command(ws.registry, &s.command)
                                .ok_or_else(|| {
                                    AgentError::Invalid(format!(
                                        "unknown command {} in batch (use a command ID like attr.set)",
                                        s.command
                                    ))
                                })?;
                            Ok(Step {
                                command,
                                params: s.params,
                            })
                        })
                        .collect::<Result<Vec<_>, AgentError>>()?
                };
                self.run_steps(ws, p.label.as_deref(), steps)
            }
            tools::HISTORY_UNDO | tools::HISTORY_REDO => {
                let undo = tool.id == tools::HISTORY_UNDO;
                let mut session = self.session.lock();
                let session = session.as_mut().expect("bound");
                let event = if undo {
                    session.undo(ws)?
                } else {
                    session.redo(ws)?
                };
                let reply = match &event {
                    Some(e) => json!({
                        "ok": true,
                        "sublayers": e.sublayers,
                        "changed": changed_paths(e).into_iter().take(MAX_CHANGED_PATHS).collect::<Vec<_>>(),
                        "saved": self.autosave(ws),
                    }),
                    None => {
                        json!({ "ok": false, "note": format!("nothing to {}", if undo { "undo" } else { "redo" }) })
                    }
                };
                Ok(Done {
                    reply: Reply::Json(reply),
                    event,
                })
            }
            other => Err(AgentError::Invalid(format!(
                "tool {other} is not implemented"
            ))),
        }
    }

    fn run_steps(
        &self,
        ws: &mut WorkspaceMut<'_>,
        label: Option<&str>,
        steps: Vec<Step>,
    ) -> Result<Done, AgentError> {
        self.keep_names_apart(ws);
        let mut session = self.session.lock();
        let session = session.as_mut().expect("bound");
        let mut outcome = session.execute(ws, label, &steps)?;
        self.finish_scripts(ws, session, label, &mut outcome)?;
        let changed: Vec<&PrimPath> = changed_paths(&outcome.event);
        let truncated = changed.len() > MAX_CHANGED_PATHS;
        let mut reply = json!({
            "ok": true,
            "sublayers": outcome.event.sublayers,
            "changed": changed.into_iter().take(MAX_CHANGED_PATHS).collect::<Vec<_>>(),
        });
        if truncated {
            reply["changed_truncated"] = json!(true);
        }
        if steps.len() == 1 {
            let out = outcome.outputs.into_iter().next().unwrap_or(Json::Null);
            if !out.is_null() {
                reply["output"] = out;
            }
        } else {
            reply["outputs"] = json!(outcome.outputs);
        }
        let adjusted = adjusted(&outcome.event.notes);
        if !adjusted.is_empty() {
            reply["adjusted"] = json!(adjusted);
        }
        if let Some(saved) = self.autosave(ws) {
            reply["saved"] = saved;
        }
        let saves = ws.user.as_ref().and_then(|u| u.saves.as_ref()?());
        Ok(Done {
            reply: match saves {
                None => Reply::Json(reply),
                Some(saves) => Reply::Later(Box::new(move || {
                    reply["saved"] = saved(&saves);
                    Ok(Reply::Json(reply))
                })),
            },
            event: Some(outcome.event),
        })
    }

    /// A script that waits for another project or for a save goes on when it has
    /// it, until it ends. A batch is one step in one project: it is taken back.
    fn finish_scripts(
        &self,
        ws: &mut WorkspaceMut<'_>,
        session: &mut AgentSession,
        label: Option<&str>,
        outcome: &mut ExecOutcome,
    ) -> Result<(), AgentError> {
        let Some(scripts) = &self.scripts else {
            return Ok(());
        };
        let [report] = &mut outcome.outputs[..] else {
            if !scripts.dismiss() {
                return Ok(());
            }
            if !outcome.event.is_empty() {
                session.undo(ws)?;
            }
            return Err(AgentError::Invalid(
                "a script in a batch cannot open or save a project (nothing was changed): run it \
                 by itself"
                    .into(),
            ));
        };
        while let Some(served) = scripts.serve(ws) {
            let Served {
                go_on,
                replaced,
                told,
            } = served;
            if let Some(told) = told {
                match &mut report["log"] {
                    Json::Array(log) => log.push(told.into()),
                    log => *log = json!([told]),
                }
            }
            let step = Step {
                command: "script.run".into(),
                params: go_on,
            };
            let next = session.execute(ws, label, &[step]).inspect_err(|_| {
                scripts.dismiss();
            })?;
            let so_far = &mut outcome.event;
            if replaced {
                // Of the project that was open before.
                so_far.sublayers.clear();
                so_far.changes.clear();
            }
            for id in next.event.sublayers {
                if !so_far.sublayers.contains(&id) {
                    so_far.sublayers.push(id);
                }
            }
            so_far.changes.extend(next.event.changes);
            so_far.notes.extend(next.event.notes);
            if let Some(next) = next.outputs.into_iter().next() {
                join_reports(report, next);
            }
        }
        Ok(())
    }

    /// Once somebody has the project open that this server saves into, new prims
    /// get names of their own: two of one name would become one when a save takes
    /// in what they wrote. (The app, which has the project itself, does not save
    /// here and tells its stage.)
    fn keep_names_apart(&self, ws: &mut WorkspaceMut<'_>) {
        let saves = self.options.autosave && ws.project.stage.name_tag().is_none();
        if saves
            && let Some(path) = ws.project.location()
            && bae_model::project::team_folder(path).is_dir()
        {
            ws.project.stage.set_names_apart(true);
        }
    }

    /// Save after an edit if configured; returns a status for the reply.
    fn autosave(&self, ws: &mut WorkspaceMut<'_>) -> Option<Json> {
        let result = (self.options.autosave && ws.project.location().is_some())
            .then(|| bae_package::embed::save(ws.project));
        if let Some(scripts) = &self.scripts {
            match &result {
                Some(Ok(_)) => scripts.saved(ws),
                _ => scripts.changed(ws),
            }
        }
        Some(match result? {
            Ok(left_out) if left_out.missing.is_empty() => json!(true),
            Ok(left_out) => {
                let names: Vec<&str> = left_out.missing.iter().map(|(n, _)| &**n).collect();
                json!(format!(
                    "saved; not in the project, because the file is missing: {}",
                    names.join(", ")
                ))
            }
            Err(e) => {
                let message = match (&self.save_error_text, ws.project.location()) {
                    (Some(text), Some(path)) => text(path, &e),
                    _ => format!("save failed: {e}"),
                };
                tracing::debug!("autosave: {e}");
                tracing::warn!("{message}");
                json!(message)
            }
        })
    }

    fn render_meta(&self, comp: &PrimPath, extra: Json) -> Json {
        let mut meta = json!({ "comp": comp });
        if let (Json::Object(m), Json::Object(e)) = (&mut meta, extra) {
            m.extend(e);
        }
        if self.renderer.is_placeholder() {
            meta["placeholder"] = json!(true);
            meta["note"] = json!(
                "Placeholder image: the compositor is not connected yet, so this only shows the frame number and timing, not the comp's content."
            );
        }
        meta
    }

    fn render_frame(
        &self,
        ws: &WorkspaceMut<'_>,
        p: &tools::RenderFrameParams,
    ) -> Result<Reply, AgentError> {
        let stage = &ws.project.stage;
        let settings = describe::comp_settings(stage, &p.comp)
            .ok_or_else(|| AgentError::Invalid(format!("{} is not a Comp", p.comp)))?;
        let scale = p.scale.unwrap_or(0.5).clamp(0.05, 1.0);
        let (w, h) = fit(settings.width, settings.height, scale, MAX_RENDER_SIDE);
        let req = FrameRequest {
            comp: p.comp.clone(),
            frame: p.frame,
            time: settings.frame_rate.frame_to_time(p.frame),
            width: w,
            height: h,
            frame_count: settings.frame_count(),
        };
        let meta = self.render_meta(
            &p.comp,
            json!({
                "frame": p.frame,
                "time_seconds": req.time.as_seconds(),
                "width": w,
                "height": h,
                "comp_frames": settings.frame_count(),
            }),
        );
        let renderer = self.renderer.clone();
        self.draw(stage, move |stage| {
            let png = renderer
                .render(stage, &req)
                .and_then(|img| img.to_png())
                .map_err(|e| AgentError::Invalid(e.to_string()))?;
            Ok(Reply::Image { png, meta })
        })
    }

    /// Run `finish` on the stage now, or (renderers that draw on another
    /// thread) on a snapshot of it after the host job.
    fn draw(
        &self,
        stage: &Stage,
        finish: impl FnOnce(&Stage) -> Result<Reply, AgentError> + Send + 'static,
    ) -> Result<Reply, AgentError> {
        if !self.renderer.off_thread() {
            return finish(stage);
        }
        let read = stage.snapshot_reader();
        Ok(Reply::Later(Box::new(move || {
            let stage =
                read().map_err(|e| AgentError::Invalid(format!("cannot read the project: {e}")))?;
            finish(&stage)
        })))
    }

    fn render_contact_sheet(
        &self,
        ws: &WorkspaceMut<'_>,
        p: &tools::ContactSheetParams,
    ) -> Result<Reply, AgentError> {
        let stage = &ws.project.stage;
        let settings = describe::comp_settings(stage, &p.comp)
            .ok_or_else(|| AgentError::Invalid(format!("{} is not a Comp", p.comp)))?;
        let last = settings.frame_count() - 1;
        let frames: Vec<i64> = match &p.frames {
            Some(f) if !f.is_empty() => f.clone(),
            _ => {
                let start = p.start.unwrap_or(0).clamp(0, last);
                let end = p.end.unwrap_or(last).clamp(start, last);
                let step = p.step.unwrap_or_else(|| ((end - start) / 11).max(1)).max(1);
                let mut v: Vec<i64> = (start..=end).step_by(step as usize).collect();
                if v.last() != Some(&end) && v.len() < MAX_SHEET_FRAMES {
                    v.push(end);
                }
                v
            }
        };
        if frames.len() > MAX_SHEET_FRAMES {
            return Err(AgentError::Invalid(format!(
                "{} frames requested; a contact sheet shows at most {MAX_SHEET_FRAMES} (raise step)",
                frames.len()
            )));
        }
        let thumb_w = p.thumb_width.unwrap_or(320).clamp(32, 1024);
        let scale = (f64::from(thumb_w) / f64::from(settings.width)).min(1.0);
        let (w, h) = fit(settings.width, settings.height, scale, 1024);
        let requests: Vec<FrameRequest> = frames
            .iter()
            .map(|&frame| FrameRequest {
                comp: p.comp.clone(),
                frame,
                time: settings.frame_rate.frame_to_time(frame),
                width: w,
                height: h,
                frame_count: settings.frame_count(),
            })
            .collect();
        let columns = p.columns.unwrap_or(4);
        let meta = self.render_meta(
            &p.comp,
            json!({
                "frames": frames,
                "columns": columns.clamp(1, frames.len().max(1) as u32),
                "thumb_width": w,
                "thumb_height": h,
                "fps": settings.frame_rate.as_f64(),
                "seconds_per_frame": Time::from_flicks(settings.frame_rate.frame_duration().flicks()).as_seconds(),
            }),
        );
        let renderer = self.renderer.clone();
        self.draw(stage, move |stage| {
            let tiles = requests
                .iter()
                .map(|req| Ok((req.frame, renderer.render(stage, req)?)))
                .collect::<Result<Vec<(i64, RgbaImage)>, RenderError>>()
                .map_err(|e| AgentError::Invalid(e.to_string()))?;
            let png = render::contact_sheet(&tiles, columns)
                .to_png()
                .map_err(|e| AgentError::Invalid(e.to_string()))?;
            Ok(Reply::Image { png, meta })
        })
    }
}

fn checkpoint_view(
    ws: &WorkspaceMut<'_>,
    id: &str,
) -> Result<(bae_sync::Checkpoint, bae_sync::VersionView), AgentError> {
    let id = bae_sync::CheckpointId(id.to_owned());
    let cp = ws.history.checkpoint(&id).ok_or_else(|| {
        AgentError::Invalid(format!("no version or snapshot {}; see history_list", id.0))
    })?;
    let view = ws.history.view(&ws.project.stage, &id)?;
    Ok((cp, view))
}

fn checkpoint_json(cp: &bae_sync::Checkpoint) -> Json {
    let kind = match &cp.kind {
        bae_sync::CheckpointKind::Named => "named",
        bae_sync::CheckpointKind::Auto => "auto",
        bae_sync::CheckpointKind::Other(k) => k.as_str(),
    };
    json!({
        "id": cp.id.0,
        "kind": kind,
        "name": cp.name,
        "note": cp.note,
        "author": cp.author,
        "created_ms": cp.created_ms,
        "layer_stack": cp.layer_stack,
        "version": cp.version.to_json(),
    })
}

fn prim_diff_json(d: &bae_sync::PrimDiff) -> Json {
    let (change, from) = match &d.change {
        bae_sync::PrimChange::Added => ("added", None),
        bae_sync::PrimChange::Removed => ("removed", None),
        bae_sync::PrimChange::Modified => ("modified", None),
        bae_sync::PrimChange::Moved { from } => ("moved", Some(from)),
    };
    let mut j = json!({
        "sublayer": d.sublayer,
        "path": d.path,
        "change": change,
        "attrs": d.attrs,
        "fields": d.fields,
        "authors": d.authors,
        "last_changed_ms": d.last_changed,
    });
    if let Some(from) = from {
        j["from"] = json!(from);
    }
    j
}

/// Frames one `attribute.evaluate` call may ask for.
const MAX_EVALUATED_FRAMES: usize = 600;

/// `attribute.evaluate`: evaluated on a snapshot after the host job (expressions
/// never run on the app's UI thread).
fn attribute_evaluate(
    ws: &WorkspaceMut<'_>,
    p: tools::AttributeEvaluateParams,
) -> Result<Reply, AgentError> {
    let stage = &ws.project.stage;
    if !stage.has_prim(&p.prim) {
        return Err(AgentError::Invalid(format!("no prim {}", p.prim)));
    }
    let comp = describe::enclosing_comp(stage, &p.prim)
        .ok_or_else(|| AgentError::Invalid(format!("{} is not in a comp", p.prim)))?;
    let rate = describe::comp_settings(stage, &comp)
        .map(|s| s.frame_rate)
        .ok_or_else(|| AgentError::Invalid(format!("{comp} is not a Comp")))?;
    let frames = match p.frames {
        Some(frames) if !frames.is_empty() => frames,
        _ => vec![p.frame],
    };
    if frames.len() > MAX_EVALUATED_FRAMES {
        return Err(AgentError::Invalid(format!(
            "{} frames asked for; at most {MAX_EVALUATED_FRAMES} per call",
            frames.len()
        )));
    }
    let read = stage.snapshot_reader();
    Ok(Reply::Later(Box::new(move || {
        let stage =
            read().map_err(|e| AgentError::Invalid(format!("cannot read the project: {e}")))?;
        let mut evaluator = bae_anim::Evaluator::new();
        let values = frames
            .iter()
            .map(|&frame| {
                let value = evaluator
                    .evaluate_attribute(&stage, &p.prim, &p.attr, rate.frame_to_time(frame))
                    .map_err(|e| AgentError::Invalid(format!("frame {frame}: {e}")))?;
                Ok(json!({ "frame": frame, "value": value }))
            })
            .collect::<Result<Vec<Json>, AgentError>>()?;
        Ok(Reply::Json(json!({
            "prim": p.prim,
            "attr": p.attr,
            "comp": comp,
            "values": values,
        })))
    })))
}

/// `selection.get`: times as frames of the selected comp.
fn selection_json(stage: &Stage, s: &crate::workspace::Selection) -> Json {
    let rate = s
        .comp
        .as_ref()
        .and_then(|c| describe::comp_settings(stage, c))
        .map(|c| c.frame_rate)
        .or_else(|| {
            let sequence = stage.prim(s.sequence.as_ref()?.path.as_ref()?)?;
            match sequence.value("frame_rate") {
                Some(bae_model::Value::FrameRate(rate)) => Some(*rate),
                _ => Some(bae_model::FrameRate::FPS_24),
            }
        });
    let frame = |t: Time| rate.map(|r| r.time_to_frame(t));
    let mut out = json!({
        "comp": s.comp,
        "frame": s.time.and_then(frame),
        "time_seconds": s.time.map(Time::as_seconds),
        "layers": s.layers,
        "properties": s.properties.iter()
            .map(|(prim, attr)| json!({ "prim": prim, "attr": attr }))
            .collect::<Vec<_>>(),
        "keyframes": s.keyframes.iter()
            .map(|(prim, attr, t)| json!({ "prim": prim, "attr": attr, "frame": frame(*t) }))
            .collect::<Vec<_>>(),
        "effects": s.effects,
        "project_items": s.project_items,
    });
    let mut add = |name: &str, value: Json| {
        if !value.is_null() && value.as_array().is_none_or(|a| !a.is_empty()) {
            out[name] = value;
        }
    };
    if let Some(d) = &s.drawing {
        add("drawing", json!(d.path));
        add("objects", json!(d.objects));
        add("artboards", json!(d.artboards));
        let anchors = d.anchors.iter();
        let anchor = |(path, outline, point): &(PrimPath, u32, u32)| json!({ "path": path, "outline": outline, "point": point });
        add("anchors", anchors.map(anchor).collect());
    }
    if let Some(q) = &s.sequence {
        add("sequence", json!(q.path));
        add("clips", json!(q.clips));
        let edits = q.edits.iter();
        let edit = |(clip, end): &(PrimPath, bool)| json!({ "clip": clip, "end": if *end { "out" } else { "in" } });
        add("edits", edits.map(edit).collect());
        add("transitions", json!(q.transitions));
        add("tracks", json!(q.tracks));
    }
    out
}

/// Scale `w`×`h` by `scale`, capping the longer side at `max_side`.
fn fit(w: u32, h: u32, scale: f64, max_side: u32) -> (u32, u32) {
    let mut s = scale;
    let longest = f64::from(w.max(h)) * s;
    if longest > f64::from(max_side) {
        s *= f64::from(max_side) / longest;
    }
    (
        ((f64::from(w) * s).round() as u32).max(1),
        ((f64::from(h) * s).round() as u32).max(1),
    )
}

#[derive(Debug, thiserror::Error)]
pub enum ServeError {
    #[error("I/O: {0}")]
    Io(#[from] std::io::Error),
}

/// Serve `server` over stdin/stdout until the client closes stdin (`bae mcp`).
/// Blocks the calling thread; requests are handled one at a time.
pub fn run_stdio(server: BaeMcpServer) -> Result<(), ServeError> {
    let stdin = std::io::stdin();
    let stdout = std::io::stdout();
    crate::protocol::serve_io(&server, stdin.lock(), stdout.lock())?;
    tracing::info!("MCP session ended (stdin closed)");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Workspace;

    /// Guide tool names this server does not offer (yet); see the server notes.
    const PENDING: &[&str] = &[
        "transaction.begin",
        "transaction.commit",
        "transaction.abort",
        "proposal.describe",
        "comment.add",
        "selection.get",
    ];

    const NAMESPACES: &[&str] = &[
        "stage",
        "prim",
        "attr",
        "key",
        "render",
        "attribute",
        "transaction",
        "proposal",
        "comment",
        "sublayer",
        "history",
        "command",
        "opinion",
        "schema",
        "selection",
    ];

    /// Dotted tool names (`ns.verb`) mentioned in a text.
    fn mentioned_tools(text: &str) -> Vec<String> {
        let mut out: Vec<String> = text
            .split(|c: char| !(c.is_ascii_alphanumeric() || c == '_' || c == '.'))
            .map(|w| w.trim_matches('.'))
            .filter(|w| {
                w.split_once('.').is_some_and(|(ns, verb)| {
                    NAMESPACES.contains(&ns) && !verb.is_empty() && !verb.contains('.')
                })
            })
            .map(str::to_owned)
            .collect();
        out.sort();
        out.dedup();
        out
    }

    #[test]
    fn guide_instructions_fit_and_name_real_tools() {
        let ws = Workspace::new(bae_model::Project::new());
        let catalog = tools::catalog(&ws.registry, Permission::AnyLayer);
        for (lang, text) in [("en", GUIDE_INSTRUCTIONS_EN), ("zh", GUIDE_INSTRUCTIONS_ZH)] {
            assert!(text.chars().count() <= 3000, "{lang}: over 3000 characters");
            let names = mentioned_tools(text);
            assert!(
                names.contains(&"stage.describe".to_owned()),
                "{lang}: {names:?}"
            );
            for name in names {
                let offered = catalog.iter().any(|t| t.id == name);
                assert!(
                    offered || PENDING.contains(&name.as_str()),
                    "{lang} instructions mention {name}, which the server does not offer \
                     (add it, or list it in the server notes and PENDING)"
                );
            }
        }
        for lang in [InstructionsLang::En, InstructionsLang::Zh] {
            assert!(instructions(lang).contains("command_batch"));
        }
        assert_eq!("ZH".parse::<InstructionsLang>(), Ok(InstructionsLang::Zh));
    }

    #[test]
    fn fit_caps_the_longer_side() {
        assert_eq!(fit(1920, 1080, 0.5, 2048), (960, 540));
        assert_eq!(fit(8000, 1000, 1.0, 2048), (2048, 256));
        assert_eq!(fit(10, 10, 0.01, 2048), (1, 1));
    }
}
