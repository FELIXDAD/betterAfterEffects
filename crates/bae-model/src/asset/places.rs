//! Where footage is on this computer, kept out of the project.
//!
//! A project goes to other people: a `.baez` with its footage in it, a `.bae`
//! over a NAS. The folders of whoever imported the footage, with their user
//! name, are of no use there. The project says where a file is from itself
//! (`file:relative`) or in it (`assets/…`), and names the rest
//! `local:<key>/<name>`: what the key stands for is in a list on this computer.
//! One that carries its footage says no folder at all. A plain `.bae` whose
//! footage is on another disk, or far from it, says the whole path, which
//! nobody could find otherwise; far away on the same disk, the way from the
//! project too: a share is `/Volumes/NAS` on one computer and `Z:` on another.
//!
//! The app and the MCP server keep such a list ([`keep_in`]); without one
//! (tests, tools that read a project) references are stored as they are given.

use std::borrow::Cow;
use std::collections::HashMap;
use std::io::{Read as _, Seek as _, Write as _};
use std::path::{Path, PathBuf};
use std::sync::RwLock;
use std::time::{Duration, Instant};

use super::{AssetFile, is_absolute, name_of, to_slash};

const LOCAL: &str = "local:";

/// Folders between the project and its footage beyond which a relative path
/// says less than the whole one.
const NEAR: usize = 4;

/// More entries than this are cut to the last half of them.
const MOST: usize = 40_000;

static PLACES: RwLock<Option<Places>> = RwLock::new(None);

/// The list: a line for each file, `<key>\t<path>`. Every BAE of this user
/// adds to the same one, so it is read again for a key it does not have.
#[derive(Default)]
struct Places {
    list: PathBuf,
    /// How much of the list was read.
    read: u64,
    looked: Option<Instant>,
    paths: HashMap<String, String>,
    keys: HashMap<String, String>,
    project: Option<Base>,
}

/// Where a project is, or will be once it is saved, as its footage is seen
/// from there ([`AssetFile::stored_at`]).
#[derive(Clone, Debug)]
pub struct Place(Option<Base>);

impl Place {
    /// Resolves the path on disk: not on the UI thread.
    pub fn of(location: &Path) -> Self {
        Place(Base::of(location))
    }
}

/// What relative paths of a project start at.
#[derive(Clone, Debug)]
struct Base {
    path: String,
    /// The project is a file, `path` itself.
    itself: bool,
    /// The project carries its footage (`.baez`).
    carries: bool,
}

impl Base {
    fn of(location: &Path) -> Option<Base> {
        let base = crate::project::base_dir(location)?;
        let whole = std::fs::canonicalize(base).or_else(|_| {
            // Not written yet.
            let folder = std::fs::canonicalize(crate::project::folder_of(base))?;
            Ok::<_, std::io::Error>(folder.join(base.file_name().unwrap_or_default()))
        });
        let carries = crate::project::is_baez(location);
        Some(Base {
            path: to_slash(whole.as_deref().unwrap_or(base)),
            itself: !carries && !location.is_dir(),
            carries,
        })
    }
}

/// From now on what the commands write about footage does not say where it is
/// on this computer; `list` does. For the whole process.
pub fn keep_in(list: &Path) {
    let mut places = Places {
        list: list.to_owned(),
        ..Places::default()
    };
    places.read_list();
    if places.paths.len() > MOST {
        places.shorten();
    }
    *PLACES.write().unwrap() = Some(places);
}

/// The open project is at `place` (`None`: not saved yet).
pub fn project_is_at(place: Option<Place>) {
    if let Some(places) = PLACES.write().unwrap().as_mut() {
        places.project = place.and_then(|Place(base)| base);
    }
}

/// The path that `original`, as a project has it, stands for on this
/// computer. As it is where it does not stand for one here.
pub fn known(original: &str) -> Cow<'_, str> {
    let Some((key, _)) = local(original) else {
        return Cow::Borrowed(original);
    };
    {
        let places = PLACES.read().unwrap();
        let Some(places) = places.as_ref() else {
            return Cow::Borrowed(original);
        };
        if let Some(path) = places.paths.get(key) {
            return Cow::Owned(path.clone());
        }
        // Another BAE may have added it; not looked for at every frame.
        if (places.looked).is_some_and(|at| at.elapsed() < Duration::from_secs(2)) {
            return Cow::Borrowed(original);
        }
    }
    let mut places = PLACES.write().unwrap();
    let Some(places) = places.as_mut() else {
        return Cow::Borrowed(original);
    };
    places.read_list();
    match places.paths.get(key) {
        Some(path) => Cow::Owned(path.clone()),
        None => Cow::Borrowed(original),
    }
}

