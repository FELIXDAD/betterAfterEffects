//! The MCP tool catalog.
//!
//! **Naming.** Every tool has a canonical dotted ID (`stage.describe`, `attr.set`);
//! the MCP tool name replaces `.` with `_` (`stage_describe`, `attr_set`), because
//! the Claude and OpenAI tool-use APIs only accept `[a-zA-Z0-9_-]` in tool names and
//! some MCP clients rewrite or reject dotted names. The audit log records the
//! canonical ID.
//!
//! **Sources.** Built-in agent tools (queries, renders, batch, history) are defined
//! here; every command in the [`CommandRegistry`] becomes a tool automatically, with
//! its title, description and parameter schema. A command whose tool name collides
//! with a built-in tool is skipped.

use std::sync::Arc;

use bae_model::{CommandInfo, CommandRegistry, ParamsSchema, PrimPath, SublayerId};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::Value as Json;

use crate::describe::{DescribeParams, FindParams, PrimGetParams};
use crate::identity::Permission;
use crate::track::{TrackCancelParams, TrackStartParams, TrackStatusParams};

pub const STAGE_DESCRIBE: &str = "stage.describe";
pub const PRIM_GET: &str = "prim.get";
pub const PRIM_FIND: &str = "prim.find";
pub const SUBLAYER_LIST: &str = "sublayer.list";
pub const SUBLAYER_DIFF: &str = "sublayer.diff";
pub const SCHEMA_GET: &str = "schema.get";
pub const RENDER_FRAME: &str = "render.frame";
pub const ATTRIBUTE_EVALUATE: &str = "attribute.evaluate";
pub const SELECTION_GET: &str = "selection.get";
pub const RENDER_CONTACT_SHEET: &str = "render.contact_sheet";
pub const COMMAND_BATCH: &str = "command.batch";
pub const HISTORY_UNDO: &str = "history.undo";
pub const HISTORY_REDO: &str = "history.redo";
pub const HISTORY_LIST: &str = "history.list";
pub const HISTORY_CHECKPOINT: &str = "history.checkpoint";
pub const HISTORY_DIFF: &str = "history.diff";
pub const HISTORY_REVERT: &str = "history.revert";
pub const BRANCH_LIST: &str = "branch.list";
pub const BRANCH_CREATE: &str = "branch.create";
pub const BRANCH_SWITCH: &str = "branch.switch";
pub const BRANCH_MERGE: &str = "branch.merge";

pub const TRACK_START: &str = "track.start";
pub const TRACK_STATUS: &str = "track.status";
pub const TRACK_CANCEL: &str = "track.cancel";

/// The tracking tools: only where something runs the analyses.
pub const TRACK_TOOLS: [&str; 3] = [TRACK_START, TRACK_STATUS, TRACK_CANCEL];

/// The branch tools: only in the BAE app, which keeps the project's lines.
pub const BRANCH_TOOLS: [&str; 4] = [BRANCH_LIST, BRANCH_CREATE, BRANCH_SWITCH, BRANCH_MERGE];

/// MCP tool name for a canonical ID: `.` → `_`.
pub fn tool_name(id: &str) -> String {
    id.replace('.', "_")
}

/// Where a tool comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ToolKind {
    /// Defined by this crate.
    Builtin,
    /// Generated from a registry command.
    Command,
}

/// One tool as offered over MCP.
#[derive(Clone, Debug)]
pub struct ToolEntry {
    /// MCP tool name (`attr_set`).
    pub name: String,
    /// Canonical ID (`attr.set`).
    pub id: String,
    pub title: String,
    pub description: String,
    /// JSON Schema of the arguments object (`"type": "object"`).
    pub input_schema: Arc<serde_json::Map<String, Json>>,
    /// Does not modify the project.
    pub read_only: bool,
    pub kind: ToolKind,
}

// ---------------------------------------------------------------------------
// Parameters of the built-in tools (the doc comments become schema descriptions).

#[derive(Clone, Debug, Default, Deserialize, JsonSchema)]
pub struct NoParams {}

#[derive(Clone, Debug, Default, Deserialize, JsonSchema)]
pub struct SublayerDiffParams {
    /// Sublayer to show (default: your edit target, normally agent/<you>).
    #[serde(default)]
    pub sublayer: Option<SublayerId>,
}

