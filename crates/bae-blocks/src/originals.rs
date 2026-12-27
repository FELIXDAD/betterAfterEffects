//! The files that documents were opened from (`.psd`, `.ai`), whole: what of one nobody changed is
//! written back from there as it was. A document only says which one it was (`ai:of`, `psd:of`:
//! its fingerprint, before the `:`).
//!
//! One is where it was needed: on this computer, in the cache, as soon as it is opened; in the
//! project's file once it is saved ([`ORIGINALS`]), as it is and not packed, so that a part of it
//! can be read; and with others who have the project open, in its team folder.

use std::fs::{self, File};
use std::io::{self, Read as _, Write as _};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use bae_model::project::{BaezAsset, project_zip};
use bae_model::{Op, PrimTree, PrimType, Stage, Value};
use parking_lot::Mutex;
use rustc_hash::FxHashMap as HashMap;

use crate::ORIGINALS;
use crate::pack::Part;
use crate::shelf::{Stamp, stamp};

/// The attributes that say it, and what the files are called.
const SAID: [(&str, &str); 2] = [("ai:of", "ai"), ("psd:of", "psd")];
/// Those that no project asked for in so long are deleted from the cache.
const KEPT: Duration = Duration::from_secs(14 * 24 * 3600);
/// Copied at a time.
const PIECE: usize = 1 << 20;
/// Of what is being written: not there yet for anybody.
const UNFINISHED: &str = "part";

/// Why one cannot be read.
#[derive(Debug)]
pub enum NoOriginal {
    /// Others have it, and it is on its way.
    NotYet,
    /// It is nowhere.
    Gone,
    /// It is there, but not to be read.
    Unreadable(io::Error),
}

impl std::fmt::Display for NoOriginal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            NoOriginal::NotYet => f.write_str("the original file is not here yet"),
            NoOriginal::Gone => f.write_str("the original file is gone"),
            NoOriginal::Unreadable(e) => write!(f, "the original file cannot be read: {e}"),
        }
    }
}

impl std::error::Error for NoOriginal {}

/// What a save, or a package, takes along.
#[derive(Debug, Default)]
#[must_use]
pub struct OriginalsToSave {
    /// `ProjectContents::also`.
    pub embed: Vec<BaezAsset>,
    pub forget: Vec<String>,
    /// These are nowhere.
    pub missing: Vec<String>,
}

/// The originals of an open project. Clones are the same ones.
#[derive(Clone, Debug)]
pub struct Originals(Arc<Inner>);

#[derive(Debug)]
struct Inner {
    /// In this computer's cache, for all projects: each is there once.
    folder: PathBuf,
    places: Mutex<Places>,
}

#[derive(Debug, Default)]
struct Places {
    project: Option<PathBuf>,
    /// What is in the project's file, as it was then.
    listed: Option<(Stamp, Listed)>,
    team: Option<PathBuf>,
    /// Somebody else has the project open.
    others: bool,
    /// [`Originals::also_in`].
    also_in: Option<PathBuf>,
}

/// By their names.
type Listed = Arc<HashMap<String, Part>>;

impl Originals {
    /// Of a project at `project`, or a new one; `root`: the folder in this computer's cache for
    /// all projects. Nothing is read or made yet.
    pub fn new(root: &Path, project: Option<&Path>) -> Self {
        let places = Places {
            project: project.map(Path::to_owned),
            ..Places::default()
        };
        Originals(Arc::new(Inner {
            folder: folder_of(root),
            places: Mutex::new(places),
        }))
    }

    // ---- putting

    /// Keeps `bytes` as `<fingerprint>.<extension>`, which is its name from now on.
    pub fn put(&self, fingerprint: &str, extension: &str, bytes: &[u8]) -> io::Result<String> {
        let name = named(fingerprint, extension)?;
        if !self.is_here(&name, bytes.len() as u64) {
            let mut new = self.begin()?;
            new.write(bytes)?;
            new.done(&self.0.folder.join(&name))?;
        }
        Ok(name)
    }

