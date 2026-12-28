//! Commands and the command registry (ARCHITECTURE §2 rule 1, §4.5).
//!
//! A command has an ID, a description and a JSON Schema for its parameters, and runs
//! inside a [`Transaction`] so it is one undo step. `bae-agent` exposes the registry
//! as MCP tools; menus and shortcuts bind to command IDs.

use std::borrow::Cow;
use std::sync::{Arc, OnceLock};

use indexmap::IndexMap;
use schemars::{JsonSchema, Schema, SchemaGenerator};
use serde::Serialize;
use serde::de::DeserializeOwned;

use crate::error::ModelError;
use crate::event::StageEvent;
use crate::ids::AuthorId;
use crate::stage::{Stage, Transaction};

mod schemas;
#[doc(hidden)]
pub use schemas::schema_in;

/// A statically typed command.
///
/// Parameter doc comments become descriptions in the generated JSON Schema, which is
/// what agents read: document every field.
pub trait Command: Send + Sync + 'static {
    type Params: DeserializeOwned + JsonSchema;
    type Output: Serialize;

    /// Stable ID, `<domain>.<verb>`, e.g. `prim.create`.
    const ID: &'static str;
    /// Short English title (UI strings are localized by the UI via the ID).
    const TITLE: &'static str;
    /// What it does, for agents and the command palette.
    const DESCRIPTION: &'static str;
    /// Takes paths of files, which a script may not name. (Not that it reads
    /// the file of footage the project has.)
    const FILESYSTEM: bool = false;

    fn run(
        &self,
        tx: &mut Transaction<'_>,
        params: Self::Params,
    ) -> Result<Self::Output, CommandError>;
}

/// Type-erased command, implemented for every [`Command`] and directly by plugins.
pub trait DynCommand: Send + Sync {
    fn info(&self) -> &CommandInfo;
    /// Whether invocation requires authority over files outside the project model.
    fn requires_filesystem(&self) -> bool {
        false
    }
    fn run_json(
        &self,
        tx: &mut Transaction<'_>,
        params: serde_json::Value,
    ) -> Result<serde_json::Value, CommandError>;
}

/// Command metadata (exported to MCP tool definitions).
#[derive(Clone, Debug, Serialize)]
pub struct CommandInfo {
    pub id: String,
    pub title: String,
    pub description: String,
    /// JSON Schema of the parameters object.
    pub params_schema: ParamsSchema,
    /// Plugin ID for plugin commands; `None` for built-in and app-module commands.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub owner: Option<String>,
}

/// The JSON Schema of a command's parameters (reads as a [`serde_json::Value`]), made when
/// somebody first asks: only agents and scripts do, and there are two hundred commands to
/// register at every start.
///
/// A debug build makes it from the parameters' type. What makes them all is 0.7 MiB of code,
/// so a release build has them as text ([`schemas`]), and a test (`command_schemas` of
/// `bae-agent`) that the text says what the types do.
#[derive(Clone)]
pub struct ParamsSchema {
    value: OnceLock<serde_json::Value>,
    id: &'static str,
    of: Option<Maker>,
}

/// What makes the schema of a type: its name, and the schema itself.
type Maker = (
    fn() -> Cow<'static, str>,
    fn(&mut SchemaGenerator) -> Schema,
);

impl ParamsSchema {
    /// Of the command, or the tool of `bae-agent`, `id`, which takes a `T`.
    pub fn of<T: JsonSchema>(id: &'static str) -> Self {
        Self {
            value: OnceLock::new(),
            id,
            of: cfg!(debug_assertions).then_some((T::schema_name, T::json_schema)),
        }
    }
}

impl From<serde_json::Value> for ParamsSchema {
    fn from(value: serde_json::Value) -> Self {
        Self {
            value: OnceLock::from(value),
            id: "",
            of: None,
        }
    }
}

impl std::ops::Deref for ParamsSchema {
    type Target = serde_json::Value;

