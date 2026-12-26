//! Decoded-frame cache: an LRU of [`GpuFrame`]s bounded by GPU memory.
//!
//! What one frame of a comp reads stays together ([`FrameCache::needs`]): with a
//! plain LRU a comp whose pictures take a little more than the cache holds loses
//! each picture just before it is drawn again, and decodes all of them for every
//! frame.
//!
//! Keys are (source id, frame index, request variant). The source id is chosen
//! by the owner of the source (the compositor's footage item, the timeline's
//! clip …); [`source_id_for`] derives one from the file path and modification
//! time so that a re-rendered file is not served from stale entries.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::hash::{Hash, Hasher};
use std::path::Path;
use std::sync::Arc;
use std::thread::ThreadId;
use std::time::{Duration, Instant};

use parking_lot::Mutex;

use crate::frame::{FrameRequest, GpuFrame};

/// Cache key of one decoded frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct FrameKey {
    /// Identifies the source (see [`source_id_for`]).
    pub source: u64,
    /// Frame index.
    pub index: i64,
    /// Hash of the request parameters other than the index (alpha handling,
    /// downscale), so different deliveries of one frame do not collide.
    pub variant: u64,
}

impl FrameKey {
    /// The key of `request` on `source`.
    pub fn new(source: u64, request: &FrameRequest) -> Self {
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        FrameRequest {
            index: 0,
            ..*request
        }
        .hash(&mut hasher);
        FrameKey {
            source,
            index: request.index,
            variant: hasher.finish(),
        }
    }
}

/// A source id from the path, size and modification time of a file.
pub fn source_id_for(path: &Path) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    path.hash(&mut hasher);
    if let Ok(meta) = std::fs::metadata(path) {
        meta.len().hash(&mut hasher);
        if let Ok(modified) = meta.modified() {
            modified.hash(&mut hasher);
        }
    }
    hasher.finish()
}

struct Entry {
    frame: GpuFrame,
    /// Always release exactly the charge included in the cache total.
    bytes: u64,
    _on_resize: Option<Arc<dyn Fn() + Send + Sync>>,
    tick: u64,
    /// One frame of a movie or a sequence: of no use once it was shown.
    passes: bool,
    shown: bool,
}

/// What the frame a renderer draws reads: stays until that thread draws another.
struct Need {
    by: By,
    at: Instant,
    /// With their bytes.
    keys: HashMap<FrameKey, u64>,
    /// Those of [`By::Ahead`] as they were asked for: the last go first.
    order: Vec<FrameKey>,
}

/// Who needs frames.
#[derive(Clone, Copy, PartialEq, Eq)]
enum By {
    Renderer(ThreadId),
    /// The shot that plays next.
    Ahead,
}

/// A renderer that drew nothing for so long gives way to others.
pub(crate) const RESTED: Duration = Duration::from_secs(10);

/// Besides what is needed there is room for 1 / this of the cache's own budget:
/// for frames decoded ahead.
const AHEAD_SHARE: u64 = 2;

#[derive(Default)]
struct Inner {
    entries: HashMap<FrameKey, Entry>,
    /// Access tick → key, oldest first.
    order: BTreeMap<u64, FrameKey>,
    tick: u64,
    bytes: u64,
    /// Its own budget, and what it may hold now ([`FrameCache::needs`]).
    own: u64,
    budget: u64,
    needs: Vec<Need>,
    /// Bytes of all that is needed, there or not.
    needed: u64,
    hits: u64,
    misses: u64,
    /// Of the first frames that were ever here ([`FrameCache::ink`]): a picture has no
    /// other.
    inks: HashMap<FrameKey, (Option<[u32; 4]>, [u32; 2])>,
}

impl Inner {
    fn touch(&mut self, key: &FrameKey) -> Option<GpuFrame> {
        self.tick += 1;
        let tick = self.tick;
        let entry = self.entries.get_mut(key)?;
        self.order.remove(&entry.tick);
        entry.tick = tick;
        entry.shown = true;
        self.order.insert(tick, *key);
        Some(entry.frame.clone())
    }

