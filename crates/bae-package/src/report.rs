//! Packaging reports: what was packed, what is missing, sizes.
//!
//! Reports are plain data (JSON for agents and logs); the UI formats and
//! localizes them.

use bae_model::{PrimPath, Time};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::collect::AssetKind;

/// What produced the report.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ReportKind {
    /// Dry run: what packing would do.
    Scan,
    /// A `.baez` was written.
    Baez,
    /// A project folder was written ("collect files").
    Folder,
}

/// What happened to one asset.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum AssetStatus {
    /// Its files are in the package (for a scan: would be).
    Packed,
    /// The file could not be found; the reference is left as it was.
    Missing,
    /// Not used by any comp in scope and unused assets were excluded; the
    /// reference is left as it was.
    Excluded,
    /// No file to pack (solid, placeholder).
    NoFile,
}

/// One asset in a report.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct AssetReport {
    pub path: PrimPath,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    pub kind: AssetKind,
    /// Referenced by something in scope.
    pub used: bool,
    pub status: AssetStatus,
    /// The original reference (`file:original`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub original: Option<String>,
    /// Where the file was found (disk path, or `<package>!/<entry>`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    /// The asset's new `file:relative` in the package (`assets/…`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub packaged_as: Option<String>,
    /// Files (a sequence has one per frame).
    pub files: u64,
    /// Bytes of those files.
    pub bytes: u64,
    /// Packed as the part the project uses (video trimming).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trim: Option<TrimReport>,
}

/// A trimmed movie or image sequence.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct TrimReport {
    /// Footage time of the packed clip's first frame (the asset's
    /// `file:trim_start`). In a scan of a movie: the start of the range that
    /// would be kept, before widening to keyframes.
    pub start: Time,
    /// Footage time where the packed clip ends.
    pub end: Time,
    /// Compressed samples were copied (`true`) or re-encoded; `None` in a scan
    /// of a movie (the trimmer decides when it writes).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub passthrough: Option<bool>,
    /// Bytes of the untrimmed file(s).
    pub source_bytes: u64,
}

/// What happened to a font.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum FontStatus {
    /// Its file is in the package's `fonts/` folder.
    Embedded,
    /// Recorded by name only (fonts are not packed, or there is no way to
    /// find font files here); the receiver needs it installed.
    #[default]
    Recorded,
    /// Its license does not allow embedding (or it has no `OS/2` table).
    NotEmbeddable,
    /// A font of the operating system: not packed.
    System,
    /// Not installed here: text using it shows in a substitute font.
    Missing,
}

/// A font in a report.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct FontReport {
    /// PostScript name.
    pub name: String,
    /// Text layers using it.
    pub users: Vec<PrimPath>,
    /// Font file packed (`status` is [`FontStatus::Embedded`]).
    pub embedded: bool,
    #[serde(default)]
    pub status: FontStatus,
    /// The license, when the file was looked at.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub embedding: Option<crate::fonts::Embedding>,
    /// The font file in the package (`fonts/…`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub packaged_as: Option<String>,
}

/// Totals.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct PackageStats {
    /// Asset prims in the project.
    pub assets: usize,
    pub packed: usize,
    pub missing: usize,
    pub excluded: usize,
    /// Distinct files packed (assets sharing a file count it once).
    pub files: u64,
    /// Bytes of those files.
    pub asset_bytes: u64,
    /// What those files are expected to come to once the movies are trimmed:
    /// for a scan, which cuts nothing, an estimate from the part of each
    /// movie that is used.
    #[serde(default)]
    pub expected_bytes: u64,
    /// Project data (manifest and sublayer snapshots), uncompressed.
    pub project_bytes: u64,
    /// Size of the written `.baez`, or of everything written into the folder.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output_bytes: Option<u64>,
    /// Assets packed trimmed.
    #[serde(default)]
    pub trimmed: usize,
    /// What `asset_bytes` would be without trimming.
    #[serde(default)]
    pub untrimmed_bytes: u64,
}

/// The result of scanning, packing or collecting a project.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct PackageReport {
    pub kind: ReportKind,
    /// The written `.baez` or folder (`/`-separated).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output: Option<String>,
    /// Every asset prim, in project order.
    pub assets: Vec<AssetReport>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fonts: Vec<FontReport>,
    /// Other projects referenced (`Reference::project`); not packed, so these
    /// references break unless the receiver has the projects too.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub external_projects: Vec<String>,
    /// Things the user should know (stable English sentences; the UI shows them
    /// as-is or maps them by `code`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub warnings: Vec<Warning>,
    pub stats: PackageStats,
}

impl PackageReport {
    /// Assets whose file could not be found.
    pub fn missing(&self) -> impl Iterator<Item = &AssetReport> {
        self.assets
            .iter()
            .filter(|a| a.status == AssetStatus::Missing)
    }

    /// Fonts not installed here.
    pub fn missing_fonts(&self) -> impl Iterator<Item = &FontReport> {
        self.fonts
            .iter()
            .filter(|f| f.status == FontStatus::Missing)
    }

    pub fn asset(&self, path: &PrimPath) -> Option<&AssetReport> {
        self.assets.iter().find(|a| &a.path == path)
    }

    /// Whether the package is complete: nothing missing, nothing outside it.
    pub fn is_self_contained(&self) -> bool {
        let lacks = [WarningCode::MissingPixels, WarningCode::MissingOriginals];
        let pixels = (self.warnings.iter()).all(|w| !lacks.contains(&w.code));
        self.stats.missing == 0
            && self.stats.excluded == 0
            && self.external_projects.is_empty()
            && pixels
    }
}

/// A warning with a stable code (for i18n in the UI) and an English message.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Warning {
    pub code: WarningCode,
    pub message: String,
}

/// Warning codes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum WarningCode {
    /// Some asset files are missing.
    MissingAssets,
    /// Fonts are recorded by name only, or some could not be packed (license,
    /// system fonts).
    FontsNotEmbedded,
    /// Fonts the project uses are not installed here.
    MissingFonts,
    /// Other projects are referenced and not packed.
    ExternalProjects,
    /// Some movies cannot be trimmed here (no trimmer for the format or
    /// platform); they were packed whole.
    TrimNotAvailable,
    /// Trimming a movie failed; it was packed whole.
    TrimFailed,
    /// The trimmed copy of a movie was not smaller than the file (a short
    /// or lightly compressed movie re-encoded, or keyframes far apart); the
    /// file was packed whole.
    TrimNotSmaller,
    /// Pixels of photo documents are nowhere to be found, or damaged.
    MissingPixels,
    /// Files that documents were opened from (`.psd`, `.ai`) are nowhere to be found.
    MissingOriginals,
}

impl Warning {
    pub(crate) fn new(code: WarningCode, message: impl Into<String>) -> Self {
        Warning {
            code,
            message: message.into(),
        }
    }
}
