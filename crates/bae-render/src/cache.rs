//! Frame cache (AE's RAM preview cache) with a memory budget and precise
//! invalidation from [`StageEvent`]s.
//!
//! Entries are keyed by `(comp, time, request fingerprint)` and remember the
//! [`Dependency`] list of the frame (every prim it was built from and the time
//! it was sampled at, in that prim's own time base). A change invalidates an
//! entry only if it touches one of those prims **and** its time range contains
//! the sampled time:
//!
//! * `attr_changed { path, range }` is matched against the *most specific*
//!   dependency covering `path` (a layer attribute uses the layer's time, a comp
//!   attribute the comp time), so moving a keyframe at 2 s only drops frames
//!   between its neighbouring keyframes.
//! * Structural changes (create / remove / move / type / references / resync)
//!   drop every frame that depends on anything at, above or below the path.
//! * The project's settings are part of every frame.
//!
//! The cache is generic over the stored value so it can be tested without a GPU;
//! the renderer stores frame textures in it.

use bae_model::{Change, PrimPath, StageEvent, Time, TimeRange};
use rustc_hash::FxHashMap;

use crate::GpuImage;
use crate::input::Dependency;
use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::hash::BuildHasher;
use std::ops::{Bound, RangeInclusive};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Frame-local writes and submitted intermediates share the renderer's LRU budget.
pub(crate) struct IntermediateImages<'a> {
    pub submitted: &'a mut FrameCache<GpuImage>,
    pub pending: &'a mut FrameCache<GpuImage>,
    pub request: u64,
}

impl IntermediateImages<'_> {
    fn key(&self, mut key: FrameKey) -> FrameKey {
        key.request =
            rustc_hash::FxBuildHasher.hash_one(("effect intermediate", self.request, key.request));
        key
    }

    pub(crate) fn get(&mut self, key: FrameKey) -> Option<GpuImage> {
        let key = self.key(key);
        self.pending
            .get(&key)
            .or_else(|| self.submitted.get(&key))
            .cloned()
    }

    pub(crate) fn store(&mut self, key: FrameKey, image: GpuImage) {
        let bytes = image.byte_size();
        self.pending
            .insert(self.key(key), image, bytes, Vec::new(), 0);
    }
}

impl FrameCache<GpuImage> {
    pub(crate) fn publish(mut self, submitted: &mut Self, comp: &crate::RenderComp) {
        for (key, entry) in std::mem::take(&mut self.entries) {
            submitted.insert(key, entry.value, entry.bytes, comp.dependencies(), 0);
        }
        self.forget_all();
    }
}

/// Key of a cached frame.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct FrameKey {
    /// The comp.
    pub comp: PrimPath,
    /// Comp time.
    pub time: Time,
    /// [`crate::RenderRequest::fingerprint`].
    pub request: u64,
}

#[derive(Debug)]
struct Entry<T> {
    reads: Option<Arc<bae_anim::FrameReads>>,
    value: T,
    history: bool,
    bytes: u64,
    /// The prims of the frame's [`Dependency`] list, shared with the frames
    /// around it, and the time of each.
    paths: Arc<[PrimPath]>,
    times: Box<[Time]>,
    content_hash: u64,
    last_used: u64,
    /// An edit may have changed it: not served until its content key is
    /// found unchanged ([`FrameCache::suspect_with`]).
    suspect: bool,
    /// How many edits had been made when it was drawn, or compared with them
    /// ([`FrameCache::edited`]).
    seen: u64,
}

/// Statistics of a [`FrameCache`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CacheStats {
    /// Entries stored.
    pub entries: usize,
    /// Bytes stored.
    pub bytes: u64,
    /// Budget in bytes.
    pub budget: u64,
    /// Lookups that found a valid frame.
    pub hits: u64,
    /// Lookups that did not.
    pub misses: u64,
    /// Entries dropped by invalidation.
    pub invalidated: u64,
    /// Entries dropped to stay within the budget.
    pub evicted: u64,
}

/// GPU memory retained for reuse outside a renderer's frame cache (rasterized
/// layer images, idle textures and viewer display targets).
#[derive(Debug)]
pub struct RetainedGpuBytes {
    #[cfg(feature = "media")]
    bytes: u64,
}

impl RetainedGpuBytes {
    /// Reserve from the same process-wide budget as rendered frames.
    pub fn claim(bytes: u64) -> Option<Self> {
        #[cfg(feature = "media")]
        {
            bae_media::memory::rendered()
                .try_add(bytes)
                .then(|| Self { bytes })
        }
        #[cfg(not(feature = "media"))]
        {
            let _ = bytes;
            Some(Self {})
        }
    }

    /// Existing allocations must be trimmed after the limit shrinks.
    pub fn within_budget() -> bool {
        #[cfg(feature = "media")]
        {
            bae_media::memory::rendered().fits(0)
        }
        #[cfg(not(feature = "media"))]
        {
            true
        }
    }
}

impl Drop for RetainedGpuBytes {
    fn drop(&mut self) {
        #[cfg(feature = "media")]
        bae_media::memory::rendered().remove(self.bytes);
    }
}

/// A frame's place among those of its comp and request, in time order.
type Place = (PrimPath, u64, Time);

fn place(key: &FrameKey) -> Place {
    (key.comp.clone(), key.request, key.time)
}

/// An LRU frame cache bounded by bytes.
#[derive(Debug)]
pub struct FrameCache<T> {
    entries: FxHashMap<FrameKey, Entry<T>>,
    /// The entries by [`Entry::last_used`], so that the one to go is found
    /// without looking at all: a still comp of an hour is 100 000 frames.
    by_use: BTreeMap<u64, FrameKey>,
    /// Where they are in time.
    by_time: BTreeSet<Place>,
    /// The edits not every entry was compared with yet, and the last one
    /// ([`FrameCache::edited`]), each with its number: `made` is the last's.
    edits: Vec<(u64, Arc<Edit<'static>>)>,
    made: u64,
    /// Every entry was compared with the edits up to this one.
    compared: u64,
    /// The round of all entries under way: `made` when it began, and the entry
    /// looked at last.
    round: Option<(u64, Place)>,
    /// `made` when a frame was drawn last.
    drawn: u64,
    /// The lists of prims frames were stored with last, newest first
    /// ([`FrameCache::share_paths`]).
    paths: VecDeque<Arc<[PrimPath]>>,
    clock: u64,
    stats: CacheStats,
    /// The budget it also counts against ([`FrameCache::shared`]).
    #[cfg(feature = "media")]
    shared: Option<&'static bae_media::memory::SharedBudget>,
    /// Bytes counted there.
    #[cfg_attr(not(feature = "media"), allow(dead_code))]
    counted: u64,
}

impl<T> FrameCache<T> {
    /// An empty cache holding at most `budget` bytes.
    pub fn new(budget: u64) -> Self {
        Self {
            entries: FxHashMap::default(),
            by_use: BTreeMap::new(),
            by_time: BTreeSet::new(),
            edits: Vec::new(),
            made: 0,
            compared: 0,
            round: None,
            drawn: 0,
            paths: VecDeque::new(),
            clock: 0,
            stats: CacheStats {
                budget,
                ..CacheStats::default()
            },
            #[cfg(feature = "media")]
            shared: None,
            counted: 0,
        }
    }