    fn remove(&mut self, key: &FrameKey) {
        if let Some(entry) = self.entries.remove(key) {
            self.order.remove(&entry.tick);
            self.bytes -= entry.bytes;
        }
    }

    /// Read the current entry: the old frame may already have been replaced.
    fn resize(&mut self, key: FrameKey) {
        let Some(entry) = self.entries.get_mut(&key) else {
            return;
        };
        let size = entry.frame.byte_size();
        self.bytes = self.bytes - entry.bytes + size;
        entry.bytes = size;
        let mut changed = false;
        for need in &mut self.needs {
            if let Some(bytes) = need.keys.get_mut(&key) {
                changed |= *bytes != size;
                *bytes = size;
            }
        }
        if changed {
            self.keep_needs(|_| true);
        }
    }

    fn is_needed(&self, key: &FrameKey) -> bool {
        self.needs.iter().any(|need| need.keys.contains_key(key))
    }

    /// Lets go of what is only to be ready later, from the end, until all that is
    /// needed takes `most` bytes.
    fn trim_ahead(&mut self, most: u64) {
        while self.needed > most {
            let ahead = self.needs.iter_mut().find(|need| need.by == By::Ahead);
            let Some(key) = ahead.and_then(|need| {
                let key = need.order.pop()?;
                need.keys.remove(&key);
                Some(key)
            }) else {
                return;
            };
            // (A renderer may read it now.)
            if !self.is_needed(&key) {
                self.keep_needs(|_| true);
            }
        }
    }

    /// Drops the needs that are not to `stay`.
    fn keep_needs(&mut self, stay: impl Fn(&Need) -> bool) {
        self.needs.retain(stay);
        let all: HashMap<&FrameKey, &u64> = self.needs.iter().flat_map(|n| &n.keys).collect();
        self.needed = all.into_values().sum();
    }

    /// The room for what is not needed.
    fn spare(&self) -> u64 {
        self.budget.saturating_sub(self.needed)
    }

    /// Drops what is not needed until that takes `spare` bytes at most and
    /// everything together `most`: movie frames that were shown first, then the
    /// least recently used.
    fn evict_to(&mut self, spare: u64, most: u64) {
        let here = |key: &FrameKey| self.entries.get(key).map_or(0, |e| e.bytes);
        let keys: HashSet<&FrameKey> = (self.needs.iter())
            .flat_map(|need| need.keys.keys())
            .collect();
        let mut loose = self.bytes - keys.into_iter().map(here).sum::<u64>();
        for passed in [true, false] {
            if loose <= spare && self.bytes <= most {
                return;
            }
            let keys: Vec<FrameKey> = (self.order.values())
                .filter(|key| {
                    let entry = &self.entries[key];
                    (entry.passes && entry.shown) == passed && !self.is_needed(key)
                })
                .copied()
                .collect();
            for key in keys {
                if loose <= spare && self.bytes <= most {
                    return;
                }
                let before = self.bytes;
                self.remove(&key);
                loose -= before - self.bytes;
            }
        }
    }

    fn evict(&mut self) {
        self.evict_to(self.spare(), self.budget);
    }
}

/// Cache statistics.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CacheStats {
    /// Frames held.
    pub frames: usize,
    /// GPU bytes held.
    pub bytes: u64,
    /// Byte budget: larger than the cache's own while one frame needs more.
    pub budget: u64,
    /// Bytes of what the frames being drawn read ([`FrameCache::needs`]).
    pub needed: u64,
    /// Lookups that found a frame.
    pub hits: u64,
    /// Lookups that did not.
    pub misses: u64,
}

/// A thread-safe LRU of decoded GPU frames with a byte budget.
pub struct FrameCache {
    inner: Arc<Mutex<Inner>>,
    /// It never grows beyond this.
    most: u64,
}

impl std::fmt::Debug for FrameCache {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FrameCache")
            .field("stats", &self.stats())
            .finish()
    }
}

impl FrameCache {
    /// A cache holding at most `budget_bytes` of textures (an `Rgba16Float` 4K
    /// frame is ~66 MB, 1080p ~16.6 MB).
    pub fn new(budget_bytes: u64) -> Self {
        FrameCache {
            inner: Arc::new(Mutex::new(Inner {
                own: budget_bytes,
                budget: budget_bytes,
                ..Inner::default()
            })),
            most: u64::MAX,
        }
    }

