//! Agent access to BAE (ARCHITECTURE §10): an MCP server, agent sessions, proposal
//! sublayers, permissions and an audit log.
//!
//! - [`Workspace`]: the open project plus the [`CommandRegistry`] agents can call.
//! - [`AgentIdentity`] / [`Permission`]: who an agent is and what it may write. By
//!   default an agent writes into its own proposal sublayer `agent/<name>`.
//! - [`AgentSession`]: runs commands for one agent, enforcing its permission inside
//!   the transaction (a command that would write another sublayer is rolled back).
//! - [`AuditLog`]: every tool call, with its outcome and the sublayers it wrote.
//! - [`proposal`]: `proposal.accept` / `proposal.reject` commands and proposal
//!   summaries for the Agent panel (workstream 11).
//! - [`render`]: the [`FrameRenderer`] seam for `render.frame` and
//!   `render.contact_sheet` (a placeholder until the compositor lands).
//! - [`Host`]: where tool calls run (a locked [`Workspace`] for `bae mcp`, the
//!   desktop app's UI thread for [`http`], the Streamable HTTP endpoint).
//! - [`BaeMcpServer`]: the MCP server. Tools are generated from the command
//!   registry (tool name = command ID with `.` replaced by `_`), plus query, render,
//!   batch and history tools ([`tools`]). [`protocol`] is a small synchronous
//!   JSON-RPC layer (no async runtime, to keep the app small); rmcp's client is used
//!   in the tests to check interoperability with the official SDK.
//!
//! This crate has no GPU, window or platform dependencies; the app injects a real
//! renderer and wires `bae mcp` (see `bae-shell`).

mod attrs;
pub mod audit;
pub mod describe;
mod footage;
pub mod http;
mod identity;
mod limits;
pub mod proposal;
pub mod protocol;
pub mod render;
mod server;
mod session;
pub mod timeargs;
pub mod tools;
pub mod track;
mod unknown;
mod workspace;

pub use audit::{AuditEntry, AuditLog, AuditOutcome};
/// Named versions (`bae-sync`'s history of checkpoints) as tool calls see them.
pub use bae_sync::History as NamedVersions;
pub use footage::ReadFootage;
pub use identity::{AgentIdentity, InvalidAgentName, Permission};
pub use limits::EffectLookup;
pub use render::{FrameRenderer, FrameRequest, PlaceholderRenderer, RenderError, RgbaImage};
pub use server::{
    BaeMcpServer, Content, GUIDE_INSTRUCTIONS_EN, GUIDE_INSTRUCTIONS_ZH, InstructionsLang,
    McpOptions, SaveErrorText, ScriptHost, ServeError, Served, ToolResult, instructions, run_stdio,
};
pub use session::{AgentError, AgentSession, ExecOutcome, Step};
pub use track::Analyses;
pub use workspace::{
    BranchJob, Branches, DrawingSelection, HistoryError, Host, HostError, Job, SaveResults,
    Selection, SequenceSelection, SharedWorkspace, UserSide, Workspace, WorkspaceMut,
    agent_registry, load_named_versions, named_versions, reload_named_versions,
};

/// Register this crate's commands (`proposal.accept`, `proposal.reject`).
pub fn register_commands(registry: &mut bae_model::CommandRegistry) {
    proposal::register(registry);
}

#[doc(no_inline)]
pub use bae_model::CommandRegistry;
