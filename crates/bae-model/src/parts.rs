//! [`UpdateParts`]: an update taken in a part at a time.

use std::ops::Range;

use loro::VersionVector;
use loro_internal::encoding::{
    UPDATE_BLOCKS_START, update_blocks, update_in_small_blocks, update_of_blocks,
    update_of_snapshot,
};

/// Operations in a block: about five layers, 0.3 ms to import.
const OPS: usize = 128;

/// `update` written so that [`UpdateParts`] can take small parts of it: a
/// block as Loro writes them is some 60 layers, 4 ms to import. It takes about
/// as long as reading the update, so do this where nobody waits. One that is
/// small, or cannot be read, stays as it is.
pub fn small_blocks(update: Vec<u8>) -> Vec<u8> {
    /// Bytes of an update not worth it: less than a block of those.
    const SMALL: usize = 4 * 1024;
    if update.len() <= SMALL {
        return update;
    }
    update_in_small_blocks(update.clone(), OPS).unwrap_or(update)
}

/// All of `snapshot` as an update in such blocks, for a document that has
/// something already, `known` or about that: a snapshot is imported at once.
/// (Into an empty one, a snapshot is much faster.) `None` if it cannot be read
/// or does not have its whole history.
pub fn snapshot_as_update(snapshot: &[u8], known: &VersionVector) -> Option<Vec<u8>> {
    update_of_snapshot(snapshot, known, OPS).ok().flatten()
}

/// An update of a document somebody sent, to import in several steps when it
/// is large (hundreds of pasted layers): in between, the thread that owns the
/// document does something else. Imported in order, the parts are the update.
/// Until the last one, the document holds a part of what was edited: layers
/// without the properties set last, for one.
///
/// Loro writes an update as blocks (see [`small_blocks`]), and a part is some
/// of them. A snapshot is one part.
#[derive(Debug)]
pub struct UpdateParts {
    update: Vec<u8>,
    /// What is left of it.
    left: Range<usize>,
    /// Where its blocks end and how many operations they have, once they were
    /// looked for: those in `left`, the last first.
    blocks: Option<Vec<(usize, usize)>>,
}

impl UpdateParts {
    pub fn new(update: Vec<u8>) -> Self {
        UpdateParts {
            left: 0..update.len(),
            update,
            blocks: None,
        }
    }

    /// Bytes not taken yet: 0 once all parts were.
    pub fn left(&self) -> usize {
        self.left.len()
    }

    /// The next part, an update of its own, with as many blocks as have `max`
    /// operations, at least one; and how many it has. How long they take to
    /// import goes by that, not by the bytes: hundreds of layers alike take few.
    /// Of what is no update of blocks, a snapshot, `max` is said.
    pub fn take(&mut self, max: usize) -> (Vec<u8>, usize) {
        if self.blocks.is_none() {
            // (One that cannot be read says so when it is imported.)
            let Ok(Some(mut blocks)) = update_blocks(&self.update) else {
                return (self.take_rest(), max);
            };
            let ops = blocks.iter().map(|(_, ops)| ops).sum();
            if ops <= max {
                return (self.take_rest(), ops);
            }
            blocks.reverse();
            self.blocks = Some(blocks);
            self.left.start = UPDATE_BLOCKS_START;
        }
        let start = self.left.start;
        let blocks = self.blocks.as_mut().expect("looked for");
        let (mut end, mut ops) = blocks.pop().unwrap_or((self.left.end, 0));
        while let Some((next, more)) = blocks.pop_if(|(_, more)| ops + *more <= max) {
            end = next;
            ops += more;
        }
        self.left.start = end;
        (update_of_blocks(&self.update, start, end), ops)
    }

