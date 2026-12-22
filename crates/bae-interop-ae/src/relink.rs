//! Finding footage files from the manifest (`docs/interop/bae-interchange.md`
//! §8) in After Effects' order: the collected copy, then the absolute path AE
//! recorded (a Windows share also as its macOS mount, `/Volumes/<share>`),
//! then relative paths (to the interchange file, to the original .aep, and
//! the recorded path's last folders under the project's folder or the
//! folders above it, AE's "relative to the project" when a project moved
//! with its footage), then the file name near the project.

use std::cell::OnceCell;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use bae_model::asset::AssetFile;
use bae_model::{AttrSpec, PrimPath, PrimTree, Value};

use crate::format::{AssetEntry, Interchange};
use crate::report::{EntryKind, ImportReport};

const RELATIVE: &str = "file:relative";
const ORIGINAL: &str = "file:original";
const SIZE: &str = "file:size";
const MTIME: &str = "file:mtime";

/// How deep and how wide the search by file name looks.
const SEARCH_DEPTH: usize = 3;
const SEARCH_ENTRIES: usize = 5000;

/// Shared by every asset in one import. Build the bounded name index only
/// when recorded and project-relative paths have failed.
pub(crate) struct ProjectSearch<'a> {
    base: &'a Path,
    duplicates: HashSet<String>,
    names: OnceCell<HashMap<String, Vec<PathBuf>>>,
}

impl<'a> ProjectSearch<'a> {
    pub(crate) fn new(base: &'a Path, doc: &Interchange) -> Self {
        Self {
            base,
            duplicates: duplicate_names(doc),
            names: OnceCell::new(),
        }
    }

    fn by_name(&self, name: &str, size: Option<u64>) -> Option<PathBuf> {
        let paths = self
            .names
            .get_or_init(|| index_names(self.base).unwrap_or_default());
        let mut hits = paths.get(name)?.iter().filter(|p| {
            p.metadata()
                .is_ok_and(|m| m.is_file() && size.is_none_or(|s| m.len() == s))
        });
        let first = hits.next()?;
        hits.next().is_none().then(|| first.clone())
    }
}

/// Ambiguous source names must never be recovered by basename on initial open.
fn duplicate_names(doc: &Interchange) -> HashSet<String> {
    let mut originals = HashMap::<String, HashSet<String>>::new();
    let trees = doc
        .root("assets")
        .into_iter()
        .flat_map(|root| &root.children)
        .filter_map(|t| string(t, ORIGINAL));
    for path in trees.chain(
        doc.assets
            .iter()
            .filter_map(|entry| entry.path_absolute.clone()),
    ) {
        originals
            .entry(file_name(&path).to_ascii_lowercase())
            .or_default()
            .insert(path.replace('\\', "/"));
    }
    originals
        .into_iter()
        .filter(|(_, paths)| paths.len() > 1)
        .map(|(name, _)| name)
        .collect()
}