#[derive(Clone, Debug, Default, Deserialize, JsonSchema)]
pub struct SchemaGetParams {
    /// Prim type, e.g. Comp, Layer, Mask, Effect. Omitted lists every built-in type.
    #[serde(default)]
    pub prim_type: Option<String>,
}

#[derive(Clone, Debug, Deserialize, JsonSchema)]
pub struct AttributeEvaluateParams {
    /// The prim the attribute is on (a layer, effect, mask, shape item …).
    pub prim: PrimPath,
    /// Attribute name, as prim_get lists it (position, opacity, …).
    pub attr: String,
    /// Comp frame (of the comp containing the prim), from 0 (default 0).
    #[serde(default)]
    pub frame: i64,
    /// Several comp frames at once (at most 600); overrides frame.
    #[serde(default)]
    pub frames: Option<Vec<i64>>,
}

#[derive(Clone, Debug, Deserialize, JsonSchema)]
pub struct RenderFrameParams {
    /// Comp to render, e.g. /comps/main.
    pub comp: PrimPath,
    /// Comp frame number, from 0 (default 0).
    #[serde(default)]
    pub frame: i64,
    /// Output scale relative to the comp size: 1, 0.5 (default) or 0.25. The longer
    /// side is capped at 2048 pixels.
    #[serde(default)]
    pub scale: Option<f64>,
}

#[derive(Clone, Debug, Deserialize, JsonSchema)]
pub struct ContactSheetParams {
    /// Comp to render, e.g. /comps/main.
    pub comp: PrimPath,
    /// Explicit comp frame numbers. If omitted, frames go from `start` to `end` every
    /// `step`.
    #[serde(default)]
    pub frames: Option<Vec<i64>>,
    /// First frame (default 0).
    #[serde(default)]
    pub start: Option<i64>,
    /// Last frame, inclusive (default: the comp's last frame).
    #[serde(default)]
    pub end: Option<i64>,
    /// Frame step (default: chosen so that about 12 frames are shown).
    #[serde(default)]
    pub step: Option<i64>,
    /// Grid columns (default 4).
    #[serde(default)]
    pub columns: Option<u32>,
    /// Width of each thumbnail in pixels (default 320).
    #[serde(default)]
    pub thumb_width: Option<u32>,
}

#[derive(Clone, Debug, Deserialize, JsonSchema)]
pub struct BranchCreateParams {
    /// Name of the branch, e.g. "Client A".
    pub name: String,
    /// What the branch is for.
    #[serde(default)]
    pub note: String,
    /// Branch from this named version or automatic snapshot (ID from
    /// history_list); omitted branches the line being edited as it is now.
    #[serde(default)]
    pub from: Option<String>,
}

#[derive(Clone, Debug, Deserialize, JsonSchema)]
pub struct BranchSwitchParams {
    /// Branch ID from branch_list; "" for the main line.
    pub line: String,
}

/// Which side stays where both lines changed the same thing.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Keep {
    /// The line merged in (default).
    #[default]
    Source,
    /// The line merged into.
    Target,
}

#[derive(Clone, Debug, Deserialize, JsonSchema)]
pub struct BranchMergeParams {
    /// The line to merge: a branch ID from branch_list, or "" for the main line.
    pub source: String,
    /// The line to merge into ("" the main line); omitted: the line the
    /// source branched from.
    #[serde(default)]
    pub target: Option<String>,
    /// source (default) | target: whose change stays where both changed the same thing.
    #[serde(default)]
    pub keep: Keep,
}

#[derive(Clone, Debug, Deserialize, JsonSchema)]
pub struct CheckpointParams {
    /// Short name of the version, e.g. "title_in v1".
    pub name: String,
    /// What this version contains and why it was saved.
    #[serde(default)]
    pub note: String,
}

/// Which checkpoints history_list lists.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum HistoryKind {
    /// Named versions (also kinds written by newer clients).
    #[default]
    Named,
    /// Automatic snapshots.
    Auto,
    /// Both.
    All,
}

#[derive(Clone, Debug, Default, Deserialize, JsonSchema)]
pub struct HistoryListParams {
    /// named (default) | auto (automatic snapshots, made every few minutes while the project changes) | all.
    #[serde(default)]
    pub kind: HistoryKind,
}