    fn deref(&self) -> &serde_json::Value {
        self.value.get_or_init(|| match self.of {
            // (Said here too, so that nothing of `schemars` is left in a release build.)
            Some((name, of)) if cfg!(debug_assertions) => {
                serde_json::to_value(root_schema(name, of)).expect("schema serializes")
            }
            _ => schemas::given(self.id),
        })
    }
}

impl std::fmt::Debug for ParamsSchema {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        (**self).fmt(f)
    }
}

impl Serialize for ParamsSchema {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        (**self).serialize(serializer)
    }
}

#[derive(Debug, thiserror::Error)]
pub enum CommandError {
    #[error("unknown command {0}")]
    Unknown(String),
    #[error("command {0} is already registered")]
    Duplicate(String),
    #[error("invalid parameters for {command}: {message}")]
    InvalidParams { command: String, message: String },
    #[error(transparent)]
    Model(#[from] ModelError),
    #[error("{0}")]
    Failed(String),
}

/// Result of [`CommandRegistry::execute`].
#[derive(Clone, Debug)]
pub struct CommandOutput {
    pub output: serde_json::Value,
    pub event: StageEvent,
}

struct Typed<C: Command> {
    cmd: C,
    info: CommandInfo,
}

impl<C: Command> DynCommand for Typed<C> {
    fn info(&self) -> &CommandInfo {
        &self.info
    }

    fn requires_filesystem(&self) -> bool {
        C::FILESYSTEM
    }

    fn run_json(
        &self,
        tx: &mut Transaction<'_>,
        params: serde_json::Value,
    ) -> Result<serde_json::Value, CommandError> {
        let params: C::Params =
            serde_json::from_value(params).map_err(|e| CommandError::InvalidParams {
                command: C::ID.to_owned(),
                message: e.to_string(),
            })?;
        let out = self.cmd.run(tx, params)?;
        serde_json::to_value(out).map_err(|e| CommandError::Failed(e.to_string()))
    }
}

/// What [`CommandRegistry::register_owned`] does for every command alike, compiled once and
/// not for each of them.
#[inline(never)]
fn command_info(
    [id, title, description]: [&str; 3],
    params_schema: ParamsSchema,
    owner: Option<&str>,
) -> CommandInfo {
    CommandInfo {
        id: id.to_owned(),
        title: title.to_owned(),
        description: description.to_owned(),
        params_schema,
        owner: owner.map(str::to_owned),
    }
}

/// `schemars::schema_for!` a type that has these as its [`JsonSchema`].
#[inline(never)]
fn root_schema(name: fn() -> Cow<'static, str>, of: fn(&mut SchemaGenerator) -> Schema) -> Schema {
    let mut generator = SchemaGenerator::default();
    let mut schema = of(&mut generator);
    let object = schema.ensure_object();
    object.entry("title").or_insert_with(|| name().into());
    if let Some(meta) = generator.settings().meta_schema.as_deref() {
        object.insert("$schema".to_owned(), meta.into());
    }
    let definitions = generator.take_definitions(false);
    if !definitions.is_empty() {
        object.insert("$defs".to_owned(), definitions.into());
    }
    for transform in generator.transforms_mut() {
        transform.transform(&mut schema);
    }
    schema
}

/// All registered commands, in registration order.
#[derive(Default)]
pub struct CommandRegistry {
    commands: IndexMap<String, Arc<dyn DynCommand>>,
}

impl std::fmt::Debug for CommandRegistry {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_list().entries(self.commands.keys()).finish()
    }
}

