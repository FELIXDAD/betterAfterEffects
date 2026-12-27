//! Where a project's auto-saved copies are and what they are called.

use std::path::{Path, PathBuf};
use std::sync::LazyLock;
use std::time::SystemTime;

use bae_model::ColdSort as _;
use bae_prefs::{Preferences, keys};

/// Folder created next to the project (AE: "Adobe After Effects Auto-Save").
pub const FOLDER: &str = "BAE Auto-Save";

/// The auto-save folder of the project at `location`: the custom folder of
/// the preferences, else "BAE Auto-Save" next to the project (`None` for an
/// untitled project without a custom folder).
pub fn folder(location: Option<&Path>, prefs: &Preferences) -> Option<PathBuf> {
    match custom_folder(prefs) {
        Some(dir) => Some(dir),
        None => Some(location?.parent()?.join(FOLDER)),
    }
}

fn custom_folder(prefs: &Preferences) -> Option<PathBuf> {
    (prefs.str(keys::AUTO_SAVE_LOCATION) == keys::CUSTOM_LOCATION
        && !prefs.str(keys::AUTO_SAVE_FOLDER).is_empty())
    .then(|| PathBuf::from(prefs.str(keys::AUTO_SAVE_FOLDER)))
}

/// How a project's copies are named in `folder(location)`: the file name
/// (a `.bae` without its extension), with a tag of the full path in
/// a custom folder; `name` for an untitled project. The first look at it
/// resolves the path on disk: not on the UI thread.
pub fn copy_name(location: Option<&Path>, name: &str, prefs: &Preferences) -> CopyName {
    let Some(path) = location else {
        let name = name.to_owned();
        return CopyName::new(Box::new(|| name));
    };
    let base = base_name(path, name);
    let tagged = custom_folder(prefs).is_some().then(|| path.to_owned());
    CopyName::new(Box::new(move || match tagged {
        Some(path) => {
            let full = std::fs::canonicalize(&path).unwrap_or(path);
            format!("{base} {}", path_tag(&full))
        }
        None => base,
    }))
}

/// How the copies on this computer of the project at `path` are named, while
/// those in its folder cannot be written. Asks no disk about the project: the
/// share it is on may not answer.
pub fn local_name(path: &Path) -> String {
    format!("{} {}", base_name(path, ""), path_tag(path))
}

fn base_name(path: &Path, name: &str) -> String {
    let base = if path.extension().is_some_and(|e| e == "bae") {
        path.file_stem()
    } else {
        path.file_name()
    }
    .map_or_else(|| name.to_owned(), |s| s.to_string_lossy().into_owned());
    // The copies' names are longer than the project's.
    bae_model::project::shortened(&base, 120).unwrap_or(base)
}

/// See [`copy_name`].
pub type CopyName = LazyLock<String, Box<dyn FnOnce() -> String + Send>>;

/// Eight hex digits of the project's absolute path (FNV-1a: the same in
/// every build and on every machine).
fn path_tag(full: &Path) -> String {
    let mut hash: u32 = 0x811c_9dc5;
    for byte in full.to_string_lossy().bytes() {
        hash ^= u32::from(byte);
        hash = hash.wrapping_mul(0x0100_0193);
    }
    format!("{hash:08x}")
}

/// The auto-saved copies called `name` in the folder `dir`, oldest first: every
/// `<name> auto-save <k>.bae`, whatever `k`; an earlier version wrote them as folders. A name
/// taken by anything that is not a project is not one of them.
pub fn copies(dir: &Path, name: &str) -> Vec<PathBuf> {
    let prefix = format!("{} auto-save ", name);
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut found: Vec<(SystemTime, PathBuf)> = entries
        .flatten()
        .filter(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            name.strip_prefix(&prefix)
                .and_then(|rest| rest.strip_suffix(".bae"))
                .is_some_and(|k| !k.is_empty() && k.bytes().all(|b| b.is_ascii_digit()))
        })
        .filter_map(|e| {
            let p = e.path();
            let written = if e.file_type().ok()?.is_dir() {
                std::fs::metadata(p.join("project.json"))
            } else if bae_model::project::file_id(&p).is_some() {
                e.metadata()
            } else {
                return None;
            };
            Some((written.and_then(|m| m.modified()).ok()?, p))
        })
        .collect();
    found.cold_sort();
    found.into_iter().map(|(_, p)| p).collect()
}
