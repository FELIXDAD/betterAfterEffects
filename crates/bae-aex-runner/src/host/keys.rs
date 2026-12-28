//! The keyframes of layers' own data that BAE sent: kept while BAE names them, and each
//! curve made once.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

use after_effects_sys as ae;
use bae_aex_host::ipc::{CompLayer, stream_numbers};
use bae_aex_host::keys::{KeySet, KeysHeld, StreamKeys, each};

const ORIENTATION: i32 = ae::AEGP_LayerStream_ORIENTATION as i32;

/// A layer's keyframes and what BAE's curves make of them.
#[derive(Debug, Default)]
pub(crate) struct Keyed {
    streams: Arc<[StreamKeys]>,
    curves: Vec<OnceLock<Option<bae_anim::Curve>>>,
}

impl Keyed {
    pub(crate) fn new(streams: Arc<[StreamKeys]>) -> Self {
        let curves = streams.iter().map(|_| OnceLock::new()).collect();
        Keyed { streams, curves }
    }

    /// The keyframes of layer stream `which`; `None` of one that has none.
    pub(crate) fn of(&self, which: i32) -> Option<&StreamKeys> {
        self.streams.iter().find(|s| s.which == which)
    }

    /// Layer stream `which` at layer second `t` as BAE evaluates it.
    pub(crate) fn at(&self, which: i32, t: f64) -> Option<[f64; 4]> {
        let i = self.streams.iter().position(|s| s.which == which)?;
        let curve = self.curves[i].get_or_init(|| {
            let s = &self.streams[i];
            let kind = match s.which {
                ORIENTATION => bae_anim::CurveKind::Turn,
                _ if s.spatial => bae_anim::CurveKind::Spatial,
                _ => bae_anim::CurveKind::PerDimension,
            };
            bae_anim::Curve::new(&s.keys.iter().cloned().collect(), kind)
        });
        let t = bae_model::Time::from_seconds(t);
        stream_numbers(&curve.as_ref()?.sample(t))
    }
}

#[derive(Default)]
struct Store {
    held: KeysHeld,
    sets: HashMap<u64, Arc<Keyed>>,
}

static STORE: Mutex<Option<Store>> = Mutex::new(None);

/// Keeps the keyframes a message about `layers` brings, as long as BAE counts on them.
pub fn receive_keys(layers: &mut [CompLayer]) {
    let mut store = STORE.lock().unwrap_or_else(PoisonError::into_inner);
    let store = store.get_or_insert_default();
    each(layers, &mut |set| {
        if let Some(streams) = set.streams.take() {
            store.sets.insert(set.id, Arc::new(Keyed::new(streams)));
        }
    });
    store.name(layers);
}

impl Store {
    /// A message about `layers`: the sets BAE has let go of go.
    fn name(&mut self, layers: &[CompLayer]) {
        for id in self.held.name(layers) {
            self.sets.remove(&id);
        }
    }
}

/// [`receive_keys`] of layers that were sent before.
pub(super) fn name(layers: &[CompLayer]) {
    let mut store = STORE.lock().unwrap_or_else(PoisonError::into_inner);
    store.get_or_insert_default().name(layers);
}

/// As if none had been sent.
pub(super) fn forget_all() {
    *STORE.lock().unwrap_or_else(PoisonError::into_inner) = None;
}

/// What `set` stands for.
pub(crate) fn keyed(set: &KeySet) -> Option<Arc<Keyed>> {
    if let Some(streams) = &set.streams {
        return Some(Arc::new(Keyed::new(streams.clone())));
    }
    let store = STORE.lock().unwrap_or_else(PoisonError::into_inner);
    store.as_ref()?.sets.get(&set.id).cloned()
}
