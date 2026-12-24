//! What caches keep in the system's memory of what can be made again: laid-out
//! text, the paths of shapes, extruded solids. They are counted together.
//!
//! A cache holds a [`Kept`] with every entry. Before it adds one that does not
//! fit any more ([`fits`]) it drops its own oldest entries, but none of the
//! frame being drawn and of the one before ([`Kept::is_old`]): the next frame
//! asks for most of those again. So what a frame needs always stays, however
//! much it is, and goes once it is not needed.
//!
//! (Limits by number alone kept 4 GB of an animated text of tens of thousands of
//! characters: 45 MB for every frame of an export.)

use std::collections::HashMap;
use std::hash::{BuildHasher, Hash};
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

/// Bytes of all of them together.
pub const LIMIT: u64 = 256 << 20;

static BYTES: AtomicU64 = AtomicU64::new(0);
static FRAME: AtomicU64 = AtomicU64::new(0);

/// A frame has been drawn.
pub fn next_frame() {
    FRAME.fetch_add(1, Relaxed);
}

/// Whether `more` bytes fit besides everything kept.
pub fn fits(more: u64) -> bool {
    BYTES.load(Relaxed) + more <= LIMIT
}

/// An entry's place in the common count, given back when dropped.
#[derive(Debug)]
pub struct Kept {
    bytes: u64,
    /// The frame that used it last.
    last: u64,
}

impl Kept {
    /// Counts `bytes`.
    pub fn new(bytes: u64) -> Self {
        BYTES.fetch_add(bytes, Relaxed);
        Kept {
            bytes,
            last: FRAME.load(Relaxed),
        }
    }

    /// The entry is used.
    pub fn touch(&mut self) {
        self.last = FRAME.load(Relaxed);
    }

    /// Neither this frame nor the one before has used it.
    pub fn is_old(&self) -> bool {
        self.last + 1 < FRAME.load(Relaxed)
    }
}

impl Drop for Kept {
    fn drop(&mut self) {
        BYTES.fetch_sub(self.bytes, Relaxed);
    }
}

/// The frame in which a cache looked for old entries and had none left: until the
/// next there are none.
#[derive(Debug, Default)]
pub struct Searched(Option<u64>);

/// Drops old entries of `map` until `more` bytes fit, the oldest first and a few
/// more than needed: looking for them takes going through all.
pub fn make_room<K, V, S>(
    map: &mut HashMap<K, V, S>,
    searched: &mut Searched,
    more: u64,
    kept: impl Fn(&V) -> &Kept,
) where
    K: Copy + Eq + Hash,
    S: BuildHasher,
{
    let frame = FRAME.load(Relaxed);
    if fits(more) || searched.0 == Some(frame) {
        return;
    }
    let mut old: Vec<(u64, K)> = (map.iter())
        .filter(|(_, v)| kept(v).is_old())
        .map(|(k, v)| (kept(v).last, *k))
        .collect();
    old.sort_unstable_by_key(|(last, _)| *last);
    for (_, k) in old {
        if fits(more + LIMIT / 4) {
            return;
        }
        map.remove(&k);
    }
    searched.0 = Some(frame);
}

// TEMP
pub fn seen(cache: &'static str, key: u64) {
    type Seen = std::collections::HashMap<&'static str, (std::collections::HashSet<u64>, u64)>;
    static SEEN: std::sync::Mutex<Option<Seen>> = std::sync::Mutex::new(None);
    let mut all = SEEN.lock().unwrap();
    let one = all.get_or_insert_default().entry(cache).or_default();
    if !one.0.insert(key) {
        one.1 += 1;
        if one.1.is_power_of_two() || one.1 % 50 == 0 {
            eprintln!("AGAIN {cache}: {} of {}", one.1, one.0.len());
        }
    }
}
pub fn total() -> u64 {
    BYTES.load(Relaxed)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// (One test: the count is the process's.)
    #[test]
    fn frames_keep_what_they_use_and_nothing_piles_up() {
        type Map = HashMap<u32, Kept>;
        let mut searched = Searched::default();
        let mut add = |map: &mut Map, key: u32, bytes: u64| {
            make_room(map, &mut searched, bytes, |k| k);
            map.insert(key, Kept::new(bytes));
        };
        let mut map = Map::new();
        // A small entry every frame uses, and a large one that is another each time.
        add(&mut map, 0, 1 << 20);
        for frame in 1..200 {
            next_frame();
            map.get_mut(&0).unwrap().touch();
            add(&mut map, frame, 45 << 20);
            assert!(map.contains_key(&0), "used in every frame");
            assert!(map.contains_key(&frame) && (frame == 1 || map.contains_key(&(frame - 1))));
            assert!(BYTES.load(Relaxed) <= LIMIT + (45 << 20), "frame {frame}");
        }
        // One larger than all of them may be: there while it is used, then gone.
        let huge = 2 * LIMIT;
        add(&mut map, 1000, huge);
        next_frame();
        add(&mut map, 1001, 1);
        assert!(map.contains_key(&1000), "the frame before used it");
        next_frame();
        next_frame();
        add(&mut map, 1002, 1);
        assert!(!map.contains_key(&1000));
        map.clear();
        assert_eq!(BYTES.load(Relaxed), 0);
    }
}
