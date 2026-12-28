//! Layered preview cache: what graph nodes rendered (a layer after its masks
//! and effects, a nested comp, a track matte, a whole composite), kept on the
//! GPU across frames and edits and found again by content.
//!
//! A node's content key covers everything its pixels are made from: its own
//! inputs (evaluated parameters, transform, opacity, blend mode, source
//! identity and time, region and resolution) and the content keys of the
//! nodes it reads, so a key changes exactly when the pixels do. Editing one
//! layer changes the keys of that layer's nodes and of the composites that
//! draw it; every other layer is found in the cache and the frame is only
//! composited again. An edit that draws nothing new (an empty layer, a layer
//! at 0 % opacity, off screen or switched off) adds no draw, so the composite
//! keeps its key and the frame is not rendered at all. Track mattes,
//! adjustment layers, parenting, expressions and pre-comps reach only the
//! nodes that read them, through these keys.
//!
//! One cache serves every renderer on a GPU (viewers, playback, live drags,
//! idle caching). Its textures count against the budget of all rendered
//! frames (`bae_media::memory::rendered`), take at most [`LAYER_SHARE`] of it,
//! shrink with it under GPU memory pressure, and the least recently used go
//! first. Nothing is copied back to system memory: a dropped layer is drawn
//! again when needed (the finished frames keep their RAM preview cache).
//!
//! An image something could overwrite instead of copying is kept only when
//! the frame before drew the same one: a composite an effect writes into
//! ([`crate::EncodeContext::writable_effect_layer`], the backdrop of a layer
//! style), or an image a composite draws onto because its first op only
//! copies it. In playback such an image changes every frame and would never
//! be found, while an edit above it draws it again once and then finds it
//! here.

use std::hash::{Hash, Hasher};
use std::sync::{Arc, Weak};

use bae_gpu::GpuContext;
use parking_lot::Mutex;
use rustc_hash::{FxHashMap, FxHashSet, FxHasher};

use crate::GpuImage;
use crate::graph::{MixCoverage, NodeKind, RenderGraph};

/// Share of the rendered-frame budget the layer cache may hold (the rest is
/// left to the frame caches of viewers and playback).
pub const LAYER_SHARE: f64 = 0.75;

/// Content key of every node of `graph` (by node index), `None` where the
/// pixels depend on something the key does not cover (3D model and lighting
/// passes) and for whatever reads such a node.
/// `salt` covers what is the same for the whole graph (working format, bit
/// depth, blending gamma, request). An effect drawn only where something of it
/// shows has the key of all of its picture, and so has what reads it: they
/// show the same ([`image_keys`]).
pub(crate) fn content_keys(graph: &RenderGraph, salt: u64) -> Vec<Option<u64>> {
    let mut keys: Vec<Option<u64>> = Vec::with_capacity(graph.nodes.len());
    for (index, node) in graph.nodes.iter().enumerate() {
        let key = || -> Option<u64> {
            let mut h = FxHasher::default();
            salt.hash(&mut h);
            let id = crate::graph::NodeId(index as u32);
            graph.uncut.get(&id).unwrap_or(&node.rect).hash(&mut h);
            node.pixel_scale.to_bits().hash(&mut h);
            match &node.kind {
                // The builder's keys of these cover all they are made of.
                NodeKind::Source(_) | NodeKind::Mask(_) => {
                    (node.kind.name(), node.key).hash(&mut h);
                }
                NodeKind::Fill(fill) => {
                    "fill".hash(&mut h);
                    fill.color.map(f32::to_bits).hash(&mut h);
                    rect_bits(&fill.rect).hash(&mut h);
                }
                NodeKind::Effect(_) | NodeKind::Mix(_) => {
                    // Their own settings, not the builder's key: that one
                    // has the builder's keys of what they read in it,
                    // which can change while the pixels stay the same.
                    match &node.kind {
                        NodeKind::Effect(e) => ("effect", e.settings).hash(&mut h),
                        NodeKind::Mix(m) => {
                            let weight = match m.coverage {
                                MixCoverage::Alpha(_) => None,
                                MixCoverage::Weight(w) => Some(w.to_bits()),
                            };
                            ("mix", weight, m.alpha.is_some()).hash(&mut h);
                        }
                        _ => unreachable!(),
                    }
                    let mut complete = true;
                    let add = |id: crate::graph::NodeId| match keys[id.index()] {
                        Some(k) => k.hash(&mut h),
                        None => complete = false,
                    };
                    match &node.kind {
                        NodeKind::Effect(e) => e.for_each_pixel_input(add),
                        kind => kind.for_each_input(add),
                    }
                    if !complete {
                        return None;
                    }
                }
                NodeKind::Composite(c) => {
                    "composite".hash(&mut h);
                    c.clamp.hash(&mut h);
                    for op in &c.ops {
                        op.hash_draw(|id| keys[id.index()], &mut h)?;
                    }
                }
                NodeKind::DepthBlur(_)
                | NodeKind::Mesh(_)
                | NodeKind::Sky(_)
                | NodeKind::ShadowMap(_) => return None,
            }
            Some(h.finish())
        };
        let key = key();
        keys.push(key);
    }
    keys
}

