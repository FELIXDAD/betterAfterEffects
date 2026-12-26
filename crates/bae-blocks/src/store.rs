//! The blocks of an open project.

use std::collections::VecDeque;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use bae_model::project::{BaezAsset, project_zip};
use bae_model::{BlockName, PrimType, Stage, Value};
use parking_lot::{Condvar, Mutex};
use rayon::prelude::*;
use rustc_hash::{FxHashMap as HashMap, FxHashSet as HashSet};

use crate::pack::{Part, Place, Writer};
use crate::record::Record;

/// Where they are in a project's file, and in its team folder.
pub const FOLDER: &str = "assets/blocks/";
const EXT: &str = "blocks";
/// A file of blocks is not made longer than this; the next one goes on.
const FULL: u64 = 256 << 20;
/// So many blocks are packed at a time.
const BATCH: usize = 64;
/// Between looks for blocks that others have not sent yet.
const LOOK_AGAIN: Duration = Duration::from_millis(300);
/// What a program left behind that ended without closing its project is kept so long.
const KEPT: Duration = Duration::from_secs(14 * 24 * 3600);
/// Bytes in memory, unless it is said.
const MEMORY: u64 = 512 << 20;

/// A block that is nowhere, or only damaged.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NotThere(pub BlockName);

impl std::fmt::Display for NotThere {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "block {} is not there", self.0)
    }
}

impl std::error::Error for NotThere {}

/// The blocks of an open project. Clones are the same ones.
#[derive(Clone, Debug)]
pub struct Blocks(Arc<Inner>);

#[derive(Debug)]
struct Inner {
    /// The folder of all projects' blocks on this computer.
    root: PathBuf,
    /// This one's in it: made with the first block.
    own: PathBuf,
    state: Mutex<State>,
    /// Something is to be written, or was.
    changed: Condvar,
}

#[derive(Default)]
struct State {
    memory: HashMap<BlockName, Kept>,
    bytes: u64,
    limit: u64,
    clock: u64,
    /// Where those are that are on a disk.
    places: HashMap<BlockName, (usize, Place)>,
    sources: Vec<Source>,
    /// Damaged there.
    bad: HashSet<(usize, BlockName)>,
    /// To be written yet.
    queue: VecDeque<BlockName>,
    /// The thread that writes them is there.
    writing: bool,
    closed: bool,
    trouble: Option<String>,
    project: Option<Project>,
    /// What was left of earlier programs was looked through.
    searched_left: bool,
    team: Option<Team>,
    wanted: HashMap<BlockName, Vec<Ready>>,
    looking: bool,
}

type Ready = Arc<dyn Fn() + Send + Sync>;

impl std::fmt::Debug for State {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("State")
            .field("memory", &self.memory.len())
            .field("bytes", &self.bytes)
            .field("places", &self.places.len())
            .field("queue", &self.queue.len())
            .field("wanted", &self.wanted.len())
            .finish_non_exhaustive()
    }
}

struct Kept {
    record: Arc<Record>,
    used: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    /// Written by this program.
    Own,
    /// By one that ended.
    Left,
    Project,
    Team,
}

/// A file of blocks.
#[derive(Debug)]
struct Source {
    kind: Kind,
    part: Part,
    /// How far it was read.
    listed: u64,
    /// It is not read any more: the project's file was written anew.
    gone: bool,
}

#[derive(Debug)]
struct Project {
    path: PathBuf,
    stamp: Option<Stamp>,
    /// The entry of each of its sources.
    entries: Vec<(String, usize)>,
}

type Stamp = (u64, Option<SystemTime>);

fn stamp(path: &Path) -> Option<Stamp> {
    let meta = fs::metadata(path).ok()?;
    Some((meta.len(), meta.modified().ok()))
}

#[derive(Debug)]
struct Team {
    folder: PathBuf,
    who: String,
    /// Taken while it writes.
    writer: Option<Writer>,
    /// Those that are for the others, too.
    queue: VecDeque<BlockName>,
    /// Some of them are being written.
    busy: bool,
}