/// Points the asset `t` (at `old` in the file) at its file, if it has one.
/// Whether that may be another file by now ([`ImportReport::changed_footage`]).
pub(crate) fn relink(
    t: &mut PrimTree,
    old: &PrimPath,
    doc: &Interchange,
    search: &ProjectSearch<'_>,
    project_dir: Option<&Path>,
    report: &mut ImportReport,
) -> bool {
    let kind = string(t, "kind").unwrap_or_default();
    if !matches!(kind.as_str(), "footage" | "sequence") {
        return false;
    }
    let entry = doc.assets.iter().find(|e| e.prim == old.as_str());
    let original = string(t, ORIGINAL).or_else(|| entry.and_then(|e| e.path_absolute.clone()));
    let Some(original) = original else {
        return false;
    };
    let seen = [SIZE, MTIME].map(|a| t.spec.attrs.get(a).cloned());
    let size = entry.and_then(|e| e.size);
    let unique_name = !search
        .duplicates
        .contains(&file_name(&original).to_ascii_lowercase());
    let found = candidates(t, entry, doc, search.base, &original)
        .into_iter()
        .find(|p| p.is_file())
        .or_else(|| {
            if !unique_name {
                return None;
            }
            let mut moved = moved_with_project(&original, search.base)
                .into_iter()
                .filter(|p| {
                    p.metadata()
                        .is_ok_and(|m| m.is_file() && size.is_none_or(|s| m.len() == s))
                });
            match moved.next() {
                Some(path) => moved.next().is_none().then_some(path),
                None => search.by_name(file_name(&original), size),
            }
        });
    match found.and_then(|p| AssetFile::from_path(&p, project_dir, false).ok()) {
        Some(file) => {
            for op in file.to_ops(&PrimPath::root()) {
                if let bae_model::Op::SetValue { attr, value, .. } = op {
                    match value {
                        Some(v) => {
                            t.spec.attrs.insert(attr, AttrSpec::with_value(v));
                        }
                        None => {
                            t.spec.attrs.remove(&attr);
                        }
                    }
                }
            }
            report.counts.footage_found += 1;
            // A file of another length is another file: the item keeps what the
            // project knew of it, so that it is found changed and read again
            // (as AE does, which reloads no sequences by itself). Its time
            // alone also changes when it is copied.
            let recorded = match seen[0].as_ref().and_then(|a| a.value.as_ref()) {
                Some(Value::Int(length)) => Some(*length),
                _ => None,
            };
            let length = size.and_then(|s| i64::try_from(s).ok()).or(recorded);
            let changed = kind == "footage" && length != i64::try_from(file.size).ok();
            if changed && let Some(length) = length {
                let length = AttrSpec::with_value(Value::Int(length));
                t.spec.attrs.insert(SIZE.into(), length);
                match &seen[1] {
                    Some(time) => t.spec.attrs.insert(MTIME.into(), time.clone()),
                    None => t.spec.attrs.remove(MTIME),
                };
            }
            changed
        }
        None => {
            // Not where it was for whoever made the project.
            t.spec.attrs.insert(
                ORIGINAL.into(),
                AttrSpec::with_value(Value::String(bae_model::asset::named(&original))),
            );
            if let Some(size) = size.and_then(|s| i64::try_from(s).ok()) {
                t.spec
                    .attrs
                    .insert("file:size".into(), AttrSpec::with_value(Value::Int(size)));
            }
            // Relative to the interchange file, which is not the project.
            t.spec.attrs.remove(RELATIVE);
            t.spec.attrs.insert(
                ORIGINAL.into(),
                AttrSpec::with_value(Value::String(original.clone())),
            );
            report.counts.footage_missing += 1;
            let name = string(t, "name").unwrap_or_else(|| t.name.clone());
            report.push(
                EntryKind::Footage,
                name,
                original,
                "file not found: imported as missing footage (File ▸ Replace Footage relinks it)"
                    .into(),
            );
            false
        }
    }
}

/// Illustrator and PDF footage becomes vector footage (kind `vector`, as
/// BAE's own import makes it): drawn as vectors, not decoded as media, which
/// drew colour bars. AE's project and its export call it footage.
pub(crate) fn mark_vector_footage(t: &mut PrimTree) {
    let vector = string(t, "kind").as_deref() == Some("footage")
        && string(t, ORIGINAL).is_some_and(|f| is_vector_file(&f));
    if vector {
        t.spec.attrs.insert(
            "kind".to_owned(),
            AttrSpec::with_value(Value::Enum("vector".into())),
        );
    }
}

/// An Illustrator or PDF file (by its extension; the path may be Windows').
fn is_vector_file(path: &str) -> bool {
    file_name(path)
        .rsplit_once('.')
        .is_some_and(|(_, ext)| ext.eq_ignore_ascii_case("ai") || ext.eq_ignore_ascii_case("pdf"))
}

fn string(t: &PrimTree, attr: &str) -> Option<String> {
    t.spec
        .attrs
        .get(attr)
        .and_then(|s| s.value.as_ref())
        .and_then(Value::as_str)
        .map(str::to_owned)
}

fn file_name(path: &str) -> &str {
    path.rsplit(['/', '\\']).next().unwrap_or(path)
}