/// The keys of the nodes' images, of their content keys: of an effect that is drawn in
/// part, that part.
pub(crate) fn image_keys(graph: &RenderGraph, content: &[Option<u64>]) -> Vec<Option<u64>> {
    let mut keys = content.to_vec();
    for id in graph.uncut.keys() {
        if let Some(key) = &mut keys[id.index()] {
            let mut h = FxHasher::default();
            (*key, graph.nodes[id.index()].rect).hash(&mut h);
            *key = h.finish();
        }
    }
    keys
}

/// What the layers of the frames before looked like, for a renderer that keeps their
/// pictures: one that stays the same while what shows of it moves (behind a matte, under
/// an adjustment layer's mask) is drawn whole, once; one that changes only where it shows.
#[derive(Debug, Default)]
pub(crate) struct Stills {
    frame: u64,
    layers: FxHashMap<bae_model::PrimPath, Still>,
}

#[derive(Debug)]
struct Still {
    frame: u64,
    content: u64,
    shown: crate::IRect,
    whole: bool,
}

impl Stills {
    /// The next frame is planned.
    pub fn next_frame(&mut self) {
        self.frame += 1;
        if self.frame.is_multiple_of(256) {
            let long_ago = self.frame - 256;
            self.layers.retain(|_, l| l.frame > long_ago);
        }
    }

    /// [`crate::graph::SourceResolver::is_still`].
    pub fn is_still(
        &mut self,
        layer: &bae_model::PrimPath,
        content: u64,
        shown: crate::IRect,
    ) -> bool {
        let frame = self.frame;
        let whole = match self.layers.get(layer) {
            // (Seen twice in one frame: as before.)
            Some(l) if l.frame == frame => return l.whole,
            Some(l) => l.content == content && (l.whole || l.shown != shown),
            None => false,
        };
        let now = Still {
            frame,
            content,
            shown,
            whole,
        };
        self.layers.insert(layer.clone(), now);
        whole
    }
}

fn rect_bits(r: &crate::geom::Rect) -> [u64; 4] {
    [r.x0, r.y0, r.x1, r.y1].map(f64::to_bits)
}

/// Whether the cache keeps what a node of this kind rendered: layers after
/// their effects, composites (nested comps, mattes, the frame itself) and
/// adjustment mixes. Sources keep their own caches (decoded footage,
/// rasterized vectors), solids and masks are cheap to draw again.
pub(crate) fn keeps(kind: &NodeKind) -> bool {
    matches!(
        kind,
        NodeKind::Effect(_) | NodeKind::Composite(_) | NodeKind::Mix(_)
    )
}

/// The images, by their keys, that effects of `graph` read of other times, and what those
/// effects get at this one: the frames that come next read them again. An effect that starts
/// the next two frames ahead ([`crate::Effect::starts_ahead`]) has what is below it drawn at
/// three times, and so had the next frame, two of which are the same: a plug-in's below it
/// rendered every frame three times.
pub(crate) fn read_again(graph: &RenderGraph, keys: &[Option<u64>]) -> FxHashSet<u64> {
    let mut again = FxHashSet::default();
    for node in &graph.nodes {
        let NodeKind::Effect(effect) = &node.kind else {
            continue;
        };
        let now = effect.frame.comp_time;
        let others = effect.layers.iter().filter(|(dep, _)| dep.time != now);
        let mut read: Vec<_> = others.map(|(_, id)| *id).collect();
        if !read.is_empty() {
            read.push(effect.input);
        }
        again.extend(read.iter().filter_map(|id| keys[id.index()]));
    }
    again
}

/// Statistics of a [`LayerCache`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LayerCacheStats {
    /// Images stored.
    pub entries: usize,
    /// Bytes stored.
    pub bytes: u64,
    /// Lookups that found an image.
    pub hits: u64,
    /// Lookups that did not.
    pub misses: u64,
    /// Images dropped to stay within the budget.
    pub evicted: u64,
}

struct Entry {
    image: GpuImage,
    bytes: u64,
    last_used: u64,
}