/// `original` as the user is told about it: the path where it is known, else
/// the file's name.
pub fn shown(original: &str) -> Cow<'_, str> {
    match known(original) {
        Cow::Borrowed(original) => match local(original) {
            Some((_, name)) => Cow::Borrowed(name),
            None => Cow::Borrowed(original),
        },
        path => path,
    }
}

/// `original` as the open project stores it, for a file that is not there.
pub fn named(original: &str) -> String {
    let file = AssetFile {
        relative: None,
        original: original.to_owned(),
        size: 0,
        mtime_ms: None,
        hash: None,
        trim_start: None,
    };
    file.stored().original
}

fn local(original: &str) -> Option<(&str, &str)> {
    original.strip_prefix(LOCAL)?.split_once('/')
}

impl AssetFile {
    /// The reference as the open project stores it.
    pub(super) fn stored(&self) -> AssetFile {
        if !is_absolute(&self.original) {
            return self.clone();
        }
        match PLACES.write().unwrap().as_mut() {
            Some(places) => {
                let base = places.project.clone();
                places.refer(self, base.as_ref())
            }
            None => self.clone(),
        }
    }

    /// The reference as a project at `place` stores it, for one that is saved
    /// there ([`AssetFile::to_ops_as_is`]). Without a list, only what
    /// `relative` says changes.
    #[must_use]
    pub fn stored_at(&self, place: &Place) -> AssetFile {
        if !is_absolute(&self.original) {
            return self.clone();
        }
        let base = place.0.as_ref();
        match PLACES.write().unwrap().as_mut() {
            Some(places) => places.refer(self, base),
            None => AssetFile {
                relative: match self.is_embedded() {
                    true => self.relative.clone(),
                    false => base.and_then(|b| Some(b.relative(&self.original)?.0)),
                },
                ..self.clone()
            },
        }
    }
}

impl Places {
    fn refer(&mut self, file: &AssetFile, base: Option<&Base>) -> AssetFile {
        let (relative, near) = match base {
            Some(base) if !file.is_embedded() => match base.relative(&file.original) {
                Some((relative, near)) => (Some(relative), near),
                None => (None, false),
            },
            _ => (file.relative.clone(), file.relative.is_some()),
        };
        let findable = near || base.is_none_or(|base| base.carries);
        AssetFile {
            original: match findable {
                true => format!(
                    "{LOCAL}{}/{}",
                    self.key(&file.original),
                    name_of(&file.original)
                ),
                false => file.original.clone(),
            },
            relative,
            ..file.clone()
        }
    }

    fn key(&mut self, path: &str) -> String {
        if let Some(key) = self.keys.get(path) {
            return key.clone();
        }
        let key = crate::project::random_id()[..16].to_owned();
        // One write, so that two processes do not mix their lines.
        let line = format!("{key}\t{path}\n");
        let added = std::fs::create_dir_all(crate::project::folder_of(&self.list)).and_then(|()| {
            let mut list = std::fs::File::options()
                .create(true)
                .append(true)
                .open(&self.list)?;
            list.write_all(line.as_bytes())
        });
        if let Err(error) = added {
            // Known until BAE ends, and found through the project after that.
            tracing::warn!("{}: {error}", self.list.display());
        }
        self.add(key.clone(), path.to_owned());
        key
    }

    fn add(&mut self, key: String, path: String) {
        self.keys.insert(path.clone(), key.clone());
        self.paths.insert(key, path);
    }

    /// Reads what was added to the list since.
    fn read_list(&mut self) {
        self.looked = Some(Instant::now());
        let Ok(mut list) = std::fs::File::open(&self.list) else {
            return;
        };
        let length = list.metadata().map_or(0, |m| m.len());
        if length < self.read {
            // Somebody shortened it.
            self.read = 0;
        }
        let mut new = Vec::new();
        if list.seek(std::io::SeekFrom::Start(self.read)).is_err()
            || list.read_to_end(&mut new).is_err()
        {
            return;
        }
        // Whole lines only.
        let end = new.iter().rposition(|b| *b == b'\n').map_or(0, |i| i + 1);
        self.read += end as u64;
        for line in String::from_utf8_lossy(&new[..end]).lines() {
            if let Some((key, path)) = line.split_once('\t') {
                self.add(key.to_owned(), path.to_owned());
            }
        }
    }