    /// A cache of rendered frames (a viewer's, playback's) with its own
    /// `budget` that also counts against the budget all such caches share
    /// (`bae_media::memory::rendered`), so they do not take more GPU memory
    /// with every viewer opened. Both budgets shrink while GPU memory is over
    /// BAE's limit (`bae_media::memory::cache_scale`); call
    /// [`FrameCache::fit`] when that changes.
    pub fn shared(budget: u64) -> Self {
        #[cfg(feature = "media")]
        {
            Self::shared_in(budget, bae_media::memory::rendered())
        }
        #[cfg(not(feature = "media"))]
        {
            Self::new(budget)
        }
    }

    /// [`FrameCache::shared`] with another shared budget (tests).
    #[cfg(feature = "media")]
    pub fn shared_in(budget: u64, shared: &'static bae_media::memory::SharedBudget) -> Self {
        let mut cache = Self::new(budget);
        cache.shared = Some(shared);
        cache
    }

    /// The budget it keeps to now: its own, times the GPU memory scale.
    fn limit(&self) -> u64 {
        #[cfg(feature = "media")]
        {
            self.shared.map_or_else(
                || bae_media::memory::scaled(self.stats.budget),
                |s| s.limit(self.stats.budget),
            )
        }
        #[cfg(not(feature = "media"))]
        {
            self.stats.budget
        }
    }

    /// Claims `bytes` in the shared budget; `false` when they do not fit.
    #[cfg_attr(not(feature = "media"), allow(clippy::needless_pass_by_ref_mut))]
    fn reserve(&mut self, bytes: u64) -> bool {
        #[cfg(feature = "media")]
        {
            if let Some(shared) = self.shared {
                if !shared.try_add(bytes) {
                    return false;
                }
                self.counted += bytes;
            }
            true
        }
        #[cfg(not(feature = "media"))]
        {
            let _ = bytes;
            true
        }
    }

    /// Reports its bytes to the shared budget.
    #[cfg_attr(not(feature = "media"), allow(clippy::needless_pass_by_ref_mut))]
    fn account(&mut self) {
        #[cfg(feature = "media")]
        if let Some(shared) = self.shared
            && self.counted != self.stats.bytes
        {
            debug_assert!(self.stats.bytes <= self.counted);
            shared.remove(self.counted - self.stats.bytes);
            self.counted = self.stats.bytes;
        }
    }

    /// Evicts least recently used frames until `bytes` more fit the shared
    /// budget (something kept from one frame to the next needs them).
    pub fn make_room(&mut self, bytes: u64) {
        #[cfg(feature = "media")]
        if let Some(shared) = self.shared {
            while !shared.fits(bytes) && self.evict_oldest() {
                self.account();
            }
        }
        #[cfg(not(feature = "media"))]
        let _ = bytes;
    }

    /// Evicts down to the current limit (after the GPU memory scale changed).
    pub fn fit(&mut self) {
        self.evict_to(self.capacity());
        self.account();
    }

    /// How many bytes this cache can hold given the other caches' usage.
    pub fn capacity(&self) -> u64 {
        let limit = self.limit();
        #[cfg(feature = "media")]
        if let Some(shared) = self.shared {
            return limit.min(
                shared
                    .limit(shared.budget())
                    .saturating_sub(shared.bytes().saturating_sub(self.counted)),
            );
        }
        limit
    }

    fn put(&mut self, key: FrameKey, entry: Entry<T>) {
        self.drawn = entry.seen;
        self.stats.bytes += entry.bytes;
        self.by_use.insert(entry.last_used, key.clone());
        self.by_time.insert(place(&key));
        self.entries.insert(key, entry);
    }

    fn take(&mut self, key: &FrameKey) -> Option<Entry<T>> {
        let entry = self.entries.remove(key)?;
        self.stats.bytes -= entry.bytes;
        self.by_use.remove(&entry.last_used);
        self.by_time.remove(&place(key));
        Some(entry)
    }

    /// Current statistics.
    pub fn stats(&self) -> CacheStats {
        CacheStats {
            entries: self.entries.len(),
            ..self.stats
        }
    }

    /// Changes the budget, evicting if needed.
    pub fn set_budget(&mut self, budget: u64) {
        self.stats.budget = budget;
        self.evict_to(self.capacity());
        self.account();
    }

    /// [`FrameCache::set_budget`] that leaves the frames beyond it to
    /// [`FrameCache::drop_oldest`]: with thousands of them, not all at once.
    pub fn resize(&mut self, budget: u64) {
        self.stats.budget = budget;
    }

    /// Whether `bytes` more are more than it can hold now.
    pub fn is_over(&self, bytes: u64) -> bool {
        self.stats.bytes.saturating_add(bytes) > self.capacity()
    }

    /// Drops the least recently used frame; `false` when there is none.
    pub fn drop_oldest(&mut self) -> bool {
        let dropped = self.evict_oldest();
        self.account();
        dropped
    }

    /// The cached frame for `key`, marking it recently used.
    pub fn get(&mut self, key: &FrameKey) -> Option<&T> {
        self.clock += 1;
        let entry = self.entries.get_mut(key);
        match entry.filter(|e| e.is_served(self.made)) {
            Some(entry) => {
                if let Some(key) = self.by_use.remove(&entry.last_used) {
                    self.by_use.insert(self.clock, key);
                }
                entry.last_used = self.clock;
                self.stats.hits += 1;
                Some(&entry.value)
            }
            None => {
                self.stats.misses += 1;
                None
            }
        }
    }

    /// True when a valid frame is cached (does not count as a lookup).
    pub fn contains(&self, key: &FrameKey) -> bool {
        let entry = self.entries.get(key);
        entry.is_some_and(|e| e.is_served(self.made))
    }

    /// The content hash the frame was stored with.
    pub fn content_hash(&self, key: &FrameKey) -> Option<u64> {
        self.entries.get(key).map(|e| e.content_hash)
    }

    /// Stores the frame's content hash again (the content changed but not
    /// the picture).
    pub fn set_content_hash(&mut self, key: &FrameKey, hash: u64) {
        if let Some(e) = self.entries.get_mut(key) {
            e.content_hash = hash;
        }
    }

    /// Stores a frame, evicting least recently used frames beyond the budget.
    /// A frame larger than the whole budget is not stored.
    pub fn insert(
        &mut self,
        key: FrameKey,
        value: T,
        bytes: u64,
        deps: Vec<Dependency>,
        content_hash: u64,
    ) {
        self.insert_surface(key, value, bytes, deps, content_hash, false);
    }

