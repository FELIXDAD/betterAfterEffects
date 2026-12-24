//! Asking the disk for the footage of a project. A project can have hundreds
//! of files on a share where every question takes tens of milliseconds, and
//! often on one that is not there at all. So each folder is asked for once
//! (nothing below a missing one is), each file once, and many at a time.

use bae_model::ColdSort as _;
use std::collections::{HashMap, HashSet};
use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use bae_model::asset::AssetFile;

/// Questions under way at the same time.
const AT_ONCE: usize = 16;

/// Files not found in a folder before its names are read instead of asking for
/// one more: a folder with thousands of frames is not read for a few files.
const MISSES: usize = 4;

/// `f` of every item, [`AT_ONCE`] at a time, in order.
pub(crate) fn at_once<T: Sync, R: Send>(items: &[T], f: impl Fn(&T) -> R + Sync) -> Vec<R> {
    let next = AtomicUsize::new(0);
    let work = || {
        let mut done = Vec::new();
        loop {
            let i = next.fetch_add(1, Ordering::Relaxed);
            let Some(item) = items.get(i) else {
                return done;
            };
            done.push((i, f(item)));
        }
    };
    let mut all: Vec<(usize, R)> = if items.len() < 2 {
        work()
    } else {
        std::thread::scope(|s| {
            let threads = AT_ONCE.min(items.len());
            let threads: Vec<_> = (0..threads).map(|_| s.spawn(work)).collect();
            let joined = threads.into_iter().map(|t| t.join());
            joined
                .flat_map(|r| r.unwrap_or_else(|panic| std::panic::resume_unwind(panic)))
                .collect()
        })
    };
    all.cold_sort_by_key(|(i, _)| *i);
    all.into_iter().map(|(_, r)| r).collect()
}

/// What was asked so far.
#[derive(Default)]
pub(crate) struct Disk {
    folders: Mutex<HashMap<PathBuf, Arc<OnceLock<Folder>>>>,
}

struct Folder {
    /// Its real path; `None` when it is not there.
    real: Option<PathBuf>,
    misses: AtomicUsize,
    /// The names in it, in lower case, once [`MISSES`] files were not found.
    names: OnceLock<Option<HashSet<String>>>,
}

impl Folder {
    fn at(real: Option<PathBuf>) -> Self {
        Folder {
            real,
            misses: AtomicUsize::new(0),
            names: OnceLock::new(),
        }
    }

    /// Whether `name` may be in it.
    fn may_have(&self, name: &OsStr) -> bool {
        if self.misses.load(Ordering::Relaxed) < MISSES {
            return true;
        }
        let names = self.names.get_or_init(|| {
            let entries = std::fs::read_dir(self.real.as_deref()?).ok()?;
            entries
                .map(|e| Some(e.ok()?.file_name().to_string_lossy().to_ascii_lowercase()))
                .collect()
        });
        let name = name.to_string_lossy();
        // Which names other than equal ones are the same file is up to the disk.
        match names {
            Some(names) => !name.is_ascii() || names.contains(&name.to_ascii_lowercase()),
            None => true,
        }
    }
}

impl Disk {
    fn cell(&self, dir: &Path) -> Arc<OnceLock<Folder>> {
        let mut folders = self.folders.lock().unwrap();
        folders.entry(dir.to_owned()).or_default().clone()
    }

    /// Whether `dir` is known not to be there, from the folders above it.
    fn known_missing(&self, dir: &Path) -> bool {
        let folders = self.folders.lock().unwrap();
        dir.ancestors()
            .skip(1)
            .find_map(|a| folders.get(a)?.get())
            .is_some_and(|f| f.real.is_none())
    }

    /// The real path of the folder `dir`, if it is there.
    pub(crate) fn folder(&self, dir: &Path) -> Option<PathBuf> {
        self.look(dir).get()?.real.clone()
    }

