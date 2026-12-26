//! The blocks of an open project.
//!
//! The lock of [`State`] is taken by whoever paints: under it no file is read or written, and
//! nothing goes through all blocks.

use std::collections::{BTreeMap, VecDeque};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, SystemTime};

use bae_model::project::BaezAsset;
use bae_model::tiles::{Content, Tile};
use bae_model::{BlockName, PrimPath, PrimType, Stage, Value};
use parking_lot::{Condvar, Mutex, MutexGuard};
use rayon::prelude::*;
use rustc_hash::{FxHashMap as HashMap, FxHashSet as HashSet};

use crate::pack::{Part, Place, Writer};
use crate::record::Record;
use crate::shelf::{self, Amended, Kind, Shelf, Stamp, files_in};

/// Where they are in a project's file, and in its team folder.
pub const FOLDER: &str = "assets/blocks/";
pub(crate) const EXT: &str = "blocks";
/// A file of blocks is not made longer than this; the next one goes on.
const FULL: u64 = 256 << 20;
/// So many blocks are packed at a time.
const BATCH: usize = 64;
/// So many are looked up before others may have the lock.
const TURN: usize = 512;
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

/// What a save takes along.
#[derive(Clone, Debug, Default)]
#[must_use]
pub struct ForSave {
    /// The files to take into the project's, and those in it that are not needed any more:
    /// `ProjectContents::also`.
    pub embed: Vec<BaezAsset>,
    pub forget: Vec<String>,
    /// These are nowhere, or damaged: the project is saved without them, and says so where they
    /// are ([`places_of`]). The user is to be told; the next save looks for them again.
    pub missing: Vec<BlockName>,
}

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
    /// Those in memory that may go, the one used longest ago first.
    old: BTreeMap<u64, BlockName>,
    /// What is on disks, by [`Kind`].
    shelves: [Shelf; 4],
    project: Option<Project>,
    /// To be written on this computer.
    queue: Queue,
    team: Option<Team>,
    /// The threads that write.
    threads: Vec<JoinHandle<()>>,
    writing: bool,
    closed: bool,
    trouble: Option<String>,
    /// What was left of earlier programs was looked through.
    searched_left: bool,
    wanted: HashMap<BlockName, Vec<Ready>>,
    looking: bool,
}

type Ready = Arc<dyn Fn() + Send + Sync>;

impl std::fmt::Debug for State {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("State")
            .field("memory", &self.memory.len())
            .field("bytes", &self.bytes)
            .field("queue", &self.queue.names.len())
            .field("wanted", &self.wanted.len())
            .finish_non_exhaustive()
    }
}

struct Kept {
    record: Arc<Record>,
    used: u64,
    /// For being written. Until then it stays.
    waits: bool,
}

/// Blocks to be written, in the order they came.
#[derive(Default)]
struct Queue {
    names: VecDeque<BlockName>,
    /// So many came so far, and so many of them are done. (Between the two are also those that
    /// are being written.)
    came: u64,
    done: u64,
}

impl Queue {
    fn push(&mut self, name: BlockName) {
        self.names.push_back(name);
        self.came += 1;
    }

    fn take(&mut self) -> Vec<BlockName> {
        let count = self.names.len().min(BATCH);
        self.names.drain(..count).collect()
    }

    fn back(&mut self, names: Vec<BlockName>) {
        for name in names.into_iter().rev() {
            self.names.push_front(name);
        }
    }
}

struct Project {
    path: PathBuf,
    /// The file as its list was read; `None`: it is another by now, or was not read.
    listed: Option<Stamp>,
    /// The entries that the files of its shelf are.
    entries: Arc<[String]>,
}

struct Team {
    /// Another one than before, though the folder may be the same.
    id: u64,
    folder: PathBuf,
    who: String,
    queue: Queue,
    /// What was, or is to be written for them.
    sent: HashSet<BlockName>,
    writing: bool,
    /// The last try failed: the share went away.
    failing: bool,
}

/// Where a block is.
struct Found {
    kind: Kind,
    file: usize,
    place: Place,
    part: Part,
}