    /// Feedback surfaces carry dependencies across earlier frames.
    pub(crate) fn insert_surface(
        &mut self,
        key: FrameKey,
        value: T,
        bytes: u64,
        deps: Vec<Dependency>,
        content_hash: u64,
        history: bool,
    ) {
        let limit = self.limit();
        if bytes > limit {
            return;
        }
        self.clock += 1;
        self.take(&key);
        if history {
            self.trim_history(&key.comp);
        }
        self.evict_to(limit - bytes);
        self.account();
        // Room in the budget every viewer shares: older frames of this cache
        // go first; when the others hold the rest, the frame is not kept.
        while !self.reserve(bytes) {
            if !self.evict_oldest() {
                return;
            }
            self.account();
        }
        let entry = Entry {
            reads: None,
            history,
            value,
            bytes,
            paths: self.share_paths(&deps),
            times: deps.iter().map(|d| d.time).collect(),
            content_hash,
            last_used: self.clock,
            suspect: false,
            seen: self.made,
        };
        self.put(key, entry);
        self.account();
    }

    /// The prims of `deps`, as one list with the frames stored lately that
    /// have the same ones: most frames of a comp do, and a change is then
    /// matched against each list once, not once for every frame.
    fn share_paths(&mut self, deps: &[Dependency]) -> Arc<[PrimPath]> {
        /// Frames are rendered on several threads and for several requests, so
        /// those of two spans of a comp come in turns.
        const LISTS: usize = 16;
        let same = |list: &Arc<[PrimPath]>| {
            list.len() == deps.len() && list.iter().zip(deps).all(|(path, d)| *path == d.path)
        };
        let found = self.paths.iter().position(same);
        let list = match found.and_then(|i| self.paths.remove(i)) {
            Some(list) => list,
            None => deps.iter().map(|d| d.path.clone()).collect(),
        };
        self.paths.push_front(list.clone());
        self.paths.truncate(LISTS);
        list
    }

    /// A feedback effect's earlier surfaces: only the newest are worth keeping
    /// (the next frame reads the previous one, a step back the one before), so
    /// a playing feedback effect does not push every other entry out of the
    /// cache with a full-resolution surface per frame.
    fn trim_history(&mut self, comp: &PrimPath) {
        const KEEP: usize = 1;
        let mut older: Vec<_> = self
            .entries
            .iter()
            .filter(|(k, e)| e.history && k.comp == *comp)
            .map(|(k, e)| (e.last_used, k.clone()))
            .collect();
        if older.len() <= KEEP {
            return;
        }
        older.sort_unstable_by_key(|(used, _)| std::cmp::Reverse(*used));
        for (_, key) in older.drain(KEEP..) {
            if self.take(&key).is_some() {
                self.stats.evicted += 1;
            }
        }
    }

    fn evict_to(&mut self, limit: u64) {
        while self.stats.bytes > limit && self.evict_oldest() {}
    }

    /// Evicts the least recently used frame; `false` when empty.
    fn evict_oldest(&mut self) -> bool {
        let Some(oldest) = self.by_use.first_key_value().map(|(_, k)| k.clone()) else {
            return false;
        };
        self.take(&oldest);
        self.stats.evicted += 1;
        true
    }

    /// Drops every frame `event` affects; returns how many were dropped.
    pub fn invalidate(&mut self, event: &StageEvent) -> usize {
        self.invalidate_with(event, |_| None)
    }

    /// [`FrameCache::invalidate`] knowing where the layers the event created
    /// show: `span` gives a new layer's comp-time range (`None`: every frame,
    /// a soloed layer or one it cannot tell). AE redraws only the frames a new
    /// layer shows in, so its creation and first values count as a change of
    /// its comp over that range.
    pub fn invalidate_with(
        &mut self,
        event: &StageEvent,
        span: impl Fn(&PrimPath) -> Option<TimeRange>,
    ) -> usize {
        let hit = self.affected(&Edit::of(event, span));
        for key in &hit {
            self.take(key);
        }
        self.account();
        self.stats.invalidated += hit.len() as u64;
        hit.len()
    }

    /// [`FrameCache::invalidate_with`] keeping the frames stored with a
    /// content key (a nonzero content hash): they stay, but are not served
    /// ([`FrameCache::get`], [`FrameCache::contains`]) until their key is
    /// checked again ([`FrameCache::suspect`], [`FrameCache::confirm`]). An
    /// edit that changed nothing drawn (an empty layer, a hidden one) keeps
    /// every frame. The others are dropped. Returns how many were affected.
    pub fn suspect_with(
        &mut self,
        event: &StageEvent,
        span: impl Fn(&PrimPath) -> Option<TimeRange>,
    ) -> usize {
        let hit = self.affected(&Edit::of(event, span));
        self.suspect_keys(&hit);
        hit.len()
    }