#[derive(Default)]
struct Inner {
    entries: FxHashMap<u64, Entry>,
    clock: u64,
    stats: LayerCacheStats,
    /// Bytes counted in the shared budget.
    #[cfg_attr(not(feature = "media"), allow(dead_code))]
    counted: u64,
    /// A cache of its own ([`LayerCache::private`]): its byte limit, outside
    /// the shared budget.
    own: Option<u64>,
}

/// The layered cache of one GPU (see the module docs). Clones share it.
#[derive(Clone)]
pub struct LayerCache(Arc<Mutex<Inner>>);

impl std::fmt::Debug for LayerCache {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("LayerCache").field(&self.stats()).finish()
    }
}

impl LayerCache {
    /// The cache every renderer on `gpu` shares (made with the first, gone
    /// with the last).
    pub fn shared(gpu: &Arc<GpuContext>) -> Self {
        type Shared = (Weak<GpuContext>, Weak<Mutex<Inner>>);
        static SHARED: Mutex<Vec<Shared>> = Mutex::new(Vec::new());
        let mut shared = SHARED.lock();
        shared.retain(|(ctx, cache)| ctx.strong_count() > 0 && cache.strong_count() > 0);
        if let Some(cache) = shared
            .iter()
            .find(|(ctx, _)| std::ptr::eq(ctx.as_ptr(), Arc::as_ptr(gpu)))
            .and_then(|(_, cache)| cache.upgrade())
        {
            return Self(cache);
        }
        let cache = Arc::new(Mutex::new(Inner::default()));
        shared.push((Arc::downgrade(gpu), Arc::downgrade(&cache)));
        Self(cache)
    }

    /// A cache of its own holding up to `bytes`, outside the budget the
    /// GPU's caches share: what one renderer keeps whatever the others do
    /// (tests that count its hits).
    pub fn private(bytes: u64) -> Self {
        let mut inner = Inner::default();
        inner.own = Some(bytes);
        Self(Arc::new(Mutex::new(inner)))
    }

    /// The bytes it may hold now.
    pub(crate) fn capacity(&self) -> u64 {
        self.0.lock().own.unwrap_or_else(capacity)
    }

    /// The image stored under `key`.
    pub fn get(&self, key: u64) -> Option<GpuImage> {
        let mut inner = self.0.lock();
        inner.clock += 1;
        let clock = inner.clock;
        match inner.entries.get_mut(&key) {
            Some(entry) => {
                entry.last_used = clock;
                let image = entry.image.clone();
                inner.stats.hits += 1;
                Some(image)
            }
            None => {
                inner.stats.misses += 1;
                None
            }
        }
    }

    /// Whether an image is stored under `key` (no statistics, no LRU touch).
    pub fn contains(&self, key: u64) -> bool {
        self.0.lock().entries.contains_key(&key)
    }

    /// Stores `images` (rendered and submitted), dropping the least recently
    /// used to make room. An image that does not fit is not kept.
    pub fn insert(&self, images: impl IntoIterator<Item = (u64, GpuImage)>) {
        let mut inner = self.0.lock();
        let capacity = inner.own.unwrap_or_else(capacity);
        for (key, image) in images {
            let bytes = image.byte_size();
            inner.clock += 1;
            let clock = inner.clock;
            if let Some(entry) = inner.entries.get_mut(&key) {
                entry.last_used = clock;
                continue;
            }
            if bytes > capacity {
                continue;
            }
            while inner.stats.bytes + bytes > capacity && inner.evict_one() {}
            if !inner.reserve(bytes) {
                continue;
            }
            inner.stats.bytes += bytes;
            inner.entries.insert(
                key,
                Entry {
                    image,
                    bytes,
                    last_used: clock,
                },
            );
        }
        inner.stats.entries = inner.entries.len();
    }

    /// Drops the least recently used until `bytes` more fit: a frame's new
    /// images wait for its submission, and the cache with them stays within
    /// its share.
    pub(crate) fn make_room(&self, bytes: u64) {
        let mut inner = self.0.lock();
        let capacity = inner.own.unwrap_or_else(capacity);
        while inner.stats.bytes + bytes > capacity && inner.evict_one() {}
        inner.stats.entries = inner.entries.len();
    }

    /// Drops the least recently used down to the current budget (after GPU
    /// memory pressure changed it).
    pub fn fit(&self) {
        let mut inner = self.0.lock();
        let capacity = inner.own.unwrap_or_else(capacity);
        while inner.stats.bytes > capacity && inner.evict_one() {}
        inner.stats.entries = inner.entries.len();
    }

    /// Drops everything (effects or sources changed what keys mean).
    pub fn clear(&self) {
        let mut inner = self.0.lock();
        inner.entries.clear();
        inner.stats.bytes = 0;
        inner.stats.entries = 0;
        inner.account();
    }