    fn look(&self, dir: &Path) -> Arc<OnceLock<Folder>> {
        let cell = self.cell(dir);
        cell.get_or_init(|| {
            if self.known_missing(dir) {
                return Folder::at(None);
            }
            let real = std::fs::canonicalize(dir).ok();
            // Not there: is what it is in? The next one may be in it too.
            if real.is_none()
                && let Some(above) = dir.parent().filter(|a| !a.as_os_str().is_empty())
            {
                self.look(above);
            }
            Folder::at(real)
        });
        cell
    }

    /// The file at `path`, if it is one, as an asset refers to it; `base`: the
    /// folder the reference is also relative to.
    pub(crate) fn file(&self, path: &Path, base: Option<&Path>) -> Option<AssetFile> {
        let (dir, name) = (path.parent()?, path.file_name()?);
        let cell = self.look(dir);
        let folder = cell.get()?;
        let real = folder.real.as_deref()?;
        if !folder.may_have(name) {
            return None;
        }
        let path = real.join(name);
        let base = || base.and_then(|b| self.folder(b));
        match std::fs::symlink_metadata(&path) {
            Ok(meta) if meta.is_file() => {
                Some(AssetFile::from_metadata(&path, base().as_deref(), &meta))
            }
            // A link: what it points to.
            Ok(meta) if !meta.is_dir() => AssetFile::from_path(&path, base().as_deref(), false)
                .ok()
                .filter(|_| path.is_file()),
            Ok(_) => None,
            Err(_) => {
                folder.misses.fetch_add(1, Ordering::Relaxed);
                None
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn answers_come_in_order() {
        let items: Vec<usize> = (0..100).collect();
        assert_eq!(at_once(&items, |i| i * 2)[99], 198);
        assert_eq!(at_once(&items, |i| *i), items);
        assert!(at_once(&[] as &[usize], |i| *i).is_empty());
    }

    /// The disk's answers are those of asking for each file on its own, also
    /// once a folder's names are read.
    #[test]
    fn files_are_found_as_the_disk_finds_them() {
        let dir = tempfile::tempdir().unwrap();
        let base = dir.path().join("project");
        let media = dir.path().join("media");
        std::fs::create_dir_all(media.join("folder.png")).unwrap();
        std::fs::create_dir(&base).unwrap();
        std::fs::write(media.join("Clip.mov"), "clip").unwrap();
        std::fs::write(media.join("片段.mov"), "clip").unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(media.join("Clip.mov"), media.join("link.mov")).unwrap();
        let disk = Disk::default();
        for round in 0..3 {
            for name in [
                "Clip.mov",
                "CLIP.MOV",
                "片段.mov",
                "link.mov",
                "folder.png",
                "gone.mov",
                "没有.mov",
            ] {
                // Through another folder, as relative paths go.
                let path = base.join("../media").join(name);
                let want = path
                    .is_file()
                    .then(|| AssetFile::from_path(&path, Some(&base), false).unwrap());
                let got = disk.file(&path, Some(&base));
                assert_eq!(got.is_some(), want.is_some(), "{name}, round {round}");
                if let (Some(got), Some(want)) = (got, want) {
                    assert_eq!((got.size, got.mtime_ms), (want.size, want.mtime_ms));
                    // The name's letters may be the project's.
                    let same = |a: &str, b: &str| a.eq_ignore_ascii_case(b);
                    assert!(same(&got.original, &want.original), "{got:?}, {want:?}");
                    let (a, b) = (got.relative.unwrap(), want.relative.unwrap());
                    assert!(same(&a, &b), "{a}, {b}");
                }
            }
        }
    }

    /// Nothing is asked below a folder that is not there.
    #[test]
    fn a_missing_folder_is_asked_for_once() {
        let dir = tempfile::tempdir().unwrap();
        let disk = Disk::default();
        let gone = dir.path().join("share");
        assert_eq!(disk.file(&gone.join("job/shots/a.mov"), None), None);
        assert!(disk.known_missing(&gone.join("job/other/deep")));
        assert!(!disk.known_missing(&dir.path().join("footage")));
        // Even one made since: the questions are those of one import.
        std::fs::create_dir_all(gone.join("job/other")).unwrap();
        std::fs::write(gone.join("job/other/b.mov"), "b").unwrap();
        assert_eq!(disk.file(&gone.join("job/other/b.mov"), None), None);
    }
}