    /// Keeps a copy of `file`; its fingerprint is of all of it. `went`: how many bytes were copied,
    /// of how many; `false` stops it, and nothing is left behind.
    pub fn put_file(
        &self,
        file: &Path,
        extension: &str,
        went: &mut dyn FnMut(u64, u64) -> bool,
    ) -> io::Result<String> {
        let mut from = File::open(file)?;
        let all = from.metadata()?.len();
        let mut new = self.begin()?;
        let mut hash = blake3::Hasher::new();
        let mut piece = vec![0; PIECE];
        let mut done = 0;
        loop {
            if !went(done, all.max(done)) {
                return Err(io::ErrorKind::Interrupted.into());
            }
            let n = match from.read(&mut piece) {
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                n => n?,
            };
            if n == 0 {
                break;
            }
            hash.update(&piece[..n]);
            new.write(&piece[..n])?;
            done += n as u64;
        }
        let fingerprint = hash.finalize().to_hex();
        let name = named(&fingerprint[..32], extension)?;
        if !self.is_here(&name, done) {
            new.done(&self.0.folder.join(&name))?;
        }
        Ok(name)
    }

    /// Whether it is in the cache; then it is not old any more.
    fn is_here(&self, name: &str, len: u64) -> bool {
        let file = File::options().append(true).open(self.0.folder.join(name));
        let Ok(file) = file else { return false };
        let _ = file.set_modified(SystemTime::now());
        file.metadata().is_ok_and(|m| m.len() == len)
    }

    fn begin(&self) -> io::Result<New> {
        fs::create_dir_all(&self.0.folder)?;
        New::in_folder(&self.0.folder)
    }

    // ---- getting

    /// How long it is.
    pub fn len(&self, name: &str) -> Result<u64, NoOriginal> {
        self.find(name).map(|part| part.len)
    }

    /// `range` of it, less where it ends before. Reads from the disk: not on the thread of the UI.
    pub fn read(&self, name: &str, range: Range<u64>) -> Result<Vec<u8>, NoOriginal> {
        let part = self.find(name)?;
        let from = range.start.min(part.len);
        let len = range.end.min(part.len).saturating_sub(from);
        let read = part.bytes(from, len as usize);
        read.map_err(NoOriginal::Unreadable)
    }

    /// All of it.
    pub fn read_all(&self, name: &str) -> Result<Vec<u8>, NoOriginal> {
        self.read(name, 0..u64::MAX)
    }

    /// Whether it is nowhere. (One that is on its way or cannot be read now is somewhere.)
    pub fn is_gone(&self, name: &str) -> bool {
        matches!(self.find(name), Err(NoOriginal::Gone))
    }

    fn find(&self, name: &str) -> Result<Part, NoOriginal> {
        if let Ok(part) = Part::whole(&self.0.folder.join(name)) {
            return Ok(part);
        }
        let mut trouble = None;
        match self.in_project() {
            Ok(listed) => {
                if let Some(part) = listed.get(name) {
                    return Ok(part.clone());
                }
            }
            Err(e) => trouble = Some(e),
        }
        let (team, others, also_in) = {
            let places = self.0.places.lock();
            let also_in = places.also_in.clone();
            (places.team.clone(), places.others, also_in)
        };
        if let Some(project) = also_in
            && let Some(part) = in_file(&project)
                .ok()
                .and_then(|(_, l)| l.get(name).cloned())
        {
            return Ok(part);
        }
        if let Some(team) = team
            && let Ok(part) = Part::whole(&team.join(ORIGINALS).join(name))
        {
            return Ok(part);
        }
        Err(match trouble {
            _ if others => NoOriginal::NotYet,
            Some(e) => NoOriginal::Unreadable(e),
            None => NoOriginal::Gone,
        })
    }