    /// [`FrameCache::suspect_with`] for more frames than can be compared with
    /// the edit at once: none is served before it was
    /// ([`FrameCache::check`], [`FrameCache::check_frame`]).
    pub fn edited(&mut self, edit: &Arc<Edit<'static>>) {
        if self.entries.is_empty() || edit.changes.is_empty() {
            return;
        }
        // Dragging a value makes the same change over and over: one edit, made
        // last again. To frames drawn before it was made last it does nothing
        // more.
        let same = |(_, other): &(u64, Arc<Edit<'static>>)| other.same(edit);
        if let Some(i) = self.edits.iter().position(same) {
            if self.drawn < self.edits[i].0 {
                return;
            }
            self.edits.remove(i);
        }
        self.made += 1;
        self.edits.push((self.made, edit.clone()));
    }

    /// Compares frames with the edits made for about `time`; whether none is
    /// left to compare.
    pub fn check(&mut self, time: Duration) -> bool {
        const AT_ONCE: usize = 64;
        let started = Instant::now();
        while self.has_edits() {
            // (An edit made meanwhile gets a round of its own: with one after
            // another, none would come to its end.)
            let (began, from) = match self.round.take() {
                Some((began, place)) => (began, Bound::Excluded(place)),
                None => (self.made, Bound::Unbounded),
            };
            let next = self.by_time.range((from, Bound::Unbounded)).take(AT_ONCE);
            let next: Vec<Place> = next.cloned().collect();
            let last = next.last().filter(|_| next.len() == AT_ONCE).cloned();
            let keys = next.into_iter().map(|(comp, request, time)| FrameKey {
                comp,
                time,
                request,
            });
            self.compare(&keys.collect::<Vec<_>>());
            self.round = last.map(|place| (began, place));
            if self.round.is_none() {
                self.compared = began;
                let made = self.made;
                self.edits.retain(|(n, _)| *n > began || *n == made);
            }
            if started.elapsed() >= time {
                break;
            }
        }
        !self.has_edits()
    }

    /// Whether frames are still to be compared with an edit.
    pub fn has_edits(&self) -> bool {
        self.compared < self.made
    }

    /// Compares this frame with the edits made, ahead of the others.
    pub fn check_frame(&mut self, key: &FrameKey) {
        if self.has_edits() && self.entries.contains_key(key) {
            self.compare(std::slice::from_ref(key));
        }
    }

    fn compare(&mut self, keys: &[FrameKey]) {
        let mut lists: FxHashMap<(u64, *const PrimPath), Vec<Touch>> = FxHashMap::default();
        let mut hit = Vec::new();
        for key in keys {
            let Some(entry) = self.entries.get_mut(key) else {
                continue;
            };
            let mut edits = self.edits.iter().filter(|(n, _)| *n > entry.seen);
            let changed = |(n, edit): &(u64, Arc<Edit<'static>>)| {
                let touches = lists
                    .entry((*n, entry.paths.as_ptr()))
                    .or_insert_with(|| edit.touches(&entry.paths));
                edit.hits(entry, touches)
            };
            if !entry.suspect && edits.any(changed) {
                hit.push(key.clone());
            }
            entry.seen = self.made;
        }
        self.suspect_keys(&hit);
    }

    /// Every frame to check again (what it depends on is not all known).
    pub fn suspect_all(&mut self) {
        let keys: Vec<FrameKey> = self.entries.keys().cloned().collect();
        self.suspect_keys(&keys);
    }

    fn suspect_keys(&mut self, keys: &[FrameKey]) {
        for key in keys {
            if let Some(entry) = self.entries.get_mut(key) {
                if entry.content_hash != 0 {
                    entry.suspect = true;
                } else {
                    self.take(key);
                    self.stats.invalidated += 1;
                }
            }
        }
        self.account();
    }

    /// The content key of a frame waiting to be checked.
    pub fn suspect(&self, key: &FrameKey) -> Option<u64> {
        self.entries
            .get(key)
            .filter(|e| !e.is_served(self.made) && e.content_hash != 0)
            .map(|e| e.content_hash)
    }

    /// Drops the frame stored under `key`.
    pub fn remove(&mut self, key: &FrameKey) {
        if self.take(key).is_some() {
            self.stats.invalidated += 1;
            self.account();
        }
    }

    /// The expression inputs for this evaluation. Replace them even if
    /// the pixels match: switching branches can give the same value today.
    pub fn set_reads(&mut self, key: &FrameKey, reads: Arc<bae_anim::FrameReads>) {
        if let Some(entry) = self.entries.get_mut(key) {
            entry.reads = Some(reads);
        }
    }

    /// Confirmed pixels can now come from different layers or sample times.
    pub fn confirm_with(
        &mut self,
        key: &FrameKey,
        deps: &[Dependency],
        reads: Arc<bae_anim::FrameReads>,
    ) {
        if self.entries.contains_key(key) {
            let paths = self.share_paths(deps);
            let entry = self.entries.get_mut(key).expect("just looked");
            entry.suspect = false;
            (entry.seen, self.drawn) = (self.made, self.made);
            entry.paths = paths;
            entry.times = deps.iter().map(|d| d.time).collect();
            entry.reads = Some(reads);
        }
    }

    /// The frame's content key was found unchanged: it is served again.
    pub fn confirm(&mut self, key: &FrameKey) {
        if let Some(entry) = self.entries.get_mut(key) {
            entry.suspect = false;
            (entry.seen, self.drawn) = (self.made, self.made);
        }
    }

    /// The frames `edit` affects.
    fn affected(&self, edit: &Edit<'_>) -> Vec<FrameKey> {
        if edit.changes.is_empty() {
            return Vec::new();
        }
        // What the edit means to a list of prims, by the list.
        let mut lists: FxHashMap<*const PrimPath, Vec<Touch>> = FxHashMap::default();
        let mut hit = Vec::new();
        for (key, entry) in &self.entries {
            let touches = lists
                .entry(entry.paths.as_ptr())
                .or_insert_with(|| edit.touches(&entry.paths));
            if edit.hits(entry, touches) {
                hit.push(key.clone());
            }
        }
        hit
    }

    /// Drops everything.
    pub fn clear(&mut self) {
        self.forget_all();
        self.account();
    }

    fn forget_all(&mut self) {
        self.entries.clear();
        self.by_use.clear();
        self.by_time.clear();
        self.edits.clear();
        self.compared = self.made;
        self.round = None;
        self.stats.bytes = 0;
    }

    /// Takes everything out, to be dropped on another thread: that takes
    /// 100 000 frames tens of milliseconds. Their bytes count no more.
    pub fn take_all(&mut self) -> Taken<T> {
        let taken = Taken {
            bytes: self.stats.bytes,
            entries: std::mem::take(&mut self.entries),
            _by_use: std::mem::take(&mut self.by_use),
            _by_time: std::mem::take(&mut self.by_time),
        };
        self.clear();
        taken
    }

    /// The times of the frames for `like`'s comp and request in `range`, in
    /// order.
    pub fn times(
        &self,
        like: &FrameKey,
        range: RangeInclusive<Time>,
    ) -> impl DoubleEndedIterator<Item = Time> {
        let place = |time| (like.comp.clone(), like.request, time);
        let (start, end) = range.into_inner();
        self.by_time
            .range(place(start.min(end))..=place(end))
            .map(|(.., time)| *time)
            .filter(move |time| *time >= start)
    }

    /// Times with a cached frame for `comp` (any request), sorted: the data for
    /// the timeline's cached-frames bar (AE's green line).
    pub fn cached_times(&self, comp: &PrimPath) -> Vec<Time> {
        let place = |request, time| (comp.clone(), request, time);
        let mut times: Vec<Time> = self
            .by_time
            .range(place(0, Time::MIN)..=place(u64::MAX, Time::MAX))
            .map(|(.., time)| *time)
            .collect();
        times.sort();
        times.dedup();
        times
    }
}

/// What [`FrameCache::take_all`] took out.
#[derive(Debug)]
pub struct Taken<T> {
    /// The bytes of its frames.
    pub bytes: u64,
    entries: FxHashMap<FrameKey, Entry<T>>,
    _by_use: BTreeMap<u64, FrameKey>,
    _by_time: BTreeSet<Place>,
}

impl<T> Taken<T> {
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

impl<T> Entry<T> {
    /// No edit may have changed it, of the `edits` there were.
    fn is_served(&self, edits: u64) -> bool {
        !self.suspect && self.seen == edits
    }
}

/// An edit of the project, as caches of frames look at it.
#[derive(Debug)]
pub struct Edit<'a> {
    changes: Cow<'a, [Change]>,
    /// The new layers, their comps and where in them they show.
    created: Vec<(PrimPath, PrimPath, TimeRange)>,
    /// The project's settings (color depth, working space, Mercury Software
    /// Only) say how every frame is drawn.
    settings: bool,
}

impl<'a> Edit<'a> {
    /// `span`: see [`FrameCache::invalidate_with`].
    fn of(event: &'a StageEvent, span: impl Fn(&PrimPath) -> Option<TimeRange>) -> Self {
        let created = event.changes.iter().filter_map(|c| match c {
            Change::PrimCreated { path } => {
                let range = span(path)?;
                Some((path.clone(), path.parent()?.parent()?, range))
            }
            _ => None,
        });
        let mut paths = event.changes.iter().map(Change::path);
        Edit {
            created: created.collect(),
            settings: paths.any(|p| p.as_str() == "/project"),
            changes: Cow::Borrowed(&event.changes),
        }
    }

