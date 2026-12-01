//! After Effects interchange (workstream 15): the bae-interchange format that
//! `bridges/ae/bae-export.jsx` writes in AE, read into a BAE project and
//! written back.
//!
//! ```text
//! AE ──bae-export.jsx──► interchange JSON ──import──► commands ──► Stage (one undo step)
//! Stage ──export──► interchange JSON ──bae-import.jsx──► AE
//! ```
//!
//! - [`format`]: the document (header, Prim trees in bae-model JSON, asset
//!   manifest, the exporter's report).
//! - [`names`]: the reversible `ae:` attribute names (AE matchName paths).
//! - [`mapping`]: AE properties and settings ↔ BAE attributes, one table for
//!   both directions.
//! - [`time`]: AE's decimal NTSC rates and comp ↔ layer key times.
//! - [`plan_import`] / [`ImportAe`] (`ae.import`): a file into the open
//!   project as one undo step, with an [`ImportReport`] of what did not map.
//! - [`export`] / [`jsx`]: a project back into the format, and the AE script
//!   that rebuilds it in AE (File ▸ Export ▸ AE Script).
//!
//! The format: `docs/interop/bae-interchange.md`. No GPU, window or platform
//! dependencies.

mod command;
mod error;
pub mod export;
pub mod format;
mod import;
pub mod jsx;
pub mod mapping;
pub mod names;
mod relink;
mod report;
pub mod time;

pub use command::{Effects, ImportAe, ImportAeParams, register_commands};
pub use error::Error;
pub use format::{AssetEntry, ExportReport, Interchange, ReportItem};
pub use import::{
    COMPARED_SETTINGS, EffectLookup, ImportOptions, ImportPlan, plan_import, preview_import,
};
pub use report::{Counts, EntryKind, ImportReport, ReportEntry};

/// File extension of interchange files (`<project>.bae-interchange.json`).
pub const EXTENSION: &str = "json";
/// The suffix the AE export script gives its files.
pub const FILE_SUFFIX: &str = ".bae-interchange.json";
