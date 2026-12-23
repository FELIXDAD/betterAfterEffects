//! Asset file references (ARCHITECTURE §16).
//!
//! An `Asset` prim records where its file is in three ways: relative to the project,
//! the original absolute path, and a fingerprint (size, modification time, optional
//! content hash). [`AssetResolver`] looks for the file in that order, then applies
//! team path mappings, then searches by name and fingerprint; anything still not
//! found is *missing* and can be relinked. Relinking one asset yields a
//! [`PathMapping`] ([`infer_mapping`]) that usually finds the others too.
//!
//! All stored paths use `/` separators; Windows drive letters stay (`Z:/footage`).

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::compose::PrimView;
use crate::op::Op;
use crate::path::PrimPath;
use crate::time::Time;
use crate::value::Value;

mod places;
pub use places::{Place, keep_in, known, named, project_is_at, shown};

/// Attribute names on `Asset` prims.
pub mod attrs {
    pub const RELATIVE: &str = "file:relative";
    pub const ORIGINAL: &str = "file:original";
    pub const SIZE: &str = "file:size";
    pub const MTIME: &str = "file:mtime";
    pub const HASH: &str = "file:hash";
    /// Packaged trimmed clip: time of the footage item at the file's first frame.
    pub const TRIM_START: &str = "file:trim_start";
}

/// Incremented by Replace Footage, including a reload of the same path.
pub const FILE_REVISION: &str = "file:revision";
pub fn file_revision(prim: &crate::PrimView<'_>) -> i64 {
    match prim.value(FILE_REVISION) {
        Some(crate::Value::Int(n)) => *n,
        _ => 0,
    }
}

/// Where an asset's file is, and how to recognize it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct AssetFile {
    /// Path relative to the project's base directory (`/`-separated), if it is on
    /// the same volume.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub relative: Option<String>,
    /// Absolute path when the asset was imported (`/`-separated). The project
    /// may not say it ([`known`]): then what stands for it there
    /// (`local:<key>/<name>`), on a computer that does not know it. Only the
    /// file's name in a project packed for somebody else.
    pub original: String,
    /// File size in bytes.
    pub size: u64,
    /// Modification time, milliseconds since the Unix epoch.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mtime_ms: Option<i64>,
    /// BLAKE3 of the content, hex (optional; expensive for large media).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hash: Option<String>,
    /// The file is a trimmed copy of the footage (a packaged project with video
    /// trimming, workstream 21): its first frame is this time of the footage
    /// item. Readers decode the file at `item time - trim_start`
    /// ([`AssetFile::file_time`]). `original` still names the untrimmed source
    /// for provenance, so the resolver never falls back to it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trim_start: Option<Time>,
}

impl AssetFile {
    /// Fingerprint a file on disk. `base_dir` is the project's base directory.
    pub fn from_path(
        file: &Path,
        base_dir: Option<&Path>,
        with_hash: bool,
    ) -> std::io::Result<Self> {
        let abs = fs::canonicalize(file)?;
        let meta = fs::metadata(&abs)?;
        let base = base_dir.and_then(|b| fs::canonicalize(b).ok());
        Ok(AssetFile {
            hash: if with_hash {
                Some(hash_file(&abs)?)
            } else {
                None
            },
            ..Self::from_metadata(&abs, base.as_deref(), &meta)
        })
    }

    /// The file `file` as the disk described it already; `file` and `base_dir`
    /// are real paths ([`fs::canonicalize`]).
    pub fn from_metadata(file: &Path, base_dir: Option<&Path>, meta: &fs::Metadata) -> Self {
        AssetFile {
            relative: base_dir.and_then(|b| relative_path(b, file)),
            original: to_slash(file),
            size: meta.len(),
            mtime_ms: mtime_ms(meta),
            hash: None,
            trim_start: None,
        }
    }

    /// Read from an `Asset` prim's attributes.
    pub fn from_prim(prim: &PrimView<'_>) -> Option<Self> {
        let s = |n| prim.value(n).and_then(Value::as_str).map(str::to_owned);
        let i = |n| match prim.value(n) {
            Some(Value::Int(v)) => Some(*v),
            _ => None,
        };
        Some(AssetFile {
            relative: s(attrs::RELATIVE),
            original: known(prim.value(attrs::ORIGINAL)?.as_str()?).into_owned(),
            size: i(attrs::SIZE).unwrap_or(0).max(0) as u64,
            mtime_ms: i(attrs::MTIME),
            hash: s(attrs::HASH),
            trim_start: prim.value(attrs::TRIM_START).and_then(Value::as_time),
        })
    }