    /// To be compared with frames later ([`FrameCache::edited`]). `span`: see
    /// [`FrameCache::invalidate_with`].
    pub fn kept(
        event: &StageEvent,
        span: impl Fn(&PrimPath) -> Option<TimeRange>,
    ) -> Arc<Edit<'static>> {
        let edit = Edit::of(event, span);
        Arc::new(Edit {
            changes: Cow::Owned(edit.changes.into_owned()),
            created: edit.created,
            settings: edit.settings,
        })
    }

    /// It changes the same frames as `other`.
    fn same(&self, other: &Edit<'_>) -> bool {
        self.changes == other.changes && self.created == other.created
    }

    /// What each change means to a list of prims.
    fn touches(&self, paths: &[PrimPath]) -> Vec<Touch> {
        // By path: a paste is thousands of changes, to hundreds of layers.
        let mut new: FxHashMap<&str, usize> = FxHashMap::default();
        for (i, (path, ..)) in self.created.iter().enumerate() {
            new.entry(path.as_str()).or_insert(i);
        }
        let index = (self.changes.len() > 8).then(|| Places::of(paths));
        let on = |c| {
            let at = Change::path(c).self_and_ancestors();
            match at
                .filter_map(|p| new.get(p))
                .min()
                .map(|&i| &self.created[i])
            {
                Some((_, comp, range)) => Touch::At {
                    deps: match &index {
                        Some(index) => index.at(comp).to_vec(),
                        None => places(paths, |p| p == comp),
                    },
                    range: *range,
                    switch: false,
                    history: None,
                },
                None => match &index {
                    Some(index) => Touch::looked_up(c, index),
                    None => Touch::of(c, paths),
                },
            }
        };
        self.changes.iter().map(on).collect()
    }

    /// Whether `entry` can look different now; `touches`: its prims'.
    fn hits<T>(&self, entry: &Entry<T>, touches: &[Touch]) -> bool {
        let reads = |c| entry.reads.as_ref().is_some_and(|r| r.touched_by(c));
        let touched = |touch: &Touch| touch.hits(&entry.times, entry.history);
        self.settings || touches.iter().any(touched) || self.changes.iter().any(reads)
    }
}

/// What a change means to the frames built from one list of prims: which of
/// their times decide.
#[derive(Debug)]
enum Touch {
    /// All of the frames, or none.
    All(bool),
    /// Those with the time of one of `deps` (places in the list) in `range`.
    /// A prim that does not show in the frame counts only if the change is to
    /// one of the `switch`es that could make it show. `history`: whether
    /// frames that carry earlier ones change, at whatever time.
    At {
        deps: Vec<u32>,
        range: TimeRange,
        switch: bool,
        history: Option<bool>,
    },
    /// Those in which one of the prims at these places shows.
    Shown(Vec<u32>),
}

impl Touch {
    fn of(change: &Change, paths: &[PrimPath]) -> Self {
        match change {
            Change::AttrChanged { path, attr, range } => {
                // The most specific dependencies covering `path` decide, in
                // their own time base.
                let covering = paths.iter().filter(|p| p.is_prefix_of(path));
                let depth = covering.map(PrimPath::depth).max();
                let deps = places(paths, |p| Some(p.depth()) == depth && p.is_prefix_of(path));
                let itself = deps.first().is_some_and(|&i| paths[i as usize] == *path);
                Touch::At {
                    deps,
                    range: *range,
                    switch: itself && Dependency::SWITCHES.contains(&attr.as_str()),
                    history: Some(paths.iter().any(|p| related(p, path))),
                }
            }
            Change::PrimMoved { from, to } => {
                Touch::All(paths.iter().any(|p| related(p, from) || related(p, to)))
            }
            // A removed layer changes only the frames it showed in (AE).
            Change::PrimRemoved { path } if paths.contains(path) => {
                Touch::Shown(places(paths, |p| path.is_prefix_of(p)))
            }
            other => Touch::All(paths.iter().any(|p| related(p, other.path()))),
        }
    }

    /// [`Touch::of`], for many changes to the same prims.
    fn looked_up(change: &Change, paths: &Places<'_>) -> Self {
        match change {
            Change::AttrChanged { path, attr, range } => {
                let covering = paths.covering(path);
                let itself = covering.is_some_and(|(at, _)| at == path.as_str());
                Touch::At {
                    deps: covering.map(|(_, deps)| deps.to_vec()).unwrap_or_default(),
                    range: *range,
                    switch: itself && Dependency::SWITCHES.contains(&attr.as_str()),
                    history: Some(paths.related(path)),
                }
            }
            Change::PrimMoved { from, to } => Touch::All(paths.related(from) || paths.related(to)),
            Change::PrimRemoved { path } if !paths.at(path).is_empty() => {
                Touch::Shown(paths.below.get(path.as_str()).cloned().unwrap_or_default())
            }
            other => Touch::All(paths.related(other.path())),
        }
    }

    /// Whether the frame sampled at `times` can look different; `carries`
    /// earlier frames (a feedback effect's).
    fn hits(&self, times: &[Time], carries: bool) -> bool {
        let time = |i: &u32| times[*i as usize];
        match self {
            Touch::All(all) => *all,
            Touch::At {
                history: Some(changed),
                ..
            } if carries => *changed,
            Touch::At {
                deps,
                range,
                switch,
                ..
            } => deps.iter().any(|i| match time(i) {
                Dependency::INACTIVE => *switch,
                time => range.contains(time),
            }),
            Touch::Shown(deps) => deps.iter().any(|i| time(i) != Dependency::INACTIVE),
        }
    }
}

/// Where in `paths` the ones are that `is` says.
fn places(paths: &[PrimPath], is: impl Fn(&PrimPath) -> bool) -> Vec<u32> {
    let all = paths.iter().enumerate();
    all.filter(|(_, p)| is(p)).map(|(i, _)| i as u32).collect()
}

/// Where the prims of a list are in it, by their paths.
struct Places<'a> {
    at: FxHashMap<&'a str, Vec<u32>>,
    /// Those at or below a path.
    below: FxHashMap<&'a str, Vec<u32>>,
}

impl<'a> Places<'a> {
    fn of(paths: &'a [PrimPath]) -> Self {
        let mut index = Places {
            at: FxHashMap::with_capacity_and_hasher(paths.len(), Default::default()),
            below: FxHashMap::with_capacity_and_hasher(paths.len(), Default::default()),
        };
        for (path, i) in paths.iter().zip(0..) {
            index.at.entry(path.as_str()).or_default().push(i);
            for above in path.self_and_ancestors().chain(["/"]) {
                index.below.entry(above).or_default().push(i);
            }
        }
        index
    }

    fn at(&self, path: &PrimPath) -> &[u32] {
        self.at.get(path.as_str()).map_or(&[], Vec::as_slice)
    }

    /// The nearest to `path` of the prims it is or is below, and where.
    fn covering<'p>(&self, path: &'p PrimPath) -> Option<(&'p str, &[u32])> {
        let above = path.self_and_ancestors().chain(["/"]);
        above
            .into_iter()
            .find_map(|p| Some((p, self.at.get(p)?.as_slice())))
    }

    fn related(&self, path: &PrimPath) -> bool {
        self.below.contains_key(path.as_str()) || self.covering(path).is_some()
    }
}