/// A number nobody else has.
fn new_id() -> String {
    use std::hash::{BuildHasher as _, RandomState};
    let n = RandomState::new().hash_one((SystemTime::now(), std::process::id()));
    format!("{n:016x}")
}

impl Blocks {
    /// Of a project that was opened from `project`, or is new; `root`: the folder in this
    /// computer's cache for the blocks of all projects. Nothing is read or made yet.
    pub fn new(root: &Path, project: Option<&Path>) -> Self {
        let blocks = Blocks(Arc::new(Inner {
            root: root.to_owned(),
            own: root.join(new_id()),
            state: Mutex::new(State {
                limit: MEMORY,
                ..State::default()
            }),
            changed: Condvar::new(),
        }));
        blocks.set_project(project);
        blocks
    }

    /// So many bytes of them may stay in memory. (Those not written yet do in any case.)
    pub fn set_memory(&self, bytes: u64) {
        let mut state = self.0.state.lock();
        state.limit = bytes;
        state.make_room(0);
    }

    pub fn memory(&self) -> u64 {
        self.0.state.lock().bytes
    }

    /// Why blocks could not be written on this computer, while that is so: they stay in memory.
    pub fn trouble(&self) -> Option<String> {
        self.0.state.lock().trouble.clone()
    }

    // ---- putting

    /// Keeps `record`; it is written on this computer in the background.
    pub fn put(&self, record: Record) -> BlockName {
        let name = record.name();
        let mut state = self.0.state.lock();
        if state.memory.contains_key(&name) || state.places.contains_key(&name) {
            return name;
        }
        state.keep(name, Arc::new(record));
        state.queue.push_back(name);
        if let Some(team) = &mut state.team {
            team.queue.push_back(name);
        }
        self.start_writing(&mut state);
        name
    }

    fn start_writing(&self, state: &mut State) {
        self.0.changed.notify_all();
        if std::mem::replace(&mut state.writing, true) {
            return;
        }
        let inner = Arc::downgrade(&self.0);
        let thread = std::thread::Builder::new().name("bae-blocks".into());
        let spawned = thread.spawn(move || {
            let mut writer = None;
            // (It ends with the last who has the blocks.)
            while let Some(inner) = inner.upgrade() {
                if !inner.write_some(&mut writer) {
                    break;
                }
            }
        });
        if let Err(e) = spawned {
            state.writing = false;
            state.trouble = Some(e.to_string());
        }
    }

    /// Waits until all that was put is on this computer's disk (or cannot be: [`Blocks::trouble`]).
    pub fn flush(&self) {
        let mut state = self.0.state.lock();
        let to_do = |s: &State| {
            let team = s.team.as_ref();
            let team = team.is_some_and(|t| t.busy || !t.queue.is_empty());
            (!s.queue.is_empty() || team) && s.trouble.is_none() && s.writing
        };
        while to_do(&state) {
            self.0
                .changed
                .wait_for(&mut state, Duration::from_millis(100));
        }
    }

    // ---- getting

    /// If it is in memory.
    pub fn get(&self, name: BlockName) -> Option<Arc<Record>> {
        self.0.state.lock().used(name)
    }

    /// From wherever it is. Reads from the disk: not on the thread of the UI.
    pub fn read(&self, name: BlockName) -> Result<Arc<Record>, NotThere> {
        if let Some(record) = self.get(name) {
            return Ok(record);
        }
        let inner = &*self.0;
        if let Some(record) = inner.read_known(name) {
            return Ok(record);
        }
        let found = Inner::LOOKS
            .iter()
            .find_map(|look| look(inner).then(|| inner.read_known(name))?);
        found.ok_or(NotThere(name))
    }

    /// Looks for these in the background; `ready` is called when some of them are in memory, more
    /// than once if they come one after the other. Those that are nowhere yet are looked for again
    /// until they come ([`Blocks::missing`]).
    pub fn want(&self, names: &[BlockName], ready: impl Fn() + Send + Sync + 'static) {
        let ready: Ready = Arc::new(ready);
        let blocks = self.clone();
        let names = names.to_vec();
        rayon::spawn(move || {
            let found = names.par_iter().filter(|name| match blocks.read(**name) {
                Ok(_) => true,
                Err(NotThere(name)) => {
                    let mut state = blocks.0.state.lock();
                    state.wanted.entry(name).or_default().push(ready.clone());
                    false
                }
            });
            if found.count() > 0 {
                ready();
            }
            blocks.look_again();
        });
    }

