//! A hash map whose copies share what they have in common.
//!
//! Playback, the viewer and a dialog's preview each look at the project as it was at one moment,
//! while it is edited on: they take a copy with every edit. With ten thousand objects in it, that
//! copied (and freed) tens of thousands of entries for one point that moved.

use std::borrow::Borrow;
use std::hash::Hash;
use std::sync::Arc;

use rustc_hash::FxHashMap;

/// To take a copy costs what is different in this one since the last copy that is still there;
/// to look something up, what it does in a [`FxHashMap`].
#[derive(Clone, Debug)]
pub(crate) struct SharedMap<K, V> {
    /// What this one was when a copy was taken.
    base: Arc<FxHashMap<K, V>>,
    /// What is different by now: `None` for what is no longer there.
    since: FxHashMap<K, Option<V>>,
}

impl<K, V> Default for SharedMap<K, V> {
    fn default() -> Self {
        SharedMap {
            base: Default::default(),
            since: Default::default(),
        }
    }
}

impl<K: Clone + Eq + Hash, V: Clone> SharedMap<K, V> {
    pub(crate) fn get<Q: Eq + Hash + ?Sized>(&self, key: &Q) -> Option<&V>
    where
        K: Borrow<Q>,
    {
        if !self.since.is_empty()
            && let Some(value) = self.since.get(key)
        {
            return value.as_ref();
        }
        self.base.get(key)
    }

    pub(crate) fn contains_key<Q: Eq + Hash + ?Sized>(&self, key: &Q) -> bool
    where
        K: Borrow<Q>,
    {
        self.get(key).is_some()
    }

    pub(crate) fn len(&self) -> usize {
        let gone = |(key, now): (&K, &Option<V>)| now.is_none() && self.base.contains_key(key);
        let new = |(key, now): (&K, &Option<V>)| now.is_some() && !self.base.contains_key(key);
        self.base.len() + self.since.iter().filter(|e| new(*e)).count()
            - self.since.iter().filter(|e| gone(*e)).count()
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.iter().next().is_none()
    }

    pub(crate) fn iter(&self) -> impl Iterator<Item = (&K, &V)> {
        let since = &self.since;
        let still = move |(key, _): &(&K, &V)| since.is_empty() || !since.contains_key(*key);
        let now = since
            .iter()
            .filter_map(|(key, value)| Some((key, value.as_ref()?)));
        self.base.iter().filter(still).chain(now)
    }

    pub(crate) fn keys(&self) -> impl Iterator<Item = &K> {
        self.iter().map(|(key, _)| key)
    }

    /// The keys with something else, or nothing, in `other`, and perhaps some more; `None` when
    /// any can be.
    pub(crate) fn differs_from<'a>(&'a self, other: &'a Self) -> Option<Vec<&'a K>> {
        let more = other.since.keys().filter(|k| !self.since.contains_key(*k));
        Arc::ptr_eq(&self.base, &other.base).then(|| self.since.keys().chain(more).collect())
    }

    /// Makes `base` all there is, to be written to, unless a copy shares it. When as much is
    /// different as makes that worth it, a copy gets it to itself.
    fn settle(&mut self) -> bool {
        // (Every copy copies what is different, and once in so many edits there is a new base.)
        if self.since.len() > 2 * self.base.len().isqrt() + 16 {
            Arc::make_mut(&mut self.base);
        }
        let Some(base) = Arc::get_mut(&mut self.base) else {
            return false;
        };
        if !self.since.is_empty() {
            for (key, value) in self.since.drain() {
                match value {
                    Some(value) => _ = base.insert(key, value),
                    None => _ = base.remove(&key),
                }
            }
        }
        true
    }

    /// `base`, after [`Self::settle`] said that it can be written to.
    fn all(&mut self) -> &mut FxHashMap<K, V> {
        Arc::get_mut(&mut self.base).expect("nobody shares it")
    }

    pub(crate) fn insert(&mut self, key: K, value: V) {
        if self.settle() {
            self.all().insert(key, value);
        } else {
            self.since.insert(key, Some(value));
        }
    }