fn related(a: &PrimPath, b: &PrimPath) -> bool {
    a.is_prefix_of(b) || b.is_prefix_of(a)
}

impl<T> Drop for FrameCache<T> {
    fn drop(&mut self) {
        self.stats.bytes = 0;
        self.account();
    }
}

#[cfg(test)]
mod tests {
    use bae_model::{EventOrigin, TimeRange};

    use super::*;

    /// Two viewers' caches with 600 bytes each share 1000: together they
    /// stay within 1000, each giving up its own oldest frames first; a
    /// smaller shared budget (the preference, GPU memory pressure) applies at
    /// the next insert, dropping a cache frees its share.
    /// Something kept from one frame to the next (mask pages) that did not
    /// fit the shared budget gets room from the oldest frames, and only as
    /// much as it needs.
    #[cfg(feature = "media")]
    #[test]
    fn making_room_drops_the_oldest_frames_until_it_fits() {
        static SHARED: bae_media::memory::SharedBudget = bae_media::memory::SharedBudget::new(1000);
        let mut a: FrameCache<u32> = FrameCache::shared_in(1000, &SHARED);
        for t in 0..10 {
            a.insert(key(t), 0, 100, Vec::new(), 0);
        }
        assert!(!SHARED.fits(250));
        a.make_room(250);
        assert!(SHARED.fits(250));
        assert_eq!((a.stats().bytes, SHARED.bytes()), (700, 700));
        assert!(!a.contains(&key(2)) && a.contains(&key(3)));
        // Already fits: nothing dropped.
        a.make_room(300);
        assert_eq!(a.stats().bytes, 700);
    }

    #[cfg(feature = "media")]
    #[test]
    fn caches_of_all_viewers_share_one_budget() {
        static SHARED: bae_media::memory::SharedBudget = bae_media::memory::SharedBudget::new(1000);
        let mut a: FrameCache<u32> = FrameCache::shared_in(600, &SHARED);
        let mut b: FrameCache<u32> = FrameCache::shared_in(600, &SHARED);
        for t in 0..6 {
            a.insert(key(t), 0, 100, Vec::new(), 0);
        }
        assert_eq!((a.stats().bytes, SHARED.bytes()), (600, 600));
        for t in 0..6 {
            b.insert(key(t), 0, 100, Vec::new(), 0);
        }
        // b got the 400 left, then made room among its own frames.
        assert_eq!(SHARED.bytes(), 1000);
        assert_eq!((a.stats().bytes, b.stats().bytes), (600, 400));
        assert!(b.contains(&key(5)) && !b.contains(&key(0)));
        // Smaller: a's next frame needs all its older ones gone (b holds
        // 400), b's next one one of b's.
        SHARED.set_budget(500);
        a.insert(key(10), 0, 100, Vec::new(), 0);
        b.insert(key(10), 0, 100, Vec::new(), 0);
        assert_eq!(SHARED.bytes(), 500);
        assert_eq!((a.stats().bytes, b.stats().bytes), (100, 400));
        a.set_budget(50);
        assert_eq!(a.stats().bytes, 0);
        assert_eq!(SHARED.bytes(), 400);
        b.clear();
        assert_eq!(SHARED.bytes(), 0);
        b.insert(key(20), 0, 100, Vec::new(), 0);
        assert_eq!(SHARED.bytes(), 100);
        drop(a);
        drop(b);
        assert_eq!(SHARED.bytes(), 0);
    }

    #[cfg(feature = "media")]
    #[test]
    fn concurrent_viewers_cannot_spend_the_same_bytes() {
        static BUDGET: bae_media::memory::SharedBudget = bae_media::memory::SharedBudget::new(100);
        let barrier = std::sync::Barrier::new(8);
        std::thread::scope(|scope| {
            for _ in 0..8 {
                scope.spawn(|| {
                    let mut frames = FrameCache::shared_in(100, &BUDGET);
                    barrier.wait();
                    frames.insert(key(0), (), 60, vec![], 0);
                    barrier.wait();
                    assert_eq!(BUDGET.bytes(), 60);
                    barrier.wait();
                });
            }
        });
        assert_eq!(BUDGET.bytes(), 0);
    }

    fn p(s: &str) -> PrimPath {
        PrimPath::new(s).unwrap()
    }

    fn key(t: i64) -> FrameKey {
        FrameKey {
            comp: p("/comps/main"),
            time: Time::from_flicks(t),
            request: 0,
        }
    }

    fn affects(change: &Change, deps: &[Dependency]) -> bool {
        let paths: Vec<PrimPath> = deps.iter().map(|d| d.path.clone()).collect();
        let times: Vec<Time> = deps.iter().map(|d| d.time).collect();
        Touch::of(change, &paths).hits(&times, false)
    }

    /// Many changes at once are looked up, a few compared: the same comes out.
    #[test]
    fn looked_up_as_compared() {
        let names = [
            "/",
            "/c",
            "/c/m",
            "/c/m/l",
            "/c/m/l/A",
            "/c/m/l/AB",
            "/c/m/l/A/t",
        ];
        let more = ["/c/m/l/B", "/c/m/l/A/t/x", "/a", "/a/S", "/c/m/l/AB/t"];
        let all: Vec<PrimPath> = names.iter().chain(&more).map(|n| p(n)).collect();
        for set in 0..1usize << all.len() {
            // (A prim is in the list once for each time it is read at.)
            let some = (0..all.len()).filter(|i| set >> i & 1 == 1);
            let mut paths: Vec<PrimPath> = some.map(|i| all[i].clone()).collect();
            paths.extend(paths.first().cloned());
            let index = Places::of(&paths);
            for path in &all {
                let path = path.clone();
                let attr = |attr: &str| Change::AttrChanged {
                    path: path.clone(),
                    attr: attr.into(),
                    range: TimeRange::ALL,
                };
                for change in [
                    attr("enabled"),
                    attr("opacity"),
                    Change::PrimRemoved { path: path.clone() },
                    Change::Resynced { path: path.clone() },
                    Change::PrimMoved {
                        from: path.clone(),
                        to: p("/z"),
                    },
                ] {
                    assert_eq!(
                        format!("{:?}", Touch::of(&change, &paths)),
                        format!("{:?}", Touch::looked_up(&change, &index)),
                        "{change:?} {paths:?}"
                    );
                }
            }
        }
    }

