//! Finding footage files from the manifest (`docs/interop/bae-interchange.md`
//! §8) in After Effects' order: the collected copy, then the absolute path AE
//! recorded (a Windows share also as its macOS mount, `/Volumes/<share>`),
//! then relative paths (to the interchange file, to the original .aep, and
//! the recorded path's last folders under the project's folder or the
//! folders above it, AE's "relative to the project" when a project moved
//! with its footage), then the file name near the project.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicUsize, Ordering};

use bae_model::asset::AssetFile;
use bae_model::{AttrSpec, PrimPath, PrimTree, Value};

use crate::disk::{Disk, at_once};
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
    doc: &'a Interchange,
    base: &'a Path,
    /// The folder the BAE project is saved in.
    project: Option<&'a Path>,
    disk: Disk,
    /// The recorded paths of files with the same name.
    duplicates: HashMap<String, HashSet<String>>,
    names: OnceLock<HashMap<String, Vec<PathBuf>>>,
}

impl<'a> ProjectSearch<'a> {
    pub(crate) fn new(base: &'a Path, project: Option<&'a Path>, doc: &'a Interchange) -> Self {
        Self {
            doc,
            base,
            project,
            disk: Disk::default(),
            duplicates: duplicate_names(doc),
            names: OnceLock::new(),
        }
    }

    fn file(&self, path: &Path) -> Option<AssetFile> {
        self.disk.file(path, self.project)
    }

    fn by_name(&self, name: &str, size: Option<u64>) -> Option<AssetFile> {
        let paths = self
            .names
            .get_or_init(|| index_names(self.base).unwrap_or_default());
        self.only(paths.get(name)?.iter().cloned(), size)
    }

    /// The one file of `paths` that is there, `size` bytes long.
    fn only(&self, paths: impl Iterator<Item = PathBuf>, size: Option<u64>) -> Option<AssetFile> {
        let mut found = paths
            .filter_map(|p| self.file(&p))
            .filter(|f| size.is_none_or(|s| f.size == s));
        let first = found.next()?;
        found.next().is_none().then_some(first)
    }

    /// The file of each of `assets` (their paths in the interchange file).
    pub(crate) fn find_all(&self, assets: &[(&PrimPath, &PrimTree)]) -> Vec<Option<AssetFile>> {
        at_once(assets, |(old, t)| self.find(old, t))
    }

    fn find(&self, old: &PrimPath, t: &PrimTree) -> Option<AssetFile> {
        let (entry, original) = recorded(old, t, self.doc)?;
        let size = entry.and_then(|e| e.size);
        candidates(t, entry, self.doc, self.base, &original)
            .iter()
            .find_map(|p| self.file(p))
            .or_else(|| {
                let name = file_name(&original);
                if let Some(same) = self.duplicates.get(&name.to_ascii_lowercase()) {
                    return self.among_same_names(&original, same, size);
                }
                let moved = moved_with_project(&original, self.base);
                let mut there = moved.iter().filter_map(|p| self.file(p));
                match there.find(|f| size.is_none_or(|s| f.size == s)) {
                    Some(first) => {
                        let another = there.any(|f| size.is_none_or(|s| f.size == s));
                        (!another).then_some(first)
                    }
                    None => self.by_name(name, size),
                }
            })
    }
}

impl ProjectSearch<'_> {
    /// The file recorded at `original`, moved with the project, where the
    /// project has others of its name (`same`): two sequences `0001.png` in
    /// their own folders. The name alone does not tell which one a file is;
    /// with the folder it is in it does, if no other goes by that too.
    fn among_same_names(
        &self,
        original: &str,
        same: &HashSet<String>,
        size: Option<u64>,
    ) -> Option<AssetFile> {
        let with_folder = |path: &str| -> Vec<PathBuf> {
            let name = file_name(path);
            let mut found = moved_with_project(path, self.base);
            found.retain(|p| *p != self.base.join(name) && self.file(p).is_some());
            found
        };
        let [path] = &with_folder(original)[..] else {
            return None;
        };
        // One recorded right there is this file, in the project a second time.
        let another = same.iter().any(|o| {
            o.as_str() != original.replace('\\', "/")
                && self.file(Path::new(o)).is_none()
                && with_folder(o).contains(path)
        });
        let file = self.file(path).filter(|_| !another)?;
        size.is_none_or(|s| file.size == s).then_some(file)
    }
}

