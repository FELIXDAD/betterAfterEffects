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
//!
//! The format: `docs/interop/bae-interchange.md`. No GPU, window or platform
//! dependencies.

mod error;
pub mod format;
pub mod mapping;
pub mod names;
pub mod time;

pub use error::Error;
pub use format::{AssetEntry, ExportReport, Interchange, ReportItem};

/// File extension of interchange files (`<project>.bae-interchange.json`).
pub const EXTENSION: &str = "json";
/// The suffix the AE export script gives its files.
pub const FILE_SUFFIX: &str = ".bae-interchange.json";