    /// The file is one of those embedded in the project.
    pub fn is_embedded(&self) -> bool {
        self.relative
            .as_deref()
            .is_some_and(|r| r.starts_with("assets/"))
    }

    /// Ops that write this reference onto the asset prim at `path`, saying no
    /// more about this computer than the open project needs ([`known`]).
    pub fn to_ops(&self, path: &PrimPath) -> Vec<Op> {
        self.stored().to_ops_as_is(path)
    }

    /// [`AssetFile::to_ops`] for a reference that is as it is to be stored
    /// ([`AssetFile::stored_at`]).
    pub fn to_ops_as_is(&self, path: &PrimPath) -> Vec<Op> {
        let set = |attr: &str, value: Option<Value>| Op::SetValue {
            path: path.clone(),
            attr: attr.to_owned(),
            value,
        };
        vec![
            set(attrs::RELATIVE, self.relative.clone().map(Value::String)),
            set(attrs::ORIGINAL, Some(Value::String(self.original.clone()))),
            set(attrs::SIZE, Some(Value::Int(self.size as i64))),
            set(attrs::MTIME, self.mtime_ms.map(Value::Int)),
            set(attrs::HASH, self.hash.clone().map(Value::String)),
            set(attrs::TRIM_START, self.trim_start.map(Value::Time)),
        ]
    }

    /// The time in the file that shows footage item time `item_time`: the same
    /// time, or earlier by [`trim_start`](Self::trim_start) for a trimmed copy.
    pub fn file_time(&self, item_time: Time) -> Time {
        match self.trim_start {
            Some(start) => item_time - start,
            None => item_time,
        }
    }

    pub fn file_name(&self) -> &str {
        self.original.rsplit('/').next().unwrap_or(&self.original)
    }
}

/// Replace a path prefix: `from` (as stored, `/`-separated) → `to`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct PathMapping {
    pub from: String,
    pub to: String,
}

impl PathMapping {
    pub fn apply(&self, path: &str) -> Option<String> {
        let rest = strip_prefix_ci(path, &self.from)?;
        let mut out = self.to.trim_end_matches('/').to_owned();
        if !rest.is_empty() {
            out.push('/');
            out.push_str(rest.trim_start_matches('/'));
        }
        Some(out)
    }
}

/// How a file was found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Resolution {
    Relative(PathBuf),
    Original(PathBuf),
    Mapped(PathBuf),
    /// Found by name and fingerprint in a search directory.
    Searched(PathBuf),
    Missing,
}

impl Resolution {
    pub fn path(&self) -> Option<&Path> {
        match self {
            Resolution::Relative(p)
            | Resolution::Original(p)
            | Resolution::Mapped(p)
            | Resolution::Searched(p) => Some(p),
            Resolution::Missing => None,
        }
    }

    pub fn is_missing(&self) -> bool {
        matches!(self, Resolution::Missing)
    }
}

/// Finds asset files (ARCHITECTURE §16 lookup order).
#[derive(Clone, Debug, Default)]
pub struct AssetResolver {
    /// Project base directory (relative paths resolve against it).
    pub base_dir: Option<PathBuf>,
    /// Project and team path mappings, tried in order.
    pub mappings: Vec<PathMapping>,
    /// Extra directories searched by name + fingerprint (recent folders, the
    /// project directory is always searched).
    pub search_dirs: Vec<PathBuf>,
    /// Directory depth for the name search.
    pub search_depth: usize,
}

impl AssetResolver {
    pub fn new(base_dir: Option<PathBuf>, mappings: Vec<PathMapping>) -> Self {
        AssetResolver {
            base_dir,
            mappings,
            search_dirs: Vec::new(),
            search_depth: 4,
        }
    }

    pub fn resolve(&self, file: &AssetFile) -> Resolution {
        let linked = self.resolve_recorded(file);
        if !linked.is_missing() {
            return linked;
        }
        self.search(&|| false, |entry| {
            if !entry
                .file_name()
                .to_string_lossy()
                .eq_ignore_ascii_case(file.file_name())
            {
                return false;
            }
            matches(&entry.path(), file, &|| false)
        })
        .map_or(Resolution::Missing, Resolution::Searched)
    }

