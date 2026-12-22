//! BAE patch: the kv store of a document whose snapshot can be written while the
//! document goes on being read and edited. See `LoroDoc::export_snapshot_aside`.

use std::{collections::BTreeMap, ops::Bound, sync::Arc};

use bytes::Bytes;
use loro_kv_store::{mem_store::MemKvConfig, MemKvStore};

use crate::{kv_store::KvStore, sync::Mutex};

type Entry = (Bytes, Bytes);

/// A [`MemKvStore`] an export can look at without holding the store: while it does
/// ([`KvStore::share`]), what is written goes to `recent` and is read from there first.
/// The next write after the export takes `recent` into the store.
#[derive(Debug)]
pub(crate) struct SharedKvStore {
    base: Arc<MemKvStore>,
    /// Written while an export had `base`; an empty value is a removed key, as in
    /// [`MemKvStore`].
    recent: BTreeMap<Bytes, Bytes>,
}

/// What an export of a [`SharedKvStore`] writes.
#[derive(Debug)]
pub struct SharedKv {
    base: Arc<MemKvStore>,
    /// Empty unless another export was at work.
    recent: BTreeMap<Bytes, Bytes>,
}

impl SharedKvStore {
    pub(crate) fn new(config: MemKvConfig) -> Self {
        Self {
            base: Arc::new(MemKvStore::new(config)),
            recent: BTreeMap::new(),
        }
    }

    /// Takes `recent` into `base` unless an export still has it.
    fn settle(&mut self) -> Option<&mut MemKvStore> {
        let base = Arc::get_mut(&mut self.base)?;
        for (k, v) in std::mem::take(&mut self.recent) {
            base.set(&k, v);
        }
        Some(base)
    }

    /// The whole store in one piece: a copy of it when an export has it.
    fn whole(&mut self) -> &mut MemKvStore {
        let base = Arc::make_mut(&mut self.base);
        for (k, v) in std::mem::take(&mut self.recent) {
            base.set(&k, v);
        }
        base
    }
}

/// Writes the tables of `shared`, which came from `store`, and leaves them in `store`,
/// as [`KvStore::export_all`] does, so the next export writes only what changed since.
/// `store` is locked only to put them there.
pub(crate) fn export_shared(store: &Mutex<dyn KvStore>, shared: SharedKv) -> Bytes {
    let SharedKv { base, recent } = shared;
    let mut own = MemKvStore::clone(&base);
    let complete = recent.is_empty();
    for (k, v) in recent {
        own.set(&k, v);
    }
    let bytes = own.export_all();
    if complete {
        // Freed here, not under the lock.
        let _old = store.lock().put_exported(&base, own);
    }
    bytes
}

impl KvStore for SharedKvStore {
    fn get(&self, key: &[u8]) -> Option<Bytes> {
        match self.recent.get(key) {
            Some(v) if v.is_empty() => None,
            Some(v) => Some(v.clone()),
            None => self.base.get(key),
        }
    }

    fn set(&mut self, key: &[u8], value: Bytes) {
        match self.settle() {
            Some(base) => base.set(key, value),
            None if key.is_empty() => {}
            None => {
                self.recent.insert(Bytes::copy_from_slice(key), value);
            }
        }
    }

    fn compare_and_swap(&mut self, key: &[u8], old: Option<Bytes>, new: Bytes) -> bool {
        let same = !key.is_empty() && self.get(key) == old;
        if same {
            self.set(key, new);
        }
        same
    }

    fn remove(&mut self, key: &[u8]) -> Option<Bytes> {
        let old = self.get(key);
        self.set(key, Bytes::new());
        old
    }

    fn contains_key(&self, key: &[u8]) -> bool {
        match self.recent.get(key) {
            Some(v) => !v.is_empty(),
            None => self.base.contains_key(key),
        }
    }