    /// It never holds more than `bytes`, whatever a frame needs ([`Self::needs`]).
    pub fn at_most(mut self, bytes: u64) -> Self {
        self.most = bytes;
        self
    }

    /// The frame for `key`, marking it most recently used.
    pub fn get(&self, key: &FrameKey) -> Option<GpuFrame> {
        let mut inner = self.inner.lock();
        let frame = inner.touch(key);
        if frame.is_some() {
            inner.hits += 1;
        } else {
            inner.misses += 1;
        }
        frame
    }

    /// Where the picture of `key` has anything ([`GpuFrame::ink`]), and its size in texels.
    /// `None`: it was not here yet. It stays known when the frame itself is dropped.
    pub fn ink(&self, key: &FrameKey) -> Option<(Option<[u32; 4]>, [u32; 2])> {
        self.inner.lock().inks.get(key).copied()
    }

    /// `true` if `key` is cached (does not count as an access).
    pub fn contains(&self, key: &FrameKey) -> bool {
        self.inner.lock().entries.contains_key(key)
    }

    /// The frame this thread draws next reads `frames` (with their bytes): they stay
    /// until it calls this again, and the budget grows for them, up to `most`
    /// (`None`: nobody knows how much memory there is). Of more than that the first
    /// ones stay, always the same ones, and [`Self::insert`] turns the others down: those
    /// are returned.
    pub fn needs(
        &self,
        frames: impl IntoIterator<Item = (FrameKey, u64)>,
        most: Option<u64>,
    ) -> HashSet<FrameKey> {
        self.needed_by(By::Renderer(std::thread::current().id()), frames, most)
    }

    /// [`Self::needs`] of the shot that plays next: its pictures stay beside those of
    /// the frames drawn meanwhile, as many as there is room for, and give way as soon
    /// as a renderer needs more.
    pub(crate) fn needs_ahead(
        &self,
        frames: impl IntoIterator<Item = (FrameKey, u64)>,
        most: Option<u64>,
    ) -> HashSet<FrameKey> {
        self.needed_by(By::Ahead, frames, most)
    }

    fn needed_by(
        &self,
        by: By,
        frames: impl IntoIterator<Item = (FrameKey, u64)>,
        most: Option<u64>,
    ) -> HashSet<FrameKey> {
        let mut inner = self.inner.lock();
        let now = Instant::now();
        inner.keep_needs(|need| need.by != by && now - need.at < RESTED);
        let most = most.unwrap_or(4 * inner.own).min(self.most).max(inner.own);
        // What is only to be ready later takes no room from what is drawn now.
        let before: HashMap<FrameKey, u64> = (inner.needs.iter())
            .filter(|need| need.by != By::Ahead)
            .flat_map(|need| need.keys.iter().map(|(key, bytes)| (*key, *bytes)))
            .collect();
        let mut left = most.saturating_sub(before.values().sum());
        let (mut keys, mut order) = (HashMap::new(), Vec::new());
        let mut others = HashSet::new();
        for (key, bytes) in frames {
            // (One that is there may be smaller than its picture: `FrameRequest::compact`.)
            let there = inner.entries.get(&key);
            let bytes = there.map_or(bytes, |entry| entry.frame.byte_size());
            if before.contains_key(&key) || keys.contains_key(&key) {
                // (Whoever has it, too, may let go of it first.)
            } else if bytes <= left {
                left -= bytes;
            } else {
                others.insert(key);
                continue;
            }
            if keys.insert(key, bytes).is_none() && by == By::Ahead {
                order.push(key);
            }
        }
        inner.needs.push(Need {
            by,
            at: now,
            keys,
            order,
        });
        inner.keep_needs(|_| true);
        inner.trim_ahead(most);
        inner.budget = (inner.needed + inner.own / AHEAD_SHARE).clamp(inner.own, most);
        inner.evict();
        others
    }

