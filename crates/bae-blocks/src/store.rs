//! The blocks of an open project.
//!
//! Two locks, never both at once: [`Memory`]'s, which whoever paints takes, and [`Disks`]', of the
//! lists of what is where, which only those take who read and write files. No file is read or
//! written under either.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, MutexGuard, PoisonError, Weak};
use std::thread::JoinHandle;
use std::time::{Duration, SystemTime};

use bae_model::project::BaezAsset;
use bae_model::tiles::{Content, Tile};
use bae_model::{
    BlockName, Change, Op, PiecesChange, PrimPath, PrimSpec, PrimTree, PrimType, Stage, StageEvent,
    Value,
};
use parking_lot::Mutex;
use rayon::prelude::*;
use rustc_hash::{FxHashMap as HashMap, FxHashSet as HashSet};

use crate::memory::{BATCH, Memory, Queue, Ready, TeamQueue};
use crate::originals::{self, Originals};
use crate::pack::{Part, Place, Writer};
use crate::record::Record;
use crate::shelf::{self, Amended, Kind, Listed, Shelf, Stamp, files_in};

/// Where they are in a project's file, and in its team folder.
pub const FOLDER: &str = "assets/blocks/";
pub(crate) const EXT: &str = "blocks";
/// A file of blocks is not made longer than this; the next one goes on.
const FULL: u64 = 256 << 20;
/// Of a [`BATCH`] one thread does so many: no more than four are at it, and whoever paints has the
/// rest of the processor.
const SHARE: usize = 16;
/// So many at a time before whoever paints may have the lock.
const TURN: usize = 256;
/// Between looks for blocks that others have not sent yet.
const LOOK_AGAIN: Duration = Duration::from_millis(300);
/// What a program left behind that ended without closing its project is kept so long.
const KEPT: Duration = Duration::from_secs(14 * 24 * 3600);
/// Bytes in memory, unless it is said.
const LIMIT: u64 = 512 << 20;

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

/// The blocks of whatever project is open: commands that make pixels put them there.
#[derive(Clone, Debug, Default)]
pub struct OpenBlocks(Arc<Mutex<Option<Blocks>>>);

impl OpenBlocks {
    pub fn set(&self, blocks: Option<Blocks>) {
        *self.0.lock() = blocks;
    }

    pub fn get(&self) -> Option<Blocks> {
        self.0.lock().clone()
    }
}

#[derive(Debug)]
pub(crate) struct Inner {
    /// The folder of all projects' blocks on this computer.
    root: PathBuf,
    /// This one's in it: made with the first block.
    pub(crate) own: PathBuf,
    /// (The standard one: on a Mac whoever has it goes first while the UI waits for it. With
    /// another one a thread that had to stop in the middle held painting up for 10 ms.)
    memory: std::sync::Mutex<Memory>,
    /// Something is to be written, or was.
    changed: Condvar,
    pub(crate) disks: Mutex<Disks>,
    /// One at a time looks through what was left; the next one has what it found.
    left: Mutex<()>,
    me: Weak<Inner>,
    originals: Originals,
}

/// What is where.
#[derive(Default)]
pub(crate) struct Disks {
    /// By [`Kind`].
    shelves: [Shelf; 4],
    project: Option<InProject>,
    team: Option<Team>,
    /// Where others' blocks are looked for, also when nobody else is there any more.
    team_folder: Option<PathBuf>,
    /// Counts what was found: who found nothing before looks again.
    found: u64,
    /// What was left of earlier programs was looked through.
    searched_left: bool,
    /// The file of our own that is written into.
    pub(crate) written_into: Option<usize>,
    /// [`Blocks::also_in`].
    also_in: Vec<PathBuf>,
    /// Says that this program uses its folder in the cache, and those that were left which it
    /// reads: nobody cleans them away meanwhile, however old they are.
    in_use: Vec<fs::File>,
}

/// In a folder of the cache: whoever uses the folder has a lock on it. (It goes with the program,
/// also with one that crashes.)
const IN_USE: &str = "open";

/// Makes known that the folder of the cache is used; `None`: others say so already, or it cannot
/// be said.
fn use_folder(folder: &Path) -> Option<fs::File> {
    // (To read and write: Windows locks no file that is open to be appended to.)
    let mut options = fs::File::options();
    options.read(true).write(true).create(true).truncate(false);
    let file = options.open(folder.join(IN_USE));
    file.ok().filter(|file| file.try_lock().is_ok())
}

impl std::fmt::Debug for Disks {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Disks").finish_non_exhaustive()
    }
}

/// The project's file as its list was read.
struct InProject {
    path: Arc<Path>,
    /// [`Memory::said`] then.
    said: u64,
    stamp: Stamp,
    /// The entries that the files of its shelf are.
    entries: Arc<[String]>,
}