    /// Those that somebody wants and that are nowhere, so far.
    pub fn missing(&self) -> Vec<BlockName> {
        let state = self.0.state.lock();
        let mut missing: Vec<_> = state.wanted.keys().copied().collect();
        missing.sort_unstable();
        missing
    }

    /// Looks for the missing ones every now and then, as long as there are some.
    fn look_again(&self) {
        let mut state = self.0.state.lock();
        if state.wanted.is_empty() || std::mem::replace(&mut state.looking, true) {
            return;
        }
        drop(state);
        let inner = Arc::downgrade(&self.0);
        let look = move || {
            loop {
                std::thread::sleep(LOOK_AGAIN);
                let Some(inner) = inner.upgrade() else { return };
                let blocks = Blocks(inner);
                blocks.0.look_in_team();
                blocks.0.look_in_project();
                for name in blocks.missing() {
                    if blocks.read(name).is_ok() {
                        let ready = blocks.0.state.lock().wanted.remove(&name);
                        ready.into_iter().flatten().for_each(|ready| ready());
                    }
                }
                let mut state = blocks.0.state.lock();
                if state.wanted.is_empty() || state.closed {
                    state.looking = false;
                    return;
                }
            }
        };
        let thread = std::thread::Builder::new().name("bae-blocks-look".into());
        if thread.spawn(look).is_err() {
            self.0.state.lock().looking = false;
        }
    }

    // ---- saving

    /// The files to take into the project's with a save (`ProjectContents::embed`), and those in
    /// it that are not needed any more (`without_files`), so that the blocks `needed` are in it.
    /// `tidy`: also without waste, if there is much; not while something else may need it (named
    /// versions that were not looked at).
    ///
    /// Then [`Blocks::saved`], also after one that failed.
    pub fn for_save(
        &self,
        needed: impl IntoIterator<Item = BlockName>,
        tidy: bool,
    ) -> io::Result<(Vec<BaezAsset>, Vec<String>)> {
        let mut needed: Vec<BlockName> = needed.into_iter().collect();
        needed.sort_unstable();
        needed.dedup();
        if needed.is_empty() && self.0.state.lock().project.is_none() {
            return Ok((Vec::new(), Vec::new()));
        }
        self.flush();
        self.0.look_in_project();
        let (new, forget) = self.0.state.lock().to_save(&needed, tidy);
        if new.is_empty() {
            return Ok((Vec::new(), forget));
        }
        fs::create_dir_all(&self.0.own)?;
        let id = new_id();
        let mut writer = Writer::create(&self.0.own.join(format!("save-{id}.{EXT}")))?;
        for names in new.chunks(BATCH) {
            let mut records = Vec::with_capacity(names.len());
            for name in names {
                match self.0.packed(*name) {
                    Some(record) => records.push((*name, record)),
                    None => tracing::warn!("saved without it: {}", NotThere(*name)),
                }
            }
            writer.add(records.iter().map(|(name, record)| (*name, &record[..])))?;
        }
        let source = writer.finish()?;
        let name = format!("{FOLDER}{id}.{EXT}");
        Ok((vec![BaezAsset { name, source }], forget))
    }

    /// The project is at `path` now, written or not: its blocks are read from there.
    pub fn saved(&self, path: Option<&Path>) {
        self.set_project(path);
        for entry in fs::read_dir(&self.0.own).into_iter().flatten().flatten() {
            if entry.file_name().to_string_lossy().starts_with("save-") {
                let _ = fs::remove_file(entry.path());
            }
        }
    }

    fn set_project(&self, path: Option<&Path>) {
        let mut state = self.0.state.lock();
        state.forget_project();
        state.project = path.filter(|p| p.is_file()).map(|path| Project {
            path: path.to_owned(),
            stamp: None,
            entries: Vec::new(),
        });
    }

