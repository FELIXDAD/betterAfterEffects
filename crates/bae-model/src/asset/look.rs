//! Looking for footage that is not where the project says, every few seconds
//! while it is missing: in the folders [`AssetResolver::resolve`] searches, but
//! once for all files, and the folders are only read again when one of them
//! changed.

use crate::ColdSort as _;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

use super::{AssetFile, AssetResolver, matches};
use crate::PrimPath;

/// Folder entries looked at before giving up, as [`AssetResolver::resolve`].
const MOST: usize = 20_000;

/// What is known about the folders since they were read.
#[derive(Debug, Default)]
pub struct FolderLook {
    files: Vec<(PrimPath, AssetFile)>,
    roots: Vec<PathBuf>,
    /// The folders read, and when each had changed last. Also those that could
    /// not be read: a disk that is away has no time, and one when it is back.
    folders: Vec<(PathBuf, Option<SystemTime>)>,
    /// The files with the names sought (in lower case), in the order they
    /// were come across.
    named: HashMap<String, Vec<PathBuf>>,
    /// The folders are read once more: what came in just after they were read
    /// may have left the time as it was. (Windows' clock moves every 16 ms, a
    /// disk may tell the time to two seconds only.)
    once_more: bool,
    looked: Option<Instant>,
    /// How often the folders were read.
    #[cfg(test)]
    reads: usize,
}

impl FolderLook {
    /// Where each of `files` is, those that are found. Whether a folder
    /// changed is asked at most every `pause`; blocks on the disk.
    pub fn find(
        &mut self,
        resolver: &AssetResolver,
        files: Vec<(PrimPath, AssetFile)>,
        pause: Duration,
    ) -> HashMap<PrimPath, PathBuf> {
        if files.is_empty() {
            *self = Self::default();
            return HashMap::new();
        }
        let roots = resolver.base_dir.iter().chain(&resolver.search_dirs);
        let roots: Vec<PathBuf> = roots.cloned().collect();
        let others = files != self.files || roots != self.roots;
        if others || self.looked.is_none_or(|at| at.elapsed() >= pause) {
            let changed =
                !others && (self.folders.iter()).any(|(folder, time)| changed_at(folder) != *time);
            if others || changed || self.once_more {
                (self.files, self.roots) = (files, roots);
                self.once_more = others || changed;
                self.read(resolver.search_depth);
            }
            self.looked = Some(Instant::now());
        }
        // A file still being copied gets its size without its folder changing.
        let there = |file: &AssetFile| {
            let named = self.named.get(&file.file_name().to_ascii_lowercase())?;
            named.iter().find(|path| matches(path, file, &|| false))
        };
        let found = self.files.iter();
        found
            .filter_map(|(item, file)| Some((item.clone(), there(file)?.clone())))
            .collect()
    }

    fn read(&mut self, depth: usize) {
        #[cfg(test)]
        {
            self.reads += 1;
        }
        self.folders.clear();
        self.named.clear();
        let names = self.files.iter();
        let names = names.map(|(_, file)| file.file_name().to_ascii_lowercase());
        let names: HashSet<String> = names.collect();
        let mut budget = MOST;
        for root in self.roots.clone() {
            self.read_folder(root, depth, &names, &mut budget);
        }
    }

    fn read_folder(
        &mut self,
        folder: PathBuf,
        depth: usize,
        names: &HashSet<String>,
        budget: &mut usize,
    ) {
        // Before it is read: what comes in meanwhile is a change.
        let time = changed_at(&folder);
        let entries = fs::read_dir(&folder);
        self.folders.push((folder, time));
        let Ok(entries) = entries else {
            return;
        };
        let mut inside = Vec::new();
        for entry in entries.flatten() {
            if *budget == 0 {
                return;
            }
            *budget -= 1;
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
            if kind.is_dir() {
                // (Written to with every edit while a project is open.)
                if !(name.starts_with('.') && name.ends_with(crate::project::TEAM_SUFFIX)) {
                    inside.push(entry.path());
                }
            } else if names.contains(&name) {
                self.named.entry(name).or_default().push(entry.path());
            }
        }
        if depth > 0 {
            inside.cold_sort();
            for folder in inside {
                self.read_folder(folder, depth - 1, names, budget);
            }
        }
    }
}

