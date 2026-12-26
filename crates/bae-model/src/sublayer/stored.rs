//! Every prim of a document read in one pass over the maps as Loro stores them, for opening a
//! project. One prim is a map for itself, one for its attributes, one for each of them and one
//! for the keyframes of each: [`read_spec`] looks each up by its long name, and Loro keeps what it
//! decoded. (21,000 prims: 600 ms and 99 MB that way, 125 ms and 85 MB this way.)

use std::sync::{Mutex, mpsc};

use loro_internal::stored::{Encoded, MapPlace, StoredContainers, StoredValue, read_map};

use super::*;
use crate::attr_map::{AttrMap, AttrName};

/// Names and specs of prims, also of those that were deleted.
pub(super) type Specs = FxHashMap<TreeID, (String, PrimSpec)>;

/// Smaller documents (stored bytes) are read on this thread: it takes about a millisecond.
/// (The tests' are small; they are to be read both ways.)
const SMALL: usize = if cfg!(test) { 1 << 12 } else { 1 << 17 };
/// Maps read at a time.
const STEP: usize = if cfg!(test) { 16 } else { 1024 };
/// Threads that read maps while one more unpacks them.
const READERS: usize = 2;

/// Part of a prim.
enum Part {
    /// Its name and spec without attributes, and whether it has some.
    Prim(String, PrimSpec, bool),
    /// Which it has. (The maps of those it had are still stored.)
    Attrs(Vec<AttrName>),
    /// One, and whether it has keyframes.
    Attr(AttrName, AttrSpec, bool),
    /// The keyframes of one.
    Keys(AttrName, BTreeMap<Time, Keyframe>),
}

/// The parts of a prim in the order they are stored in: that of the length of their names.
#[derive(Default)]
struct Parts {
    prim: Option<(String, PrimSpec, bool)>,
    live: Vec<AttrName>,
    attrs: Vec<(AttrName, AttrSpec, bool)>,
    keys: Vec<(AttrName, BTreeMap<Time, Keyframe>)>,
}

impl Parts {
    fn add(&mut self, part: Part) {
        match part {
            Part::Prim(name, spec, has_attrs) => self.prim = Some((name, spec, has_attrs)),
            Part::Attrs(live) => self.live = live,
            Part::Attr(name, attr, has_keys) => self.attrs.push((name, attr, has_keys)),
            Part::Keys(name, keys) => self.keys.push((name, keys)),
        }
    }

    fn spec(mut self) -> (String, PrimSpec) {
        let (name, mut spec, has_attrs) = self.prim.unwrap_or_default();
        if has_attrs {
            self.attrs.sort_unstable_by(|a, b| a.0.cmp(&b.0));
            for (name, keys) in self.keys {
                let at = self.attrs.binary_search_by(|a| a.0.cmp(&name));
                if let Some((_, attr, true)) = at.ok().map(|at| &mut self.attrs[at]) {
                    attr.keyframes = keys;
                }
            }
            self.live.sort_unstable();
            let live = |name: &AttrName| self.live.binary_search(name).is_ok();
            let attrs = self.attrs.into_iter();
            let attrs = attrs
                .filter(|(name, attr, _)| !attr.is_empty() && live(name))
                .map(|(name, attr, _)| (name, attr));
            spec.attrs = AttrMap::of_sorted(attrs.collect());
        }
        (name, spec)
    }
}

/// The containers of `doc` for [`read_specs`], if all are stored. To be asked for before anything
/// else of `doc`: asking for a map that it does not have (older projects have no [`META`]) makes
/// one, which is not stored.
pub(super) fn containers(doc: &LoroDoc) -> Option<StoredContainers> {
    #[cfg(test)]
    if tests::ONE_BY_ONE.get() {
        return None;
    }
    doc.inner().stored_containers()
}