#[derive(Clone, Debug, Deserialize, JsonSchema)]
pub struct HistoryDiffParams {
    /// Named version or automatic snapshot to compare from (ID from history_list).
    pub from: String,
    /// Named version or automatic snapshot to compare to; omitted compares to the current project.
    #[serde(default)]
    pub to: Option<String>,
    /// Maximum number of changed prims listed (default 200).
    #[serde(default)]
    pub limit: Option<usize>,
}

#[derive(Clone, Debug, Deserialize, JsonSchema)]
pub struct HistoryRevertParams {
    /// Named version or automatic snapshot to go back to (ID from history_list).
    pub checkpoint: String,
    /// Only put back this sublayer (e.g. your own agent/<you>).
    #[serde(default)]
    pub sublayer: Option<SublayerId>,
    /// Only put back this prim and its descendants.
    #[serde(default)]
    pub prim: Option<PrimPath>,
}

#[derive(Clone, Debug, Deserialize, JsonSchema)]
pub struct BatchStep {
    /// Command ID (attr.set) or its tool name (attr_set).
    pub command: String,
    /// The command's parameters, exactly as for its own tool.
    #[serde(default = "empty_object")]
    pub params: Json,
}

fn empty_object() -> Json {
    Json::Object(Default::default())
}

#[derive(Clone, Debug, Deserialize, JsonSchema)]
pub struct BatchParams {
    /// Commands to run in order as one undo step. If any fails, none is applied.
    pub commands: Vec<BatchStep>,
    /// Undo/history label (default: the first command's title).
    #[serde(default)]
    pub label: Option<String>,
}

// ---------------------------------------------------------------------------

/// Turn a schemars schema into an MCP input schema: an object schema without the
/// `$schema` and `title` noise.
pub fn input_schema(schema: &Json) -> Arc<serde_json::Map<String, Json>> {
    let mut map = match schema {
        Json::Object(m) => m.clone(),
        _ => serde_json::Map::new(),
    };
    map.remove("$schema");
    map.remove("title");
    if map.get("type").and_then(Json::as_str) != Some("object") {
        // Unit / non-object params: no arguments.
        map = serde_json::Map::new();
        map.insert("type".into(), "object".into());
        map.insert("properties".into(), Json::Object(Default::default()));
    }
    Arc::new(map)
}

fn schema_of<T: JsonSchema>(id: &'static str) -> Arc<serde_json::Map<String, Json>> {
    input_schema(&ParamsSchema::of::<T>(id))
}

fn builtin(
    id: &str,
    title: &str,
    description: &str,
    read_only: bool,
    input_schema: Arc<serde_json::Map<String, Json>>,
) -> ToolEntry {
    ToolEntry {
        name: tool_name(id),
        id: id.to_owned(),
        title: title.to_owned(),
        description: description.to_owned(),
        input_schema,
        read_only,
        kind: ToolKind::Builtin,
    }
}