    /// What the project's file has. (Its list is read again when it was written.)
    fn in_project(&self) -> io::Result<Listed> {
        let Some(path) = self.0.places.lock().project.clone() else {
            return Ok(Listed::default());
        };
        if path.is_dir() {
            return Ok(Arc::new(in_folder(&path.join(ORIGINALS))));
        }
        let now = match fs::metadata(&path) {
            // (A new project is not there yet.)
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Listed::default()),
            meta => stamp(&meta?),
        };
        {
            let places = self.0.places.lock();
            if let Some((then, listed)) = &places.listed
                && *then == now
                && places.project.as_ref() == Some(&path)
            {
                return Ok(listed.clone());
            }
        }
        let (now, listed) = in_file(&path)?;
        let mut places = self.0.places.lock();
        if places.project.as_ref() == Some(&path) {
            places.listed = Some((now, listed.clone()));
        }
        Ok(listed)
    }

    // ---- saving

    /// What the project's file is to have, of which `needed` are ([`originals_in`]). `tidy`: what
    /// is in it and nobody needs goes: not while others, a version or a branch may.
    pub fn for_save(&self, needed: &[String], tidy: bool) -> io::Result<OriginalsToSave> {
        if needed.is_empty() && !tidy {
            return Ok(OriginalsToSave::default());
        }
        let there = self.in_project()?;
        let mut out = self.bring(needed.iter().filter(|n| !there.contains_key(*n)))?;
        if tidy && out.missing.is_empty() {
            let gone = there.keys().filter(|name| !needed.contains(name));
            out.forget = gone.map(|name| format!("{ORIGINALS}{name}")).collect();
            // (They may be needed again when that is undone.)
            for name in there.keys().filter(|name| !needed.contains(name)) {
                self.to_cache(name)?;
            }
        }
        Ok(out)
    }

    /// All `needed` ones, for a package or another copy that stands for itself.
    pub fn for_copy(&self, needed: &[String]) -> io::Result<OriginalsToSave> {
        self.bring(needed.iter())
    }

    fn bring<'n>(&self, names: impl Iterator<Item = &'n String>) -> io::Result<OriginalsToSave> {
        let mut out = OriginalsToSave::default();
        for name in names {
            match self.to_cache(name)? {
                Some(source) => out.embed.push(BaezAsset {
                    name: format!("{ORIGINALS}{name}"),
                    source,
                }),
                None => out.missing.push(name.clone()),
            }
        }
        Ok(out)
    }

    /// Where it is in the cache, from wherever it is now. `None`: it is nowhere.
    fn to_cache(&self, name: &str) -> io::Result<Option<PathBuf>> {
        let path = self.0.folder.join(name);
        let part = match self.find(name) {
            Ok(part) if self.is_here(name, part.len) => return Ok(Some(path)),
            Ok(part) => part,
            Err(NoOriginal::Unreadable(e)) => return Err(e),
            Err(_) => return Ok(None),
        };
        self.copy(&part, &self.0.folder, &path)?;
        Ok(Some(path))
    }

    fn copy(&self, part: &Part, folder: &Path, to: &Path) -> io::Result<()> {
        fs::create_dir_all(folder)?;
        let mut new = New::in_folder(folder)?;
        let mut at = 0;
        while at < part.len {
            let len = (part.len - at).min(PIECE as u64);
            new.write(&part.bytes(at, len as usize)?)?;
            at += len;
        }
        new.done(to)
    }

    /// The project is at `path` now, and is read from there.
    pub fn saved(&self, path: Option<&Path>) {
        let mut places = self.0.places.lock();
        places.project = path.map(Path::to_owned);
        places.listed = None;
    }

    /// This project is a copy of the one at `project`: what it does not have may be there.
    pub fn also_in(&self, project: &Path) {
        self.0.places.lock().also_in = Some(project.to_owned());
    }

    // ---- with others

    /// The project's team folder, where others put theirs, too: also when nobody is there now.
    pub fn look_in(&self, team: &Path) {
        self.0.places.lock().team = Some(team.to_owned());
    }

    /// Whether somebody else has the project open.
    pub fn others(&self, here: bool) {
        self.0.places.lock().others = here;
    }

    /// Those of `needed` that the others cannot have yet go to them: what is in the project's file
    /// they have. On a thread that may wait.
    pub fn send(&self, needed: &[String]) -> io::Result<()> {
        let Some(team) = self.0.places.lock().team.clone() else {
            return Ok(());
        };
        let folder = team.join(ORIGINALS);
        let there = self.in_project()?;
        for name in needed.iter().filter(|n| !there.contains_key(*n)) {
            let to = folder.join(name);
            if !to.exists()
                && let Ok(part) = Part::whole(&self.0.folder.join(name))
            {
                self.copy(&part, &folder, &to)?;
            }
        }
        Ok(())
    }

    /// Deletes from the cache what no project asked for in two weeks. (`root`: as in
    /// [`Originals::new`].)
    pub fn clean(root: &Path) {
        let entries = fs::read_dir(folder_of(root)).into_iter().flatten();
        for file in entries.flatten() {
            let used = file.metadata().and_then(|m| m.modified()).ok();
            let old = used.is_some_and(|t| t.elapsed().is_ok_and(|e| e > KEPT));
            if old {
                let _ = fs::remove_file(file.path());
            }
        }
    }
}