/// What is in the project's file.
#[derive(Default)]
struct OnFile {
    shelf: Shelf,
    entries: Arc<[String]>,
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
        blocks.0.state.lock().set_project(project);
        blocks
    }

    /// So many bytes of them may stay in memory. (Those not written yet do in any case.)
    pub fn set_memory(&self, bytes: u64) {
        let mut state = self.0.state.lock();
        state.limit = bytes;
        let gone = state.make_room(0);
        self.start(&mut state);
        drop(state);
        drop(gone);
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
        let gone = match state.memory.get(&name).map(|kept| kept.waits) {
            None => {
                let waits = !state.is_safe(name);
                state.keep(name, Arc::new(record), waits)
            }
            Some(waits) => {
                if !waits && !state.is_safe(name) {
                    state.wait(name);
                }
                Vec::new()
            }
        };
        state.for_team(name);
        self.start(&mut state);
        drop(state);
        drop(gone);
        name
    }

    /// Starts the threads that write, if there is something for them to do.
    fn start(&self, state: &mut State) {
        if state.closed {
            return;
        }
        self.0.changed.notify_all();
        if !state.writing && !state.queue.names.is_empty() {
            let inner = Arc::downgrade(&self.0);
            // (They end with the last who has the blocks.)
            let write = move || {
                let mut writer = None;
                while inner.upgrade().is_some_and(|i| i.write_own(&mut writer)) {}
            };
            state.writing = state.spawn("bae-blocks", write);
        }
        let Some(team) = &mut state.team else { return };
        if !team.writing && !team.queue.names.is_empty() {
            let id = team.id;
            let inner = Arc::downgrade(&self.0);
            let write = move || {
                let mut writer = None;
                while (inner.upgrade()).is_some_and(|i| i.write_for_team(id, &mut writer)) {}
                writer.map(Writer::finish);
            };
            let writing = state.spawn("bae-blocks-team", write);
            if let Some(team) = &mut state.team {
                team.writing = writing;
            }
        }
    }

    /// Waits until all that was put so far is on this computer's disk (or cannot be:
    /// [`Blocks::trouble`]), and with the others, if they are to be reached.
    pub fn flush(&self) {
        let own = self.0.flush_own();
        let mut state = own;
        let team = state.team.as_ref().map(|t| (t.id, t.queue.came));
        let Some((id, came)) = team else { return };
        let to_do = |s: &State| {
            let team = s.team.as_ref().filter(|t| t.id == id && t.writing);
            team.is_some_and(|t| t.queue.done < came && !t.failing) && !s.closed
        };
        while to_do(&state) {
            self.0.wait(&mut state);
        }
    }

    // ---- getting

    /// If it is in memory.
    pub fn get(&self, name: BlockName) -> Option<Arc<Record>> {
        self.0.state.lock().used(name)
    }

    /// From wherever it is. Reads from the disk: not on the thread of the UI.
    pub fn read(&self, name: BlockName) -> Result<Arc<Record>, NotThere> {
        let (mut found, _) = self.0.everywhere(&[name], |name| self.0.read_known(name));
        found.pop().map(|(_, record)| record).ok_or(NotThere(name))
    }

    /// Looks for these in the background; `ready` is called when some of them are in memory, more
    /// than once if they come one after the other. Those that are nowhere yet are looked for again
    /// until they come ([`Blocks::missing`]).
    pub fn want(&self, names: &[BlockName], ready: impl Fn() + Send + Sync + 'static) {
        let ready: Ready = Arc::new(ready);
        let blocks = self.clone();
        let names = names.to_vec();
        rayon::spawn(move || {
            let known = |name| blocks.0.read_known(name).map(drop);
            let (found, missing) = blocks.0.everywhere(&names, known);
            if !missing.is_empty() {
                let mut state = blocks.0.state.lock();
                for name in missing {
                    state.wanted.entry(name).or_default().push(ready.clone());
                }
            }
            if !found.is_empty() {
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

    /// Those of `needed` that are in no list of what is where: of a project that was just opened,
    /// what it was saved without. (A damaged one is noticed when it is read.)
    pub fn absent(&self, needed: impl IntoIterator<Item = BlockName>) -> Vec<BlockName> {
        let mut absent: Vec<BlockName> = needed.into_iter().collect();
        let left = |absent: &mut Vec<BlockName>| {
            for names in std::mem::take(absent).chunks(TURN) {
                let state = self.0.state.lock();
                let is_there = |name: BlockName| {
                    state.memory.contains_key(&name) || state.find(name, [false; 4]).is_some()
                };
                absent.extend(names.iter().filter(|name| !is_there(**name)));
                MutexGuard::unlock_fair(state);
            }
        };
        left(&mut absent);
        for look in Inner::LOOKS {
            if !absent.is_empty() && look(&self.0) {
                left(&mut absent);
            }
        }
        absent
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
                    if blocks.0.read_known(name).is_some() {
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

    /// What to take into the project's file with a save so that the blocks `needed` are in it, and
    /// what of it is not needed any more. `tidy`: also without waste, if there is much; not while
    /// something else may need it (others, or named versions that were not looked at).
    ///
    /// Then [`Blocks::saved`], also after one that failed.
    pub fn for_save(
        &self,
        needed: impl IntoIterator<Item = BlockName>,
        tidy: bool,
    ) -> io::Result<ForSave> {
        let mut needed: Vec<BlockName> = needed.into_iter().collect();
        needed.sort_unstable();
        needed.dedup();
        if needed.is_empty() && self.0.state.lock().project.is_none() {
            return Ok(ForSave::default());
        }
        // (What is on the disk is packed already.)
        drop(self.0.flush_own());
        self.0.look_in_project();
        let on_file = self.0.on_file();
        let (new, go) = on_file.to_save(&needed, tidy);
        let mut out = ForSave::default();
        if !new.is_empty() {
            let id = new_id();
            let source = self.0.own.join(format!("save-{id}.{EXT}"));
            let (written, missing) = self.0.copy(&new, &source)?;
            out.missing = missing;
            if let Some(source) = written {
                let name = format!("{FOLDER}{id}.{EXT}");
                out.embed.push(BaezAsset { name, source });
            }
        }
        // (A damaged one may be there, though this version does not get it out.)
        if out.missing.is_empty() && !go.is_empty() {
            self.0.keep_rest(&on_file, &go, &needed)?;
            out.forget = go.iter().map(|at| on_file.entries[*at].clone()).collect();
        }
        for name in &out.missing {
            tracing::warn!("saved without it: {}", NotThere(*name));
        }
        Ok(out)
    }

    /// The blocks `needed` in one file at `to`, to be taken into a package or a copy that is to
    /// stand for itself: as [`Blocks::for_save`], without looking at what a file has already.
    pub fn for_copy(
        &self,
        needed: impl IntoIterator<Item = BlockName>,
        to: &Path,
    ) -> io::Result<ForSave> {
        let mut needed: Vec<BlockName> = needed.into_iter().collect();
        needed.sort_unstable();
        needed.dedup();
        let (written, missing) = self.0.copy(&needed, to)?;
        let embed = written.map(|source| BaezAsset {
            name: format!("{FOLDER}{}.{EXT}", new_id()),
            source,
        });
        Ok(ForSave {
            embed: embed.into_iter().collect(),
            forget: Vec::new(),
            missing,
        })
    }

    /// The project is at `path` now, written or not: its blocks are read from there.
    pub fn saved(&self, path: Option<&Path>) {
        let some = {
            let mut state = self.0.state.lock();
            state.set_project(path);
            state.shelves.iter().any(|s| !s.there.files.is_empty())
        };
        if some {
            let inner = Arc::downgrade(&self.0);
            let look = move || inner.upgrade().is_some_and(|i| i.look_in_project());
            // (If it cannot now, whoever needs it does.)
            let _ = std::thread::Builder::new().spawn(look);
        }
        for entry in fs::read_dir(&self.0.own).into_iter().flatten().flatten() {
            if entry.file_name().to_string_lossy().starts_with("save-") {
                let _ = fs::remove_file(entry.path());
            }
        }
    }

    // ---- with others

    /// Others have the project open: what is put from now on, and `needed` as far as it is not in
    /// the project's file, is written for them in `folder`, its team folder, too. `who`: this
    /// program among them. `None`: nobody any more.
    pub fn share(&self, team: Option<(&Path, &str)>, needed: impl IntoIterator<Item = BlockName>) {
        let Some((folder, who)) = team else {
            self.0.state.lock().team = None;
            self.0.changed.notify_all();
            return;
        };
        let folder = folder.join(FOLDER);
        let is_same = |s: &State| s.team.as_ref().is_some_and(|t| t.folder == folder);
        if is_same(&self.0.state.lock()) {
            return self.send(needed);
        }
        self.0.look_in_project();
        // They have been there before.
        let own = files_of(&folder, who, true).into_iter();
        let lists = own.filter_map(|path| Part::whole(&path).ok()?.list(0).ok());
        let sent = lists.flat_map(|(blocks, _)| blocks).map(|(name, _)| name);
        let sent = sent.collect();
        {
            let mut state = self.0.state.lock();
            state.clock += 1;
            state.team = Some(Team {
                id: state.clock,
                folder,
                who: who.to_owned(),
                queue: Queue::default(),
                sent,
                writing: false,
                failing: false,
            });
        }
        self.send(needed);
    }

    /// Others are told of these: they get them, unless they have them. (All that is [`put`] is
    /// sent; this is for what comes back with an undo, and was put before somebody was there.)
    ///
    /// [`put`]: Blocks::put
    pub fn send(&self, names: impl IntoIterator<Item = BlockName>) {
        let names: Vec<BlockName> = names.into_iter().collect();
        for names in names.chunks(TURN) {
            let mut state = self.0.state.lock();
            if state.team.is_none() {
                return;
            }
            names.iter().for_each(|name| state.for_team(*name));
            self.start(&mut state);
            MutexGuard::unlock_fair(state);
        }
    }

    /// The project is closed. `keep`: what is not saved is to be found again (it was not asked).
    pub fn close(&self, keep: bool) {
        self.flush();
        let mut state = self.0.state.lock();
        state.closed = true;
        let threads = std::mem::take(&mut state.threads);
        let shelves = std::mem::take(&mut state.shelves);
        let memory = std::mem::take(&mut state.memory);
        state.old.clear();
        state.bytes = 0;
        drop(state);
        self.0.changed.notify_all();
        // (Nothing of ours is open when the folders go.)
        for thread in threads {
            let _ = thread.join();
        }
        drop((shelves, memory));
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

/// The files of blocks in a team folder that `who` wrote, or that others did.
fn files_of(folder: &Path, who: &str, own: bool) -> Vec<PathBuf> {
    let start = format!("{who}-");
    let mut files = files_in(folder);
    files.retain(|path| {
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        name.starts_with(&start) == own
    });
    files
}

impl State {
    fn set_project(&mut self, path: Option<&Path>) {
        // (What was where in it is still tried until its list is read.)
        self.project = path.map(|path| Project {
            path: path.to_owned(),
            listed: None,
            entries: Arc::default(),
        });
    }

    /// `false`: there can be no more threads.
    fn spawn(&mut self, name: &str, run: impl FnOnce() + Send + 'static) -> bool {
        let thread = std::thread::Builder::new().name(name.into());
        match thread.spawn(run) {
            Ok(thread) => self.threads.push(thread),
            Err(e) => {
                self.trouble = Some(e.to_string());
                return false;
            }
        }
        true
    }

    /// Keeps it in memory. What goes for it is given back, to be dropped without the lock.
    #[must_use]
    fn keep(&mut self, name: BlockName, record: Arc<Record>, waits: bool) -> Vec<Arc<Record>> {
        if self.memory.contains_key(&name) {
            return Vec::new();
        }
        let size = record.size() as u64;
        let gone = self.make_room(size);
        self.clock += 1;
        let used = self.clock;
        self.bytes += size;
        let kept = Kept {
            record,
            used,
            waits,
        };
        self.memory.insert(name, kept);
        match waits {
            true => self.queue.push(name),
            false => drop(self.old.insert(used, name)),
        }
        gone
    }

    fn used(&mut self, name: BlockName) -> Option<Arc<Record>> {
        self.clock += 1;
        let kept = self.memory.get_mut(&name)?;
        if !kept.waits {
            self.old.remove(&kept.used);
            self.old.insert(self.clock, name);
        }
        kept.used = self.clock;
        Some(kept.record.clone())
    }

    /// It is in memory and on no disk (any more): it is written.
    fn wait(&mut self, name: BlockName) {
        if let Some(kept) = self.memory.get_mut(&name) {
            kept.waits = true;
            self.old.remove(&kept.used);
            self.queue.push(name);
        }
    }

    fn written(&mut self, name: BlockName) {
        if let Some(kept) = self.memory.get_mut(&name).filter(|k| k.waits) {
            kept.waits = false;
            self.old.insert(kept.used, name);
        }
    }

    /// The ones used longest ago go until `more` bytes fit.
    #[must_use]
    fn make_room(&mut self, more: u64) -> Vec<Arc<Record>> {
        let mut gone = Vec::new();
        while self.bytes + more > self.limit {
            let Some((_, name)) = self.old.pop_first() else {
                break;
            };
            if !self.is_safe(name) {
                self.wait(name);
            } else if let Some(kept) = self.memory.remove(&name) {
                self.bytes -= kept.record.size() as u64;
                gone.push(kept.record);
            }
        }
        gone
    }

    fn shelf(&self, kind: Kind) -> &Shelf {
        &self.shelves[kind as usize]
    }

    fn shelf_mut(&mut self, kind: Kind) -> &mut Shelf {
        &mut self.shelves[kind as usize]
    }

    /// `away`: the kinds that are not to be read right now.
    fn find(&self, name: BlockName, away: [bool; 4]) -> Option<Found> {
        let kinds = Kind::ALL.into_iter().filter(|kind| !away[*kind as usize]);
        kinds.into_iter().find_map(|kind| {
            let shelf = self.shelf(kind);
            let (file, place) = shelf.find(name)?;
            let part = shelf.there.files[file].part.clone();
            Some(Found {
                kind,
                file,
                place,
                part,
            })
        })
    }

    /// It is on a disk, where it stays. (What a program left that ended is cleaned some day.)
    fn is_safe(&self, name: BlockName) -> bool {
        let safe = [Kind::Own, Kind::Project, Kind::Team].iter();
        safe.into_iter()
            .any(|k| self.shelf(*k).find(name).is_some())
    }

    /// Others need it, if there are others and they have it not.
    fn for_team(&mut self, name: BlockName) {
        let listed = self.project.as_ref().is_some_and(|p| p.listed.is_some());
        let on_file = listed && self.shelf(Kind::Project).find(name).is_some();
        let have = on_file || self.shelf(Kind::Team).find(name).is_some();
        if let Some(team) = &mut self.team
            && !have
            && team.sent.insert(name)
        {
            team.queue.push(name);
        }
    }
}

impl OnFile {
    /// Which of `needed` are to be written into the file, and which files in it go.
    fn to_save(&self, needed: &[BlockName], tidy: bool) -> (Vec<BlockName>, Vec<usize>) {
        let files = &self.shelf.there.files;
        let mut used = vec![0; files.len()];
        let mut new = Vec::new();
        let mut there = Vec::new();
        for name in needed {
            match self.shelf.find(*name) {
                Some((file, place)) => {
                    used[file] += u64::from(place.len);
                    there.push((*name, file));
                }
                None => new.push(*name),
            }
        }
        // (Those of a later version are nobody's to judge.)
        let known: Vec<usize> = (0..files.len()).filter(|at| files[*at].to > 0).collect();
        let all: u64 = known.iter().map(|at| files[*at].part.len).sum();
        let needed: u64 = used.iter().sum();
        // (The lists of what is where count as waste, and are little.)
        if !tidy || (all - needed.min(all)) * 4 <= all.max(4 << 20) {
            return (new, Vec::new());
        }
        let waste = |at: usize| used[at] * 4 < files[at].part.len * 3;
        new.extend((there.iter().filter(|(_, at)| waste(*at))).map(|(name, _)| *name));
        let go = known.into_iter().filter(|at| waste(*at)).collect();
        (new, go)
    }
}

impl Inner {
    fn wait(&self, state: &mut MutexGuard<'_, State>) {
        self.changed.wait_for(state, Duration::from_millis(100));
    }

    /// Waits until what came so far is on this computer's disk, or cannot be.
    fn flush_own(&self) -> MutexGuard<'_, State> {
        let mut state = self.state.lock();
        let came = state.queue.came;
        while state.queue.done < came && state.writing && state.trouble.is_none() && !state.closed {
            self.wait(&mut state);
        }
        state
    }

    // ---- reading

    /// Reads what was not looked through yet, the cheapest first. Whether there was something new.
    const LOOKS: [fn(&Inner) -> bool; 3] = [
        Inner::look_in_project,
        Inner::look_in_team,
        Inner::look_in_left,
    ];

    /// What `get` gives for each of `names`, and those it gives nothing for wherever one looks.
    fn everywhere<T: Send>(
        &self,
        names: &[BlockName],
        get: impl Fn(BlockName) -> Option<T> + Sync,
    ) -> (Vec<(BlockName, T)>, Vec<BlockName>) {
        let mut found = Vec::new();
        let mut missing = names.to_vec();
        let mut again = |missing: &mut Vec<BlockName>| {
            let names = std::mem::take(missing);
            let get = |name: &BlockName| (*name, get(*name));
            let got: Vec<_> = match names.len() {
                1 => names.iter().map(get).collect(),
                _ => names.par_iter().map(get).collect(),
            };
            for (name, got) in got {
                match got {
                    Some(got) => found.push((name, got)),
                    None => missing.push(name),
                }
            }
        };
        again(&mut missing);
        for look in Self::LOOKS {
            if !missing.is_empty() && look(self) {
                again(&mut missing);
            }
        }
        (found, missing)
    }

    /// From a disk, as it is packed there and not.
    fn from_disk(&self, name: BlockName) -> Option<(Vec<u8>, Record)> {
        let mut away = [false; 4];
        loop {
            let found = self.state.lock().find(name, away)?;
            match found.part.record(found.place) {
                Ok(packed) => {
                    let record = Record::unpack(&packed).filter(|r| r.name() == name);
                    if let Some(record) = record {
                        return Some((packed, record));
                    }
                }
                Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => {}
                // The disk or the share is away: that says nothing about the block.
                Err(e) => {
                    tracing::warn!("{}: {e}", found.part.path.display());
                    away[found.kind as usize] = true;
                    continue;
                }
            }
            // (Perhaps the project's file was written anew.)
            if found.kind != Kind::Project || !self.look_in_project() {
                self.is_bad(&found, name);
            }
        }
    }

    fn packed_known(&self, name: BlockName) -> Option<Vec<u8>> {
        if let Some((packed, _)) = self.from_disk(name) {
            return Some(packed);
        }
        let state = self.state.lock();
        let record = state.memory.get(&name)?.record.clone();
        drop(state);
        Some(record.pack())
    }

    fn read_known(&self, name: BlockName) -> Option<Arc<Record>> {
        let there = self.state.lock().used(name);
        if there.is_some() {
            return there;
        }
        let record = Arc::new(self.from_disk(name)?.1);
        let gone = self.state.lock().keep(name, record.clone(), false);
        drop(gone);
        Some(record)
    }

    /// What is there under this name is something else: it is looked for elsewhere.
    fn is_bad(&self, found: &Found, name: BlockName) {
        tracing::warn!("a damaged block in {}: {name}", found.part.path.display());
        let at = Some((found.file, found.place));
        let (there, mut bad) = {
            let state = self.state.lock();
            let shelf = state.shelf(found.kind);
            if shelf.find(name) != at {
                return;
            }
            let bad = shelf.amended.get(&name).map(|a| a.bad.clone());
            (shelf.there.files.clone(), bad.unwrap_or_default())
        };
        bad.push(found.file);
        // (Seldom enough to read the lists again.)
        let now = shelf::elsewhere(&there, &bad, name);
        let mut state = self.state.lock();
        let shelf = state.shelf_mut(found.kind);
        if shelf.find(name) == at {
            shelf.amended.insert(name, Amended { bad, now });
        }
    }

    /// Reads which blocks are in the project's file, if it is not known or another by now. Whether
    /// there is something new.
    fn look_in_project(&self) -> bool {
        let (path, listed) = {
            let state = self.state.lock();
            let Some(project) = &state.project else {
                return false;
            };
            (project.path.clone(), project.listed)
        };
        let now = fs::metadata(&path).ok().map(|m| shelf::stamp(&m));
        if listed.is_some() && listed == now {
            return false;
        }
        let read = shelf::in_project(&path);
        let mut state = self.state.lock();
        let Some(project) = state.project.as_mut().filter(|p| p.path == path) else {
            return false;
        };
        match read {
            Ok((there, entries, stamp)) => {
                project.listed = Some(stamp);
                project.entries = entries.into();
                let new = Shelf {
                    there: Arc::new(there),
                    amended: HashMap::default(),
                };
                let before = std::mem::replace(state.shelf_mut(Kind::Project), new);
                drop(state);
                drop(before);
                true
            }
            Err(e) => {
                project.listed = None;
                drop(state);
                // (A new project is not there yet.)
                if e.kind() != io::ErrorKind::NotFound {
                    tracing::warn!("{}: {e}", path.display());
                }
                false
            }
        }
    }

    /// What is in the project's file, as it is known. Nothing, if it is not.
    fn on_file(&self) -> OnFile {
        let state = self.state.lock();
        let Some(project) = state.project.as_ref().filter(|p| p.listed.is_some()) else {
            return OnFile::default();
        };
        let shelf = state.shelf(Kind::Project);
        OnFile {
            shelf: Shelf {
                there: shelf.there.clone(),
                amended: shelf.amended.clone(),
            },
            entries: project.entries.clone(),
        }
    }

    /// These are in `file` of the shelf.
    fn found(&self, kind: Kind, file: usize, blocks: &[(BlockName, Place)]) {
        for blocks in blocks.chunks(TURN) {
            let mut state = self.state.lock();
            state.shelf_mut(kind).found(file, blocks);
            MutexGuard::unlock_fair(state);
        }
    }

    /// Reads what others wrote since.
    fn look_in_team(&self) -> bool {
        let (folder, who) = {
            let state = self.state.lock();
            let Some(team) = &state.team else {
                return false;
            };
            (team.folder.clone(), team.who.clone())
        };
        let mut new = false;
        for path in files_of(&folder, &who, false) {
            let known = {
                let state = self.state.lock();
                let files = &state.shelf(Kind::Team).there.files;
                let at = files.iter().position(|f| *f.part.path == path);
                at.map(|at| (at, files[at].to, files[at].part.len))
            };
            let len = fs::metadata(&path).map_or(0, |m| m.len());
            if known.is_some_and(|(_, _, had)| had == len) {
                continue;
            }
            let Ok(part) = Part::whole(&path) else {
                continue;
            };
            let Ok((blocks, to)) = part.list(known.map_or(0, |k| k.1)) else {
                continue;
            };
            let at = {
                let mut state = self.state.lock();
                let shelf = state.shelf_mut(Kind::Team);
                match known {
                    Some((at, ..)) => {
                        Arc::make_mut(&mut shelf.there).files[at] = shelf::Listed { part, to };
                        at
                    }
                    None => shelf.add_file(part, to),
                }
            };
            new |= !blocks.is_empty();
            self.found(Kind::Team, at, &blocks);
        }
        new
    }

    /// Reads what is beside the project, and what programs left that ended without closing theirs.
    fn look_in_left(&self) -> bool {
        let project = {
            let mut state = self.state.lock();
            if std::mem::replace(&mut state.searched_left, true) {
                return false;
            }
            state.project.as_ref().map(|p| p.path.clone())
        };
        // An earlier BAE that unpacks a project puts them beside it.
        let beside = project.and_then(|p| Some(p.parent()?.join(FOLDER)));
        let left = fs::read_dir(&self.root).into_iter().flatten().flatten();
        let left = left
            .map(|folder| folder.path())
            .filter(|path| *path != self.own);
        let mut new = false;
        for folder in beside.into_iter().chain(left) {
            for path in files_in(&folder) {
                let Ok(part) = Part::whole(&path) else {
                    continue;
                };
                let Ok((blocks, to)) = part.list(0) else {
                    continue;
                };
                let at = {
                    let mut state = self.state.lock();
                    state.shelf_mut(Kind::Left).add_file(part, to)
                };
                new |= !blocks.is_empty();
                self.found(Kind::Left, at, &blocks);
            }
        }
        new
    }

    // ---- writing

    /// Writes `names` into a new file at `to`, from wherever they are: where it is, unless there is
    /// nothing in it, and those that are nowhere.
    fn copy(
        &self,
        names: &[BlockName],
        to: &Path,
    ) -> io::Result<(Option<PathBuf>, Vec<BlockName>)> {
        let mut writer = None;
        let mut missing = Vec::new();
        for names in names.chunks(BATCH) {
            let (records, not) = self.everywhere(names, |name| self.packed_known(name));
            missing.extend(not);
            if records.is_empty() {
                continue;
            }
            let writer = match &mut writer {
                Some(writer) => writer,
                None => {
                    to.parent().map_or(Ok(()), fs::create_dir_all)?;
                    writer.insert(Writer::create(to)?)
                }
            };
            writer.add(records.iter().map(|(name, record)| (*name, &record[..])))?;
        }
        Ok((writer.map(Writer::finish).transpose()?, missing))
    }

    /// The files `go` of the project's go with this save. What is in them and not needed stays on
    /// this computer: an undo brings it back.
    fn keep_rest(&self, on_file: &OnFile, go: &[usize], needed: &[BlockName]) -> io::Result<()> {
        let places = on_file.shelf.there.places.iter();
        let rest = places.filter(|(name, (at, _))| {
            go.contains(at)
                && needed.binary_search(name).is_err()
                && on_file.shelf.find(**name).is_some()
        });
        let mut rest: Vec<BlockName> = rest.map(|(name, _)| *name).collect();
        for names in std::mem::take(&mut rest).chunks(TURN) {
            let state = self.state.lock();
            let own = state.shelf(Kind::Own);
            rest.extend(names.iter().filter(|n| own.find(**n).is_none()));
            MutexGuard::unlock_fair(state);
        }
        let (written, _) = self.copy(&rest, &self.own.join(format!("{}.{EXT}", new_id())))?;
        if let Some(path) = written {
            let part = Part::whole(&path)?;
            let (blocks, to) = part.list(0)?;
            let at = self.state.lock().shelf_mut(Kind::Own).add_file(part, to);
            self.found(Kind::Own, at, &blocks);
        }
        Ok(())
    }

    /// Writes some of what is to be written on this computer; waits if there is nothing. `false`:
    /// it is over.
    fn write_own(&self, writer: &mut Option<(Writer, usize)>) -> bool {
        let (names, records) = {
            let mut state = self.state.lock();
            if state.queue.names.is_empty() && !state.closed {
                // (Not for long: whoever has the blocks may have gone.)
                self.changed.wait_for(&mut state, Duration::from_secs(1));
            }
            if state.closed {
                return false;
            }
            let names = state.queue.take();
            let of = |name: &BlockName| Some((*name, state.memory.get(name)?.record.clone()));
            let records: Vec<_> = names.iter().filter_map(of).collect();
            (names, records)
        };
        if names.is_empty() {
            return true;
        }
        let result = self.write_records(writer, &records);
        drop(records);
        let mut state = self.state.lock();
        let failed = result.is_err();
        match result {
            Ok((file, new)) => {
                state.shelf_mut(Kind::Own).found(file, &new);
                names.iter().for_each(|name| state.written(*name));
                state.queue.done += names.len() as u64;
                state.trouble = None;
            }
            // They stay in memory.
            Err(e) => {
                if state.trouble.is_none() {
                    tracing::warn!("{}: {e}", self.own.display());
                }
                state.trouble = Some(e.to_string());
                state.queue.back(names);
            }
        }
        let gone = state.make_room(0);
        drop(state);
        drop(gone);
        self.changed.notify_all();
        if failed {
            // (With its disk away it is no use when that is back.)
            let _ = writer.take_if(|(w, _)| !w.path().exists());
            std::thread::sleep(Duration::from_secs(1));
        }
        true
    }

    #[allow(clippy::type_complexity)]
    fn write_records(
        &self,
        writer: &mut Option<(Writer, usize)>,
        records: &[(BlockName, Arc<Record>)],
    ) -> io::Result<(usize, Vec<(BlockName, Place)>)> {
        let packed: Vec<Vec<u8>> = records.par_iter().map(|(_, r)| r.pack()).collect();
        if let Some((full, _)) = writer.take_if(|(w, _)| w.size() > FULL) {
            full.finish()?;
        }
        let (writer, file) = match writer {
            Some(writer) => writer,
            None => {
                fs::create_dir_all(&self.own)?;
                let new = Writer::create(&self.own.join(format!("{}.{EXT}", new_id())))?;
                let part = new.part()?;
                let file = self.state.lock().shelf_mut(Kind::Own).add_file(part, 0);
                writer.insert((new, file))
            }
        };
        let new = writer.add((records.iter().zip(&packed)).map(|((n, _), p)| (*n, &p[..])))?;
        let size = writer.size();
        let mut state = self.state.lock();
        let listed = &mut Arc::make_mut(&mut state.shelf_mut(Kind::Own).there).files[*file];
        listed.part.len = size;
        listed.to = size;
        Ok((*file, new))
    }

    /// As [`Inner::write_own`], what is for the others.
    fn write_for_team(&self, id: u64, writer: &mut Option<Writer>) -> bool {
        let (names, folder, who) = {
            let mut state = self.state.lock();
            let closed = state.closed;
            let Some(team) = state.team.as_mut().filter(|t| t.id == id && !closed) else {
                return false;
            };
            if team.queue.names.is_empty() {
                self.changed.wait_for(&mut state, Duration::from_secs(1));
                return true;
            }
            (team.queue.take(), team.folder.clone(), team.who.clone())
        };
        let of = |name: &BlockName| Some((*name, self.packed_known(*name)?));
        let records: Vec<_> = names.par_iter().filter_map(of).collect();
        let mut write = || -> io::Result<()> {
            if let Some(full) = writer.take_if(|w| w.size() > FULL) {
                full.finish()?;
            }
            let writer = match writer {
                Some(writer) => writer,
                None => {
                    fs::create_dir_all(&folder)?;
                    let path = folder.join(format!("{who}-{}.{EXT}", new_id()));
                    writer.insert(Writer::create(&path)?)
                }
            };
            writer.add(records.iter().map(|(name, record)| (*name, &record[..])))?;
            Ok(())
        };
        let result = write();
        let failed = result.is_err();
        {
            let mut state = self.state.lock();
            let Some(team) = state.team.as_mut().filter(|t| t.id == id) else {
                return false;
            };
            match result {
                Ok(()) => {
                    team.queue.done += names.len() as u64;
                    // (Not here either: whoever has it sends it.)
                    if records.len() < names.len() {
                        names.iter().for_each(|name| drop(team.sent.remove(name)));
                        team.sent.extend(records.iter().map(|(name, _)| *name));
                    }
                }
                Err(e) => {
                    if !team.failing {
                        tracing::warn!("blocks for the others: {e}");
                    }
                    team.queue.back(names);
                }
            }
            team.failing = failed;
        }
        self.changed.notify_all();
        if failed {
            // The share went away: again when it is back.
            *writer = None;
            std::thread::sleep(Duration::from_secs(1));
        }
        true
    }
}

/// The files of blocks in the team folder `team`, with their length and time: whether somebody
/// wrote into it since.
pub fn team_files(team: &Path) -> Vec<(String, u64, Option<SystemTime>)> {
    let one = |path: PathBuf| {
        let (len, time) = shelf::stamp(&fs::metadata(&path).ok()?);
        Some((path.file_name()?.to_string_lossy().into_owned(), len, time))
    };
    let files = files_in(&team.join(FOLDER)).into_iter();
    files.filter_map(one).collect()
}

/// What whoever closes the project `file` last takes into it from its team folder `team`: the
/// blocks that `wanted` says, as far as they are in no file of the project, in one file at `to`.
/// `None`: there is nothing to take.
pub fn from_team(
    team: &Path,
    file: &Path,
    wanted: impl Fn(&BlockName) -> bool,
    to: &Path,
) -> io::Result<Option<BaezAsset>> {
    let (on_file, ..) = shelf::in_project(file)?;
    let mut there: HashSet<BlockName> = on_file.places.into_keys().collect();
    let mut writer = None;
    for path in files_in(&team.join(FOLDER)) {
        let (part, _open) = Part::opened(&path)?;
        let blocks = match part.list(0) {
            // (One that is not of blocks is somebody else's.)
            Err(e) if e.raw_os_error().is_none() => continue,
            listed => listed?.0,
        };
        for (name, place) in blocks {
            if there.contains(&name) || !wanted(&name) {
                continue;
            }
            let packed = part.record(place)?;
            if Record::unpack(&packed).is_none_or(|r| r.name() != name) {
                tracing::warn!("a damaged block in {}: {name}", path.display());
                continue;
            }
            let writer = match &mut writer {
                Some(writer) => writer,
                None => writer.insert(Writer::create(to)?),
            };
            writer.add([(name, &packed[..])])?;
            there.insert(name);
        }
    }
    let source = writer.map(Writer::finish).transpose()?;
    Ok(source.map(|source| BaezAsset {
        name: format!("{FOLDER}{}.{EXT}", new_id()),
        source,
    }))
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

/// Where in `stage` the blocks `names` are: the layer, which of its values, and the column and row
/// of the tile. Those that a save was without, for telling the user where.
pub fn places_of(stage: &Stage, names: &[BlockName]) -> Vec<(PrimPath, String, [i32; 2])> {
    let names: HashSet<BlockName> = names.iter().copied().collect();
    let mut out = Vec::new();
    if names.is_empty() {
        return out;
    }
    for layer in stage.sublayers() {
        for path in layer.paths() {
            let attrs = layer.spec(path).into_iter().flat_map(|spec| &spec.attrs);
            for (attr, value) in attrs {
                let Some(Value::Tiles(tiles)) = &value.value else {
                    continue;
                };
                for place in tiles.places() {
                    let is = |tile: &Tile| match tile.content {
                        Content::Block(name) => names.contains(&name),
                        _ => false,
                    };
                    if let Some(tile) = place.iter().find(|tile| is(tile)) {
                        out.push((path.clone(), attr.to_string(), tile.at));
                    }
                }
            }
        }
    }
    out
}