    // ---- with others

    /// Others have the project open: what is put from now on, and `needed` as far as it is not in
    /// the project's file, is written for them in `folder`, its team folder, too. `who`: this
    /// program among them. `None`: nobody any more.
    pub fn share(&self, team: Option<(&Path, &str)>, needed: impl IntoIterator<Item = BlockName>) {
        let Some((folder, who)) = team else {
            self.0.state.lock().team = None;
            return;
        };
        self.0.look_in_project();
        let mut state = self.0.state.lock();
        let folder = folder.join(FOLDER);
        if state.team.as_ref().is_some_and(|t| t.folder == folder) {
            return;
        }
        let there = |name: &BlockName| {
            let place = state
                .places
                .get(name)
                .map(|(source, _)| &state.sources[*source]);
            place.is_some_and(|s| matches!(s.kind, Kind::Project | Kind::Team))
        };
        let queue: VecDeque<BlockName> = needed.into_iter().filter(|n| !there(n)).collect();
        let some = !queue.is_empty();
        state.team = Some(Team {
            folder,
            who: who.to_owned(),
            writer: None,
            queue,
            busy: false,
        });
        if some {
            self.start_writing(&mut state);
        }
    }

    /// The files in the team folder `folder`, to be taken into the project's by whoever closes it
    /// last.
    pub fn of_team(folder: &Path) -> Vec<BaezAsset> {
        let files = files_in(&folder.join(FOLDER)).into_iter();
        files
            .filter_map(|source| {
                let name = source.file_name()?.to_str()?;
                Some(BaezAsset {
                    name: format!("{FOLDER}{name}"),
                    source,
                })
            })
            .collect()
    }

    /// The project is closed. `keep`: what is not saved is to be found again (it was not asked).
    pub fn close(&self, keep: bool) {
        self.flush();
        let mut state = self.0.state.lock();
        state.closed = true;
        state.sources.clear();
        state.places.clear();
        state.memory.clear();
        state.bytes = 0;
        self.0.changed.notify_all();
        drop(state);
        if !keep {
            let _ = fs::remove_dir_all(&self.0.own);
        }
    }

    /// Deletes what programs left in `root` that ended long ago.
    pub fn clean(root: &Path) {
        for entry in fs::read_dir(root).into_iter().flatten().flatten() {
            let newest = files_in(&entry.path())
                .iter()
                .filter_map(|f| f.metadata().ok()?.modified().ok())
                .max();
            let old = newest.is_none_or(|t| t.elapsed().is_ok_and(|age| age > KEPT));
            if old && entry.file_type().is_ok_and(|t| t.is_dir()) {
                let _ = fs::remove_dir_all(entry.path());
            }
        }
    }
}

/// The files of blocks in a folder, in order.
fn files_in(folder: &Path) -> Vec<PathBuf> {
    let entries = fs::read_dir(folder).into_iter().flatten().flatten();
    let mut files: Vec<PathBuf> = entries.map(|e| e.path()).collect();
    files.retain(|p| p.extension().is_some_and(|e| e == EXT));
    files.sort();
    files
}

impl State {
    fn keep(&mut self, name: BlockName, record: Arc<Record>) {
        let size = record.size() as u64;
        self.make_room(size);
        self.clock += 1;
        let used = self.clock;
        if self.memory.insert(name, Kept { record, used }).is_none() {
            self.bytes += size;
        }
    }

    fn used(&mut self, name: BlockName) -> Option<Arc<Record>> {
        self.clock += 1;
        let kept = self.memory.get_mut(&name)?;
        kept.used = self.clock;
        Some(kept.record.clone())
    }

    /// The ones used longest ago go until `more` bytes fit, and a few more: looking for them takes
    /// going through all.
    fn make_room(&mut self, more: u64) {
        if self.bytes + more <= self.limit {
            return;
        }
        let places = &self.places;
        // (What is on no disk yet stays.)
        let safe = self
            .memory
            .iter()
            .filter(|(name, _)| places.contains_key(name));
        let mut old: Vec<(u64, BlockName)> = safe.map(|(name, kept)| (kept.used, *name)).collect();
        old.sort_unstable();
        for (_, name) in old {
            if self.bytes + more + self.limit / 8 <= self.limit {
                return;
            }
            if let Some(kept) = self.memory.remove(&name) {
                self.bytes -= kept.record.size() as u64;
            }
        }
    }