    fn scan(
        &self,
        start: Bound<&[u8]>,
        end: Bound<&[u8]>,
    ) -> Box<dyn DoubleEndedIterator<Item = Entry> + '_> {
        let base = self.base.scan(start, end);
        if self.recent.is_empty() {
            return base;
        }
        Box::new(Merged {
            recent: Ends::new(
                self.recent
                    .range::<[u8], _>((start, end))
                    .map(|(k, v)| (k.clone(), v.clone())),
            ),
            base: Ends::new(base),
        })
    }

    fn len(&self) -> usize {
        self.scan(Bound::Unbounded, Bound::Unbounded).count()
    }

    fn is_empty(&self) -> bool {
        self.scan(Bound::Unbounded, Bound::Unbounded)
            .next()
            .is_none()
    }

    fn size(&self) -> usize {
        self.base.size()
            + self
                .recent
                .iter()
                .map(|(k, v)| k.len() + v.len())
                .sum::<usize>()
    }

    fn export_all(&mut self) -> Bytes {
        self.whole().export_all()
    }

    fn import_all(&mut self, bytes: Bytes) -> Result<(), String> {
        self.whole().import_all(bytes)
    }

    fn import_all_unchecked(&mut self, bytes: Bytes) -> Result<(), String> {
        self.whole().import_all_unchecked(bytes)
    }

    fn clone_store(&self) -> Arc<Mutex<dyn KvStore>> {
        Arc::new(Mutex::new(Self {
            // A copy: the two would otherwise never be able to write to theirs again.
            base: Arc::new(MemKvStore::clone(&self.base)),
            recent: self.recent.clone(),
        }))
    }

    fn share(&mut self) -> Option<SharedKv> {
        self.settle();
        Some(SharedKv {
            base: self.base.clone(),
            recent: self.recent.clone(),
        })
    }

    fn put_exported(
        &mut self,
        shared: &Arc<MemKvStore>,
        exported: MemKvStore,
    ) -> Option<Arc<MemKvStore>> {
        // Not when the store was replaced meanwhile (another export finished first).
        Arc::ptr_eq(&self.base, shared)
            .then(|| std::mem::replace(&mut self.base, Arc::new(exported)))
    }
}

/// An iterator that can be looked at from both ends.
struct Ends<I> {
    iter: I,
    front: Option<Entry>,
    back: Option<Entry>,
}

impl<I: DoubleEndedIterator<Item = Entry>> Ends<I> {
    fn new(iter: I) -> Self {
        Self {
            iter,
            front: None,
            back: None,
        }
    }

    fn front(&mut self) -> Option<&Bytes> {
        if self.front.is_none() {
            self.front = self.iter.next().or_else(|| self.back.take());
        }
        self.front.as_ref().map(|(k, _)| k)
    }

    fn back(&mut self) -> Option<&Bytes> {
        if self.back.is_none() {
            self.back = self.iter.next_back().or_else(|| self.front.take());
        }
        self.back.as_ref().map(|(k, _)| k)
    }
}

/// `recent` over `base`, without the removed keys.
struct Merged<R, B> {
    recent: Ends<R>,
    base: Ends<B>,
}

impl<R, B> Iterator for Merged<R, B>
where
    R: DoubleEndedIterator<Item = Entry>,
    B: DoubleEndedIterator<Item = Entry>,
{
    type Item = Entry;

    fn next(&mut self) -> Option<Entry> {
        loop {
            match (self.recent.front(), self.base.front()) {
                (Some(r), Some(b)) if b < r => return self.base.front.take(),
                (Some(r), b) => {
                    if b == Some(r) {
                        self.base.front = None;
                    }
                    let entry = self.recent.front.take();
                    if entry.as_ref().is_some_and(|(_, v)| !v.is_empty()) {
                        return entry;
                    }
                }
                (None, _) => return self.base.front.take(),
            }
        }
    }
}