    /// Keeps the entries added last.
    fn shorten(&self) {
        let Ok(text) = std::fs::read_to_string(&self.list) else {
            return;
        };
        let lines: Vec<&str> = text.lines().collect();
        let mut kept = lines[lines.len() - MOST / 2..].join("\n");
        kept.push('\n');
        let _ = crate::project::write_atomic(&self.list, kept.as_bytes());
    }
}

impl Base {
    /// What `file:relative` says about the file at `path`, and whether that is
    /// all the project says ([`Base::way_to`]).
    fn relative(&self, path: &str) -> Option<(String, bool)> {
        // The next save takes it in.
        self.way_to(path).filter(|_| !self.carries)
    }

    /// `path` from the project, if it is on the same volume and does not lead
    /// through somebody's home folder, and whether it is near: from far away
    /// it says no less than the whole path, and is lost sooner when the
    /// project moves.
    fn way_to(&self, path: &str) -> Option<(String, bool)> {
        let base: Vec<&str> = self.path.split('/').collect();
        let path: Vec<&str> = path.split('/').collect();
        let volume = volume(&path);
        if volume != self::volume(&base) || !same_start(&base, &path, volume) {
            return None;
        }
        let common = base.iter().zip(&path).take_while(|(a, b)| a == b).count();
        let up = base.len() - common;
        if common < home(&path) {
            return None;
        }
        let mut parts = vec![".."; up];
        parts.extend(&path[common..]);
        let near = up.saturating_sub(usize::from(self.itself)) <= NEAR;
        Some((parts.join("/"), near))
    }
}

/// How many parts of `path` name the volume it is on.
fn volume(path: &[&str]) -> usize {
    match path {
        ["", "", _, _, ..] => 4,
        ["", "Volumes" | "mnt", _, ..] => 3,
        ["", "media", _, _, ..] => 4,
        _ => 1,
    }
}

/// How many parts of `path` name somebody's home folder (0: it is in none).
fn home(path: &[&str]) -> usize {
    match path {
        [_, users, _, _, ..]
            if ["users", "home"]
                .iter()
                .any(|u| users.eq_ignore_ascii_case(u)) =>
        {
            3
        }
        _ => 0,
    }
}

fn same_start(a: &[&str], b: &[&str], parts: usize) -> bool {
    let start = |p: &[&str]| {
        p.iter()
            .take(parts)
            .map(|s| s.to_lowercase())
            .collect::<Vec<_>>()
    };
    start(a) == start(b)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn near(base: &str, itself: bool, path: &str) -> Option<String> {
        Base {
            path: base.into(),
            itself,
            carries: false,
        }
        .way_to(path)
        .and_then(|(relative, near)| near.then_some(relative))
    }

    #[test]
    fn what_is_near_a_project() {
        let bae = |base: &str, path: &str| near(base, true, path);
        assert_eq!(
            bae(
                "/Volumes/NAS/film/cut/A.bae",
                "/Volumes/NAS/film/shots/a.mov"
            ),
            Some("../../shots/a.mov".into())
        );
        assert_eq!(
            bae("D:/film/A.bae", "D:/footage/a.mov"),
            Some("../../footage/a.mov".into())
        );
        assert_eq!(
            bae("//nas/share/A.bae", "//nas/share/b/a.mov"),
            Some("../b/a.mov".into())
        );
        assert_eq!(
            near("/w/film", false, "/w/film/a.mov"),
            Some("a.mov".into())
        );
        // One's own home folder is not said.
        assert_eq!(
            bae("/Users/me/Film/A.bae", "/Users/me/Desktop/a.mov"),
            Some("../../Desktop/a.mov".into())
        );
        for (base, path) in [
            // Other disks and shares.
            ("/Volumes/NAS/A.bae", "/Volumes/SSD/a.mov"),
            ("/Volumes/NAS/A.bae", "/Users/me/a.mov"),
            ("D:/A.bae", "C:/a.mov"),
            ("//nas/share/A.bae", "//nas/other/a.mov"),
            // Through somebody's home folder.
            ("/film/A.bae", "/Users/me/Desktop/a.mov"),
            ("C:/film/A.bae", "C:/Users/me/a.mov"),
            ("/Users/you/A.bae", "/Users/me/a.mov"),
            // Far away.
            ("/a/b/c/d/e/f/A.bae", "/a/x.mov"),
        ] {
            assert_eq!(bae(base, path), None, "{base} {path}");
        }
    }
}