    pub(crate) fn remove(&mut self, key: &K) -> Option<V> {
        if self.settle() {
            return self.all().remove(key);
        }
        let was = self.get(key).cloned();
        if self.base.contains_key(key) {
            self.since.insert(key.clone(), None);
        } else {
            self.since.remove(key);
        }
        was
    }

    pub(crate) fn get_mut(&mut self, key: &K) -> Option<&mut V> {
        if self.settle() {
            return self.all().get_mut(key);
        }
        if !self.since.contains_key(key) {
            let value = self.base.get(key)?.clone();
            self.since.insert(key.clone(), Some(value));
        }
        self.since.get_mut(key)?.as_mut()
    }

    /// The value of `key`, a new one if there is none.
    pub(crate) fn or_default(&mut self, key: K) -> &mut V
    where
        V: Default,
    {
        if !self.contains_key(&key) {
            self.insert(key.clone(), V::default());
        }
        self.get_mut(&key).expect("it is there")
    }

    pub(crate) fn clear(&mut self) {
        *self = Self::default();
    }
}

#[cfg(test)]
impl<K: Clone + Eq + Hash, V: Clone + PartialEq> PartialEq for SharedMap<K, V> {
    fn eq(&self, other: &Self) -> bool {
        self.len() == other.len() && self.iter().all(|(k, v)| other.get(k) == Some(v))
    }
}

impl<K: Clone + Eq + Hash, V: Clone> std::ops::Index<&K> for SharedMap<K, V> {
    type Output = V;

    fn index(&self, key: &K) -> &V {
        self.get(key).expect("no entry for the key")
    }
}

impl<K: Clone + Eq + Hash, V: Clone> FromIterator<(K, V)> for SharedMap<K, V> {
    fn from_iter<I: IntoIterator<Item = (K, V)>>(entries: I) -> Self {
        SharedMap {
            base: Arc::new(entries.into_iter().collect()),
            since: FxHashMap::default(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Whatever is done to a map and to copies of it, each is what a map of its own would be,
    /// and says of another at least what is different in it.
    #[test]
    fn copies_are_maps_of_their_own() {
        let mut dice = 5_u32;
        let mut roll = |n: u32| {
            dice = dice.wrapping_mul(1_103_515_245).wrapping_add(12_345) % (1 << 31);
            (dice / 65_536) % n
        };
        let mut maps: Vec<(SharedMap<u32, u32>, FxHashMap<u32, u32>)> = vec![Default::default()];
        let mut shared = 0;
        for step in 0..30_000 {
            let count = maps.len();
            let (i, other) = (roll(count as u32) as usize, roll(count as u32) as usize);
            let (map, real) = &mut maps[i];
            let key = roll(300);
            match roll(40) {
                0..=14 => {
                    map.insert(key, step);
                    real.insert(key, step);
                }
                15..=22 => assert_eq!(map.remove(&key), real.remove(&key)),
                23..=30 => {
                    let (a, b) = (map.get_mut(&key), real.get_mut(&key));
                    assert_eq!(a.is_some(), b.is_some());
                    a.into_iter().chain(b).for_each(|v| *v += 1);
                }
                31..=34 => {
                    *map.or_default(key) += 2;
                    *real.entry(key).or_default() += 2;
                }
                35 if roll(20) == 0 => {
                    map.clear();
                    real.clear();
                }
                36 if count < 6 => {
                    let copy = maps[i].clone();
                    maps.push(copy);
                }
                37 if count > 1 => _ = maps.swap_remove(i),
                _ => {
                    assert_eq!(map.get(&key), real.get(&key));
                    assert_eq!((map.len(), map.is_empty()), (real.len(), real.is_empty()));
                    let all: FxHashMap<u32, u32> = map.iter().map(|(k, v)| (*k, *v)).collect();
                    assert_eq!((all.len(), &all), (map.iter().count(), &*real));
                    let ((map, real), (other, theirs)) = (&maps[i], &maps[other]);
                    if let Some(keys) = map.differs_from(other) {
                        shared += 1;
                        let same = |k: &u32| real.get(k) == theirs.get(k) || keys.contains(&k);
                        assert!((0..300).all(|k| same(&k)));
                    }
                }
            }
        }
        assert!(shared > 100, "{shared}");
    }
}