    /// How long one edit takes to find the frames it changes, with a cached
    /// work area of a comp with many layers, some with expressions, and one
    /// frame to be stored.
    #[test]
    #[ignore = "timing"]
    fn finding_the_frames_an_edit_changes() {
        use bae_anim::FrameReads;
        for (frames, layers) in [(600, 300), (2400, 300), (600, 1000)] {
            let paths: Vec<PrimPath> = (0..layers)
                .map(|i| p(&format!("/comps/main/layers/L{i}")))
                .collect();
            let mut cache: FrameCache<u32> = FrameCache::new(1 << 30);
            let mut stored = std::time::Duration::ZERO;
            for t in 0..frames {
                let time = Time::from_flicks(t);
                let mut deps = vec![Dependency {
                    path: p("/comps/main"),
                    time,
                }];
                let mut reads = FrameReads::default();
                for (i, path) in paths.iter().enumerate() {
                    deps.push(Dependency {
                        path: path.clone(),
                        time,
                    });
                    if i % 7 == 0 {
                        reads.sample_comp(path, time);
                    }
                }
                let start = std::time::Instant::now();
                cache.insert(key(t), 0, 1, deps, 1);
                stored += start.elapsed();
                cache.set_reads(&key(t), std::sync::Arc::new(reads));
            }
            let edit = event(vec![Change::AttrChanged {
                path: paths[1].clone(),
                attr: "transform:rotation".into(),
                range: TimeRange::new(Time::from_flicks(0), Time::from_flicks(10)),
            }]);
            let start = std::time::Instant::now();
            let mut hit = 0;
            for _ in 0..50 {
                hit = cache.suspect_with(&edit, |_| None);
            }
            eprintln!(
                "{frames} frames of {layers} layers: {:.3} ms per edit, {hit} frames; {:.4} ms per frame stored",
                start.elapsed().as_secs_f64() * 1000. / 50.,
                stored.as_secs_f64() * 1000. / frames as f64
            );
        }
    }

    /// A frame at comp time `t` whose layer `a` starts at 100 (layer time = t - 100).
    fn deps(t: i64) -> Vec<Dependency> {
        vec![
            Dependency {
                path: p("/comps/main"),
                time: Time::from_flicks(t),
            },
            Dependency {
                path: p("/comps/main/layers/a"),
                time: Time::from_flicks(t - 100),
            },
            Dependency {
                path: p("/assets/img"),
                time: Time::ZERO,
            },
        ]
    }

    fn event(changes: Vec<Change>) -> StageEvent {
        StageEvent {
            origin: EventOrigin::Local,
            author: None,
            sublayers: Vec::new(),
            changes,
            notes: Vec::new(),
        }
    }

    fn filled() -> FrameCache<u32> {
        let mut cache = FrameCache::new(1_000);
        for t in [0, 100, 200, 300, 400] {
            cache.insert(key(t), t as u32, 10, deps(t), 0);
        }
        cache
    }

    #[test]
    fn inert_layers_depend_only_on_their_switches() {
        // A layer shown only in the middle of the comp: frames outside its
        // in/out points do not depend on its content.
        let mut comp = crate::RenderComp::new(p("/comps/main"), 10, 10);
        let mut shown = crate::RenderLayer::new(p("/comps/main/layers/a"), Default::default());
        shown.time = Time::from_flicks(5);
        let mut hidden = crate::RenderLayer::new(p("/comps/main/layers/b"), Default::default());
        hidden.inert = true;
        comp.layers = vec![shown, hidden];
        let deps = comp.dependencies();
        let set = |path: &str, attr: &str| Change::AttrChanged {
            path: p(path),
            attr: attr.into(),
            range: TimeRange::ALL,
        };
        assert!(!affects(
            &set("/comps/main/layers/b/contents/fill", "color"),
            &deps
        ));
        assert!(!affects(
            &set("/comps/main/layers/b", "transform:position"),
            &deps
        ));
        assert!(affects(&set("/comps/main/layers/b", "in_point"), &deps));
        assert!(affects(&set("/comps/main/layers/b", "enabled"), &deps));
        assert!(affects(
            &set("/comps/main/layers/a/contents/fill", "color"),
            &deps
        ));
    }

    /// AE 26.2: a new layer only drops the frames it shows in, its first
    /// values included; a removed layer only those it showed in.
    #[test]
    fn new_and_removed_layers_drop_only_their_frames() {
        let mut cache = filled();
        let new = p("/comps/main/layers/b");
        let created = event(vec![
            Change::PrimCreated { path: new.clone() },
            Change::AttrChanged {
                path: new.clone(),
                attr: "in_point".into(),
                range: TimeRange::ALL,
            },
            Change::PrimCreated {
                path: new.child("contents").unwrap(),
            },
        ]);
        let span = TimeRange::new(Time::from_flicks(100), Time::from_flicks(250));
        let n = cache.invalidate_with(&created, |path| (*path == new).then_some(span));
        assert_eq!(n, 2);
        assert_eq!(
            cache.cached_times(&p("/comps/main")),
            [0, 300, 400].map(Time::from_flicks)
        );
        // A layer not showing in a frame (inert there) leaves it on removal.
        let mut cache = FrameCache::new(1_000);
        for (t, shown) in [(0, false), (100, true)] {
            let mut deps = deps(t);
            if !shown {
                deps[1].time = Dependency::INACTIVE;
            }
            cache.insert(key(t), t as u32, 10, deps, 0);
        }
        let removed = event(vec![Change::PrimRemoved {
            path: p("/comps/main/layers/a"),
        }]);
        assert_eq!(cache.invalidate(&removed), 1);
        assert_eq!(cache.cached_times(&p("/comps/main")), [Time::ZERO]);
    }

    #[test]
    fn layer_attr_change_uses_layer_time() {
        let mut cache = filled();
        // Keyframes of layer `a` in layer time [0, 150) = comp time [100, 250).
        let n = cache.invalidate(&event(vec![Change::AttrChanged {
            path: p("/comps/main/layers/a"),
            attr: "transform:position".into(),
            range: TimeRange::new(Time::from_flicks(0), Time::from_flicks(150)),
        }]));
        assert_eq!(n, 2);
        assert_eq!(
            cache.cached_times(&p("/comps/main")),
            [0, 300, 400].map(Time::from_flicks)
        );
        assert_eq!(cache.stats().bytes, 30);
    }

    #[test]
    fn a_project_setting_is_in_every_frame() {
        let mut cache = filled();
        let n = cache.invalidate(&event(vec![Change::AttrChanged {
            path: p("/project"),
            attr: "bit_depth".into(),
            range: TimeRange::ALL,
        }]));
        assert_eq!((n, cache.stats().entries), (5, 0));
    }

    #[test]
    fn comp_attr_change_uses_comp_time_and_unrelated_changes_keep_frames() {
        let mut cache = filled();
        assert_eq!(
            cache.invalidate(&event(vec![Change::AttrChanged {
                path: p("/comps/other/layers/x"),
                attr: "transform:opacity".into(),
                range: TimeRange::ALL,
            }])),
            0
        );
        let n = cache.invalidate(&event(vec![Change::AttrChanged {
            path: p("/comps/main"),
            attr: "bg_color".into(),
            range: TimeRange::new(Time::from_flicks(350), Time::MAX),
        }]));
        assert_eq!(n, 1);
        // A new layer anywhere in the comp drops every frame of it.
        let n = cache.invalidate(&event(vec![Change::PrimCreated {
            path: p("/comps/main/layers/new"),
        }]));
        assert_eq!(n, 4);
        assert_eq!(cache.stats().entries, 0);
    }