    /// Check the recorded reference and team mappings without walking a directory.
    pub fn resolve_recorded(&self, file: &AssetFile) -> Resolution {
        if let (Some(base), Some(rel)) = (&self.base_dir, &file.relative) {
            let p = join_relative(base, rel);
            if p.is_file() {
                return Resolution::Relative(p);
            }
        }
        // A trimmed copy's `original` is the untrimmed source: its times differ,
        // so only the copy itself (relative path, or its name and size) will do.
        let original = original_path(&file.original);
        if file.trim_start.is_none() && is_absolute(&file.original) && original.is_file() {
            return Resolution::Original(original);
        }
        for m in self.mappings.iter().filter(|_| file.trim_start.is_none()) {
            if let Some(mapped) = m.apply(&file.original) {
                let p = PathBuf::from(from_slash(&mapped));
                if p.is_file() {
                    return Resolution::Mapped(p);
                }
            }
        }
        Resolution::Missing
    }

    /// Which otherwise unlinked items the ordinary name/fingerprint search
    /// already resolves. Walk the same bounded directories once for the batch.
    pub fn search_many<'a>(
        &self,
        files: impl Iterator<Item = (&'a PrimPath, &'a AssetFile)>,
        cancelled: impl Fn() -> bool,
    ) -> HashSet<PrimPath> {
        let mut names = HashMap::<String, Vec<_>>::new();
        for (item, file) in files {
            names
                .entry(file.file_name().to_ascii_lowercase())
                .or_default()
                .push((item, file));
        }
        let mut found = HashSet::new();
        if !names.is_empty() {
            self.search(&cancelled, |entry| {
                let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
                if let Some(items) = names.get_mut(&name) {
                    items.retain(|(item, file)| {
                        if !matches(&entry.path(), file, &cancelled) {
                            return true;
                        }
                        found.insert((*item).clone());
                        false
                    });
                    if items.is_empty() {
                        names.remove(&name);
                    }
                }
                names.is_empty()
            });
        }
        found
    }

    fn search(
        &self,
        cancelled: &impl Fn() -> bool,
        mut visit: impl FnMut(&fs::DirEntry) -> bool,
    ) -> Option<PathBuf> {
        let mut budget = 20_000;
        self.base_dir
            .iter()
            .chain(&self.search_dirs)
            .find_map(|dir| search(dir, self.search_depth, &mut budget, cancelled, &mut visit))
    }
}

/// The mapping implied by relinking `original` (as stored) to `found`: the longest
/// common tail of path segments is kept, the differing heads become the mapping.
/// `None` if only the file name matches nothing or the paths are identical.
pub fn infer_mapping(original: &str, found: &Path) -> Option<PathMapping> {
    let found = to_slash(found);
    let a: Vec<&str> = original.split('/').collect();
    let b: Vec<&str> = found.split('/').collect();
    let common = a
        .iter()
        .rev()
        .zip(b.iter().rev())
        .take_while(|(x, y)| x.eq_ignore_ascii_case(y))
        .count();
    if common == 0 || common == a.len().min(b.len()) && a.len() == b.len() {
        return None;
    }
    let from = a[..a.len() - common].join("/") + "/";
    let to = b[..b.len() - common].join("/") + "/";
    Some(PathMapping { from, to })
}

fn search(
    dir: &Path,
    depth: usize,
    budget: &mut usize,
    cancelled: &impl Fn() -> bool,
    visit: &mut impl FnMut(&fs::DirEntry) -> bool,
) -> Option<PathBuf> {
    if *budget == 0 || cancelled() {
        return None;
    }
    let entries = fs::read_dir(dir).ok()?;
    let mut subdirs = Vec::new();
    for entry in entries.flatten() {
        if *budget == 0 || cancelled() {
            return None;
        }
        *budget -= 1;
        let path = entry.path();
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        if kind.is_dir() {
            subdirs.push(path);
        } else if visit(&entry) {
            return Some(path);
        }
    }
    if depth == 0 {
        return None;
    }
    subdirs.sort();
    subdirs
        .into_iter()
        .find_map(|d| search(&d, depth - 1, budget, cancelled, visit))
}

/// Fingerprint check: size must match; the hash too when recorded.
fn matches(path: &Path, file: &AssetFile, cancelled: &impl Fn() -> bool) -> bool {
    let Ok(meta) = fs::metadata(path) else {
        return false;
    };
    if !meta.is_file() || meta.len() != file.size {
        return false;
    }
    match &file.hash {
        Some(h) => hash_file_cancellable(path, cancelled).is_ok_and(|x| &x == h),
        None => true,
    }
}