impl CommandRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    /// A registry with the built-in model commands ([`crate::commands`]).
    pub fn with_builtins() -> Self {
        let mut r = Self::new();
        crate::commands::register_builtins(&mut r);
        r
    }

    pub fn register<C: Command>(&mut self, cmd: C) -> Result<(), CommandError> {
        self.register_owned(cmd, None)
    }

    /// Register a typed command on behalf of a plugin.
    pub fn register_owned<C: Command>(
        &mut self,
        cmd: C,
        owner: Option<&str>,
    ) -> Result<(), CommandError> {
        let text = [C::ID, C::TITLE, C::DESCRIPTION];
        let info = command_info(text, ParamsSchema::of::<C::Params>(C::ID), owner);
        self.register_dyn(Arc::new(Typed { cmd, info }))
    }

    pub fn register_dyn(&mut self, cmd: Arc<dyn DynCommand>) -> Result<(), CommandError> {
        let id = cmd.info().id.clone();
        if self.commands.contains_key(&id) {
            return Err(CommandError::Duplicate(id));
        }
        self.commands.insert(id, cmd);
        Ok(())
    }

    /// Remove every command a plugin registered; returns how many.
    pub fn unregister_owner(&mut self, owner: &str) -> usize {
        let before = self.commands.len();
        self.commands
            .retain(|_, c| c.info().owner.as_deref() != Some(owner));
        before - self.commands.len()
    }

    pub fn get(&self, id: &str) -> Option<&Arc<dyn DynCommand>> {
        self.commands.get(id)
    }

    pub fn infos(&self) -> impl Iterator<Item = &CommandInfo> {
        self.commands.values().map(|c| c.info())
    }

    pub fn len(&self) -> usize {
        self.commands.len()
    }

    pub fn is_empty(&self) -> bool {
        self.commands.is_empty()
    }

    /// Run a command as one undo step by `author`, writing to the stage's edit
    /// target (a step of the group in [`UNDO_GROUP`] when `params` name one).
    pub fn execute(
        &self,
        stage: &mut Stage,
        author: &AuthorId,
        id: &str,
        mut params: serde_json::Value,
    ) -> Result<CommandOutput, CommandError> {
        let cmd = self
            .commands
            .get(id)
            .ok_or_else(|| CommandError::Unknown(id.to_owned()))?;
        if take_preview(&mut params) {
            let (output, event) =
                stage.preview(author, &|_| true, |tx| cmd.run_json(tx, params))?;
            return Ok(CommandOutput { output, event });
        }
        let system = AuthorId::system();
        let author = if take_by_itself(&mut params) {
            &system
        } else {
            author
        };
        let label = cmd.info().title.clone();
        let group = take_undo_group(&mut params);
        let (output, event) = stage.transact(author, &label, |tx| {
            if let Some(group) = group {
                tx.join_undo_group(group);
            }
            cmd.run_json(tx, params)
        })?;
        Ok(CommandOutput { output, event })
    }
}

/// The parameter that makes a command run part of an undo group
/// ([`crate::UndoGroup`], a number): the commands of a dialog's OK are one
/// step. Not a parameter of the command itself.
pub const UNDO_GROUP: &str = "undo_group";

/// Removes [`UNDO_GROUP`] from `params`; the group it names, if any.
pub fn take_undo_group(params: &mut serde_json::Value) -> Option<crate::UndoGroup> {
    let value = params.as_object_mut()?.remove(UNDO_GROUP)?;
    serde_json::from_value(value).ok()
}

/// The parameter (`true`) of a command BAE runs by itself (footage of an After
/// Effects project that changed since it was saved): it is no undo step or
/// History entry of the user's, and a project without unsaved changes stays
/// so. Not a parameter of the command itself.
pub const BY_ITSELF: &str = "by_itself";

/// Removes [`BY_ITSELF`] from `params`; whether BAE runs the command itself.
pub fn take_by_itself(params: &mut serde_json::Value) -> bool {
    params
        .as_object_mut()
        .and_then(|p| p.remove(BY_ITSELF))
        .is_some_and(|v| v == true)
}

/// The parameter (`true`) that makes a command run as a preview
/// ([`Stage::preview`]): a dialog shows its values while it is open. Not a
/// parameter of the command itself.
pub const PREVIEW: &str = "live_preview";

/// Removes [`PREVIEW`] from `params`; whether it asks for a preview.
pub fn take_preview(params: &mut serde_json::Value) -> bool {
    params
        .as_object_mut()
        .and_then(|p| p.remove(PREVIEW))
        .is_some_and(|v| v == true)
}