    #[test]
    fn a_feedback_effect_keeps_only_its_newest_surfaces() {
        let mut cache = FrameCache::<u32>::new(1000);
        let at = |flicks| FrameKey {
            comp: p("/comps/main/layers/a/effects/blend"),
            time: Time::from_flicks(flicks),
            request: 0,
        };
        for t in 0..5 {
            cache.insert_surface(at(t), t as u32, 10, Vec::new(), 0, true);
        }
        // The newest and the one before it: 2 of 5.
        assert_eq!(cache.stats().entries, 2);
        assert!(cache.contains(&at(4)) && cache.contains(&at(3)));
        assert_eq!(cache.stats().bytes, 20);
    }

    #[test]
    fn editing_a_previous_keyframe_drops_accumulated_surfaces() {
        let mut cache = filled();
        cache.insert_surface(key(400), 400, 10, deps(400), 0, true);
        let change = Change::AttrChanged {
            path: p("/comps/main/layers/a"),
            attr: "transform:opacity".into(),
            range: TimeRange::new(Time::ZERO, Time::from_flicks(50)),
        };
        assert_eq!(cache.invalidate(&event(vec![change])), 2);
        assert!(!cache.contains(&key(400)));
        assert!(cache.contains(&key(300)));
    }

    #[test]
    fn asset_relink_and_resync() {
        let mut cache = filled();
        let n = cache.invalidate(&event(vec![Change::AttrChanged {
            path: p("/assets/img"),
            attr: "file:relative".into(),
            range: TimeRange::ALL,
        }]));
        assert_eq!(n, 5);
        let mut cache = filled();
        assert_eq!(
            cache.invalidate(&event(vec![Change::Resynced {
                path: PrimPath::root()
            }])),
            5
        );
    }

    fn opacity(from: i64, to: i64) -> StageEvent {
        event(vec![Change::AttrChanged {
            path: p("/comps/main/layers/a"),
            attr: "transform:opacity".into(),
            range: TimeRange::new(Time::from_flicks(from), Time::from_flicks(to)),
        }])
    }

    /// Edits told and compared with later change the same frames as at once,
    /// however they come in between.
    #[test]
    fn frames_compared_with_edits_later_are_the_same_ones() {
        let none = |_: &PrimPath| None;
        for (first, second) in [((0, 150), (250, 350)), ((0, 10), (0, 10))] {
            let edits = [first, second].map(|(from, to)| opacity(from, to));
            let mut at_once = filled();
            let mut later = filled();
            for edit in &edits {
                at_once.suspect_with(edit, none);
                later.edited(&Edit::kept(edit, none));
            }
            // None is served before it was compared.
            assert!((0..5).all(|i| !later.contains(&key(i * 100))));
            later.check_frame(&key(300));
            assert_eq!(later.contains(&key(300)), at_once.contains(&key(300)));
            assert!(later.has_edits());
            assert!(later.check(Duration::from_secs(9)) && !later.has_edits());
            for t in (0..5).map(|i| i * 100) {
                assert_eq!(later.contains(&key(t)), at_once.contains(&key(t)), "{t}");
            }
            assert_eq!(later.stats().bytes, at_once.stats().bytes);
        }
    }

    /// The same edit again counts for the frames drawn after it was made
    /// first.
    #[test]
    fn an_edit_made_twice_changes_the_frames_drawn_in_between() {
        let mut cache = filled();
        let edit = Edit::kept(&opacity(0, 150), |_| None);
        cache.edited(&edit);
        cache.insert(key(100), 1, 10, deps(100), 7);
        assert!(cache.contains(&key(100)));
        cache.edited(&edit);
        assert!(!cache.contains(&key(100)));
        cache.check(Duration::from_secs(9));
        assert!(!cache.contains(&key(100)) && cache.contains(&key(0)));
        // Found as it was: served, until the next edit.
        assert_eq!(cache.suspect(&key(100)), Some(7));
        cache.confirm(&key(100));
        assert!(cache.contains(&key(100)));
        cache.edited(&edit);
        assert!(!cache.contains(&key(100)));
        // No frame was drawn since: once more changes nothing more.
        assert!(cache.check(Duration::from_secs(9)));
        cache.edited(&edit);
        assert!(!cache.has_edits() && cache.contains(&key(0)));
    }

    /// With an edit after every part, each frame is still compared with all
    /// of them in the end, and they do not pile up.
    #[test]
    fn edits_that_keep_coming_are_compared_all_the_same() {
        const FRAMES: i64 = 1000;
        let mut cache = FrameCache::new(1 << 20);
        (0..FRAMES).for_each(|t| cache.insert(key(t), 0, 1, deps(t), 7));
        for i in 0..200 {
            cache.edited(&Edit::kept(&opacity(i, i + 1), |_| None));
            cache.check(Duration::ZERO);
            assert!(cache.edits.len() < 40, "{} after {i}", cache.edits.len());
        }
        assert!(cache.has_edits());
        while !cache.check(Duration::ZERO) {}
        // (The layer is 100 later than the comp.)
        let there = |t: &i64| cache.contains(&key(*t));
        assert!((0..FRAMES).filter(there).eq((0..100).chain(300..FRAMES)));
        assert_eq!(cache.edits.len(), 1);
    }

    #[test]
    fn frames_are_found_by_time_and_by_use() {
        let mut cache = filled();
        let other = FrameKey {
            request: 1,
            ..key(150)
        };
        cache.insert(other.clone(), 0, 10, deps(150), 0);
        let times = |cache: &FrameCache<u32>, from: i64, to: i64| -> Vec<i64> {
            let range = Time::from_flicks(from)..=Time::from_flicks(to);
            cache.times(&key(0), range).map(|t| t.flicks()).collect()
        };
        assert_eq!(times(&cache, 50, 300), [100, 200, 300]);
        assert!(times(&cache, 300, 50).is_empty());
        assert_eq!(cache.cached_times(&p("/comps/main")).len(), 6);
        cache.get(&key(0));
        cache.remove(&key(200));
        assert!(cache.drop_oldest() && !cache.contains(&key(100)));
        assert_eq!(times(&cache, 0, 400), [0, 300, 400]);
        let taken = cache.take_all();
        assert_eq!((taken.bytes, taken.is_empty()), (40, false));
        assert_eq!((cache.stats().bytes, cache.stats().entries), (0, 0));
        assert!(!cache.drop_oldest() && !cache.contains(&other));
    }

    #[test]
    fn lru_budget() {
        let mut cache = FrameCache::new(30);
        for t in 0..3 {
            cache.insert(key(t), t, 10, deps(t), 0);
        }
        assert!(cache.get(&key(0)).is_some()); // 0 is now most recent
        cache.insert(key(3), 3, 10, deps(3), 0);
        assert!(cache.contains(&key(0)));
        assert!(!cache.contains(&key(1)), "least recently used is evicted");
        assert_eq!(cache.stats().evicted, 1);
        cache.insert(key(9), 9, 31, deps(9), 0);
        assert!(!cache.contains(&key(9)), "larger than the budget");
        cache.set_budget(10);
        assert_eq!(cache.stats().entries, 1);
    }
}
