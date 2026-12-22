//! Layer pixels for the `sampleImage` expression method.
//!
//! Expressions run before anything is rendered, so pixels reach them through
//! this cache. A miss records a request and reads as transparent black; the
//! renderer that shares the cache renders the sampled layer, reads the sample
//! area back without waiting for the GPU, and fills the value in; the next
//! evaluation finds it. Callers that show frames hold a frame back while
//! [`ImageSamples::is_waiting`] (the preview keeps the previous image, export
//! waits), so a frame with a missing sample is never shown.
//!
//! An expression whose samples depend on each other (a search for a layer's
//! visible edges) would take a render and a read-back for each. A layer asked
//! for again after its first samples arrived is therefore read back whole
//! ([`SampleRequests::whole`]), and the image ([`LayerPixels`]) answers every
//! later sample of it at once.

use std::sync::{Arc, Mutex, MutexGuard};

use bae_model::{PrimPath, Time};
use rustc_hash::{FxHashMap, FxHashSet};

/// Sample areas are kept in 1/1024 layer pixel.
const AREA_UNIT: f64 = 1024.0;

/// Finished samples kept before the oldest are dropped.
const MAX_SAMPLES: usize = 1 << 16;

/// Whole layer images kept, in bytes; the oldest go first.
const MAX_IMAGE_BYTES: usize = 256 << 20;

/// Layers remembered as asked for before the memory starts over.
const MAX_ASKED: usize = 1 << 12;

/// Rounds of rendering and reading back per value or frame before its samples
/// are taken as they are. A round is needed for every layer whose samples
/// depend on another's, and for sampled layers whose own pixels come from
/// samples; without open requests none is spent.
pub const SAMPLE_ROUNDS: usize = 64;

/// One `sampleImage` call: which layer, when, and where.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct SampleKey {
    /// The comp the sampled layer is in.
    pub comp: PrimPath,
    /// The sampled layer.
    pub layer: PrimPath,
    /// Comp time of the sample.
    pub time: Time,
    /// `[left, top, right, bottom]`, in units of 1/1024 pixel: in layer pixels,
    /// in comp pixels for a layer AE rasterizes after its transform (text,
    /// shapes, a collapsed pre-comp).
    area: [i64; 4],
    /// With the layer's masks and effects (`postEffect`), or its source alone.
    pub post_effect: bool,
}

impl SampleKey {
    /// The area `center ± radius` in layer pixels (a layer pixel `(x, y)`
    /// covers `[x, x + 1) × [y, y + 1)`).
    pub fn new(
        comp: PrimPath,
        layer: PrimPath,
        time: Time,
        center: [f64; 2],
        radius: [f64; 2],
        post_effect: bool,
    ) -> Self {
        let unit = |v: f64| (v * AREA_UNIT).round() as i64;
        let [rx, ry] = radius.map(f64::abs);
        Self {
            comp,
            layer,
            time,
            area: [
                unit(center[0] - rx),
                unit(center[1] - ry),
                unit(center[0] + rx),
                unit(center[1] + ry),
            ],
            post_effect,
        }
    }

    /// `[left, top, right, bottom]` in layer pixels.
    pub fn area(&self) -> [f64; 4] {
        self.area.map(|v| v as f64 / AREA_UNIT)
    }
}

/// What a sample reads: a [`SampleKey`] without its area.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct SampleSource {
    comp: PrimPath,
    layer: PrimPath,
    time: Time,
    post_effect: bool,
}

impl SampleKey {
    /// The layer's image the sample is part of.
    pub fn source(&self) -> SampleSource {
        SampleSource {
            comp: self.comp.clone(),
            layer: self.layer.clone(),
            time: self.time,
            post_effect: self.post_effect,
        }
    }
}

/// A layer's image, read back whole.
pub trait LayerPixels: Send + Sync + std::fmt::Debug {
    /// The straight RGBA average over `[left, top, right, bottom]` in layer
    /// pixels, transparent outside the image.
    fn average(&self, area: [f64; 4]) -> [f32; 4];
    /// The memory it takes.
    fn bytes(&self) -> usize;
}