/// The specs in `stored`, or `None` if they are to be read one by one ([`read_spec`]): something
/// is not stored yet, or stored in some other way than BAE does. Runs `meanwhile` on this thread,
/// in any case.
pub(super) fn read_specs(
    stored: Option<StoredContainers>,
    meanwhile: impl FnOnce(),
) -> Option<Specs> {
    let Some(stored) = stored else {
        meanwhile();
        return None;
    };
    let mut all = FxHashMap::<TreeID, Parts>::default();
    let mut add = |parts: Vec<(TreeID, Part)>| {
        for (id, part) in parts {
            all.entry(id).or_default().add(part);
        }
    };
    let whole = if stored.size() < SMALL {
        meanwhile();
        let mut whole = true;
        stored.in_steps(STEP, |maps| {
            whole = read_maps(&maps).map(&mut add).is_some();
            whole
        });
        whole
    } else {
        read_beside(&stored, meanwhile, add)
    };
    #[cfg(test)]
    tests::IN_ONE_PASS.set(tests::IN_ONE_PASS.get() + usize::from(whole));
    whole.then(|| (all.into_iter().map(|(id, parts)| (id, parts.spec()))).collect())
}

/// [`read_specs`] on [`READERS`] threads, and one that unpacks what they read. Whether all could
/// be read.
fn read_beside(
    stored: &StoredContainers,
    meanwhile: impl FnOnce(),
    mut add: impl FnMut(Vec<(TreeID, Part)>),
) -> bool {
    // (A few steps ahead: they hold what they were unpacked to.)
    let (send_maps, maps) = mpsc::sync_channel::<Encoded>(2 * READERS);
    let maps = Arc::new(Mutex::new(maps));
    let (send_parts, parts) = mpsc::channel();
    std::thread::scope(|threads| {
        threads.spawn(move || stored.in_steps(STEP, |maps| send_maps.send(maps).is_ok()));
        for _ in 0..READERS {
            let (maps, send_parts) = (maps.clone(), send_parts.clone());
            let next = move || maps.lock().ok()?.recv().ok();
            threads.spawn(move || {
                while let Some(maps) = next() {
                    if send_parts.send(read_maps(&maps)).is_err() {
                        break;
                    }
                }
            });
        }
        // (The readers have theirs: when they are gone, the others end.)
        drop((maps, send_parts));
        meanwhile();
        let mut whole = true;
        for parts in parts {
            // (To the end: the threads wait for each other.)
            match parts {
                Some(parts) if whole => add(parts),
                _ => whole = false,
            }
        }
        whole
    })
}

/// The parts of prims that `maps` are; `None`: one is not to be read this way.
fn read_maps(maps: &Encoded) -> Option<Vec<(TreeID, Part)>> {
    let mut out = Vec::with_capacity(maps.len());
    for (key, value) in maps {
        let (mut texts, mut live) = (Vec::with_capacity(4), Vec::new());
        let place = read_map::<3>(key, value, |key, value| {
            // (There is one of each, or the last counts.)
            match value {
                StoredValue::Text(text) => {
                    live.retain(|k| *k != key);
                    texts.push((key, text));
                }
                StoredValue::Map => {
                    texts.retain(|t| t.0 != key);
                    live.push(key);
                }
                StoredValue::Other => {
                    live.retain(|k| *k != key);
                    texts.retain(|t| t.0 != key);
                }
            }
        });
        let Some(MapPlace { base, path, depth }) = place.ok()? else {
            continue;
        };
        let text = |key: &str| texts.iter().rfind(|t| t.0 == key).map(|t| t.1);
        if depth > 0 && path[0] != K_ATTRS {
            continue;
        }
        let part = match depth {
            0 => {
                let spec = spec_without_attrs(&text);
                let name = text(K_NAME).unwrap_or_default().to_owned();
                Part::Prim(name, spec, live.contains(&K_ATTRS))
            }
            1 => Part::Attrs(live.into_iter().map(AttrName::from).collect()),
            2 => {
                let mut attr = attr_without_keys(&text);
                attr.value = editions::read(texts.iter().copied()).or(attr.value);
                Part::Attr((&*path[1]).into(), attr, live.contains(&K_KEYS))
            }
            _ if path[2] == K_KEYS => {
                let keys = texts.iter().filter_map(|(time, key)| read_key(time, key));
                Part::Keys((&*path[1]).into(), keys.collect())
            }
            _ => continue,
        };
        out.push((TreeID::new(base.peer, base.counter), part));
    }
    Some(out)
}

#[cfg(test)]
mod tests;
