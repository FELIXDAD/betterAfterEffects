//! The interchange document (`docs/interop/bae-interchange.md` §3): a Prim
//! tree in bae-model's own JSON plus the asset manifest and the exporter's
//! report. Shared by the importer and the exporter.

use bae_model::PrimTree;
use serde::{Deserialize, Serialize};

use crate::Error;

/// `format` of every interchange file.
pub const FORMAT: &str = "bae-interchange";
/// The version this crate writes; it reads every 0.2.x.
pub const FORMAT_VERSION: &str = "0.2.0";
/// The property vocabulary of AE files (matchNames).
pub const PROFILE_AE: &str = "ae";
/// Flicks per second the format uses (the same as `bae_model::Time`).
pub const FLICKS_PER_SECOND: i64 = bae_model::Time::FLICKS_PER_SECOND;

/// A whole interchange file.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Interchange {
    pub format: String,
    pub format_version: String,
    pub profile: String,
    pub generator: Generator,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub host: Option<Host>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exported_at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<Source>,
    pub time: TimeBase,
    /// Trees under the root: `project`, `folders`, `assets`, `comps`.
    pub prims: Vec<PrimTree>,
    #[serde(default)]
    pub assets: Vec<AssetEntry>,
    #[serde(default)]
    pub report: ExportReport,
}

impl Interchange {
    /// An empty AE-profile document (for exporters).
    pub fn new(generator: Generator) -> Self {
        Interchange {
            format: FORMAT.into(),
            format_version: FORMAT_VERSION.into(),
            profile: PROFILE_AE.into(),
            generator,
            host: None,
            exported_at: None,
            source: None,
            time: TimeBase::default(),
            prims: Vec::new(),
            assets: Vec::new(),
            report: ExportReport::default(),
        }
    }

    /// Reads and checks a file's bytes (UTF-8, a BOM is tolerated).
    pub fn from_slice(bytes: &[u8]) -> Result<Self, Error> {
        let bytes = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes);
        // `from_str`, as bae-model reads attributes: the deserializers of the
        // model types are shared instead of built a second time for another
        // reader (release size).
        let text =
            std::str::from_utf8(bytes).map_err(|e| Error::Format(format!("not UTF-8: {e}")))?;
        // Check the header first: a wrong file gets a clear message, not a
        // serde error about some field deep inside.
        let head: Header = serde_json::from_str(text)
            .map_err(|e| Error::Format(format!("not JSON or no header: {e}")))?;
        if head.format.as_deref() != Some(FORMAT) {
            return Err(Error::Format(format!(
                "`format` is {:?}, expected \"{FORMAT}\"",
                head.format.unwrap_or_default()
            )));
        }
        let version = head.format_version.unwrap_or_default();
        if !version.starts_with("0.2.") {
            return Err(Error::Version(version));
        }
        let doc: Interchange =
            serde_json::from_str(text).map_err(|e| Error::Format(e.to_string()))?;
        if doc.profile != PROFILE_AE {
            return Err(Error::Format(format!(
                "profile {:?} (only \"{PROFILE_AE}\" files can be imported)",
                doc.profile
            )));
        }
        if doc.time.flicks_per_second != FLICKS_PER_SECOND {
            return Err(Error::Format(format!(
                "time unit of {} per second (expected {FLICKS_PER_SECOND} flicks)",
                doc.time.flicks_per_second
            )));
        }
        if doc.time.key_time_base != "comp" {
            return Err(Error::Format(format!(
                "key times based on {:?} (expected \"comp\")",
                doc.time.key_time_base
            )));
        }
        Ok(doc)
    }

    /// Reads a file.
    pub fn read(path: &std::path::Path) -> Result<Self, Error> {
        let bytes = std::fs::read(path).map_err(|source| Error::Io {
            path: path.to_owned(),
            source,
        })?;
        Self::from_slice(&bytes)
    }

    /// The JSON text (indented when `pretty`).
    pub fn to_json(&self, pretty: bool) -> String {
        let text = if pretty {
            serde_json::to_string_pretty(self)
        } else {
            serde_json::to_string(self)
        };
        text.expect("interchange documents always serialize")
    }

    /// The top-level tree named `name` (`project`, `folders`, `assets`, `comps`).
    pub fn root(&self, name: &str) -> Option<&PrimTree> {
        self.prims.iter().find(|p| p.name == name)
    }
}

#[derive(Deserialize)]
struct Header {
    format: Option<String>,
    format_version: Option<String>,
}

/// What wrote the file.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Generator {
    pub name: String,
    pub version: String,
}

/// The application the file came from (AE: `app.version` and so on).
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Host {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub app: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub build: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub os: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub language: Option<String>,
}

/// The project the file was exported from.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Source {
    /// Absolute path of the .aep, `/`-separated.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project_path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project_name: Option<String>,
}

/// `time` (§4.2): always flicks, key times in comp time.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct TimeBase {
    pub unit: String,
    pub flicks_per_second: i64,
    pub key_time_base: String,
}

impl Default for TimeBase {
    fn default() -> Self {
        TimeBase {
            unit: "flicks".into(),
            flicks_per_second: FLICKS_PER_SECOND,
            key_time_base: "comp".into(),
        }
    }
}

/// One file-based asset of the manifest (§8).
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct AssetEntry {
    /// The `/assets/...` prim.
    pub prim: String,
    /// Original absolute path, `/`-separated (`C:/...` on Windows).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path_absolute: Option<String>,
    /// Relative to the interchange file's folder.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path_relative: Option<String>,
    /// Relative to the original .aep's folder.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub aep_relative: Option<String>,
    #[serde(default)]
    pub missing: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub modified: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sequence: Option<SequenceInfo>,
    /// Where "collect assets" copied the file(s), relative to the interchange file.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub collected: Option<Collected>,
}

/// An image sequence: its first frame's file name and how many frames were found.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct SequenceInfo {
    pub first: String,
    #[serde(default)]
    pub count: u64,
}

/// One collected file, or a sequence's files.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Collected {
    File(String),
    Files(Vec<String>),
}

impl Collected {
    /// The (first) collected file.
    pub fn first(&self) -> Option<&str> {
        match self {
            Collected::File(f) => Some(f),
            Collected::Files(f) => f.first().map(String::as_str),
        }
    }
}

/// The exporter's report (§9).
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct ExportReport {
    #[serde(default)]
    pub warnings: Vec<ReportItem>,
    #[serde(default)]
    pub unsupported: Vec<ReportItem>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stats: Option<serde_json::Value>,
}

/// One report line: `code` (e.g. `gradient_colors`), where, and why.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ReportItem {
    pub code: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub attr: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub match_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
}