fn mtime_ms(meta: &fs::Metadata) -> Option<i64> {
    let d = meta.modified().ok()?.duration_since(UNIX_EPOCH).ok()?;
    i64::try_from(d.as_millis()).ok()
}

/// Whether `path`, as stored (of whatever system), says where a file is: a
/// packed project only keeps names ([`AssetFile::original`]), which are not
/// to be looked for in whatever folder the program happens to run in.
pub fn is_absolute(path: &str) -> bool {
    let bytes = path.as_bytes();
    let drive = bytes.len() > 2
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && matches!(bytes[2], b'/' | b'\\');
    drive || path.starts_with('/') || path.starts_with(r"\\")
}

/// The last part of `path`, as stored on whatever system.
pub fn name_of(path: &str) -> &str {
    path.rsplit(['/', '\\']).next().unwrap_or(path)
}

/// BLAKE3 of a file, hex.
pub fn hash_file(path: &Path) -> std::io::Result<String> {
    hash_file_cancellable(path, || false)
}

/// Read large media in chunks so cancelling a locate can stop network I/O.
pub fn hash_file_cancellable(path: &Path, cancelled: impl Fn() -> bool) -> std::io::Result<String> {
    use std::io::{BufRead, BufReader, ErrorKind};
    let mut hasher = blake3::Hasher::new();
    let mut reader = BufReader::with_capacity(64 * 1024, fs::File::open(path)?);
    loop {
        if cancelled() {
            return Err(ErrorKind::Interrupted.into());
        }
        let chunk = reader.fill_buf()?;
        if chunk.is_empty() {
            break;
        }
        hasher.update(chunk);
        let n = chunk.len();
        reader.consume(n);
    }
    Ok(hasher.finalize().to_hex().to_string())
}

/// A path as stored: `/`-separated. Windows' extended-length prefix is
/// dropped: `\\?\C:\a` is `C:/a`, and a network share's `\\?\UNC\server\share\a`
/// (what `canonicalize` gives for shares and mapped drives) is
/// `//server/share/a` (#868).
pub fn to_slash(path: &Path) -> String {
    let s = path.to_string_lossy();
    if let Some(share) = s.strip_prefix(r"\\?\UNC\") {
        return format!("//{}", share.replace('\\', "/"));
    }
    let s = s.strip_prefix(r"\\?\").unwrap_or(&s);
    s.replace('\\', "/")
}

/// The stored `original` path as a path of this system. Projects saved before
/// #868 stored a share as `UNC/server/share/a`; on Windows that is the share.
fn original_path(s: &str) -> PathBuf {
    match s.strip_prefix("UNC/") {
        Some(share) if cfg!(windows) => PathBuf::from(from_slash(&format!("//{share}"))),
        _ => PathBuf::from(from_slash(s)),
    }
}

fn from_slash(s: &str) -> String {
    if cfg!(windows) {
        s.replace('/', "\\")
    } else {
        s.to_owned()
    }
}

/// `relative` (`/`-separated) from the project's base ([`crate::project::base_dir`]).
/// `..` is taken off by name: the base may be the project file itself, which
/// no file system looks into.
pub fn join_relative(base: &Path, relative: &str) -> PathBuf {
    let mut path = base.to_owned();
    let relative = PathBuf::from(from_slash(relative));
    for part in relative.components() {
        match part {
            std::path::Component::ParentDir
                if !matches!(
                    path.components().next_back(),
                    None | Some(std::path::Component::ParentDir)
                ) =>
            {
                path.pop();
            }
            std::path::Component::CurDir => {}
            part => path.push(part),
        }
    }
    path
}

fn relative_path(base: &Path, path: &Path) -> Option<String> {
    let base: Vec<_> = base.components().collect();
    let path_c: Vec<_> = path.components().collect();
    // Different roots (other drive / volume): no relative path.
    if base.first() != path_c.first() {
        return None;
    }
    let common = base.iter().zip(&path_c).take_while(|(a, b)| a == b).count();
    let mut parts: Vec<String> =
        std::iter::repeat_n("..".to_owned(), base.len() - common).collect();
    parts.extend(
        path_c[common..]
            .iter()
            .map(|c| c.as_os_str().to_string_lossy().into_owned()),
    );
    Some(parts.join("/"))
}

fn strip_prefix_ci<'a>(s: &'a str, prefix: &str) -> Option<&'a str> {
    let prefix = prefix.trim_end_matches('/');
    if !s.get(..prefix.len())?.eq_ignore_ascii_case(prefix) {
        return None;
    }
    let rest = &s[prefix.len()..];
    (rest.is_empty() || rest.starts_with('/')).then_some(rest)
}