fn changed_at(folder: &Path) -> Option<SystemTime> {
    fs::metadata(folder).and_then(|m| m.modified()).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(name: &str) -> (PrimPath, AssetFile) {
        let file = AssetFile {
            relative: None,
            original: format!("local:1/{name}"),
            size: 4,
            mtime_ms: None,
            hash: None,
            trim_start: None,
        };
        (PrimPath::new(&format!("/{}", &name[..1])).unwrap(), file)
    }

    #[test]
    fn folders_are_read_again_only_when_they_changed() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let (deep, team) = (root.join("a/b"), root.join(".film.baez-team"));
        fs::create_dir_all(&deep).unwrap();
        fs::create_dir_all(&team).unwrap();
        let resolver = AssetResolver::new(Some(root.to_owned()), Vec::new());
        let files = || vec![file("A.png"), file("b.png")];
        let mut look = FolderLook::default();
        let mut find = |files, pause| {
            let found = look.find(&resolver, files, pause);
            let mut found: Vec<_> = found.into_values().collect();
            found.sort();
            (found, look.reads)
        };
        // A change just after the last may have the same time.
        let later = || std::thread::sleep(Duration::from_millis(50));
        let now = Duration::ZERO;
        // Read, and once more: something may have come in meanwhile.
        assert_eq!(find(files(), now), (vec![], 1));
        assert_eq!(find(files(), now), (vec![], 2));
        // Nothing new; nor what the team's edits write.
        later();
        fs::write(team.join("1.edits"), b"edit").unwrap();
        assert_eq!(find(files(), now), (vec![], 2));
        // A copy that is not whole yet, deep down: the folders are read, and
        // once more; then only the file is looked at.
        let (a, b) = (deep.join("a.PNG"), root.join("b.png"));
        fs::write(&a, b"aa").unwrap();
        assert_eq!(find(files(), now), (vec![], 3));
        assert_eq!(find(files(), now), (vec![], 4));
        fs::write(&a, b"aaaa").unwrap();
        assert_eq!(find(files(), now), (vec![a.clone()], 4));
        // Not asked before the pause is over.
        later();
        fs::write(&b, b"bbbb").unwrap();
        let hour = Duration::from_secs(3600);
        assert_eq!(find(files(), hour), (vec![a.clone()], 4));
        assert_eq!(find(files(), now), (vec![a.clone(), b.clone()], 5));
        assert_eq!(find(files(), now).1, 6);
        // Gone again.
        later();
        fs::remove_file(&a).unwrap();
        assert_eq!(find(files(), hour), (vec![b.clone()], 6));
        assert_eq!(find(files(), now), (vec![b.clone()], 7));
        // Another file is sought: at once.
        assert_eq!(find(vec![file("b.png")], hour), (vec![b], 8));
        assert_eq!(find(vec![], now).0, Vec::<PathBuf>::new());
    }

    /// Looks for a file `a.png` in `root`, again and again.
    fn finder(root: &Path) -> impl FnMut() -> Option<PathBuf> {
        let resolver = AssetResolver::new(Some(root.to_owned()), Vec::new());
        let mut look = FolderLook::default();
        move || {
            let found = look.find(&resolver, vec![file("a.png")], Duration::ZERO);
            found.into_values().next()
        }
    }

    /// What came in just after a folder was read may leave its time as it was.
    #[test]
    fn a_file_that_came_in_without_a_new_time_is_found() {
        let dir = tempfile::tempdir().unwrap();
        let mut find = finder(dir.path());
        let time = changed_at(dir.path()).unwrap();
        assert_eq!(find(), None);
        let path = dir.path().join("a.png");
        fs::write(&path, b"1234").unwrap();
        // (Windows does not open a folder like this, but its clock is slow.)
        if cfg!(unix) {
            let folder = fs::File::open(dir.path()).unwrap();
            folder.set_modified(time).unwrap();
        }
        assert_eq!(find(), Some(path));
    }

    #[test]
    fn a_disk_that_was_not_there_at_first_is_read() {
        let dir = tempfile::tempdir().unwrap();
        let disk = dir.path().join("disk");
        let mut find = finder(&disk);
        assert_eq!([find(), find(), find()], [None, None, None]);
        fs::create_dir(&disk).unwrap();
        let path = disk.join("a.png");
        fs::write(&path, b"1234").unwrap();
        assert_eq!(find(), Some(path));
    }

    #[test]
    fn a_disk_that_was_away_is_read_again() {
        let dir = tempfile::tempdir().unwrap();
        let (disk, away) = (dir.path().join("disk"), dir.path().join("away"));
        let path = disk.join("deep/a.png");
        fs::create_dir_all(disk.join("deep")).unwrap();
        fs::write(&path, b"1234").unwrap();
        let mut find = finder(&disk);
        assert_eq!(find().as_ref(), Some(&path));
        fs::rename(&disk, &away).unwrap();
        assert_eq!([find(), find(), find()], [None, None, None]);
        fs::rename(&away, &disk).unwrap();
        assert_eq!(find(), Some(path));
    }

    /// The same file as [`AssetResolver::resolve`] finds.
    #[test]
    fn the_first_of_several_is_found_as_ever() {
        let dir = tempfile::tempdir().unwrap();
        for folder in ["z", "m/n", "m", "a/b/c/d/e"] {
            fs::create_dir_all(dir.path().join(folder)).unwrap();
            fs::write(dir.path().join(folder).join("x.mov"), b"1234").unwrap();
        }
        let resolver = AssetResolver::new(Some(dir.path().to_owned()), Vec::new());
        let mut file = AssetFile::from_path(&dir.path().join("z/x.mov"), None, false).unwrap();
        file.original = "/gone/x.mov".into();
        let item = PrimPath::new("/x").unwrap();
        let found = FolderLook::default().find(
            &resolver,
            vec![(item.clone(), file.clone())],
            Duration::ZERO,
        );
        assert_eq!(found[&item], dir.path().join("m/x.mov"));
        assert_eq!(resolver.resolve(&file).path(), Some(&*found[&item]));
    }
}
