//! The import report: what came in, and everything that did not map (for
//! the report dialog, scripts and agents).

use bae_model::ColdSort as _;
use bae_model::PrimPath;
use serde::{Deserialize, Serialize};

/// What [`crate::plan_import`] made, and what it could not.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ImportReport {
    /// The project folder holding everything that was imported.
    pub folder: PrimPath,
    /// The imported comps (new paths).
    pub comps: Vec<PrimPath>,
    /// The imported sequences of an edit (new paths).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sequences: Vec<PrimPath>,
    /// The imported footage, solids and placeholders (new paths).
    pub assets: Vec<PrimPath>,
    pub counts: Counts,
    /// What did not map, by kind and place.
    pub entries: Vec<ReportEntry>,
    /// The footage items whose file may not be as the project last saw it: its
    /// length is not the recorded one, or none was recorded. AE reads those
    /// again once its window is active, and the item takes the file's size.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub changed_footage: Vec<PrimPath>,
    /// It is of an editing application's project (`bae-interop-edit`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub timeline: bool,
}

/// How much was imported.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Counts {
    pub comps: usize,
    pub layers: usize,
    pub keyframes: usize,
    pub expressions: usize,
    pub effects: usize,
    /// Footage files found (at their path or by the manifest).
    pub footage_found: usize,
    /// Footage files not found (imported as missing footage).
    pub footage_missing: usize,
}

/// The kind of a report line, in the dialog's order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EntryKind {
    /// A footage file was not found.
    Footage,
    /// An effect BAE does not have (kept as a placeholder).
    Effect,
    /// A property or value that did not map.
    Property,
    /// Something AE could not export (from the exporter's report).
    Export,
    /// A project setting that differs and was not applied.
    Setting,
}

/// One thing that did not come over as it was in AE.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReportEntry {
    pub kind: EntryKind,
    /// Where: "Comp ▸ Layer ▸ Effect" (display names), or a prim path.
    pub location: String,
    /// What: a matchName, an effect, a setting, a file.
    pub what: String,
    /// What happened to it.
    pub detail: String,
}

/// Section titles, in the report's order (`timeline`: of an editing
/// application's project, not of After Effects').
fn section(kind: EntryKind, timeline: bool) -> &'static str {
    match kind {
        EntryKind::Export if timeline => "Not brought over",
        EntryKind::Footage => "Footage not found",
        EntryKind::Effect => "Effects BAE does not have (kept as placeholders)",
        EntryKind::Property => "Properties and values",
        EntryKind::Export => "Not brought over from After Effects",
        EntryKind::Setting => "Project settings not applied",
    }
}

impl ImportReport {
    pub(crate) fn new(folder: PrimPath) -> Self {
        ImportReport {
            folder,
            comps: Vec::new(),
            sequences: Vec::new(),
            assets: Vec::new(),
            counts: Counts::default(),
            entries: Vec::new(),
            changed_footage: Vec::new(),
            timeline: false,
        }
    }

    /// Adds a line located by display names (`crumbs`).
    pub(crate) fn add(&mut self, kind: EntryKind, crumbs: &[String], what: &str, detail: &str) {
        self.push(kind, crumbs.join(" ▸ "), what.to_owned(), detail.to_owned());
    }

    pub(crate) fn push(&mut self, kind: EntryKind, location: String, what: String, detail: String) {
        self.entries.push(ReportEntry {
            kind,
            location,
            what,
            detail,
        });
    }

    /// By kind, then place; the same line once.
    pub(crate) fn sort(&mut self) {
        self.entries.cold_sort_by(|a, b| {
            (a.kind, &a.location, &a.what).cmp(&(b.kind, &b.location, &b.what))
        });
        self.entries.dedup();
    }

    /// It in words, `tr` in the user's language.
    pub fn text(&self, tr: fn(&str) -> &str) -> String {
        let c = &self.counts;
        // Opened (File ▸ Open Project): the items are at the root, no folder.
        let summary = if self.folder.is_root() {
            "{comps} comps, {layers} layers, {keys} keyframes, {expressions} expressions and {effects} effects opened."
        } else {
            "{comps} comps, {layers} layers, {keys} keyframes, {expressions} expressions and {effects} effects imported into “{folder}”."
        };
        let mut out = tr(summary)
            .replace("{comps}", &c.comps.to_string())
            .replace("{layers}", &c.layers.to_string())
            .replace("{keys}", &c.keyframes.to_string())
            .replace("{expressions}", &c.expressions.to_string())
            .replace("{effects}", &c.effects.to_string())
            .replace("{folder}", self.folder.name());
        if self.is_clean() {
            out.push_str("\n\n");
            out.push_str(tr(if self.timeline {
                "Everything in the project came over."
            } else {
                "Everything in the After Effects project came over."
            }));
            return out;
        }
        for kind in [
            EntryKind::Footage,
            EntryKind::Effect,
            EntryKind::Property,
            EntryKind::Export,
            EntryKind::Setting,
        ] {
            let mut entries = self.of(kind).peekable();
            if entries.peek().is_none() {
                continue;
            }
            out.push_str("\n\n");
            out.push_str(tr(section(kind, self.timeline)));
            for e in entries {
                out.push_str("\n• ");
                if !e.location.is_empty() {
                    out.push_str(&e.location);
                    out.push_str(" — ");
                }
                out.push_str(&e.what);
                out.push_str(": ");
                out.push_str(tr(&e.detail));
            }
        }
        out
    }

    /// Lines of one kind.
    pub fn of(&self, kind: EntryKind) -> impl Iterator<Item = &ReportEntry> {
        self.entries.iter().filter(move |e| e.kind == kind)
    }

    /// Everything came over.
    pub fn is_clean(&self) -> bool {
        self.entries.is_empty()
    }
}