    fn add_source(&mut self, kind: Kind, part: Part) -> usize {
        self.sources.push(Source {
            kind,
            part,
            listed: 0,
            gone: false,
        });
        self.sources.len() - 1
    }

    /// These are in `source`. One that is known elsewhere stays there, unless that is only of
    /// somebody else.
    fn found(&mut self, source: usize, blocks: Vec<(BlockName, Place)>) {
        let of_others = |kind: Kind| matches!(kind, Kind::Team | Kind::Left);
        for (name, place) in blocks {
            if self.bad.contains(&(source, name)) {
                continue;
            }
            let known = self.places.get(&name).map(|(at, _)| self.sources[*at].kind);
            if known.is_none_or(of_others) {
                self.places.insert(name, (source, place));
            }
        }
    }

    fn forget_project(&mut self) {
        let Some(project) = self.project.take() else {
            return;
        };
        for (_, source) in &project.entries {
            self.sources[*source].gone = true;
        }
        let sources = &self.sources;
        let gone: Vec<BlockName> = (self.places.iter())
            .filter(|(_, (source, _))| sources[*source].gone)
            .map(|(name, _)| *name)
            .collect();
        for name in &gone {
            self.places.remove(name);
        }
        // Some of them are in others, too.
        if !gone.is_empty() {
            for source in &mut self.sources {
                source.listed = 0;
            }
            self.searched_left = false;
            self.relist();
        }
    }

    /// Reads again what is in the files of this program and the team.
    fn relist(&mut self) {
        for at in 0..self.sources.len() {
            let source = &self.sources[at];
            if source.gone || source.kind == Kind::Project {
                continue;
            }
            if let Ok((blocks, end)) = source.part.list(source.listed) {
                self.sources[at].listed = end;
                self.found(at, blocks);
            }
        }
    }

    /// Which of `needed` are to be written into the project's file, and which files in it go.
    fn to_save(&self, needed: &[BlockName], tidy: bool) -> (Vec<BlockName>, Vec<String>) {
        let entries = self.project.as_ref().map_or(&[][..], |p| &p.entries);
        let mut used: HashMap<usize, u64> = HashMap::default();
        let mut new = Vec::new();
        let mut there = Vec::new();
        for name in needed {
            match self.places.get(name) {
                Some((source, place)) if self.sources[*source].kind == Kind::Project => {
                    *used.entry(*source).or_default() += u64::from(place.len);
                    there.push((*name, *source));
                }
                _ => new.push(*name),
            }
        }
        let size = |source: usize| self.sources[source].part.len;
        let of = |source: usize| used.get(&source).copied().unwrap_or(0);
        let all: u64 = entries.iter().map(|(_, s)| size(*s)).sum();
        let needed: u64 = entries.iter().map(|(_, s)| of(*s)).sum();
        // (The lists of what is where count as waste, and are little.)
        if !tidy || (all - needed.min(all)) * 4 <= all.max(4 << 20) {
            return (new, Vec::new());
        }
        let waste = |source: usize| of(source) * 4 < size(source) * 3;
        new.extend((there.iter().filter(|(_, s)| waste(*s))).map(|(name, _)| *name));
        let go = entries.iter().filter(|(_, s)| waste(*s));
        (new, go.map(|(name, _)| name.clone()).collect())
    }
}

impl Inner {
    /// Reads what was not looked through yet, the cheapest first. Whether there was something new.
    const LOOKS: [fn(&Inner) -> bool; 3] = [
        Inner::look_in_project,
        Inner::look_in_team,
        Inner::look_in_left,
    ];

    /// The record of `name` as it is packed.
    fn packed(&self, name: BlockName) -> Option<Vec<u8>> {
        let looks =
            || (Self::LOOKS.iter()).find_map(|look| look(self).then(|| self.packed_known(name))?);
        self.packed_known(name).or_else(looks)
    }