    /// Statistics.
    pub fn stats(&self) -> LayerCacheStats {
        self.0.lock().stats
    }
}

/// The bytes the layer cache may hold now.
pub(crate) fn capacity() -> u64 {
    #[cfg(feature = "media")]
    {
        let shared = bae_media::memory::rendered();
        (shared.limit(shared.budget()) as f64 * LAYER_SHARE) as u64
    }
    #[cfg(not(feature = "media"))]
    {
        (crate::RendererConfig::default().frame_cache_bytes as f64 * LAYER_SHARE) as u64
    }
}

impl Inner {
    /// Drops the least recently used image; `false` when empty.
    fn evict_one(&mut self) -> bool {
        let Some((&key, _)) = self.entries.iter().min_by_key(|(_, e)| e.last_used) else {
            return false;
        };
        let entry = self.entries.remove(&key).expect("found");
        self.stats.bytes -= entry.bytes;
        self.stats.evicted += 1;
        self.account();
        true
    }

    /// Claims `bytes` in the shared budget, dropping the least recently used
    /// while the other caches leave too little; `false` when they cannot fit.
    #[cfg_attr(not(feature = "media"), allow(clippy::needless_pass_by_ref_mut))]
    fn reserve(&mut self, bytes: u64) -> bool {
        #[cfg(feature = "media")]
        if self.own.is_none() {
            let shared = bae_media::memory::rendered();
            while !shared.try_add(bytes) {
                if !self.evict_one() {
                    return false;
                }
            }
            self.counted += bytes;
        }
        #[cfg(not(feature = "media"))]
        let _ = bytes;
        true
    }

    /// Gives back to the shared budget what is no longer stored.
    #[cfg_attr(not(feature = "media"), allow(clippy::needless_pass_by_ref_mut))]
    fn account(&mut self) {
        #[cfg(feature = "media")]
        if self.own.is_none() && self.counted > self.stats.bytes {
            bae_media::memory::rendered().remove(self.counted - self.stats.bytes);
            self.counted = self.stats.bytes;
        }
    }
}

impl Drop for Inner {
    fn drop(&mut self) {
        self.stats.bytes = 0;
        self.account();
    }
}

/// The layered cache and the content keys of a graph's nodes, for one frame.
pub(crate) struct LayerLookup<'a> {
    pub cache: &'a LayerCache,
    /// [`image_keys`].
    pub keys: &'a [Option<u64>],
    /// Keep the frame itself too (not when a frame cache keeps it).
    pub keep_output: bool,
    /// Keep only these keys (a batch renderer: what the frame before drew), and those of
    /// `again`.
    pub only: Option<&'a rustc_hash::FxHashSet<u64>>,
    /// [`read_again`].
    pub again: &'a rustc_hash::FxHashSet<u64>,
    /// Composites the frame before left to an effect to overwrite instead of
    /// keeping them ([`crate::EncodeContext::writable_effect_layer`]): drawn
    /// the same again, they are kept (and the effect copies them).
    pub overwritten_before: &'a rustc_hash::FxHashSet<u64>,
}

impl LayerLookup<'_> {
    /// Whether the frame's image under `key` goes into the cache.
    pub(crate) fn keeps(&self, key: u64) -> bool {
        self.only.is_none_or(|only| only.contains(&key)) || self.again.contains(&key)
    }

    /// Finds the nodes the frame needs in the cache, from the output down: a
    /// node found there is not drawn, nor is anything only it reads
    /// (`needed` is cleared for those). Returns the images found, by node.
    pub(crate) fn find(&self, graph: &RenderGraph, needed: &mut [bool]) -> Vec<Option<GpuImage>> {
        let n = graph.nodes.len();
        let mut hits = vec![None; n];
        let mut live = vec![false; n];
        live[graph.output.index()] = true;
        for index in (0..n).rev() {
            let node = &graph.nodes[index];
            // Kinds also read in other ways than as inputs always run.
            let prunable = matches!(
                node.kind,
                NodeKind::Source(_)
                    | NodeKind::Fill(_)
                    | NodeKind::Effect(_)
                    | NodeKind::Composite(_)
                    | NodeKind::Mask(_)
                    | NodeKind::Mix(_)
            );
            if !needed[index] || (prunable && !live[index]) {
                continue;
            }
            live[index] = true;
            if keeps(&node.kind)
                && let Some(key) = self.keys[index]
                && let Some(image) = self.cache.get(key)
            {
                hits[index] = Some(image);
                continue;
            }
            node.kind.for_each_input(|id| live[id.index()] = true);
        }
        for (need, live) in needed.iter_mut().zip(live) {
            *need &= live;
        }
        hits
    }
}