#[derive(Debug)]
enum State {
    /// Asked for by an expression; no renderer has taken it yet.
    Requested,
    /// A renderer is reading it back.
    Taken,
    /// Straight RGBA.
    Done([f32; 4]),
}

#[derive(Debug, Default)]
struct Inner {
    states: FxHashMap<SampleKey, State>,
    requested: Vec<SampleKey>,
    /// The layers samples were requested of before.
    asked: FxHashSet<SampleSource>,
    /// Layers read back whole, oldest first.
    images: Vec<(SampleSource, Arc<dyn LayerPixels>)>,
    /// Bumped by [`ImageSamples::clear`]: results of older requests are dropped.
    generation: u64,
}

/// Requests taken by a renderer ([`ImageSamples::take_requests`]).
#[derive(Debug, Default)]
pub struct SampleRequests {
    /// Pass back to [`ImageSamples::fulfil`].
    pub generation: u64,
    /// The samples to read.
    pub keys: Vec<SampleKey>,
    whole: FxHashSet<SampleSource>,
}

impl SampleRequests {
    /// Whether `source` was sampled before, so that more samples of it are
    /// likely to follow: read it back whole ([`ImageSamples::store_image`]).
    pub fn whole(&self, source: &SampleSource) -> bool {
        self.whole.contains(source)
    }
}

/// The sample cache shared by an evaluator and the renderer that serves it.
#[derive(Debug, Default)]
pub struct ImageSamples {
    inner: Mutex<Inner>,
}

impl ImageSamples {
    pub fn new() -> Self {
        Self::default()
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap()
    }

    /// The straight RGBA of `key`, or `None` after recording a request for it.
    pub fn get(&self, key: &SampleKey) -> Option<[f32; 4]> {
        let (image, generation) = {
            let mut inner = self.lock();
            match inner.states.get(key) {
                Some(State::Done(v)) => return Some(*v),
                Some(_) => return None,
                None => {}
            }
            let source = key.source();
            match inner.images.iter().find(|(s, _)| *s == source) {
                Some((_, image)) => (image.clone(), inner.generation),
                None => {
                    inner.states.insert(key.clone(), State::Requested);
                    inner.requested.push(key.clone());
                    return None;
                }
            }
        };
        let rgba = image.average(key.area());
        self.fulfil(generation, key.clone(), rgba);
        Some(rgba)
    }

    /// Requests no renderer has taken yet; they count as waiting until
    /// [`ImageSamples::fulfil`]led.
    pub fn take_requests(&self) -> SampleRequests {
        let mut inner = self.lock();
        let keys = std::mem::take(&mut inner.requested);
        let sources: FxHashSet<SampleSource> = keys.iter().map(SampleKey::source).collect();
        for key in &keys {
            inner.states.insert(key.clone(), State::Taken);
        }
        let whole = sources.intersection(&inner.asked).cloned().collect();
        if inner.asked.len() >= MAX_ASKED {
            inner.asked.clear();
        }
        inner.asked.extend(sources);
        SampleRequests {
            generation: inner.generation,
            keys,
            whole,
        }
    }

    /// Keeps `image`, the whole of `source` (ignored when the cache was
    /// cleared since the request was taken): samples of it need no request.
    pub fn store_image(&self, generation: u64, source: SampleSource, image: Arc<dyn LayerPixels>) {
        let mut inner = self.lock();
        if inner.generation != generation {
            return;
        }
        inner.images.retain(|(s, _)| *s != source);
        inner.images.push((source, image));
        let mut bytes: usize = inner.images.iter().map(|(_, i)| i.bytes()).sum();
        while bytes > MAX_IMAGE_BYTES && inner.images.len() > 1 {
            bytes -= inner.images.remove(0).1.bytes();
        }
    }

    /// Stores the straight RGBA of a taken request (ignored when the cache was
    /// cleared since it was taken).
    pub fn fulfil(&self, generation: u64, key: SampleKey, rgba: [f32; 4]) {
        let mut inner = self.lock();
        if inner.generation != generation {
            return;
        }
        if inner.states.len() >= MAX_SAMPLES {
            inner.states.retain(|_, s| !matches!(s, State::Done(_)));
        }
        inner.states.insert(key, State::Done(rgba));
    }