    /// Nothing comes after all ([`Self::needs_ahead`]).
    pub(crate) fn forget_ahead(&self) {
        let mut inner = self.inner.lock();
        inner.keep_needs(|need| need.by != By::Ahead);
        inner.budget = (inner.needed + inner.own / AHEAD_SHARE).max(inner.own);
        inner.evict();
    }

    /// Lets go of what renderers read that drew nothing for `rested`: they have all
    /// their frames, and another program wants the card's memory.
    pub(crate) fn release(&self, rested: Duration) {
        let mut inner = self.inner.lock();
        inner.keep_needs(|need| need.at.elapsed() < rested);
        inner.budget = (inner.needed + inner.own / AHEAD_SHARE).max(inner.own);
        inner.evict();
    }

    /// Whether [`Self::insert`] keeps a frame of so many bytes.
    pub fn takes(&self, key: &FrameKey, bytes: u64) -> bool {
        let inner = self.inner.lock();
        inner.is_needed(key) || bytes <= inner.spare()
    }

    /// Inserts (or replaces) a frame, dropping others over budget: none that are
    /// needed ([`Self::needs`]), and first those that were shown and pass
    /// (`passes`: a frame of a movie or a sequence, not a still picture). It is not
    /// kept where there is no room for it.
    pub fn insert(&self, key: FrameKey, frame: GpuFrame, passes: bool) {
        let mut inner = self.inner.lock();
        inner.remove(&key);
        if key.index == 0 {
            let texture = [frame.width(), frame.height()];
            let size = frame.part.map_or(texture, |part| part.picture);
            inner.inks.insert(key, (frame.ink, size));
        }
        // Subscribe before measuring so a concurrent upload cannot go unnoticed.
        let on_resize = frame.channels.as_ref().map(|channels| {
            let cache = Arc::downgrade(&self.inner);
            let update: Arc<dyn Fn() + Send + Sync> = Arc::new(move || {
                if let Some(cache) = cache.upgrade() {
                    cache.lock().resize(key);
                }
            });
            channels.on_resize(Arc::downgrade(&update));
            update
        });
        let size = frame.byte_size();
        let (needed, spare, budget) = (inner.is_needed(&key), inner.spare(), inner.budget);
        let room = if needed { budget } else { spare };
        if size > room {
            return;
        }
        inner.evict_to(if needed { spare } else { spare - size }, budget - size);
        if inner.bytes + size > budget {
            return;
        }
        inner.tick += 1;
        let tick = inner.tick;
        inner.order.insert(tick, key);
        inner.entries.insert(
            key,
            Entry {
                bytes: size,
                _on_resize: on_resize,
                frame,
                tick,
                passes,
                shown: false,
            },
        );
        inner.bytes += size;
        if needed && inner.entries[&key].frame.channels.is_some() {
            inner.resize(key);
        }
    }

    /// Removes every frame of `source` (file changed, footage replaced).
    pub fn remove_source(&self, source: u64) {
        let mut inner = self.inner.lock();
        let keys: Vec<_> = inner
            .entries
            .keys()
            .filter(|key| key.source == source)
            .copied()
            .collect();
        for key in keys {
            inner.remove(&key);
        }
        inner.inks.retain(|key, _| key.source != source);
    }

    /// Drops all frames.
    pub fn clear(&self) {
        let mut inner = self.inner.lock();
        inner.entries.clear();
        inner.order.clear();
        inner.bytes = 0;
    }

    /// Changes its own budget, evicting as needed. What is needed stays until the
    /// next frame says how much there is room for.
    pub fn set_budget(&self, budget_bytes: u64) {
        let mut inner = self.inner.lock();
        inner.own = budget_bytes;
        inner.keep_needs(|need| need.at.elapsed() < RESTED);
        inner.budget = (inner.needed + budget_bytes / AHEAD_SHARE).max(budget_bytes);
        inner.evict();
    }

