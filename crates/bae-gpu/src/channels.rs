//! Original footage samples and the metadata used by source-channel controls.
use crate::wgpu;
use std::{
    collections::BTreeMap,
    sync::{
        Arc, Mutex, OnceLock, Weak,
        atomic::{AtomicU64, Ordering},
    },
};

/// How a channel's samples are stored.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChannelKind {
    /// f32 bits in [`ChannelPlanes::words`].
    Float,
    /// Half bits in [`ChannelPlanes::halves`].
    Half,
    /// Unsigned integers in [`ChannelPlanes::words`].
    Uint,
}

/// One auxiliary channel (the beauty pass is the image itself, not a channel).
#[derive(Clone, Debug)]
pub struct Channel {
    pub name: String,
    pub kind: ChannelKind,
}

/// The rank-ordered ID/coverage planes of one Cryptomatte pass.
#[derive(Debug)]
pub struct CryptoLayer {
    pub name: String,
    /// Channel indices (into [`ChannelInfo::channels`]) per rank, -1 = none.
    pub ranks: Vec<[i32; 4]>,
    pub manifest: BTreeMap<u32, String>,
    /// First-ranked contribution at each source pixel, for synchronous viewport picks.
    pub dominant: OnceLock<Vec<u32>>,
}

#[derive(Debug)]
pub struct ChannelInfo {
    pub channels: Vec<Channel>,
    pub crypto: Vec<CryptoLayer>,
    pub size: [u32; 2],
}

impl ChannelInfo {
    pub fn pick(&self, layer: &CryptoLayer, xy: [i32; 2]) -> Option<u32> {
        let [x, y] = xy.map(|i| i as u32);
        (x < self.size[0] && y < self.size[1])
            .then(|| {
                layer
                    .dominant
                    .get()?
                    .get(y as usize * self.size[0] as usize + x as usize)
                    .copied()
            })
            .flatten()
            .filter(|&id| id != 0)
    }
    pub fn pick_bytes(&self) -> u64 {
        self.crypto
            .iter()
            .map(|l| l.dominant.get().map_or(0, Vec::len) as u64 * 4)
            .sum()
    }
    /// Prefer exact names before looking for a dot-qualified suffix.
    pub fn find(&self, names: &[&str]) -> Option<usize> {
        for name in names {
            if let Some(i) = self
                .channels
                .iter()
                .position(|c| c.name.eq_ignore_ascii_case(name))
            {
                return Some(i);
            }
        }
        for name in names {
            if let Some(i) = self.channels.iter().position(|c| {
                let Some(start) = c.name.len().checked_sub(name.len()) else {
                    return false;
                };
                c.name.get(..start).is_some_and(|s| s.ends_with('.'))
                    && c.name
                        .get(start..)
                        .is_some_and(|s| s.eq_ignore_ascii_case(name))
            }) {
                return Some(i);
            }
        }
        None
    }
}

/// The uploaded channel planes: `R32Uint` and `R16Uint` 2D arrays (at least
/// one 1×1 layer each, so both always bind).
#[derive(Debug)]
pub struct ChannelPlanes {
    pub words: wgpu::TextureView,
    pub halves: wgpu::TextureView,
    pub bytes: u64,
    /// Index in the bound texture array for each requested source channel.
    pub indices: BTreeMap<usize, i32>,
}

type Loader = Box<dyn Fn(&[usize]) -> Option<ChannelPlanes> + Send + Sync>;

/// The auxiliary channels of one decoded frame. Names (and Cryptomatte pick
/// tables) are known at decode; the planes are uploaded the first time an
/// effect asks for them, so footage without channel effects costs no extra
/// GPU memory.
pub struct FootageChannels {
    pub info: Arc<ChannelInfo>,
    planes: Mutex<Option<Arc<ChannelPlanes>>>,
    // Cache accounting must not wait for EXR file I/O under the planes lock.
    plane_bytes: AtomicU64,
    on_resize: Mutex<Vec<Weak<dyn Fn() + Send + Sync>>>,
    load: Loader,
}

impl std::fmt::Debug for FootageChannels {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FootageChannels")
            .field("info", &self.info)
            .field("loaded", &self.planes.lock().unwrap().is_some())
            .finish_non_exhaustive()
    }
}

impl FootageChannels {
    pub fn new(
        info: Arc<ChannelInfo>,
        load: impl Fn(&[usize]) -> Option<ChannelPlanes> + Send + Sync + 'static,
    ) -> Self {
        Self {
            info,
            planes: Mutex::new(None),
            plane_bytes: AtomicU64::new(0),
            on_resize: Mutex::default(),
            load: Box::new(load),
        }
    }

    /// A frame can be held under multiple cache keys. Dropping an entry
    /// ends its subscription without taking any channel locks.
    pub fn on_resize(&self, update: Weak<dyn Fn() + Send + Sync>) {
        let mut updates = self.on_resize.lock().unwrap();
        updates.retain(|u| u.strong_count() != 0);
        updates.push(update);
    }

    /// Reuse the current allocation while it contains every requested channel.
    pub fn planes(&self, indices: &[usize]) -> Option<Arc<ChannelPlanes>> {
        let mut cached = self.planes.lock().unwrap();
        if let Some(planes) = cached.as_ref()
            && indices.iter().all(|i| planes.indices.contains_key(i))
        {
            return Some(planes.clone());
        }
        // Keep previously requested planes when consecutive effects use different passes.
        let mut required = indices.to_vec();
        if let Some(planes) = cached.as_ref() {
            required.extend(planes.indices.keys().copied());
        }
        let before = self.byte_size();
        let loaded = (self.load)(&required).map(Arc::new);
        if let Some(planes) = &loaded {
            *cached = Some(planes.clone());
            self.plane_bytes.store(planes.bytes, Ordering::Release);
        }
        // Even a failed upload may have populated a Cryptomatte pick table.
        let changed = self.byte_size() != before;
        drop(cached);
        if changed {
            // Never call into a cache while holding a channel lock.
            let updates = self.on_resize.lock().unwrap().clone();
            for update in updates.iter().filter_map(Weak::upgrade) {
                update();
            }
        }
        loaded
    }

    pub fn byte_size(&self) -> u64 {
        self.plane_bytes.load(Ordering::Acquire) + self.info.pick_bytes()
    }
}