impl<R, B> DoubleEndedIterator for Merged<R, B>
where
    R: DoubleEndedIterator<Item = Entry>,
    B: DoubleEndedIterator<Item = Entry>,
{
    fn next_back(&mut self) -> Option<Entry> {
        loop {
            match (self.recent.back(), self.base.back()) {
                (Some(r), Some(b)) if b > r => return self.base.back.take(),
                (Some(r), b) => {
                    if b == Some(r) {
                        self.base.back = None;
                    }
                    let entry = self.recent.back.take();
                    if entry.as_ref().is_some_and(|(_, v)| !v.is_empty()) {
                        return entry;
                    }
                }
                (None, _) => return self.base.back.take(),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn b(s: &str) -> Bytes {
        Bytes::copy_from_slice(s.as_bytes())
    }

    fn store(entries: &[(&str, &str)]) -> SharedKvStore {
        let mut kv = SharedKvStore::new(MemKvConfig::default().should_encode_none(false));
        for (k, v) in entries {
            kv.set(k.as_bytes(), b(v));
        }
        kv
    }

    fn all(kv: &dyn KvStore) -> Vec<Entry> {
        kv.scan(Bound::Unbounded, Bound::Unbounded).collect()
    }

    /// Reads and writes while an export has the store see what a plain store would.
    #[test]
    fn a_store_being_exported_reads_and_writes_as_before() {
        let start = [("a", "1"), ("c", "3"), ("e", "5"), ("g", "7")];
        let mut plain = store(&start);
        let mut kv = store(&start);
        let shared = kv.share().unwrap();
        for kv in [&mut plain, &mut kv] {
            kv.set(b"b", b("2"));
            kv.set(b"c", b("33"));
            assert_eq!(kv.remove(b"e"), Some(b("5")));
            assert!(kv.compare_and_swap(b"g", Some(b("7")), b("77")));
            assert!(!kv.compare_and_swap(b"a", None, b("no")));
            kv.set(b"h", b("8"));
        }
        assert!(!kv.recent.is_empty() && plain.recent.is_empty());
        assert_eq!(kv.get(b"e"), None);
        assert!(!kv.contains_key(b"e") && kv.contains_key(b"b"));
        assert_eq!(all(&kv), all(&plain));
        assert_eq!(kv.len(), plain.len());
        // From both ends, meeting anywhere.
        for from_front in 0..=6 {
            let mut scan = kv.scan(Bound::Unbounded, Bound::Unbounded);
            let mut got: Vec<Entry> = scan.by_ref().take(from_front).collect();
            let mut rest: Vec<Entry> = scan.rev().collect();
            rest.reverse();
            got.extend(rest);
            assert_eq!(got, all(&plain), "{from_front} from the front");
        }
        let (c, g) = (Bound::Excluded(&b"c"[..]), Bound::Included(&b"g"[..]));
        assert_eq!(
            kv.scan(c, g).collect::<Vec<_>>(),
            plain.scan(c, g).collect::<Vec<_>>()
        );

        // The export has what was there when it began, and both go on the same.
        let lock: Arc<Mutex<dyn KvStore>> = Arc::new(Mutex::new(kv));
        assert_eq!(export_shared(&lock, shared), store(&start).export_all());
        let mut kv = lock.lock();
        assert_eq!(all(&*kv), all(&plain));
        kv.set(b"i", b("9"));
        plain.set(b"i", b("9"));
        assert_eq!(all(&*kv), all(&plain));
    }

    /// Two exports at once: each has what was there when it began.
    #[test]
    fn two_exports_at_once() {
        let mut kv = store(&[("a", "1"), ("b", "2")]);
        let first = kv.share().unwrap();
        kv.set(b"b", b("22"));
        let second = kv.share().unwrap();
        kv.set(b"c", b("3"));
        let lock: Arc<Mutex<dyn KvStore>> = Arc::new(Mutex::new(kv));
        let read = |bytes: Bytes| {
            let mut kv = store(&[]);
            kv.import_all(bytes).unwrap();
            all(&kv)
        };
        assert_eq!(
            read(export_shared(&lock, second)),
            [(b("a"), b("1")), (b("b"), b("22"))]
        );
        assert_eq!(
            read(export_shared(&lock, first)),
            [(b("a"), b("1")), (b("b"), b("2"))]
        );
        assert_eq!(
            read(lock.lock().export_all()),
            [(b("a"), b("1")), (b("b"), b("22")), (b("c"), b("3"))]
        );
    }
}