    /// Current statistics.
    pub fn stats(&self) -> CacheStats {
        let inner = self.inner.lock();
        CacheStats {
            frames: inner.entries.len(),
            bytes: inner.bytes,
            budget: inner.budget,
            needed: inner.needed,
            hits: inner.hits,
            misses: inner.misses,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_separate_variants() {
        let a = FrameKey::new(1, &FrameRequest::new(5));
        let b = FrameKey::new(1, &FrameRequest::new(5).straight());
        let c = FrameKey::new(1, &FrameRequest::new(6));
        assert_ne!(a, b);
        assert_eq!(a.variant, c.variant);
        assert_ne!(a, c);
    }

    /// A frame of 8 KiB.
    fn picture(gpu: &bae_gpu::GpuContext) -> GpuFrame {
        let texture = (gpu.device()).create_texture(&bae_gpu::wgpu::TextureDescriptor {
            label: None,
            size: bae_gpu::wgpu::Extent3d {
                width: 32,
                height: 32,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: bae_gpu::wgpu::TextureDimension::D2,
            format: bae_gpu::wgpu::TextureFormat::Rgba16Float,
            usage: bae_gpu::wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        GpuFrame {
            channels: None,
            ink: None,
            part: None,
            texture,
            alpha: crate::AlphaMode::Premultiplied,
            color: crate::ColorInfo::srgb(),
            pixel_aspect: crate::PixelAspect::SQUARE,
        }
    }

    const SIZE: u64 = 32 * 32 * 8;

    /// Frames of a comp with `stills` pictures and two movies, in a cache of ten
    /// frames that may grow to `most`. How many were decoded in each.
    fn play(cache: &FrameCache, gpu: &bae_gpu::GpuContext, stills: u64, most: u64) -> Vec<u32> {
        (0..6)
            .map(|time| {
                let still = |source| (FrameKey::new(source, &FrameRequest::new(0)), false);
                let movie = |source| (FrameKey::new(source, &FrameRequest::new(time)), true);
                let frames: Vec<_> = [movie(1000), movie(1001)]
                    .into_iter()
                    .chain((0..stills).map(still))
                    .collect();
                cache.needs(frames.iter().map(|f| (f.0, SIZE)), Some(most * SIZE));
                let mut decoded = 0;
                for (key, passes) in frames {
                    if cache.get(&key).is_none() {
                        decoded += 1;
                        cache.insert(key, picture(gpu), passes);
                    }
                    assert!(cache.stats().bytes <= most.max(10) * SIZE);
                }
                decoded
            })
            .collect()
    }

    #[test]
    fn the_pictures_of_a_frame_stay_while_it_is_drawn_again() {
        let Some(gpu) = bae_gpu::testing::shared_context() else {
            return;
        };
        let cache = || FrameCache::new(10 * SIZE);
        // One more than the cache holds: it grows. The movies go on.
        assert_eq!(play(&cache(), &gpu, 9, 40), [11, 2, 2, 2, 2, 2]);
        assert_eq!(play(&cache(), &gpu, 30, 40), [32, 2, 2, 2, 2, 2]);
        // It cannot grow: only what there is no room for is decoded again.
        assert_eq!(play(&cache(), &gpu, 12, 10), [14, 6, 6, 6, 6, 6]);
        // Back to its own size, without what nothing needs any more.
        let cache = cache();
        play(&cache, &gpu, 30, 40);
        play(&cache, &gpu, 2, 40);
        let stats = cache.stats();
        assert_eq!((stats.budget, stats.needed), (10 * SIZE, 4 * SIZE));
        assert!(stats.bytes <= 10 * SIZE, "{stats:?}");
    }

    /// What a shot that comes needs never takes the place of what is drawn now, before
    /// (another shot, a smaller card) or after.
    #[test]
    fn pictures_made_ready_give_way_to_those_being_drawn() {
        let Some(gpu) = bae_gpu::testing::shared_context() else {
            return;
        };
        let cache = FrameCache::new(4 * SIZE);
        let keys = |from: u64, to: u64| {
            let key = |source| FrameKey::new(source, &FrameRequest::new(0));
            (from..to).map(key).collect::<Vec<_>>()
        };
        let sizes = |keys: &[FrameKey]| keys.iter().map(|k| (*k, SIZE)).collect::<Vec<_>>();
        let there = |keys: &[FrameKey]| keys.iter().filter(|k| cache.contains(k)).count();
        let (coming, drawn) = (keys(0, 20), keys(100, 112));
        // They fill all there is.
        assert!(
            cache
                .needs_ahead(sizes(&coming), Some(20 * SIZE))
                .is_empty()
        );
        for key in &coming {
            cache.insert(*key, picture(&gpu), false);
        }
        assert_eq!(there(&coming), 20);
        // The playhead jumped: the frame there keeps all of its pictures at once.
        for _ in 0..3 {
            assert!(cache.needs(sizes(&drawn), Some(20 * SIZE)).is_empty());
            for key in &drawn {
                if cache.get(key).is_none() {
                    cache.insert(*key, picture(&gpu), false);
                }
            }
            assert_eq!((there(&drawn), there(&coming)), (12, 8));
            assert!(coming[..8].iter().all(|k| cache.contains(k)));
        }
        // And asked for again, those that come get what is left.
        let others = cache.needs_ahead(sizes(&coming), Some(20 * SIZE));
        assert_eq!(others.len(), 12);
        for key in &coming {
            cache.insert(*key, picture(&gpu), false);
        }
        assert_eq!((there(&drawn), there(&coming)), (12, 8));
        // A picture of both counts once, and stays with the frame that is drawn.
        let both = [&drawn[..], &coming[..8]].concat();
        assert!(cache.needs(sizes(&both), Some(20 * SIZE)).is_empty());
        cache.needs_ahead([], Some(20 * SIZE));
        assert_eq!((there(&both), cache.stats().needed), (20, 20 * SIZE));
    }

    #[test]
    fn pictures_that_turn_out_small_make_room_for_the_others() {
        let Some(gpu) = bae_gpu::testing::shared_context() else {
            return;
        };
        // Twelve pictures, thought to be four times what they are, and room for four of
        // that size.
        let cache = FrameCache::new(4 * SIZE);
        let keys = (0..12).map(|source| FrameKey::new(source, &FrameRequest::new(0)));
        let decoded = |_| {
            cache.needs(keys.clone().map(|key| (key, 4 * SIZE)), Some(16 * SIZE));
            let gone: Vec<_> = keys
                .clone()
                .filter(|key| cache.get(key).is_none())
                .collect();
            gone.iter()
                .for_each(|key| cache.insert(*key, picture(&gpu), false));
            gone.len()
        };
        let decoded: Vec<_> = (0..5).map(decoded).collect();
        assert_eq!(decoded[0], 12);
        assert_eq!(decoded[4], 0, "{decoded:?}");
    }

    #[test]
    fn frames_decoded_ahead_stay_until_they_are_shown() {
        let Some(gpu) = bae_gpu::testing::shared_context() else {
            return;
        };
        let cache = FrameCache::new(6 * SIZE);
        let movie = |time| FrameKey::new(1, &FrameRequest::new(time));
        let still = FrameKey::new(2, &FrameRequest::new(0));
        cache.insert(still, picture(&gpu), false);
        // Two frames ahead of the one that shows, all along.
        for time in 0..3 {
            cache.insert(movie(time), picture(&gpu), true);
        }
        for time in 0..20 {
            cache.needs([(still, SIZE), (movie(time), SIZE)], Some(6 * SIZE));
            assert!(cache.get(&still).is_some());
            assert!(cache.get(&movie(time)).is_some(), "frame {time}");
            cache.insert(movie(time + 3), picture(&gpu), true);
        }
        // Another renderer's frame does not lose its pictures to this one's.
        std::thread::scope(|s| {
            s.spawn(|| cache.needs([(movie(20), SIZE)], Some(6 * SIZE)));
        });
        for time in 30..40 {
            cache.insert(movie(time), picture(&gpu), true);
        }
        assert!(cache.contains(&still) && cache.contains(&movie(20)));
    }

    #[test]
    fn source_ids_track_content() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.png");
        std::fs::write(&path, b"one").unwrap();
        let first = source_id_for(&path);
        assert_eq!(first, source_id_for(&path));
        std::fs::write(&path, b"three").unwrap();
        assert_ne!(first, source_id_for(&path));
    }
}