    fn packed_known(&self, name: BlockName) -> Option<Vec<u8>> {
        loop {
            let (source, place, part) = {
                let state = self.state.lock();
                match state.places.get(&name) {
                    Some((source, place)) => (*source, *place, state.sources[*source].part.clone()),
                    None => return state.memory.get(&name).map(|k| k.record.pack()),
                }
            };
            let packed = part.record(place).ok();
            let good = |p: &Vec<u8>| Record::unpack(p).is_some_and(|r| r.name() == name);
            match packed.filter(good) {
                Some(packed) => return Some(packed),
                None => self.is_bad(source, name),
            }
        }
    }

    fn read_known(&self, name: BlockName) -> Option<Arc<Record>> {
        loop {
            let (source, place, part) = {
                let mut state = self.state.lock();
                if let Some(record) = state.used(name) {
                    return Some(record);
                }
                let (source, place) = *state.places.get(&name)?;
                (source, place, state.sources[source].part.clone())
            };
            let record = part.record(place).ok().and_then(|p| Record::unpack(&p));
            match record.filter(|r| r.name() == name) {
                Some(record) => {
                    let record = Arc::new(record);
                    self.state.lock().keep(name, record.clone());
                    return Some(record);
                }
                None => self.is_bad(source, name),
            }
        }
    }

    /// What is in `source` under this name is something else: it is looked for elsewhere.
    fn is_bad(&self, source: usize, name: BlockName) {
        let mut state = self.state.lock();
        tracing::warn!(
            "a damaged block in {}: {name}",
            state.sources[source].part.path.display()
        );
        state.bad.insert((source, name));
        if state.places.get(&name).is_some_and(|(at, _)| *at == source) {
            state.places.remove(&name);
            // (Seldom enough to read all lists again.)
            for source in &mut state.sources {
                source.listed = 0;
            }
            state.relist();
        }
    }

    /// Reads which blocks are in the project's file, if it is not known or another by now. Whether
    /// there is something new.
    fn look_in_project(&self) -> bool {
        let path = {
            let state = self.state.lock();
            let Some(project) = &state.project else {
                return false;
            };
            if project.stamp.is_some() && project.stamp == stamp(&project.path) {
                return false;
            }
            project.path.clone()
        };
        let now = stamp(&path);
        let parts = match parts_of_project(&path) {
            Ok(parts) => parts,
            Err(e) => {
                tracing::warn!("{}: {e}", path.display());
                return false;
            }
        };
        let listed = parts.into_iter().map(|(name, part)| {
            let blocks = part.list(0).map(|(blocks, _)| blocks);
            (name, part, blocks.unwrap_or_default())
        });
        let listed: Vec<_> = listed.collect();
        let mut state = self.state.lock();
        if state.project.as_ref().is_none_or(|p| p.path != path) {
            return false;
        }
        state.forget_project();
        let mut entries = Vec::new();
        for (name, part, blocks) in listed {
            let source = state.add_source(Kind::Project, part);
            entries.push((name, source));
            // In the project's file is where they are to be: the others go.
            for (name, place) in blocks {
                state.places.insert(name, (source, place));
            }
        }
        state.project = Some(Project {
            path,
            stamp: now,
            entries,
        });
        true
    }

    /// Reads what others wrote since.
    fn look_in_team(&self) -> bool {
        let (folder, own) = {
            let state = self.state.lock();
            let Some(team) = &state.team else {
                return false;
            };
            (team.folder.clone(), format!("{}-", team.who))
        };
        let mut new = false;
        for path in files_in(&folder) {
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            if name.starts_with(&own) {
                continue;
            }
            let known = {
                let state = self.state.lock();
                let at = (state.sources.iter())
                    .position(|s| s.kind == Kind::Team && !s.gone && *s.part.path == path);
                at.map(|at| (at, state.sources[at].listed, state.sources[at].part.len))
            };
            let len = fs::metadata(&path).map_or(0, |m| m.len());
            if known.is_some_and(|(_, _, had)| had == len) {
                continue;
            }
            let Ok(part) = Part::whole(&path) else {
                continue;
            };
            let Ok((blocks, end)) = part.list(known.map_or(0, |k| k.1)) else {
                continue;
            };
            let mut state = self.state.lock();
            let at = match known {
                Some((at, ..)) => at,
                None => state.add_source(Kind::Team, part.clone()),
            };
            new |= !blocks.is_empty();
            state.sources[at].part = part;
            state.sources[at].listed = end;
            state.found(at, blocks);
        }
        new
    }

