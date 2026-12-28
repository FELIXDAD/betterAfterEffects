//! BAE project data model (ARCHITECTURE §4).
//!
//! - [`Stage`]: an open project — a stack of [`Sublayer`]s composed strongest-first.
//! - [`Sublayer`]: one set of opinions ("工程层"), stored in a Loro CRDT document.
//! - [`PrimPath`], [`PrimType`], [`PrimSpec`], [`AttrSpec`], [`Keyframe`], [`Value`],
//!   [`Time`] (integer flicks).
//! - Every edit is an [`Op`]; [`Command`]s run in a [`Transaction`] and are registered
//!   in the [`CommandRegistry`]. Undo/redo is per author. Every commit emits a
//!   [`StageEvent`].
//!
//! This crate has no GPU, window or platform dependencies.

pub mod art_layer;
pub mod artwork;
pub mod asset;
mod attr;
mod attr_map;
pub mod cache_memory;
mod child_order;
mod cold_sort;
mod command;
pub mod commands;
pub mod compose;
pub mod data;
pub mod document;
pub mod durable;
pub mod effect;
mod error;
pub mod essential;
mod event;
pub mod gradient;
mod ids;
mod json;
mod kept;
pub mod layer_styles;
pub mod limits;
pub mod making;
mod op;
pub mod outline;
mod parts;
mod path;
pub mod pieces;
mod prim;
pub mod project;
pub mod proposal_meta;
pub mod psd;
pub mod schema;
mod snapshot;
mod stage;
pub mod stroke;
mod sublayer;
mod text;
pub mod tiles;
mod time;
mod value;

pub use asset::{AssetFile, AssetResolver, PathMapping, Resolution};
pub use attr::{AttrSpec, Ease, Expression, Interpolation, Keyframe, KeyframeFlags};
pub use attr_map::{AttrMap, AttrName};
pub use child_order::Place;
pub use cold_sort::ColdSort;
pub use command::{
    BY_ITSELF, Command, CommandError, CommandInfo, CommandOutput, CommandRegistry, DynCommand,
    PREVIEW, ParamsSchema, UNDO_GROUP, schema_in, take_by_itself, take_preview, take_undo_group,
};
pub use compose::{Opinion, PrimView};
pub use effect::{
    EffectDef, EffectParamDef, EffectRegistry, EffectStatus, ParamFlags, ParamKind, PluginRef,
};
pub use error::{ModelError, Result, validate_attr_name};
pub use event::{Change, EditNote, EventOrigin, StageEvent};
pub use ids::{AuthorId, InvalidId, SublayerId, file_key, is_windows_device_name};
pub use json::read_json;
pub use op::{Edit, Op, PiecesChange};
pub use outline::Outline;
pub use parts::{UpdateParts, small_blocks, snapshot_as_update};
pub use path::{PathError, PrimPath, validate_name};
pub use prim::{LayerKind, PrimSpec, PrimTree, PrimType, Reference, SoloGroup, Specifier};
pub use project::{
    BaezAsset, OpenOptions, Project, ProjectContents, ProjectError, ProjectManifest, SideDocs,
    WriteJob, export_flattened_json, export_prim_json, export_sublayer_json, extract_baez,
};
pub use snapshot::StageSnapshot;
pub use stage::{
    AE_ID, DEFAULT_UNDO_LIMIT, OwnStep, Stage, SubscriptionId, Transaction, UndoGroup,
    editable_on_locked_layer,
};
pub use sublayer::{Sublayer, SublayerMirror, copy_in_steps, export_in_steps};
pub use text::{
    AnchorGrouping, AutoKern, BaselineDirection, BaselineOption, BoxAlign, DigitSet, FillAndStroke,
    FirstBaseline, LineOrientation, ParagraphStyle, StyleRun, TextBox, TextDocument, TextJoin,
    TextReplacement, TextStyle,
};
pub use tiles::{BlockName, TileFormat, Tiles};
pub use time::{FrameRate, Time, TimeRange};
pub use value::{BezierPath, Bytes, FeatherPoint, Value, ValueType, base64_bytes, drawable};

/// Re-exported for `bae-sync` (version vectors, export modes).
pub use loro;
