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
//! - [`mogrt`]: the project in a Motion Graphics template, unpacked to open.
//! - [`export`] / [`jsx`]: a project back into the format, and the AE script
//!   that rebuilds it in AE (File ▸ Export ▸ AE Script).
//!
//! The format: `docs/interop/bae-interchange.md`. No GPU, window or platform
//! dependencies.

mod ae_styles;
pub mod aep;
mod aep_text;
mod command;
mod disk;
mod error;
pub mod export;
pub mod format;
mod import;
pub mod jsx;
pub mod lottie;
pub mod mapping;
pub mod mogrt;
pub mod names;
mod relink;
mod report;
pub mod time;

pub use aep::{base64, color_profile, illustrator_text_data};
pub use aep_text::{IllustratorText, TextOnPath, Unread, font_on_axes, illustrator_texts};
pub use command::{Effects, ImportAe, ImportAeParams, register_commands};
pub use error::Error;
pub use format::{AssetEntry, ExportReport, Interchange, ReportItem};
pub use import::{
    COMPARED_SETTINGS, EffectLookup, ImportOptions, ImportPlan, carried_definition,
    is_empty_project, open_document_into, open_project_into, param_value, plan_import,
    preview_import, sanitize as prim_name,
};
pub use report::{Counts, EntryKind, ImportReport, ReportEntry};

/// Reads an After Effects project (`.aep`) or an interchange file the export
/// script wrote, by content.
pub fn read_project(path: &std::path::Path) -> Result<Interchange, Error> {
    let bytes = std::fs::read(path).map_err(|source| Error::Io {
        path: path.to_owned(),
        source,
    })?;
    read_project_bytes(path, &bytes)
}

/// Decode the exact bytes retained by the file-open worker.
pub fn read_project_bytes(path: &std::path::Path, bytes: &[u8]) -> Result<Interchange, Error> {
    if aep::is_aep(bytes) {
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        return aep::read_aep(bytes, &name);
    }
    Interchange::from_slice(bytes)
}

/// Whether File ▸ Import should hand `path` to the AE importer: an `.aep`, or
/// a file the export script wrote (`*.bae-interchange.json`).
pub fn is_project_file(path: &std::path::Path) -> bool {
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    name.ends_with(".aep") || name.ends_with(FILE_SUFFIX)
}

/// File extension of AE project files, read directly.
pub const AEP_EXTENSION: &str = "aep";

/// File extension of interchange files (`<project>.bae-interchange.json`).
pub const EXTENSION: &str = "json";
/// The suffix the AE export script gives its files.
pub const FILE_SUFFIX: &str = ".bae-interchange.json";