/// Files in the selected image's directory with the same extension, in filename order.
pub fn alphabetical_frames(file: &Path) -> std::io::Result<Vec<PathBuf>> {
    let dir = file
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let mut paths = Vec::new();
    for entry in fs::read_dir(dir)? {
        let path = entry?.path();
        if path
            .extension()
            .zip(file.extension())
            .is_some_and(|(a, b)| a.eq_ignore_ascii_case(b))
            && !path
                .file_name()
                .is_some_and(|s| s.to_string_lossy().starts_with('.'))
            && path.is_file()
        {
            paths.push(path);
        }
    }
    paths.sort();
    Ok(paths)
}

/// AE proxies (File ▸ Set Proxy): the stand-in file of a footage item or comp
/// is an `Asset` prim with this name under the item.
pub const PROXY_PRIM: &str = "proxy";
/// Item attribute: its proxy is used where proxies are on.
pub const PROXY_ENABLED: &str = "proxy:enabled";

/// The proxy prim of `item`, if it has one.
pub fn proxy_of(stage: &crate::Stage, item: &PrimPath) -> Option<PrimPath> {
    let path = item.child(PROXY_PRIM).ok()?;
    stage
        .prim(&path)
        .is_some_and(|v| v.is_a(&crate::PrimType::ASSET))
        .then_some(path)
}

/// The proxy of `item` when it has one and it is on.
pub fn proxy_in_use(stage: &crate::Stage, item: &PrimPath) -> Option<PrimPath> {
    let on = stage
        .prim(item)
        .and_then(|v| v.value(PROXY_ENABLED).and_then(crate::Value::as_bool))
        == Some(true);
    on.then(|| proxy_of(stage, item)).flatten()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// #868: a share (or a mapped drive, which `canonicalize` turns into its
    /// share) stays an absolute `//server/share/...` path; local drives lose
    /// only the extended-length prefix.
    #[test]
    fn windows_shares_stay_absolute() {
        let share = Path::new(r"\\?\UNC\nas\footage\shots\red.png");
        assert_eq!(to_slash(share), "//nas/footage/shots/red.png");
        assert_eq!(to_slash(Path::new(r"\\?\C:\proj\a.mov")), "C:/proj/a.mov");
        assert_eq!(
            to_slash(Path::new(r"\\nas\footage\a.mov")),
            "//nas/footage/a.mov"
        );
        assert_eq!(
            to_slash(Path::new("/Volumes/footage/a.mov")),
            "/Volumes/footage/a.mov"
        );
        // Stored before the fix.
        let legacy = original_path("UNC/nas/footage/red.png");
        if cfg!(windows) {
            assert_eq!(legacy, PathBuf::from(r"\\nas\footage\red.png"));
        } else {
            assert_eq!(legacy, PathBuf::from("UNC/nas/footage/red.png"));
        }
    }

    #[test]
    fn mapping_apply_and_infer() {
        let m = PathMapping {
            from: "Z:/".into(),
            to: "/Volumes/NAS/".into(),
        };
        assert_eq!(m.apply("Z:/proj/a.mov").unwrap(), "/Volumes/NAS/proj/a.mov");
        assert_eq!(m.apply("z:/proj").unwrap(), "/Volumes/NAS/proj");
        assert_eq!(m.apply("Y:/proj"), None);
        let inferred = infer_mapping(
            "Z:/proj/footage/a.mov",
            Path::new("/Volumes/NAS/proj/footage/a.mov"),
        )
        .unwrap();
        assert_eq!(inferred.from, "Z:/");
        assert_eq!(inferred.to, "/Volumes/NAS/");
        assert_eq!(
            inferred.apply("Z:/proj/footage/b.mov").unwrap(),
            "/Volumes/NAS/proj/footage/b.mov"
        );
        assert_eq!(infer_mapping("/a/b.mov", Path::new("/a/b.mov")), None);
    }

    #[test]
    fn relative_paths() {
        assert_eq!(
            relative_path(Path::new("/p/film.bae"), Path::new("/p/footage/a.mov")).unwrap(),
            "../footage/a.mov"
        );
        assert_eq!(
            relative_path(Path::new("/p"), Path::new("/p/a.mov")).unwrap(),
            "a.mov"
        );
    }
}