    /// Reads what is beside the project, and what programs left that ended without closing theirs.
    fn look_in_left(&self) -> bool {
        if std::mem::replace(&mut self.state.lock().searched_left, true) {
            return false;
        }
        let mut new = false;
        // An earlier BAE that unpacks a project puts them beside it.
        let beside = self
            .state
            .lock()
            .project
            .as_ref()
            .and_then(|p| Some(p.path.parent()?.join(FOLDER)));
        let left = fs::read_dir(&self.root).into_iter().flatten().flatten();
        let left = left
            .map(|folder| folder.path())
            .filter(|path| *path != self.own);
        for folder in beside.into_iter().chain(left) {
            for path in files_in(&folder) {
                let Ok(part) = Part::whole(&path) else {
                    continue;
                };
                let Ok((blocks, end)) = part.list(0) else {
                    continue;
                };
                let mut state = self.state.lock();
                let at = state.add_source(Kind::Left, part);
                state.sources[at].listed = end;
                new |= !blocks.is_empty();
                state.found(at, blocks);
            }
        }
        new
    }

    // ---- writing

    /// Writes what is to be written; waits if there is nothing. `false`: it is over.
    fn write_some(&self, writer: &mut Option<(Writer, usize)>) -> bool {
        let (records, team) = {
            let mut state = self.state.lock();
            let nothing = |s: &State| {
                s.queue.is_empty() && s.team.as_ref().is_none_or(|t| t.queue.is_empty())
            };
            if state.closed {
                return false;
            }
            if nothing(&state) {
                // (Not for long: whoever has the blocks may have gone.)
                self.changed.wait_for(&mut state, Duration::from_secs(1));
            }
            if nothing(&state) {
                return !state.closed;
            }
            let names: Vec<BlockName> = state.queue.iter().take(BATCH).copied().collect();
            let own = names
                .iter()
                .filter_map(|n| Some((*n, state.memory.get(n)?.record.clone())));
            let own: Vec<_> = own.collect();
            let team = state.team.as_mut().map(|team| {
                let count = team.queue.len().min(BATCH);
                let names: Vec<BlockName> = team.queue.drain(..count).collect();
                team.busy = !names.is_empty();
                (
                    names,
                    team.folder.clone(),
                    team.who.clone(),
                    team.writer.take(),
                )
            });
            (own, team)
        };
        let packed: Vec<(BlockName, Vec<u8>)> = (records.par_iter())
            .map(|(name, record)| (*name, record.pack()))
            .collect();
        let own = self.write_own(writer, &packed);
        {
            let mut state = self.state.lock();
            match own {
                Ok(()) => {
                    state.queue.drain(..packed.len());
                    state.trouble = None;
                }
                Err(e) => {
                    tracing::warn!("blocks stay in memory: {e}");
                    state.trouble = Some(e.to_string());
                }
            }
            self.changed.notify_all();
        }
        if let Some((names, folder, who, team_writer)) = team {
            self.write_for_team(&packed, names, &folder, &who, team_writer);
        }
        if self.state.lock().trouble.is_some() {
            std::thread::sleep(Duration::from_secs(1));
        }
        true
    }