/// (Beside the folder of blocks: that is cleaned in another way.)
fn folder_of(root: &Path) -> PathBuf {
    root.with_extension("originals")
}

/// Those in the project's file at `path`, and when that was.
fn in_file(path: &Path) -> io::Result<(Stamp, Listed)> {
    let (whole, file) = Part::opened(path)?;
    let now = stamp(&file.metadata()?);
    let mut zip = project_zip(&file, path).map_err(io::Error::other)?;
    let mut out = HashMap::default();
    for i in 0..zip.len() {
        let entry = zip.by_index_raw(i).map_err(io::Error::other)?;
        let Ok(name) = entry.name() else { continue };
        let Some(name) = name.strip_prefix(ORIGINALS).map(str::to_owned) else {
            continue;
        };
        // (A packed one is nobody's of ours.)
        if entry.size() == entry.compressed_size()
            && let Some(from) = entry.data_start()
        {
            out.insert(name, whole.at(from, entry.size()));
        }
    }
    Ok((now, Arc::new(out)))
}

/// The originals in the team folder `team`: name, length, time.
pub(crate) fn in_team(team: &Path) -> Vec<(String, u64, Option<SystemTime>)> {
    let entries = fs::read_dir(team.join(ORIGINALS)).into_iter().flatten();
    let one = |entry: fs::DirEntry| {
        let name = entry.file_name().into_string().ok()?;
        let meta = entry.metadata().ok()?;
        (!name.ends_with(UNFINISHED)).then(|| (name, meta.len(), meta.modified().ok()))
    };
    entries.flatten().filter_map(one).collect()
}

/// What whoever closes the project `file` last takes into it from its team folder: those that
/// `wanted` says and the file does not have.
pub fn originals_from_team(
    team: &Path,
    file: &Path,
    wanted: impl Fn(&str) -> bool,
) -> io::Result<Vec<BaezAsset>> {
    let all = in_team(team);
    if all.is_empty() {
        return Ok(Vec::new());
    }
    let (_, there) = in_file(file)?;
    let new = all
        .into_iter()
        .map(|(name, ..)| name)
        .filter(|name| wanted(name) && !there.contains_key(name));
    let one = |name: String| BaezAsset {
        source: team.join(ORIGINALS).join(&name),
        name: format!("{ORIGINALS}{name}"),
    };
    Ok(new.map(one).collect())
}