/// The built-in agent tools.
pub fn builtin_tools() -> Vec<ToolEntry> {
    vec![
        builtin(
            STAGE_DESCRIBE,
            "Describe Project",
            "Compact text summary of the project: your identity, permission and edit target, the sublayer stack, and the prim tree (comps with size/fps/duration, layers with kind, authored attributes with keyframe counts and frame ranges, LOCKED marks). Start here; narrow with root, detail and max_chars.",
            true,
            schema_of::<DescribeParams>(STAGE_DESCRIBE),
        ),
        builtin(
            PRIM_GET,
            "Get Prim",
            "Read one prim as JSON: type, which sublayers have opinions about it, every authored attribute (static value, keyframes with key_frames in frames, expression) with the sublayer the value comes from and the weaker ones it overrides, references, children, and the enclosing comp's size and frame rate. On effects, Puppet pins and paint strokes, point_space is composition for shape and text layers or layer for other layers. Point values are full-resolution pixels. include_defaults also lists unauthored schema attributes.",
            true,
            schema_of::<PrimGetParams>(PRIM_GET),
        ),
        builtin(
            PRIM_FIND,
            "Find Prims",
            "Find prims by type, layer kind and/or name glob (* and ?; matches the path segment or the display name), optionally below a prim.",
            true,
            schema_of::<FindParams>(PRIM_FIND),
        ),
        builtin(
            SUBLAYER_LIST,
            "List Sublayers",
            "The sublayer stack (strongest first) with spec counts, which ones are yours / writable / proposals, your edit target and permission.",
            true,
            schema_of::<NoParams>(SUBLAYER_LIST),
        ),
        builtin(
            SUBLAYER_DIFF,
            "Show Sublayer Opinions",
            "Everything one sublayer says (its own opinions, not the composed result) as JSON. Defaults to your proposal layer: this is exactly what the user will review.",
            true,
            schema_of::<SublayerDiffParams>(SUBLAYER_DIFF),
        ),
        builtin(
            SCHEMA_GET,
            "Get Prim Schema",
            "Attribute names, value types, defaults, animatable flags and enum options of built-in prim types (Comp, Layer, Mask, Effect, shape items …). Use it before attr_set / key_set to get names and types right.",
            true,
            schema_of::<SchemaGetParams>(SCHEMA_GET),
        ),
        builtin(
            ATTRIBUTE_EVALUATE,
            "Evaluate Attribute",
            "The final value of an attribute at comp frames, as rendered: keyframes interpolated, expressions run, layer time (start, stretch, time remapping) applied. Use it to check animation numerically; prim_get shows what is authored.",
            true,
            schema_of::<AttributeEvaluateParams>(ATTRIBUTE_EVALUATE),
        ),
        builtin(
            SELECTION_GET,
            "Get Selection",
            "What the user has selected in BAE: the comp in the Composition panel and its current frame, selected layers, Timeline properties and keyframes (frames in the layer's time), effects and Project panel items. Start here when the user says \"this layer\" or \"here\".",
            true,
            schema_of::<NoParams>(SELECTION_GET),
        ),
        builtin(
            RENDER_FRAME,
            "Render Frame",
            "Render one comp frame and return it as a PNG image. Costs render budget: prefer scale 0.5 or 0.25.",
            true,
            schema_of::<RenderFrameParams>(RENDER_FRAME),
        ),
        builtin(
            RENDER_CONTACT_SHEET,
            "Render Contact Sheet",
            "Render several comp frames as labelled thumbnails in one PNG grid, to check timing and motion at a glance. Give frames, or start/end/step.",
            true,
            schema_of::<ContactSheetParams>(RENDER_CONTACT_SHEET),
        ),
        builtin(
            COMMAND_BATCH,
            "Run Commands",
            "Run several commands as ONE undo step (one history entry, one proposal change). All or nothing: if any command fails or is not permitted, nothing is applied. Prefer this for multi-step edits.",
            false,
            schema_of::<BatchParams>(COMMAND_BATCH),
        ),
        builtin(
            HISTORY_UNDO,
            "Undo",
            "Undo your own most recent step (other collaborators' changes are never undone).",
            false,
            schema_of::<NoParams>(HISTORY_UNDO),
        ),
        builtin(
            HISTORY_REDO,
            "Redo",
            "Redo your own most recently undone step.",
            false,
            schema_of::<NoParams>(HISTORY_REDO),
        ),
        builtin(
            HISTORY_LIST,
            "List Versions",
            "Named versions of the project, or with kind auto / all its automatic snapshots (oldest first): id, kind (named, auto, or a kind from a newer client, treated like named), name, note, author, time, layer stack, version. Pass an id as checkpoint to stage_describe or prim_get to look at that version. history_error: the saved versions cannot be read right now; the list may lack versions saved there.",
            true,
            schema_of::<HistoryListParams>(HISTORY_LIST),
        ),
        builtin(
            HISTORY_DIFF,
            "Compare Versions",
            "Which prims changed between a named version or automatic snapshot and another one (or now): per sublayer and prim, added / removed / modified / moved, the attributes and fields that differ, who changed them and when.",
            true,
            schema_of::<HistoryDiffParams>(HISTORY_DIFF),
        ),
        builtin(
            HISTORY_CHECKPOINT,
            "Save Version",
            "Name the project's current state (a checkpoint everyone can see and go back to). Does not change the project. saved: true, or why the version is only in memory (tell the user).",
            false,
            schema_of::<CheckpointParams>(HISTORY_CHECKPOINT),
        ),
        builtin(
            TRACK_START,
            "Track Motion",
            "Follow something through the footage: the points of a tracker, masks, the camera (3D Camera Tracker) or the whole picture (Warp Stabilizer). Runs on by itself; ask track_status until its state is done. To hang a picture or a title on a filmed thing: tracker_create on the footage layer with center exactly where it is to hang, track_start, track_status, tracker_apply. Put the point on the very place, not on a pattern nearby: when a thing turns (a bottle in a hand), the print on it wanders off to the side while its outline stays, and what hangs by the print slides away with it. One point gives position; two give scale and rotation as well.",
            false,
            schema_of::<TrackStartParams>(TRACK_START),
        ),
        builtin(
            TRACK_STATUS,
            "Tracking Status",
            "How far a track_start job is: state running (done of frames; step for the camera), found (ended, ask once more and it is put into the project), done (it is in the project now, one undo step), failed or cancelled. done comes with confidence, one number from 0 to 100 for every frame from first_frame on (how much the place still looks as it did at the start, the lowest of several points or masks; 0: a mask was not seen there, something is in front of it, and it goes on as it went), and weak_frames, those under 80: look at these frames (render_frame) before you trust them; a slow fall means that the point slides or what it is on turns away. A high confidence does not show that the point was put on the right thing.",
            false,
            schema_of::<TrackStatusParams>(TRACK_STATUS),
        ),
        builtin(
            TRACK_CANCEL,
            "Stop Tracking",
            "Stop a track_start job. keep: the frames found so far (trackers and masks) are kept by the next track_status.",
            false,
            schema_of::<TrackCancelParams>(TRACK_CANCEL),
        ),
        builtin(
            BRANCH_LIST,
            "List Branches",
            "The project's lines: the main line and its branches (id, name, note, who made it and when, which line and version it came from), which one the user edits, and the merges so far.",
            true,
            schema_of::<NoParams>(BRANCH_LIST),
        ),
        builtin(
            BRANCH_CREATE,
            "New Branch",
            "Make a branch of the line being edited (or of a named version) and switch to it: later edits go to the branch, the main line stays as it is. The user sees the switch.",
            false,
            schema_of::<BranchCreateParams>(BRANCH_CREATE),
        ),
        builtin(
            BRANCH_SWITCH,
            "Switch Branch",
            "Edit another line of the project (a branch, or \"\" for the main line). The user's view switches too.",
            false,
            schema_of::<BranchSwitchParams>(BRANCH_SWITCH),
        ),
        builtin(
            BRANCH_MERGE,
            "Merge Branch",
            "Merge one line into another and switch to the one merged into. Where both changed the same thing, keep decides (source by default); the reply lists those conflicts and how many prims changed. The user can take it back with Edit > Undo.",
            false,
            schema_of::<BranchMergeParams>(BRANCH_MERGE),
        ),
        builtin(
            HISTORY_REVERT,
            "Revert to Version",
            "Put the project, one sublayer or one prim back to a named version or automatic snapshot, as one new undoable step (runs version.revert; your permission applies, so with own-layer permission give sublayer agent/<you>).",
            false,
            schema_of::<HistoryRevertParams>(HISTORY_REVERT),
        ),
    ]
}