/// The manifest's entry of the asset `t` (at `old` in the file) and the path
/// its file had; `None` when it has no file.
fn recorded<'d>(
    old: &PrimPath,
    t: &PrimTree,
    doc: &'d Interchange,
) -> Option<(Option<&'d AssetEntry>, String)> {
    let kind = string(t, "kind").unwrap_or_default();
    if !matches!(kind.as_str(), "footage" | "sequence") {
        return None;
    }
    let entry = doc.assets.iter().find(|e| e.prim == old.as_str());
    let original = string(t, ORIGINAL).or_else(|| entry.and_then(|e| e.path_absolute.clone()))?;
    Some((entry, original))
}

/// Ambiguous source names must never be recovered by basename on initial open:
/// those names (in lower case) with the paths of each.
fn duplicate_names(doc: &Interchange) -> HashMap<String, HashSet<String>> {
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
    originals.retain(|_, paths| paths.len() > 1);
    originals
}

/// Points the asset `t` (at `old` in the file) at its file, `found` by
/// [`ProjectSearch::find_all`], if it has one. Whether that may be another file
/// by now ([`ImportReport::changed_footage`]).
pub(crate) fn relink(
    t: &mut PrimTree,
    old: &PrimPath,
    doc: &Interchange,
    found: Option<AssetFile>,
    report: &mut ImportReport,
) -> bool {
    let Some((entry, original)) = recorded(old, t, doc) else {
        return false;
    };
    let kind = string(t, "kind").unwrap_or_default();
    let seen = [SIZE, MTIME].map(|a| t.spec.attrs.get(a).cloned());
    let size = entry.and_then(|e| e.size);
    match found {
        Some(file) => {
            for op in file.to_ops(&PrimPath::root()) {
                if let bae_model::Op::SetValue { attr, value, .. } = op {
                    match value {
                        Some(v) => {
                            t.spec.attrs.insert(attr.into(), AttrSpec::with_value(v));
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
            // alone also changes when it is copied: it counts where the
            // project has no length (Photoshop and TIFF files).
            let number = |a: &Option<AttrSpec>| match a.as_ref()?.value {
                Some(Value::Int(n)) => Some(n),
                _ => None,
            };
            let (recorded, time) = (number(&seen[0]), number(&seen[1]));
            let length = size.and_then(|s| i64::try_from(s).ok()).or(recorded);
            let other = match length {
                Some(length) => i64::try_from(file.size) != Ok(length),
                None => !bae_model::asset::same_second(time, file.mtime_ms),
            };
            let changed = kind == "footage" && other;
            if changed && (length.is_some() || time.is_some()) {
                if let Some(length) = length {
                    let length = AttrSpec::with_value(Value::Int(length));
                    t.spec.attrs.insert(SIZE.into(), length);
                }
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
/// drew colour bars; a 3D model's file a model (`model`). AE's project and its
/// export call both footage.
pub(crate) fn mark_vector_footage(t: &mut PrimTree) {
    if string(t, "kind").as_deref() != Some("footage") {
        return;
    }
    let kind = match string(t, ORIGINAL) {
        Some(file) if is_vector_file(&file) => "vector",
        Some(file) if crate::aep::is_model(file_name(&file)) => "model",
        _ => return,
    };
    if kind == "model" {
        // AE's layers have the transform of the file's only top node.
        let top = AttrSpec::with_value(Value::Bool(true));
        t.spec.attrs.insert("model:top_in_layer".into(), top);
    }
    let kind = AttrSpec::with_value(Value::Enum(kind.into()));
    t.spec.attrs.insert("kind".into(), kind);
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
    let seen = AtomicUsize::new(0);
    let read = |dir: &PathBuf| {
        let mut out = (Vec::new(), Vec::new());
        for e in std::fs::read_dir(dir).ok()? {
            let e = e.ok()?;
            if seen.fetch_add(1, Ordering::Relaxed) >= SEARCH_ENTRIES {
                return None;
            }
            let folder = e.file_type().ok()?.is_dir();
            if folder { &mut out.0 } else { &mut out.1 }.push(e.path());
        }
        Some(out)
    };
    let mut names = HashMap::<String, Vec<PathBuf>>::new();
    let mut folders = vec![dir.to_owned()];
    for _ in 0..=SEARCH_DEPTH {
        let mut below = Vec::new();
        for read in at_once(&folders, read) {
            let (inner, files) = read?;
            below.extend(inner);
            for file in files {
                if let Some(name) = file.file_name().and_then(|n| n.to_str()) {
                    names.entry(name.to_owned()).or_default().push(file);
                }
            }
        }
        folders = below;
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
