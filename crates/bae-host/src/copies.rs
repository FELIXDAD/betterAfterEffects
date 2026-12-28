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

/// What the project in a copy is called, and the folder of the one it is a copy of.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Recovered {
    /// Without the extension.
    pub name: String,
    /// `None`: the copy is in a folder that copies of any project go to.
    pub dir: Option<PathBuf>,
}

/// What a crash's copy is called after the project (`<name> crash recovery.bae`, the next
/// `<name> crash recovery 2.bae`).
pub const CRASH: &str = "crash recovery";

/// Whether the file at `path` is a copy, by its name: `<name> auto-save <k>.bae` or
/// `<name> crash recovery.bae`, of whatever version of BAE. The next copies take its place in time, so it is no file to
/// work in: opened, it is a project that has none yet.
pub fn recovered(path: &Path) -> Option<Recovered> {
    let file = path.file_name()?.to_str()?.strip_suffix(".bae")?;
    let name = match file.rsplit_once(" auto-save ") {
        Some((name, k)) if is_number(k) => name,
        _ => match file.rsplit_once(CRASH)? {
            (name, "") => name.strip_suffix(' ')?,
            (name, n) if is_number(n.trim_start()) => name.strip_suffix(' ')?,
            _ => return None,
        },
    };
    let folder = path.parent()?;
    let beside = folder.file_name().is_some_and(|n| n == FOLDER);
    let name = match name.rsplit_once(' ') {
        Some((name, tag)) if !beside && is_tag(tag) => name,
        _ => name,
    };
    let name = [".aep", ".baez", " (recovered)", "（恢复）"]
        .iter()
        .find_map(|end| name.strip_suffix(end))
        .unwrap_or(name);
    Some(Recovered {
        name: name.to_owned(),
        dir: folder.parent().filter(|_| beside).map(Path::to_owned),
    })
}

fn is_number(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit())
}

fn is_tag(text: &str) -> bool {
    text.len() == 8 && text.bytes().all(|b| b.is_ascii_hexdigit())
}

/// A name for the copies of a project without a file in the folder `dir` that no other's have
/// ("Untitled Project 3"): such projects are all called the same, and the copies of one would
/// go for those of the next.
pub fn free_name(dir: &Path, name: &str) -> String {
    let taken: Vec<String> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    let copies = |name: &str| format!("{name} auto-save ");
    let numbered = (2..).map(|n| format!("{name} {n}"));
    std::iter::once(name.to_owned())
        .chain(numbered)
        .find(|name| !taken.iter().any(|t| t.starts_with(&copies(name))))
        .expect("some number is free")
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
                .is_some_and(is_number)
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copies_are_known_by_their_names() {
        let of = |path: &str| {
            let of = recovered(Path::new(path));
            of.map(|r| (r.name, r.dir.map(|d| d.to_string_lossy().into_owned())))
        };
        let beside = |name: &str| Some((name.to_owned(), Some("/films".to_owned())));
        let apart = |name: &str| Some((name.to_owned(), None));
        for (file, name) in [
            ("Spot auto-save 12.bae", "Spot"),
            ("Film.aep auto-save 1.bae", "Film"),
            ("Film.baez crash recovery.bae", "Film"),
            ("Film crash recovery 2.bae", "Film"),
        ] {
            assert_eq!(of(&format!("/films/{FOLDER}/{file}")), beside(name));
        }
        for (file, name) in [
            // The tag of the project's path, in a folder for the copies of all.
            ("Spot 3b334b97 auto-save 1.bae", "Spot"),
            ("未命名项目 2 auto-save 1.bae", "未命名项目 2"),
            // Recovered, not saved, and lost again.
            ("片头（恢复） auto-save 1.bae", "片头"),
        ] {
            assert_eq!(of(&format!("/app/Auto-Save/{file}")), apart(name));
        }
        for name in [
            "Spot.bae",
            "Spot auto-save.bae",
            "auto-save 1.bae",
            "Spot auto-save x.bae",
            "Spot auto-save 1.aep",
            "crash recovery.bae",
        ] {
            assert_eq!(of(&format!("/films/{name}")), None, "{name}");
        }
    }

    #[test]
    fn each_untitled_project_has_a_name_of_its_own() {
        let dir = std::env::temp_dir().join(format!("bae-free-name-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let name = || free_name(&dir, "Untitled Project");
        assert_eq!(free_name(&dir.join("not there"), "A"), "A");
        assert_eq!(name(), "Untitled Project");
        for (made, next) in [
            ("Untitled Project auto-save 3.bae", "Untitled Project 2"),
            ("Untitled Project 2 auto-save 1.bae", "Untitled Project 3"),
        ] {
            std::fs::write(dir.join(made), b"").unwrap();
            assert_eq!(name(), next);
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