fn command_entry(info: &CommandInfo) -> ToolEntry {
    let mut description = info.description.clone();
    description
        .push_str(" Writes to your edit target sublayer (agent/<you>) unless stated otherwise.");
    ToolEntry {
        name: tool_name(&info.id),
        id: info.id.clone(),
        title: info.title.clone(),
        description,
        input_schema: {
            let mut schema = (*input_schema(&info.params_schema)).clone();
            crate::timeargs::rewrite_schema(&mut schema);
            Arc::new(schema)
        },
        read_only: false,
        kind: ToolKind::Command,
    }
}

/// Does a command take an optional top-level `project` parameter (the open
/// project's location, e.g. the `package.*` commands)? The server fills it in.
pub fn takes_project(schema: &Json) -> bool {
    schema.pointer("/properties/project").is_some()
        && !schema
            .get("required")
            .and_then(Json::as_array)
            .is_some_and(|r| r.iter().any(|x| x == "project"))
}

/// Tell the agent that `project` defaults to the open project.
pub fn note_project_default(schema: &mut serde_json::Map<String, Json>) {
    if let Some(Json::Object(p)) = schema
        .get_mut("properties")
        .and_then(|p| p.get_mut("project"))
    {
        p.insert(
            "description".into(),
            "Project location (its .bae or .baez file). Omit it: the server fills in the open project.".into(),
        );
    }
}