    /// Whether an expression sampled `layer`.
    pub fn reads(&self, layer: &PrimPath) -> bool {
        let inner = self.lock();
        inner.asked.iter().any(|s| s.layer == *layer)
            || inner.requested.iter().any(|k| k.layer == *layer)
    }

    /// Whether any request is still without a value (taken or not).
    pub fn is_waiting(&self) -> bool {
        self.lock()
            .states
            .values()
            .any(|s| !matches!(s, State::Done(_)))
    }

    /// Whether some request has not been taken by a renderer yet.
    pub fn has_requests(&self) -> bool {
        !self.lock().requested.is_empty()
    }

    /// Forgets every sample (the project changed, so pixels may have too).
    pub fn clear(&self) {
        let mut inner = self.lock();
        inner.states.clear();
        inner.requested.clear();
        inner.asked.clear();
        inner.images.clear();
        inner.generation += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(x: f64) -> SampleKey {
        SampleKey::new(
            PrimPath::new("/comps/c").unwrap(),
            PrimPath::new("/comps/c/layers/l").unwrap(),
            Time::ZERO,
            [x, 20.0],
            [0.5, 0.5],
            true,
        )
    }

    #[test]
    fn miss_request_fulfil_hit() {
        let s = ImageSamples::new();
        assert_eq!(key(10.0).area(), [9.5, 19.5, 10.5, 20.5]);
        assert_eq!(s.get(&key(10.0)), None);
        assert_eq!(s.get(&key(10.0)), None, "asked once");
        assert!(s.is_waiting() && s.has_requests());
        let taken = s.take_requests();
        assert_eq!(taken.keys, vec![key(10.0)]);
        assert!(s.is_waiting() && !s.has_requests());
        s.fulfil(taken.generation, key(10.0), [1.0, 0.0, 0.0, 1.0]);
        assert_eq!(s.get(&key(10.0)), Some([1.0, 0.0, 0.0, 1.0]));
        assert!(!s.is_waiting());
    }

    /// Everything left of `edge` is opaque.
    #[derive(Debug)]
    struct Half(f64);

    impl LayerPixels for Half {
        fn average(&self, [l, _, r, _]: [f64; 4]) -> [f32; 4] {
            let covered = (self.0.min(r) - l).max(0.0) / (r - l);
            [0.0, 0.0, 0.0, covered as f32]
        }
        fn bytes(&self) -> usize {
            0
        }
    }

    #[test]
    fn a_layer_asked_for_again_is_read_whole_and_answers_at_once() {
        let s = ImageSamples::new();
        s.get(&key(10.0));
        let first = s.take_requests();
        assert!(!first.whole(&key(10.0).source()));
        s.fulfil(first.generation, key(10.0), [0.0; 4]);
        s.get(&key(20.0));
        let second = s.take_requests();
        assert!(second.whole(&key(20.0).source()));
        s.store_image(second.generation, key(20.0).source(), Arc::new(Half(30.0)));
        s.fulfil(second.generation, key(20.0), [0.0, 0.0, 0.0, 1.0]);
        // Any other place in it, without a request.
        assert_eq!(s.get(&key(30.0)), Some([0.0, 0.0, 0.0, 0.5]));
        assert_eq!(s.get(&key(40.0)), Some([0.0; 4]));
        assert!(!s.has_requests() && !s.is_waiting());
        s.clear();
        assert_eq!(s.get(&key(30.0)), None);
        assert!(!s.take_requests().whole(&key(30.0).source()));
    }

    #[test]
    fn clear_drops_results_of_older_requests() {
        let s = ImageSamples::new();
        s.get(&key(1.0));
        let taken = s.take_requests();
        s.clear();
        s.fulfil(taken.generation, key(1.0), [1.0; 4]);
        assert_eq!(s.get(&key(1.0)), None);
        assert!(s.has_requests());
    }
}
