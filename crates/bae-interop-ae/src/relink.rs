//! Finding footage files from the manifest (`docs/interop/bae-interchange.md`
//! §8) in After Effects' order: the collected copy, then the absolute path AE
//! recorded (a Windows share also as its macOS mount, `/Volumes/<share>`),
//! then relative paths (to the interchange file, to the original .aep, and
//! the recorded path's last folders under the project's folder or the
//! folders above it, AE's "relative to the project" when a project moved
//! with its footage), then the file name near the project.

use std::path::{Path, PathBuf};

use bae_model::asset::AssetFile;
use bae_model::{AttrSpec, PrimPath, PrimTree, Value};

use crate::format::{AssetEntry, Interchange};
use crate::report::{EntryKind, ImportReport};

const RELATIVE: &str = "file:relative";
const ORIGINAL: &str = "file:original";

/// How deep and how wide the search by file name looks.
const SEARCH_DEPTH: usize = 3;
const SEARCH_ENTRIES: usize = 5000;

/// Points the asset `t` (at `old` in the file) at its file, if it has one.
pub(crate) fn relink(
    t: &mut PrimTree,
    old: &PrimPath,
    doc: &Interchange,
    base_dir: &Path,
    project_dir: Option<&Path>,
    report: &mut ImportReport,
) {
    let kind = string(t, "kind").unwrap_or_default();
    if !matches!(kind.as_str(), "footage" | "sequence") {
        return;
    }
    let entry = doc.assets.iter().find(|e| e.prim == old.as_str());
    let original = string(t, ORIGINAL).or_else(|| entry.and_then(|e| e.path_absolute.clone()));
    let Some(original) = original else {
        return;
    };
    let size = entry.and_then(|e| e.size);
    let found = candidates(t, entry, doc, base_dir, &original)
        .into_iter()
        .find(|p| p.is_file())
        .or_else(|| by_name(base_dir, file_name(&original), size));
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
        }
        None => {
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
        }
    }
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
    out.extend(moved_with_project(original, base_dir));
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

/// A file named `name` in `dir` or below (and of `size` bytes when known).
fn by_name(dir: &Path, name: &str, size: Option<u64>) -> Option<PathBuf> {
    if name.is_empty() {
        return None;
    }
    let mut queue = vec![(dir.to_owned(), 0)];
    let mut seen = 0;
    while let Some((d, depth)) = queue.pop() {
        let Ok(read) = std::fs::read_dir(&d) else {
            continue;
        };
        for e in read.flatten() {
            seen += 1;
            if seen > SEARCH_ENTRIES {
                return None;
            }
            let p = e.path();
            let Ok(ty) = e.file_type() else {
                continue;
            };
            if ty.is_dir() {
                if depth < SEARCH_DEPTH {
                    queue.push((p, depth + 1));
                }
            } else if e.file_name().to_str() == Some(name)
                && size.is_none_or(|s| e.metadata().is_ok_and(|m| m.len() == s))
            {
                return Some(p);
            }
        }
    }
    None
}