fn in_folder(folder: &Path) -> HashMap<String, Part> {
    let entries = fs::read_dir(folder).into_iter().flatten().flatten();
    let one = |entry: fs::DirEntry| {
        let name = entry.file_name().into_string().ok()?;
        Some((name, Part::whole(&entry.path()).ok()?.closed()))
    };
    entries.filter_map(one).collect()
}

/// (It is part of a path: nothing else than letters and digits.)
fn named(fingerprint: &str, extension: &str) -> io::Result<String> {
    let plain = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_alphanumeric());
    match plain(fingerprint) && plain(extension) {
        true => Ok(format!("{fingerprint}.{extension}")),
        false => Err(io::ErrorKind::InvalidInput.into()),
    }
}

/// A file that is not there for anybody before all of it is; dropped before, it is gone.
struct New {
    /// `None`: it is where it is to be.
    file: Option<File>,
    path: PathBuf,
}

impl New {
    fn in_folder(folder: &Path) -> io::Result<Self> {
        let path = folder.join(format!("{}.{UNFINISHED}", crate::store::new_id()));
        let file = Some(File::create_new(&path)?);
        Ok(New { file, path })
    }

    fn write(&mut self, bytes: &[u8]) -> io::Result<()> {
        self.file
            .as_mut()
            .map_or(Ok(()), |file| file.write_all(bytes))
    }

    fn done(mut self, to: &Path) -> io::Result<()> {
        if let Some(file) = &self.file {
            file.sync_all()?;
        }
        // (Windows does not rename one that is open.)
        let file = self.file.take();
        drop(file);
        fs::rename(&self.path, to).inspect_err(|_| _ = fs::remove_file(&self.path))
    }
}

impl Drop for New {
    fn drop(&mut self) {
        if self.file.take().is_some() {
            let _ = fs::remove_file(&self.path);
        }
    }
}

/// The names of the originals that documents of `stage` were opened from, each once: those there
/// are, and with `undone` also those that come back when somebody goes back.
pub fn originals_in(stage: &Stage, undone: bool) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut last = [""; SAID.len()].map(str::to_owned);
    let mut say = |attr: &str, value: Option<&Value>| {
        let Some(kind) = SAID.iter().position(|(name, _)| *name == attr) else {
            return;
        };
        let Some(of) = value.and_then(Value::as_str) else {
            return;
        };
        let fingerprint = of.split(':').next().unwrap_or_default();
        // (One after the other they are of the same.)
        if !fingerprint.is_empty() && last[kind] != fingerprint {
            fingerprint.clone_into(&mut last[kind]);
            let name = format!("{fingerprint}.{}", SAID[kind].1);
            if !out.contains(&name) {
                out.push(name);
            }
        }
    };
    let kinds = [PrimType::DRAWING, PrimType::PHOTO];
    if kinds.iter().any(|kind| !stage.prims_of(kind).is_empty()) {
        for layer in stage.sublayers() {
            for spec in layer.paths().filter_map(|path| layer.spec(path)) {
                for (name, _) in SAID {
                    if let Some(attr) = spec.attrs.get(name) {
                        say(name, attr.value.as_ref());
                    }
                }
            }
        }
    }
    if undone {
        for op in stage.undo_ops() {
            match op {
                Op::SetValue { attr, value, .. } => say(attr, value.as_ref()),
                Op::SetAttr {
                    attr,
                    spec: Some(spec),
                    ..
                } => say(attr, spec.value.as_ref()),
                Op::RestorePrim { tree, .. } => in_tree(tree, &mut say),
                _ => {}
            }
        }
    }
    out.sort_unstable();
    out
}

fn in_tree(tree: &PrimTree, say: &mut impl FnMut(&str, Option<&Value>)) {
    for (name, _) in SAID {
        if let Some(attr) = tree.spec.attrs.get(name) {
            say(name, attr.value.as_ref());
        }
    }
    tree.children.iter().for_each(|t| in_tree(t, say));
}