struct Team {
    id: u64,
    folder: PathBuf,
    who: String,
    /// What was written for them.
    sent: HashSet<BlockName>,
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
pub(crate) struct OnFile {
    shelf: Shelf,
    entries: Arc<[String]>,
}

/// A number nobody else has.
pub(crate) fn new_id() -> String {
    use std::hash::{BuildHasher as _, RandomState};
    let n = RandomState::new().hash_one((SystemTime::now(), std::process::id()));
    format!("{n:016x}")
}

impl Blocks {
    /// Of a project that was opened from `project`, or is new; `root`: the folder in this
    /// computer's cache for the blocks of all projects. Nothing is read or made yet.
    pub fn new(root: &Path, project: Option<&Path>) -> Self {
        Blocks(Arc::new_cyclic(|me| Inner {
            root: root.to_owned(),
            own: root.join(new_id()),
            memory: std::sync::Mutex::new(Memory::new(LIMIT, project)),
            changed: Condvar::new(),
            disks: Mutex::default(),
            left: Mutex::default(),
            me: me.clone(),
            originals: Originals::new(root, project),
        }))
    }

    /// The files that documents of this project were opened from.
    pub fn originals(&self) -> &Originals {
        &self.0.originals
    }

    /// So many bytes of them may stay in memory. (Those not written yet do in any case.)
    pub fn set_memory(&self, bytes: u64) {
        let mut memory = self.0.memory();
        memory.limit = bytes;
        memory.make_room(0);
        drop_gone(memory);
    }

    pub fn memory(&self) -> u64 {
        self.0.memory().bytes
    }

    /// Whether there is room for more: not when they cannot be written ([`Blocks::trouble`]: why)
    /// and there are as many in memory as may be. Whoever is about to make blocks asks first.
    pub fn room(&self) -> Result<(), String> {
        let memory = self.0.memory();
        match &memory.trouble {
            Some(why) if memory.waiting >= memory.limit => Err(why.clone()),
            _ => Ok(()),
        }
    }

    /// Why blocks could not be written on this computer, while that is so: they stay in memory.
    pub fn trouble(&self) -> Option<String> {
        self.0.memory().trouble.clone()
    }

    // ---- putting

    /// Keeps `record`; it is written on this computer in the background, unless it is there.
    pub fn put(&self, record: Record) -> BlockName {
        let name = record.name();
        let record = Arc::new(record);
        let mut memory = self.0.memory();
        memory.keep(name, record, true);
        if let Some(team) = &mut memory.team {
            team.queue.push(name);
        }
        // (The thread that writes drops what went for it.)
        self.0.start(&mut memory);
        name
    }

    /// Waits until all that was put so far is on this computer's disk (or cannot be:
    /// [`Blocks::trouble`]), and with the others, if they are to be reached.
    pub fn flush(&self) {
        let mut memory = self.0.flush_own();
        let team = memory.team.as_ref().map(|t| (t.id, t.queue.came));
        let Some((id, came)) = team else { return };
        let to_do = |m: &Memory| {
            let team = m.team.as_ref().filter(|t| t.id == id && t.writing);
            team.is_some_and(|t| t.queue.done < came && !t.failing) && !m.closed
        };
        while to_do(&memory) {
            memory = self.0.wait(memory, Duration::from_millis(100));
        }
    }

    // ---- getting

