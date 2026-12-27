//! The blocks on this computer go when nobody needs them there: else a day of painting fills the
//! disk.

use std::fs;
use std::io;
use std::sync::Arc;

use bae_model::BlockName;
use rustc_hash::{FxHashMap as HashMap, FxHashSet as HashSet};

use crate::pack::{Part, Place};
use crate::shelf::Kind;
use crate::store::{EXT, Inner, NotThere, OnFile, new_id};

impl Inner {
    /// [`crate::Blocks::clear`].
    pub(crate) fn clear_own(&self, in_use: &HashSet<BlockName>) -> io::Result<u64> {
        let on_file = self.on_file();
        // (The one that is written into is for the next time.)
        self.memory().next_file = true;
        let (parts, places) = {
            let disks = self.disks.lock();
            let there = &disks.shelf(Kind::Own).there;
            let parts = there.files.iter().map(|f| f.part.clone());
            let skip = disks.written_into;
            let mut places: HashMap<usize, Vec<(BlockName, Place)>> = HashMap::default();
            for (name, (file, place)) in &there.places {
                if Some(*file) != skip {
                    places.entry(*file).or_default().push((*name, *place));
                }
            }
            (parts.collect::<Vec<Part>>(), places)
        };
        let mut freed = 0;
        for (file, blocks) in places {
            let needless: HashSet<BlockName> = {
                let memory = self.memory();
                let old = |name| memory.said_by_edits.contains(&name) && !in_use.contains(&name);
                let names = blocks.iter().map(|(name, _)| *name);
                names
                    .filter(|name| on_file.has(*name) || old(*name))
                    .collect()
            };
            let (go, stay): (Vec<_>, Vec<_>) =
                (blocks.iter()).partition(|(name, _)| needless.contains(name));
            let bytes = |some: &[&(BlockName, Place)]| -> u64 {
                some.iter().map(|(_, place)| u64::from(place.len)).sum()
            };
            let (goes, stays) = (bytes(&go), bytes(&stay));
            if goes == 0 || goes < stays {
                continue;
            }
            let stay: Vec<BlockName> = stay.iter().map(|(name, _)| *name).collect();
            if self.move_out(file, &parts[file], &stay, needless, &on_file)? {
                freed += parts[file].len.saturating_sub(stays);
            }
        }
        Ok(freed)
    }

    /// Those that `stay` go into a new file, the others nowhere; then `file` is deleted. `false`:
    /// not now, somebody put one of them again, or one that is to stay could not be read: it may
    /// be in no other place.
    fn move_out(
        &self,
        file: usize,
        part: &Part,
        stay: &[BlockName],
        go: HashSet<BlockName>,
        on_file: &OnFile,
    ) -> io::Result<bool> {
        let to = self.own.join(format!("{}.{EXT}", new_id()));
        let (written, missing) = self.copy(stay, &to).inspect_err(|_| {
            let _ = fs::remove_file(&to);
        })?;
        if let Some(name) = missing.first() {
            let count = missing.len();
            tracing::warn!(
                "the scratch stays as it is: {count} not read, {}",
                NotThere(*name)
            );
            written.map_or(Ok(()), fs::remove_file)?;
            return Ok(false);
        }
        // (The old file goes at once: what stays has to be on the disk by then.)
        if let Some(path) = &written {
            fs::OpenOptions::new().write(true).open(path)?.sync_all()?;
        }
        let new = match &written {
            Some(path) => {
                let part = Part::whole(path)?;
                let listed = part.list(0)?;
                Some((part, listed))
            }
            None => None,
        };
        {
            let mut memory = self.memory();
            let old = |name: &BlockName| memory.said_by_edits.contains(name) || on_file.has(*name);
            if !go.iter().all(old) {
                drop(memory);
                written.map_or(Ok(()), fs::remove_file)?;
                return Ok(false);
            }
            // Whoever puts one of them again from now on has it written again.
            memory.going.clone_from(&go);
        }
        {
            let mut disks = self.disks.lock();
            let shelf = disks.shelf_mut(Kind::Own);
            let there = Arc::make_mut(&mut shelf.there);
            // (Of those that stay, too: they are in the new file.)
            there.places.retain(|_, (at, _)| *at != file);
            there.files[file].part = part.closed();
            shelf
                .amended
                .retain(|name, a| !go.contains(name) && a.now.is_none_or(|n| n.0 != file));
            if let Some((part, (blocks, to))) = new {
                let at = shelf.add_file(part, to);
                shelf.found(at, &blocks);
            }
        }
        {
            let mut memory = self.memory();
            for name in go {
                memory.said_by_edits.remove(&name);
            }
            memory.going = HashSet::default();
        }
        fs::remove_file(&*part.path)?;
        Ok(true)
    }
}