    fn write_own(
        &self,
        writer: &mut Option<(Writer, usize)>,
        packed: &[(BlockName, Vec<u8>)],
    ) -> io::Result<()> {
        if packed.is_empty() {
            return Ok(());
        }
        if let Some((full, _)) = writer.take_if(|(w, _)| w.size() > FULL) {
            full.finish()?;
        }
        let (writer, source) = match writer {
            Some(writer) => writer,
            None => {
                fs::create_dir_all(&self.own)?;
                let new = Writer::create(&self.own.join(format!("{}.{EXT}", new_id())))?;
                let source = self.state.lock().add_source(Kind::Own, new.part()?);
                writer.insert((new, source))
            }
        };
        let new = writer.add(packed.iter().map(|(name, record)| (*name, &record[..])))?;
        let mut state = self.state.lock();
        state.sources[*source].part.len = writer.size();
        state.sources[*source].listed = writer.size();
        state.found(*source, new);
        Ok(())
    }

    fn write_for_team(
        &self,
        packed: &[(BlockName, Vec<u8>)],
        names: Vec<BlockName>,
        folder: &Path,
        who: &str,
        writer: Option<Writer>,
    ) {
        let mut writer = writer;
        let mut write = || -> io::Result<()> {
            if names.is_empty() {
                return Ok(());
            }
            if let Some(full) = writer.take_if(|w| w.size() > FULL) {
                full.finish()?;
            }
            let writer = match &mut writer {
                Some(writer) => writer,
                None => {
                    fs::create_dir_all(folder)?;
                    let path = folder.join(format!("{who}-{}.{EXT}", new_id()));
                    writer.insert(Writer::create(&path)?)
                }
            };
            let of = |name: &BlockName| match packed.iter().find(|(n, _)| n == name) {
                Some((_, record)) => Some(record.clone()),
                None => self.packed(*name),
            };
            let records: Vec<_> = names.iter().filter_map(|n| Some((*n, of(n)?))).collect();
            writer.add(records.iter().map(|(name, record)| (*name, &record[..])))?;
            Ok(())
        };
        let result = write();
        let mut state = self.state.lock();
        let Some(team) = state.team.as_mut().filter(|t| t.folder == folder) else {
            return;
        };
        team.writer = writer;
        team.busy = false;
        if let Err(e) = result {
            // The share went away: again when it is back.
            tracing::warn!("blocks for the others: {e}");
            team.writer = None;
            names
                .into_iter()
                .rev()
                .for_each(|n| team.queue.push_front(n));
            drop(state);
            std::thread::sleep(Duration::from_secs(1));
        } else {
            self.changed.notify_all();
        }
    }
}

/// The files of blocks in the project's file at `path`.
fn parts_of_project(path: &Path) -> io::Result<Vec<(String, Part)>> {
    let whole = Part::whole(path)?;
    let file = fs::File::open(path)?;
    let mut zip = project_zip(&file, path).map_err(io::Error::other)?;
    let mut out = Vec::new();
    for i in 0..zip.len() {
        let entry = zip.by_index_raw(i).map_err(io::Error::other)?;
        let Ok(name) = entry.name() else { continue };
        let name = name.into_owned();
        // (Packed ones are nobody's of ours.)
        if !name.starts_with(FOLDER) || entry.size() != entry.compressed_size() {
            continue;
        }
        let Some(from) = entry.data_start() else {
            continue;
        };
        let part = Part {
            from,
            len: entry.size(),
            ..whole.clone()
        };
        out.push((name, part));
    }
    Ok(out)
}

/// The blocks that `stage` needs: those of every sublayer, also of what was painted on pictures
/// that somebody replaced ([`bae_model::Sublayer::left_out`]).
pub fn needed(stage: &Stage) -> Vec<BlockName> {
    let mut out = Vec::new();
    if stage.prims_of(&PrimType::PHOTO).is_empty() {
        return out;
    }
    for layer in stage.sublayers() {
        for path in layer.paths() {
            let Some(spec) = layer.spec(path) else {
                continue;
            };
            for (name, attr) in &spec.attrs {
                let Some(Value::Tiles(tiles)) = &attr.value else {
                    continue;
                };
                out.extend(tiles.blocks());
                if tiles.left_out > 0 {
                    for left in layer.left_out(path, name) {
                        if let Value::Tiles(tiles) = left {
                            out.extend(tiles.blocks());
                        }
                    }
                }
            }
        }
    }
    out.sort_unstable();
    out.dedup();
    out
}
