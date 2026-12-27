//! What is in memory, and what of it waits to be written.
//!
//! Whoever paints takes the lock of this for every block, and nothing else. So under it nothing is
//! read or written, nothing goes through all blocks, and no other lock is taken.

use std::collections::{BTreeMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::thread::JoinHandle;

use bae_model::BlockName;
use rustc_hash::{FxHashMap as HashMap, FxHashSet as HashSet};

use crate::record::Record;

/// So many blocks are packed at a time.
pub const BATCH: usize = 64;

pub type Ready = Arc<dyn Fn() + Send + Sync>;

#[derive(Default)]
pub struct Memory {
    blocks: HashMap<BlockName, Kept>,
    pub bytes: u64,
    /// What went, to be dropped by somebody who has time for it, without the lock: giving back
    /// memory can take milliseconds.
    pub gone: Vec<Arc<Record>>,
    pub limit: u64,
    /// So many of the bytes wait to be written.
    pub waiting: u64,
    clock: u64,
    /// Those that may go, as they are on a disk: the one used longest ago first.
    old: BTreeMap<u64, BlockName>,
    /// To be written on this computer.
    pub queue: Queue,
    /// For the others who have the project open.
    pub team: Option<TeamQueue>,
    /// The threads that write.
    pub threads: Vec<JoinHandle<()>>,
    pub writing: bool,
    pub closed: bool,
    pub trouble: Option<String>,
    /// The next ones go into a new file.
    pub next_file: bool,
    /// What somebody waits for that is nowhere yet.
    pub wanted: HashMap<BlockName, Vec<Ready>>,
    pub looking: bool,
    /// Where the project is, and how often that was said: each time its file may be another.
    pub project: Option<Arc<Path>>,
    pub said: u64,
    /// The project said that they are in it, once, and they were not put again since: when it says
    /// so no more, nor does its history, nobody needs them.
    pub said_by_edits: HashSet<BlockName>,
    /// Those go from the scratch just now: what is put again meanwhile is written again.
    pub going: HashSet<BlockName>,
    /// Made for a save that is not over.
    pub for_save: Vec<PathBuf>,
}

impl std::fmt::Debug for Memory {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Memory")
            .field("blocks", &self.blocks.len())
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
pub struct Queue {
    names: VecDeque<BlockName>,
    /// So many came so far, and so many of them are done. (Between the two are also those that
    /// are being written.)
    pub came: u64,
    pub done: u64,
}

pub struct TeamQueue {
    /// Another one than before, though the folder may be the same.
    pub id: u64,
    pub queue: Queue,
    pub writing: bool,
    pub thread: Option<JoinHandle<()>>,
    /// The last try failed: the share went away.
    pub failing: bool,
}

impl Queue {
    pub fn is_empty(&self) -> bool {
        self.names.is_empty()
    }

    pub fn push(&mut self, name: BlockName) {
        self.names.push_back(name);
        self.came += 1;
    }

    /// The next ones: then they are done, or come back.
    pub fn take(&mut self) -> Vec<BlockName> {
        let count = self.names.len().min(BATCH);
        self.names.drain(..count).collect()
    }

    pub fn back(&mut self, names: Vec<BlockName>) {
        for name in names.into_iter().rev() {
            self.names.push_front(name);
        }
    }
}

impl Memory {
    pub fn new(limit: u64, project: Option<&Path>) -> Self {
        Memory {
            limit,
            project: project.map(Arc::from),
            ..Memory::default()
        }
    }

    pub fn has(&self, name: BlockName) -> bool {
        self.blocks.contains_key(&name)
    }

    /// Without it being used.
    pub fn look(&self, name: BlockName) -> Option<Arc<Record>> {
        Some(self.blocks.get(&name)?.record.clone())
    }

    pub fn get(&mut self, name: BlockName) -> Option<Arc<Record>> {
        self.clock += 1;
        let kept = self.blocks.get_mut(&name)?;
        if !kept.waits {
            self.old.remove(&kept.used);
            self.old.insert(self.clock, name);
        }
        kept.used = self.clock;
        Some(kept.record.clone())
    }

    /// Keeps it; `waits`: it is to be written.
    pub fn keep(&mut self, name: BlockName, record: Arc<Record>, waits: bool) {
        if waits {
            self.said_by_edits.remove(&name);
        }
        if self.has(name) {
            self.gone.push(record);
            if self.going.contains(&name) {
                self.wait(name);
            }
            return;
        }
        let size = record.size() as u64;
        self.make_room(size);
        self.clock += 1;
        let used = self.clock;
        self.bytes += size;
        let kept = Kept {
            record,
            used,
            waits,
        };
        self.blocks.insert(name, kept);
        match waits {
            true => {
                self.waiting += size;
                self.queue.push(name);
            }
            false => drop(self.old.insert(used, name)),
        }
    }

    /// It is on no disk any more: if it is here, it is written.
    pub fn wait(&mut self, name: BlockName) {
        if let Some(kept) = self.blocks.get_mut(&name).filter(|k| !k.waits) {
            kept.waits = true;
            self.waiting += kept.record.size() as u64;
            self.old.remove(&kept.used);
            self.queue.push(name);
        }
    }

    pub fn written(&mut self, name: BlockName) {
        if self.going.contains(&name) {
            // (Where it was found it is not for long.)
            self.queue.push(name);
        } else if let Some(kept) = self.blocks.get_mut(&name).filter(|k| k.waits) {
            kept.waits = false;
            self.waiting -= kept.record.size() as u64;
            self.old.insert(kept.used, name);
        }
    }

    /// The ones used longest ago go until `more` bytes fit.
    pub fn make_room(&mut self, more: u64) {
        while self.bytes + more > self.limit {
            let Some((_, name)) = self.old.pop_first() else {
                break;
            };
            if let Some(kept) = self.blocks.remove(&name) {
                self.bytes -= kept.record.size() as u64;
                self.gone.push(kept.record);
            }
        }
    }

    pub fn clear(&mut self) {
        self.old.clear();
        self.bytes = 0;
        self.waiting = 0;
        let all = std::mem::take(&mut self.blocks).into_values();
        self.gone.extend(all.map(|kept| kept.record));
    }
}