    /// If it is in memory.
    pub fn get(&self, name: BlockName) -> Option<Arc<Record>> {
        self.0.memory().get(name)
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
                let mut memory = blocks.0.memory();
                for name in missing {
                    memory.wanted.entry(name).or_default().push(ready.clone());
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
        let mut missing: Vec<_> = self.0.memory().wanted.keys().copied().collect();
        missing.sort_unstable();
        missing
    }

    /// Those of `needed` that are in no list of what is where: of a project that was just opened,
    /// what it was saved without. (A damaged one is noticed when it is read.)
    pub fn absent(&self, needed: impl IntoIterator<Item = BlockName>) -> Vec<BlockName> {
        let mut absent: Vec<BlockName> = needed.into_iter().collect();
        let left = |absent: &mut Vec<BlockName>| {
            let disks = self.0.disks.lock();
            absent.retain(|name| disks.find(*name, [false; 4]).is_none());
            drop(disks);
            for names in std::mem::take(absent).chunks(TURN) {
                let memory = self.0.memory();
                absent.extend(names.iter().filter(|name| !memory.has(**name)));
            }
        };
        let mut before = self.0.found();
        left(&mut absent);
        for look in Inner::LOOKS {
            if !absent.is_empty() && self.0.found_since(&mut before, look) {
                left(&mut absent);
            }
        }
        absent
    }

    /// Looks for the missing ones every now and then, as long as there are some.
    fn look_again(&self) {
        let mut memory = self.0.memory();
        if memory.wanted.is_empty() || std::mem::replace(&mut memory.looking, true) {
            return;
        }
        drop(memory);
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
                        let ready = blocks.0.memory().wanted.remove(&name);
                        ready.into_iter().flatten().for_each(|ready| ready());
                    }
                }
                let mut memory = blocks.0.memory();
                if memory.wanted.is_empty() || memory.closed {
                    memory.looking = false;
                    return;
                }
            }
        };
        let thread = std::thread::Builder::new().name("bae-blocks-look".into());
        if thread.spawn(look).is_err() {
            self.0.memory().looking = false;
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
        self.missing_in_file(needed, tidy, true)
    }

    /// For a copy of the project beside it (auto-save) that is not to be large: only what is not
    /// in the project's file yet; that is where the others are to be looked for
    /// ([`Blocks::also_in`]). Whoever wrote the copy deletes the files.
    pub fn for_autosave(&self, needed: impl IntoIterator<Item = BlockName>) -> io::Result<ForSave> {
        self.missing_in_file(needed, false, false)
    }

    fn missing_in_file(
        &self,
        needed: impl IntoIterator<Item = BlockName>,
        tidy: bool,
        of_project: bool,
    ) -> io::Result<ForSave> {
        let mut needed: Vec<BlockName> = needed.into_iter().collect();
        needed.sort_unstable();
        needed.dedup();
        if needed.is_empty() && self.0.memory().project.is_none() {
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
            self.0.own_folder()?;
            let source = self.0.own.join(format!("save-{id}.{EXT}"));
            if of_project {
                self.0.memory().for_save.push(source.clone());
            }
            let (written, missing) = self.0.copy(&new, &source)?;
            out.missing = missing;
            if let Some(source) = written {
                let name = format!("{FOLDER}{id}.{EXT}");
                out.embed.push(BaezAsset { name, source });
            }
        }
        // (A damaged one may be there, though this version does not get it out.)
        if out.missing.is_empty() && !go.is_empty() && self.0.keep_rest(&on_file, &go, &needed)? {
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

    /// This project is a copy of the one at `project`: what it does not have may be there.
    pub fn also_in(&self, project: &Path) {
        self.0.originals.also_in(project);
        let mut disks = self.0.disks.lock();
        disks.also_in.push(project.to_owned());
        disks.searched_left = false;
    }

    /// The project says that these are in it: whoever edits it says so of every edit, also of one
    /// that is undone or done again. The others get them ([`Blocks::send`]), and once neither the
    /// project nor its history says so any more they can go ([`Blocks::clear`]).
    pub fn said(&self, names: impl IntoIterator<Item = BlockName>) {
        let names: Vec<BlockName> = names.into_iter().collect();
        for names in names.chunks(TURN) {
            let mut memory = self.0.memory();
            for name in names {
                // (Of a large picture nearly all were said before.)
                if memory.said_by_edits.insert(*name)
                    && let Some(team) = &mut memory.team
                {
                    team.queue.push(*name);
                }
            }
            self.0.start(&mut memory);
        }
    }

    /// Gives back disk space on this computer after a save: of what is in the project's file, and
    /// of what was in the project once and is not `in_use` any more (by it, by its history). How
    /// many bytes. In the background: it may copy some.
    pub fn clear(&self, in_use: impl IntoIterator<Item = BlockName>) -> io::Result<u64> {
        let in_use: HashSet<BlockName> = in_use.into_iter().collect();
        self.0.look_in_project();
        self.0.clear_own(&in_use)
    }

    /// The project is at `path` now, written or not: its blocks are read from there.
    pub fn saved(&self, path: Option<&Path>) {
        self.0.originals.saved(path);
        let mut memory = self.0.memory();
        memory.project = path.map(Arc::from);
        memory.said += 1;
        let made = std::mem::take(&mut memory.for_save);
        drop(memory);
        if made.is_empty() {
            return;
        }
        let inner = self.0.me.clone();
        let look = move || {
            for path in made {
                let _ = fs::remove_file(path);
            }
            inner.upgrade().is_some_and(|i| i.look_in_project())
        };
        // (If it cannot now, whoever needs the list reads it.)
        let _ = std::thread::Builder::new().spawn(look);
    }

    // ---- with others

    /// The team folder of the project: what others painted is looked for there. (Also if nobody is
    /// there now: they may have left without saving it.)
    pub fn look_in(&self, team: &Path) {
        self.0.originals.look_in(team);
        self.0.disks.lock().team_folder = Some(team.join(FOLDER));
    }

    /// Others have the project open: what is put from now on is written for them in `folder`, its
    /// team folder, too. `who`: this program among them. `None`: nobody any more;
    /// nothing of ours is open there then, and what was not written by now is not written
    /// ([`Blocks::flush`] before). Not on the thread of the UI.
    ///
    /// What was put before they do not have: count what the project needs after this, and
    /// [`Blocks::send`] it.
    pub fn share(&self, team: Option<(&Path, &str)>) {
        self.0.originals.others(team.is_some());
        let Some((folder, who)) = team else {
            let team = self.0.memory().team.take();
            self.0.disks.lock().team = None;
            self.0.changed.notify_all();
            if let Some(thread) = team.and_then(|team| team.thread) {
                let _ = thread.join();
            }
            return;
        };
        self.0.originals.look_in(folder);
        let folder = folder.join(FOLDER);
        let is_same = |d: &Disks| d.team.as_ref().is_some_and(|t| t.folder == folder);
        if is_same(&self.0.disks.lock()) {
            return;
        }
        self.0.look_in_project();
        // They have been there before.
        let own = files_of(&folder, who).into_iter();
        let lists = own.filter_map(|path| Part::whole(&path).ok()?.list(0).ok());
        let sent = lists.flat_map(|(blocks, _)| blocks).map(|(name, _)| name);
        let sent = sent.collect();
        let id = {
            let mut memory = self.0.memory();
            memory.said += 1;
            memory.said
        };
        {
            let mut disks = self.0.disks.lock();
            disks.team_folder = Some(folder.clone());
            disks.team = Some(Team {
                id,
                folder,
                who: who.to_owned(),
                sent,
            });
        }
        self.0.memory().team = Some(TeamQueue {
            id,
            queue: Queue::default(),
            writing: false,
            thread: None,
            failing: false,
        });
    }

    /// Others are told of these: they get them, unless they have them, or can read them in the
    /// project's file. (All that is [`put`] is sent. This is for what was put before they were
    /// there, also if it comes back with an undo.)
    ///
    /// [`put`]: Blocks::put
    pub fn send(&self, names: impl IntoIterator<Item = BlockName>) {
        let names: Vec<BlockName> = names.into_iter().collect();
        for names in names.chunks(TURN) {
            let mut memory = self.0.memory();
            let Some(team) = &mut memory.team else { return };
            names.iter().for_each(|name| team.queue.push(*name));
            self.0.start(&mut memory);
        }
    }

    /// The project is closed. `keep`: what is not saved is to be found again (it was not asked).
    pub fn close(&self, keep: bool) {
        self.flush();
        let mut memory = self.0.memory();
        memory.closed = true;
        let mut threads = std::mem::take(&mut memory.threads);
        threads.extend(memory.team.take().and_then(|team| team.thread));
        memory.clear();
        drop_gone(memory);
        self.0.changed.notify_all();
        // (Nothing of ours is open when the folders go.)
        for thread in threads {
            let _ = thread.join();
        }
        let disks = std::mem::take(&mut *self.0.disks.lock());
        drop(disks);
        if !keep {
            let _ = fs::remove_dir_all(&self.0.own);
        }
    }

    /// Deletes what programs left in `root` that ended long ago. A project that is open keeps its
    /// own, though nobody painted in it for weeks.
    pub fn clean(root: &Path) {
        Self::clean_older(root, KEPT);
        Originals::clean(root);
    }

    fn clean_older(root: &Path, than: Duration) {
        for entry in fs::read_dir(root).into_iter().flatten().flatten() {
            let folder = entry.path();
            if !entry.file_type().is_ok_and(|t| t.is_dir()) {
                continue;
            }
            // (One that has nothing in it yet was just made: by its own time.)
            let times = files_in(&folder).into_iter().chain([folder.clone()]);
            let newest = times
                .filter_map(|f| f.metadata().ok()?.modified().ok())
                .max();
            if newest.is_none_or(|t| t.elapsed().is_ok_and(|age| age > than)) {
                let Some(lock) = use_folder(&folder) else {
                    continue;
                };
                // (Windows does not delete what is open. Nobody else wants it by now.)
                drop(lock);
                let _ = fs::remove_dir_all(folder);
            }
        }
    }
}

/// The files of blocks in a team folder that `who` wrote.
fn files_of(folder: &Path, who: &str) -> Vec<PathBuf> {
    let start = format!("{who}-");
    let mut files = files_in(folder);
    files.retain(|path| {
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        name.starts_with(&start)
    });
    files
}

impl Disks {
    pub(crate) fn shelf(&self, kind: Kind) -> &Shelf {
        &self.shelves[kind as usize]
    }

    pub(crate) fn shelf_mut(&mut self, kind: Kind) -> &mut Shelf {
        &mut self.shelves[kind as usize]
    }

    /// `away`: the kinds that are not to be read right now.
    fn find(&self, name: BlockName, away: [bool; 4]) -> Option<Found> {
        let mut kinds = Kind::ALL.into_iter().filter(|kind| !away[*kind as usize]);
        kinds.find_map(|kind| {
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

    /// It is where it stays for us, whatever others do.
    fn is_safe(&self, name: BlockName) -> bool {
        let mut safe = [Kind::Own, Kind::Project].into_iter();
        safe.any(|kind| self.shelf(kind).find(name).is_some())
    }

    /// The others can read it: it is in the project's file, or one of them wrote it, or we did.
    fn others_have(&self, name: BlockName) -> bool {
        let sent = self.team.as_ref().is_some_and(|t| t.sent.contains(&name));
        sent || (self.shelf(Kind::Team).find(name).is_some())
            || self.shelf(Kind::Project).find(name).is_some()
    }
}

impl OnFile {
    pub(crate) fn has(&self, name: BlockName) -> bool {
        self.shelf.find(name).is_some()
    }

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
    pub(crate) fn memory(&self) -> MutexGuard<'_, Memory> {
        self.memory.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Until something changes, or for so long.
    fn wait<'m>(&self, memory: MutexGuard<'m, Memory>, most: Duration) -> MutexGuard<'m, Memory> {
        let waited = self.changed.wait_timeout(memory, most);
        waited.unwrap_or_else(PoisonError::into_inner).0
    }

    /// Waits until what came so far is on this computer's disk, or cannot be.
    fn flush_own(&self) -> MutexGuard<'_, Memory> {
        let mut memory = self.memory();
        let came = memory.queue.came;
        let to_do = |m: &Memory| m.queue.done < came && m.writing && m.trouble.is_none();
        while to_do(&memory) && !memory.closed {
            memory = self.wait(memory, Duration::from_millis(100));
        }
        memory
    }

    /// Starts the threads that write, if there is something for them to do.
    fn start(&self, memory: &mut Memory) {
        if memory.closed {
            return;
        }
        self.changed.notify_all();
        if !memory.writing && !memory.queue.is_empty() {
            let inner = self.me.clone();
            // (They end with the last who has the blocks.)
            let write = move || {
                let mut writer = None;
                while inner.upgrade().is_some_and(|i| i.write_own(&mut writer)) {}
            };
            let thread = spawn(memory, "bae-blocks", write);
            memory.writing = thread.is_some();
            memory.threads.extend(thread);
        }
        let team = memory.team.as_ref();
        if let Some(id) = team
            .filter(|t| !t.writing && !t.queue.is_empty())
            .map(|t| t.id)
        {
            let inner = self.me.clone();
            let write = move || {
                let mut writer = None;
                while (inner.upgrade()).is_some_and(|i| i.write_for_team(id, &mut writer)) {}
                writer.map(Writer::finish);
            };
            let thread = spawn(memory, "bae-blocks-team", write);
            if let Some(team) = &mut memory.team {
                team.writing = thread.is_some();
                team.thread = thread;
            }
        }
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
                0 | 1 => names.iter().map(get).collect(),
                _ => names.par_iter().with_min_len(SHARE).map(get).collect(),
            };
            for (name, got) in got {
                match got {
                    Some(got) => found.push((name, got)),
                    None => missing.push(name),
                }
            }
        };
        let mut before = self.found();
        again(&mut missing);
        for look in Self::LOOKS {
            if !missing.is_empty() && self.found_since(&mut before, look) {
                again(&mut missing);
            }
        }
        (found, missing)
    }

    fn found(&self) -> u64 {
        self.disks.lock().found
    }

    /// Whether there is something new after `look`, whoever found it.
    fn found_since(&self, before: &mut u64, look: fn(&Inner) -> bool) -> bool {
        look(self);
        let now = self.found();
        std::mem::replace(before, now) != now
    }

    /// From a disk, as it is packed there and not.
    fn on_disk(&self, name: BlockName) -> Option<(Vec<u8>, Record, Kind)> {
        let mut away = [false; 4];
        let mut again = true;
        loop {
            let found = self.disks.lock().find(name, away)?;
            match found.part.record(found.place) {
                Ok(packed) => {
                    let record = Record::unpack(&packed).filter(|r| r.name() == name);
                    if let Some(record) = record {
                        return Some((packed, record, found.kind));
                    }
                }
                Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => {}
                // Somebody who is still there tidied it up: it may be in another file.
                Err(e) if e.kind() == io::ErrorKind::NotFound && found.kind == Kind::Left => {
                    if !std::mem::take(&mut again) {
                        return None;
                    }
                    {
                        let mut disks = self.disks.lock();
                        *disks.shelf_mut(Kind::Left) = Shelf::default();
                        disks.searched_left = false;
                    }
                    self.look_in_left();
                    continue;
                }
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
        if let Some((packed, ..)) = self.on_disk(name) {
            return Some(packed);
        }
        let record = self.memory().look(name)?;
        Some(record.pack())
    }

    fn read_known(&self, name: BlockName) -> Option<Arc<Record>> {
        let there = self.memory().get(name);
        if there.is_some() {
            return there;
        }
        let (_, record, kind) = self.on_disk(name)?;
        let record = Arc::new(record);
        let mut memory = self.memory();
        // (What somebody left goes some day: this program has its own.)
        memory.keep(name, record.clone(), kind == Kind::Left);
        self.start(&mut memory);
        drop_gone(memory);
        Some(record)
    }

    /// What is there under this name is something else: it is looked for elsewhere.
    fn is_bad(&self, found: &Found, name: BlockName) {
        tracing::warn!("a damaged block in {}: {name}", found.part.path.display());
        let at = Some((found.file, found.place));
        let (there, mut bad) = {
            let disks = self.disks.lock();
            let shelf = disks.shelf(found.kind);
            if shelf.find(name) != at {
                return;
            }
            let bad = shelf.amended.get(&name).map(|a| a.bad.clone());
            (shelf.there.files.clone(), bad.unwrap_or_default())
        };
        bad.push(found.file);
        // (Seldom enough to read the lists again.)
        let now = shelf::elsewhere(&there, &bad, name);
        {
            let mut disks = self.disks.lock();
            let shelf = disks.shelf_mut(found.kind);
            if shelf.find(name) == at {
                shelf.amended.insert(name, Amended { bad, now });
            }
        }
        self.write_again(&[name]);
    }

    /// These are not where they were: those in memory are written.
    fn write_again(&self, names: &[BlockName]) {
        for names in names.chunks(TURN) {
            let mut memory = self.memory();
            names.iter().for_each(|name| memory.wait(*name));
            self.start(&mut memory);
        }
    }

    /// Reads which blocks are in the project's file, if it is not known or another by now. Whether
    /// there is something new.
    fn look_in_project(&self) -> bool {
        let (path, said) = {
            let memory = self.memory();
            let Some(path) = &memory.project else {
                return false;
            };
            (path.clone(), memory.said)
        };
        let now = fs::metadata(&path).ok().map(|m| shelf::stamp(&m));
        {
            let disks = self.disks.lock();
            let known = disks.project.as_ref();
            if known.is_some_and(|p| p.said == said && p.path == path && Some(p.stamp) == now) {
                return false;
            }
        }
        let read = shelf::in_project(&path);
        if self.memory().said != said {
            // (Somebody else reads the one it is now.)
            return false;
        }
        let (there, entries, stamp) = match read {
            Ok(read) => read,
            Err(e) => {
                self.disks.lock().project = None;
                // (A new project is not there yet.)
                if e.kind() != io::ErrorKind::NotFound {
                    tracing::warn!("{}: {e}", path.display());
                }
                return false;
            }
        };
        let there = Arc::new(there);
        let new = Shelf {
            there: there.clone(),
            amended: HashMap::default(),
        };
        let before = {
            let mut disks = self.disks.lock();
            disks.project = Some(InProject {
                path,
                said,
                stamp,
                entries: entries.into(),
            });
            disks.found += 1;
            std::mem::replace(disks.shelf_mut(Kind::Project), new)
        };
        let gone = before.there.places.keys();
        let gone: Vec<BlockName> = gone
            .filter(|n| !there.places.contains_key(n))
            .copied()
            .collect();
        self.write_again(&gone);
        true
    }

    /// What is in the project's file, as it is known. Nothing, if it is not.
    pub(crate) fn on_file(&self) -> OnFile {
        let said = self.memory().said;
        let disks = self.disks.lock();
        let Some(project) = disks.project.as_ref().filter(|p| p.said == said) else {
            return OnFile::default();
        };
        let shelf = disks.shelf(Kind::Project);
        OnFile {
            shelf: Shelf {
                there: shelf.there.clone(),
                amended: shelf.amended.clone(),
            },
            entries: project.entries.clone(),
        }
    }

    /// Reads what others wrote since.
    fn look_in_team(&self) -> bool {
        let Some(folder) = self.disks.lock().team_folder.clone() else {
            return false;
        };
        let mut new = false;
        // (Ours, too: of an earlier run they are as those of others.)
        for path in files_in(&folder) {
            let known = {
                let disks = self.disks.lock();
                let files = &disks.shelf(Kind::Team).there.files;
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
            new |= !blocks.is_empty();
            let mut disks = self.disks.lock();
            let shelf = disks.shelf_mut(Kind::Team);
            let at = match known {
                Some((at, ..)) => {
                    Arc::make_mut(&mut shelf.there).files[at] = Listed { part, to };
                    at
                }
                None => shelf.add_file(part, to),
            };
            shelf.found(at, &blocks);
            disks.found += 1;
        }
        new
    }

    /// Reads what is beside the project, and what programs left that ended without closing theirs.
    fn look_in_left(&self) -> bool {
        let _one = self.left.lock();
        if std::mem::replace(&mut self.disks.lock().searched_left, true) {
            return false;
        }
        let also = self.disks.lock().also_in.clone();
        let mut new = false;
        for path in also {
            match shelf::in_project(&path) {
                Ok((there, ..)) => {
                    let mut disks = self.disks.lock();
                    new |= disks.shelf_mut(Kind::Left).take(there);
                    disks.found += 1;
                }
                Err(e) => tracing::warn!("{}: {e}", path.display()),
            }
        }
        // An earlier BAE that unpacks a project puts them beside it.
        let project = self.memory().project.clone();
        let beside = project.and_then(|p| Some(p.parent()?.join(FOLDER)));
        let left = fs::read_dir(&self.root).into_iter().flatten().flatten();
        let left = left
            .map(|folder| folder.path())
            .filter(|path| *path != self.own);
        for folder in beside.into_iter().chain(left) {
            let files = files_in(&folder);
            if !files.is_empty() && folder.starts_with(&self.root) {
                let lock = use_folder(&folder);
                self.disks.lock().in_use.extend(lock);
            }
            for path in files {
                let Ok(part) = Part::whole(&path) else {
                    continue;
                };
                let Ok((blocks, to)) = part.list(0) else {
                    continue;
                };
                new |= !blocks.is_empty();
                let mut disks = self.disks.lock();
                let shelf = disks.shelf_mut(Kind::Left);
                let at = shelf.add_file(part, to);
                shelf.found(at, &blocks);
                disks.found += 1;
            }
        }
        new
    }

    // ---- writing

    /// Makes the folder of this program in the cache, if it is not there.
    fn own_folder(&self) -> io::Result<()> {
        if self.own.join(IN_USE).exists() {
            return Ok(());
        }
        fs::create_dir_all(&self.own)?;
        let lock = use_folder(&self.own);
        self.disks.lock().in_use.extend(lock);
        Ok(())
    }

    /// Writes `names` into a new file at `to`, from wherever they are: where it is, unless there is
    /// nothing in it, and those that are nowhere.
    pub(crate) fn copy(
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

    /// The files `go` of the project's are to go with this save. What is in them and not needed
    /// stays on this computer: an undo brings it back. `false`: some of it could not be read, they
    /// are not to go.
    fn keep_rest(&self, on_file: &OnFile, go: &[usize], needed: &[BlockName]) -> io::Result<bool> {
        let places = on_file.shelf.there.places.iter();
        let rest = places.filter(|(name, (at, _))| {
            go.contains(at)
                && needed.binary_search(name).is_err()
                && on_file.shelf.find(**name).is_some()
        });
        let mut rest: Vec<BlockName> = rest.map(|(name, _)| *name).collect();
        {
            let disks = self.disks.lock();
            rest.retain(|name| disks.shelf(Kind::Own).find(*name).is_none());
        }
        if rest.is_empty() {
            return Ok(true);
        }
        self.own_folder()?;
        let (written, missing) = self.copy(&rest, &self.own.join(format!("{}.{EXT}", new_id())))?;
        if let Some(path) = written {
            let part = Part::whole(&path)?;
            let (blocks, to) = part.list(0)?;
            let mut disks = self.disks.lock();
            let shelf = disks.shelf_mut(Kind::Own);
            let at = shelf.add_file(part, to);
            shelf.found(at, &blocks);
        }
        Ok(missing.is_empty())
    }

    /// Writes some of what is to be written on this computer; waits if there is nothing. `false`:
    /// it is over.
    fn write_own(&self, writer: &mut Option<(Writer, usize)>) -> bool {
        let (names, mut records) = {
            let mut memory = self.memory();
            if memory.queue.is_empty() && !memory.closed {
                // (Not for long: whoever has the blocks may have gone.)
                memory = self.wait(memory, Duration::from_secs(1));
            }
            if memory.closed {
                return false;
            }
            let names = memory.queue.take();
            let of = |name: &BlockName| Some((*name, memory.look(*name)?));
            let records: Vec<_> = names.iter().filter_map(of).collect();
            (names, records)
        };
        if names.is_empty() {
            drop_gone(self.memory());
            return true;
        }
        {
            let disks = self.disks.lock();
            records.retain(|(name, _)| !disks.is_safe(*name));
        }
        let result = self.write_records(writer, &records);
        drop(records);
        let failed = result.is_err();
        let mut memory = self.memory();
        match result {
            Ok(()) => {
                names.iter().for_each(|name| memory.written(*name));
                memory.queue.done += names.len() as u64;
                memory.trouble = None;
            }
            // They stay in memory.
            Err(e) => {
                if memory.trouble.is_none() {
                    tracing::warn!("{}: {e}", self.own.display());
                }
                memory.trouble = Some(e.to_string());
                memory.queue.back(names);
            }
        }
        memory.make_room(0);
        drop_gone(memory);
        self.changed.notify_all();
        if failed {
            // (With its disk away it is no use when that is back.)
            let _ = writer.take_if(|(w, _)| !w.path().exists());
            std::thread::sleep(Duration::from_secs(1));
        }
        true
    }

    fn write_records(
        &self,
        writer: &mut Option<(Writer, usize)>,
        records: &[(BlockName, Arc<Record>)],
    ) -> io::Result<()> {
        if records.is_empty() {
            return Ok(());
        }
        let packed = records.par_iter().with_min_len(SHARE);
        let packed: Vec<Vec<u8>> = packed.map(|(_, r)| r.pack()).collect();
        let next = std::mem::take(&mut self.memory().next_file);
        if let Some((full, _)) = writer.take_if(|(w, _)| next || w.size() > FULL) {
            full.finish()?;
            self.disks.lock().written_into = None;
        }
        let (writer, file) = match writer {
            Some(writer) => writer,
            None => {
                self.own_folder()?;
                let new = Writer::create(&self.own.join(format!("{}.{EXT}", new_id())))?;
                let part = new.part()?;
                let mut disks = self.disks.lock();
                let file = disks.shelf_mut(Kind::Own).add_file(part, 0);
                disks.written_into = Some(file);
                writer.insert((new, file))
            }
        };
        let new = writer.add((records.iter().zip(&packed)).map(|((n, _), p)| (*n, &p[..])))?;
        let size = writer.size();
        let mut disks = self.disks.lock();
        let shelf = disks.shelf_mut(Kind::Own);
        let listed = &mut Arc::make_mut(&mut shelf.there).files[*file];
        listed.part.len = size;
        listed.to = size;
        shelf.found(*file, &new);
        Ok(())
    }

    /// As [`Inner::write_own`], what is for the others.
    fn write_for_team(&self, id: u64, writer: &mut Option<Writer>) -> bool {
        let names = {
            let mut memory = self.memory();
            let closed = memory.closed;
            let Some(team) = memory.team.as_mut().filter(|t| t.id == id && !closed) else {
                return false;
            };
            if team.queue.is_empty() {
                drop(self.wait(memory, Duration::from_secs(1)));
                return true;
            }
            team.queue.take()
        };
        let (folder, who, new) = {
            let disks = self.disks.lock();
            let Some(team) = disks.team.as_ref().filter(|t| t.id == id) else {
                return false;
            };
            let mut new = names.clone();
            new.sort_unstable();
            new.dedup();
            new.retain(|name| !disks.others_have(*name));
            (team.folder.clone(), team.who.clone(), new)
        };
        // (One that is not here either: whoever has it sends it.)
        let of = |name: &BlockName| Some((*name, self.packed_known(*name)?));
        let records = new.par_iter().with_min_len(SHARE);
        let records: Vec<_> = records.filter_map(of).collect();
        let mut write = || -> io::Result<()> {
            if records.is_empty() {
                return Ok(());
            }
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
        if result.is_ok() {
            let mut disks = self.disks.lock();
            if let Some(team) = disks.team.as_mut().filter(|t| t.id == id) {
                team.sent.extend(records.iter().map(|(name, _)| *name));
            }
        }
        let failed = result.is_err();
        {
            let mut memory = self.memory();
            let Some(team) = memory.team.as_mut().filter(|t| t.id == id) else {
                return false;
            };
            match result {
                Ok(()) => team.queue.done += names.len() as u64,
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

/// Lets go of the lock, and then of what is not kept any more.
fn drop_gone(mut memory: MutexGuard<'_, Memory>) {
    let gone = std::mem::take(&mut memory.gone);
    drop(memory);
    drop(gone);
}

/// `None`: there can be no more threads.
fn spawn(
    memory: &mut Memory,
    name: &str,
    run: impl FnOnce() + Send + 'static,
) -> Option<JoinHandle<()>> {
    let thread = std::thread::Builder::new().name(name.into());
    match thread.spawn(run) {
        Ok(thread) => Some(thread),
        Err(e) => {
            memory.trouble = Some(e.to_string());
            None
        }
    }
}

/// The files of blocks in the team folder `team`, and the originals, with their length and time: whether somebody
/// wrote into it since.
pub fn team_files(team: &Path) -> Vec<(String, u64, Option<SystemTime>)> {
    let one = |path: PathBuf| {
        let (len, time) = shelf::stamp(&fs::metadata(&path).ok()?);
        Some((path.file_name()?.to_string_lossy().into_owned(), len, time))
    };
    let files = files_in(&team.join(FOLDER)).into_iter();
    let blocks = files.filter_map(one);
    blocks.chain(originals::in_team(team)).collect()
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

/// The blocks that `stage` says it has where `event` just changed it ([`Blocks::said`]).
pub fn in_event(stage: &Stage, event: &StageEvent) -> Vec<BlockName> {
    fn of_prim(stage: &Stage, path: &PrimPath, to: &mut Vec<BlockName>) {
        if let Some(view) = stage.prim(path) {
            for attr in view.attr_names() {
                if let Some(Value::Tiles(tiles)) = view.value(attr) {
                    to.extend(tiles.blocks());
                }
            }
        }
        for child in stage.children(path) {
            of_prim(stage, &child, to);
        }
    }
    let mut out = Vec::new();
    if stage.prims_of(&PrimType::PHOTO).is_empty() {
        return out;
    }
    for change in &event.changes {
        match change {
            Change::AttrChanged { path, attr, .. } => {
                let view = stage.prim(path);
                if let Some(Value::Tiles(tiles)) = view.as_ref().and_then(|v| v.value(attr)) {
                    out.extend(tiles.blocks());
                }
            }
            Change::PrimCreated { path } | Change::Resynced { path } => {
                of_prim(stage, path, &mut out);
            }
            Change::PrimRemoved { .. } | Change::PrimMoved { .. } | Change::PrimChanged { .. } => {}
        }
    }
    out
}

/// The blocks that an undo or a redo in `stage` would need.
pub fn in_history(stage: &Stage) -> Vec<BlockName> {
    fn of_spec(spec: &PrimSpec, to: &mut Vec<BlockName>) {
        for attr in spec.attrs.values() {
            if let Some(Value::Tiles(tiles)) = &attr.value {
                to.extend(tiles.blocks());
            }
        }
    }
    fn of_tree(tree: &PrimTree, to: &mut Vec<BlockName>) {
        of_spec(&tree.spec, to);
        tree.children.iter().for_each(|tree| of_tree(tree, to));
    }
    let mut out = Vec::new();
    for op in stage.undo_ops() {
        match op {
            Op::SetValue {
                value: Some(Value::Tiles(tiles)),
                ..
            } => out.extend(tiles.blocks()),
            Op::EditPieces {
                change: PiecesChange::Tiles(change),
                ..
            } => out.extend(change.blocks()),
            Op::SetAttr {
                spec: Some(spec), ..
            } => {
                if let Some(Value::Tiles(tiles)) = &spec.value {
                    out.extend(tiles.blocks());
                }
            }
            Op::RestorePrim { tree, .. } => of_tree(tree, &mut out),
            _ => {}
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

#[cfg(test)]
mod tests {
    use super::*;
    use bae_model::TileFormat;

    fn block(n: u8) -> Record {
        let format = TileFormat {
            side: 16,
            channels: 1,
            bytes: 1,
        };
        Record::new(format, vec![n; 256]).unwrap()
    }

    #[test]
    fn what_is_open_is_not_cleaned_away_however_old_it_is() {
        let root = tempfile::tempdir().unwrap();
        let root = root.path();
        let clean = || {
            // (Everything is older than nothing.)
            std::thread::sleep(Duration::from_millis(20));
            Blocks::clean_older(root, Duration::ZERO);
            fs::read_dir(root).unwrap().count()
        };
        let open = Blocks::new(root, None);
        let name = open.put(block(1));
        open.flush();
        assert_eq!(clean(), 1);
        open.set_memory(0);
        assert!(open.read(name).is_ok());
        // It crashed. Whoever opens the copy of its project has it, as long as that is open.
        std::mem::drop(open);
        let again = Blocks::new(root, None);
        let gone = || again.read(name).is_ok();
        let start = std::time::Instant::now();
        while !gone() || again.0.disks.lock().in_use.is_empty() {
            assert!(start.elapsed() < Duration::from_secs(10));
            again.0.disks.lock().searched_left = false;
            std::thread::sleep(Duration::from_millis(50));
        }
        assert!(clean() >= 1);
        again.set_memory(0);
        assert!(again.read(name).is_ok());
        again.close(true);
        drop(again);
        assert_eq!(clean(), 0);
        // Not if it is young.
        let young = Blocks::new(root, None);
        young.put(block(2));
        young.close(true);
        Blocks::clean(root);
        assert_eq!(fs::read_dir(root).unwrap().count(), 1);
    }
}