fn candidates(
    t: &PrimTree,
    entry: Option<&AssetEntry>,
    doc: &Interchange,
    base_dir: &Path,
    original: &str,
) -> Vec<PathBuf> {
    let mut out = Vec::new();
    if let Some(c) = entry
        .and_then(|e| e.collected.as_ref())
        .and_then(|c| c.first())
    {
        out.push(base_dir.join(c));
    }
    // AE looks at the absolute path first.
    out.push(PathBuf::from(original));
    out.extend(mounted_share(original));
    let mut rel = |r: &str| out.push(base_dir.join(r));
    if let Some(r) = string(t, RELATIVE) {
        rel(&r);
    }
    if let Some(r) = entry.and_then(|e| e.path_relative.as_deref()) {
        rel(r);
    }
    if let Some(r) = entry.and_then(|e| e.aep_relative.as_deref()) {
        let aep_dir = doc
            .source
            .as_ref()
            .and_then(|s| s.project_path.as_deref())
            .and_then(|p| Path::new(p).parent().map(Path::to_owned));
        if let Some(dir) = aep_dir {
            out.push(dir.join(r));
        }
        // The .aep's folder moved along with the interchange file.
        out.push(base_dir.join(r));
    }
    out
}

/// A Windows share path (`\\server\share\a.mov`, `//server/share/a.mov`) as
/// macOS mounts it (`/Volumes/share/a.mov`).
fn mounted_share(original: &str) -> Option<PathBuf> {
    if cfg!(windows) {
        return None;
    }
    let rest = original
        .strip_prefix(r"\\")
        .or_else(|| original.strip_prefix("//"))?;
    let mut parts = rest.split(['/', '\\']).filter(|p| !p.is_empty());
    let _server = parts.next()?;
    let mut path = PathBuf::from("/Volumes");
    path.extend(parts);
    Some(path)
}

/// How many folders above the project folder are tried.
const UP: usize = 2;
/// How many trailing segments of the recorded path are tried.
const TAIL: usize = 4;

/// The recorded path's trailing segments under the project's folder and the
/// folders above it, longest first: footage that moved together with the
/// project (another drive, another machine, a share mounted elsewhere).
/// Above the project's folder at least one folder name must match.
fn moved_with_project(original: &str, base_dir: &Path) -> Vec<PathBuf> {
    let parts: Vec<&str> = original
        .split(['/', '\\'])
        .filter(|p| !p.is_empty() && !p.ends_with(':'))
        .collect();
    let mut out = Vec::new();
    let mut dir = Some(base_dir);
    for up in 0..=UP {
        let Some(d) = dir else {
            break;
        };
        let min = if up == 0 { 1 } else { 2 };
        for n in (min..=parts.len().min(TAIL)).rev() {
            let mut p = d.to_owned();
            p.extend(&parts[parts.len() - n..]);
            if !out.contains(&p) {
                out.push(p);
            }
        }
        dir = d.parent();
    }
    out
}

/// A partial scan cannot establish that a basename is unique.
fn index_names(dir: &Path) -> Option<HashMap<String, Vec<PathBuf>>> {
    let mut queue = vec![(dir.to_owned(), 0)];
    let mut seen = 0;
    let mut names = HashMap::<String, Vec<PathBuf>>::new();
    while let Some((d, depth)) = queue.pop() {
        for e in std::fs::read_dir(&d).ok()? {
            let e = e.ok()?;
            seen += 1;
            if seen > SEARCH_ENTRIES {
                return None;
            }
            let p = e.path();
            let ty = e.file_type().ok()?;
            if ty.is_dir() {
                if depth < SEARCH_DEPTH {
                    queue.push((p, depth + 1));
                }
            } else if let Some(name) = e.file_name().to_str() {
                names.entry(name.to_owned()).or_default().push(p);
            }
        }
    }
    Some(names)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Illustrator and PDF files are vector footage, whatever the case of
    /// their extension and whichever system's path AE stored.
    #[test]
    fn illustrator_and_pdf_files_are_vector_footage() {
        assert!(is_vector_file("/Users/me/logo.ai"));
        assert!(is_vector_file("C:\\art\\Poster.PDF"));
        assert!(!is_vector_file("/Users/me/clip.mov"));
        assert!(!is_vector_file("/Users/me/pdf"));
        assert!(!is_vector_file("/Users/me.ai/notes.txt"));
    }
}