/// Every tool offered to an agent with `permission`: built-ins first, then the
/// registry's commands. Read-only agents only see read-only tools.
pub fn catalog(registry: &CommandRegistry, permission: Permission) -> Vec<ToolEntry> {
    let mut tools = BUILTINS.clone();
    for info in registry.infos() {
        let entry = command_entry(info);
        if tools.iter().any(|t| t.name == entry.name) {
            tracing::warn!(
                "command {} skipped: tool name {} is already taken",
                info.id,
                entry.name
            );
            continue;
        }
        tools.push(entry);
    }
    if !permission.can_write() {
        tools.retain(|t| t.read_only);
    }
    tools
}

/// The built-in tools, made once: their schemas never change.
static BUILTINS: std::sync::LazyLock<Vec<ToolEntry>> = std::sync::LazyLock::new(builtin_tools);

/// Find a tool by MCP name or canonical ID: the one [`catalog`] lists under
/// it, made alone (every call resolves its tool; the whole catalog took
/// milliseconds to build).
pub fn resolve(registry: &CommandRegistry, name: &str) -> Option<ToolEntry> {
    if let Some(tool) = BUILTINS.iter().find(|t| t.name == name || t.id == name) {
        return Some(tool.clone());
    }
    let mut taken: std::collections::HashSet<String> =
        BUILTINS.iter().map(|t| t.name.clone()).collect();
    for info in registry.infos() {
        let tool = tool_name(&info.id);
        if taken.contains(&tool) {
            continue;
        }
        if tool == name || info.id == name {
            return Some(command_entry(info));
        }
        taken.insert(tool);
    }
    None
}

/// Command ID for a batch step given as an ID or a tool name.
pub fn resolve_command(registry: &CommandRegistry, name: &str) -> Option<String> {
    if registry.get(name).is_some() {
        return Some(name.to_owned());
    }
    registry
        .infos()
        .find(|i| tool_name(&i.id) == name)
        .map(|i| i.id.clone())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn registry() -> CommandRegistry {
        let mut r = CommandRegistry::with_builtins();
        crate::register_commands(&mut r);
        r
    }

    #[test]
    fn names_are_api_safe_and_unique() {
        let tools = catalog(&registry(), Permission::AnyLayer);
        let mut names: Vec<&str> = tools.iter().map(|t| t.name.as_str()).collect();
        for n in &names {
            assert!(
                n.len() <= 64
                    && n.chars()
                        .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-'),
                "{n}"
            );
        }
        let len = names.len();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), len);
        for t in &tools {
            assert_eq!(t.input_schema["type"], "object", "{}", t.id);
            assert!(!t.input_schema.contains_key("$schema"));
        }
        assert!(names.contains(&"attr_set") && names.contains(&"proposal_accept"));
    }

    #[test]
    fn read_only_sees_only_queries() {
        let tools = catalog(&registry(), Permission::ReadOnly);
        assert!(tools.iter().all(|t| t.read_only));
        assert!(tools.iter().any(|t| t.id == RENDER_FRAME));
        assert!(
            !tools
                .iter()
                .any(|t| t.id == "attr.set" || t.id == COMMAND_BATCH)
        );
    }

    #[test]
    fn resolves_names_and_ids() {
        let r = registry();
        // The tool the catalog lists under each name and ID.
        for t in catalog(&r, Permission::AnyLayer) {
            for key in [&t.name, &t.id] {
                let found = resolve(&r, key).unwrap();
                assert_eq!((found.name, found.id), (t.name.clone(), t.id.clone()));
            }
        }
        assert!(resolve(&r, "no_such_tool").is_none());
        assert_eq!(resolve(&r, "attr_set").unwrap().id, "attr.set");
        assert_eq!(
            resolve(&r, "stage.describe").unwrap().name,
            "stage_describe"
        );
        assert_eq!(
            resolve_command(&r, "sublayer_set_edit_target").unwrap(),
            "sublayer.set_edit_target"
        );
        assert!(resolve_command(&r, "stage_describe").is_none());
    }
}