    /// All that is left, an update of its own.
    pub fn take_rest(&mut self) -> Vec<u8> {
        let left = std::mem::take(&mut self.left);
        match self.blocks.take() {
            Some(_) => update_of_blocks(&self.update, left.start, left.end),
            None => std::mem::take(&mut self.update),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use loro::{ExportMode, LoroDoc};

    /// An update of two people's edits, some made on top of the other's.
    fn edited() -> (LoroDoc, Vec<u8>) {
        let (a, b) = (LoroDoc::new(), LoroDoc::new());
        a.set_peer_id(1).unwrap();
        b.set_peer_id(2).unwrap();
        for round in 0..6 {
            for (doc, other) in [(&b, &a), (&a, &b)] {
                let tree = doc.get_tree("t");
                let parent = tree.roots().first().copied();
                for i in 0..200 {
                    let node = tree.create(parent).unwrap();
                    let meta = tree.get_meta(node).unwrap();
                    meta.insert("name", format!("{round}-{i}")).unwrap();
                }
                doc.set_next_commit_message(&format!("edit {round}"));
                doc.commit();
                let news = doc.export(ExportMode::updates(&other.oplog_vv()));
                other.import(&news.unwrap()).unwrap();
            }
        }
        let all = a.export(ExportMode::all_updates()).unwrap();
        (a, all)
    }

    #[test]
    fn the_parts_are_the_update() {
        let (doc, update) = edited();
        let fine = small_blocks(update.clone());
        let blocks = |update: &[u8]| update_blocks(update).unwrap().unwrap().len();
        assert!(blocks(&fine) >= 2400 * 2 / 128, "{}", blocks(&fine));
        assert!(blocks(&fine) > 3 * blocks(&update));
        let all = 2 * 6 * 200 * 2;
        for max in [1, 1000, all - 1, all] {
            let mut parts = UpdateParts::new(fine.clone());
            let to = LoroDoc::new();
            let (mut taken, mut sum) = (0, 0);
            while parts.left() > 0 {
                let left = parts.left();
                let (part, ops) = parts.take(max);
                assert!(parts.left() < left);
                assert!(ops <= max.max(OPS));
                to.import(&part).unwrap();
                taken += 1;
                sum += ops;
            }
            assert_eq!(taken == 1, max >= all, "{taken} of {max}");
            assert_eq!(sum, all);
            assert_eq!(to.get_deep_value(), doc.get_deep_value());
            assert_eq!(to.oplog_vv(), doc.oplog_vv());
            // Who made each edit, when and after what is as it was, wherever
            // Loro cut the changes.
            for (peer, end) in doc.oplog_vv().iter() {
                for counter in 0..*end {
                    let id = loro::ID::new(*peer, counter);
                    let of = |doc: &LoroDoc| {
                        let c = doc.get_change(id).unwrap();
                        let first = c.id == id;
                        let lamport = c.lamport as i32 - c.id.counter;
                        ((c.message, c.timestamp, lamport), first.then_some(c.deps))
                    };
                    let (was, is) = (of(&doc), of(&to));
                    assert_eq!(was.0, is.0);
                    assert!(was.1.is_none() || is.1.is_none() || was.1 == is.1);
                }
            }
        }
    }

    /// Whatever the link believed the document to have.
    #[test]
    fn a_snapshot_as_an_update_is_the_snapshot() {
        let (doc, _) = edited();
        let at = |ops: i32| -> VersionVector { [(1, ops), (2, ops)].into_iter().collect() };
        let snapshot = doc.export(ExportMode::Snapshot).unwrap();
        for (has, known) in [(700, 700), (1500, 700), (700, 1500), (0, 900)] {
            let update = snapshot_as_update(&snapshot, &at(known)).unwrap();
            let to = LoroDoc::new();
            let old = ExportMode::updates_in_range(
                (1..=2)
                    .map(|peer| loro::IdSpan::new(peer, 0, has))
                    .collect::<Vec<_>>(),
            );
            to.import(&doc.export(old).unwrap()).unwrap();
            let mut parts = UpdateParts::new(update);
            to.import(&parts.take(1000).0).unwrap();
            to.import(&parts.take_rest()).unwrap();
            assert_eq!(parts.left(), 0);
            assert_eq!(to.get_deep_value(), doc.get_deep_value());
            assert_eq!(to.oplog_vv(), doc.oplog_vv());
        }
        assert_eq!(snapshot_as_update(b"no snapshot", &at(0)), None);
    }

    #[test]
    fn a_snapshot_or_a_damaged_update_is_one_part() {
        let (doc, mut update) = edited();
        let snapshot = doc.export(ExportMode::Snapshot).unwrap();
        *update.last_mut().unwrap() ^= 1;
        for bytes in [snapshot, update, b"no update".to_vec()] {
            let mut parts = UpdateParts::new(bytes.clone());
            assert_eq!(parts.take(1), (bytes.clone(), 1));
            assert_eq!(parts.left(), 0);
            assert_eq!(small_blocks(bytes.clone()), bytes);
        }
    }
}
