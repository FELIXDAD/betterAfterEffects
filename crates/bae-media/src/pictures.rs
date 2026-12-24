//! Still pictures as they were decoded, in memory: a picture the graphics card has
//! no room for is uploaded again from here, without the file.
//!
//! They share the memory BAE may use (Preferences ▸ Memory & CPU) with the preview's
//! frames ([`crate::memory::preview_ram`]) and never take more than that leaves. What
//! is dearer to make again stays:
//!
//! - A picture the frame being drawn reads and the card has no room for: it would be
//!   decoded again for every further frame of the shot. It goes before the preview's
//!   frames, up to half of the memory.
//! - The preview's frames: each takes a whole frame's drawing.
//! - Every other picture: decoding it once, when its shot plays again.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread::ThreadId;
use std::time::Instant;

use parking_lot::Mutex;

use crate::cache::FrameKey;
use crate::cache::RESTED;
use crate::compact::Compact;

/// The card's memory is the system's: a copy of what is on the card would only take
/// more of it.
const SHARED: bool = cfg!(target_vendor = "apple");

struct Entry {
    picture: Arc<Compact>,
    /// [`FrameKey::variant`]: what was left out of it depends on what was asked for.
    variant: u64,
    used: u64,
}

/// What the frame a renderer draws reads and the card does not keep.
struct Need {
    by: ThreadId,
    at: Instant,
    sources: HashMap<u64, u64>,
}

#[derive(Default)]
struct Pictures {
    entries: HashMap<u64, Entry>,
    needs: Vec<Need>,
    clock: u64,
}

/// Bytes of all of them.
static BYTES: AtomicU64 = AtomicU64::new(0);
/// How many of those the preview's frames leave them.
static KEPT: AtomicU64 = AtomicU64::new(0);
static PICTURES: Mutex<Option<Pictures>> = Mutex::new(None);

/// Bytes held.
pub fn bytes() -> u64 {
    BYTES.load(Ordering::Acquire)
}

/// Bytes the preview's frames leave to them.
pub(crate) fn kept() -> u64 {
    KEPT.load(Ordering::Acquire)
}

fn size(picture: &Compact) -> u64 {
    picture.frame.data.len() as u64
}

impl Pictures {
    fn needed(&self) -> HashSet<u64> {
        let needs = self.needs.iter();
        needs.flat_map(|n| n.sources.keys().copied()).collect()
    }

    fn remove(&mut self, source: u64) {
        if let Some(entry) = self.entries.remove(&source) {
            BYTES.fetch_sub(size(&entry.picture), Ordering::AcqRel);
            free(entry.picture);
        }
    }

    /// Drops what is not needed, the least recently used first, and then, if `all` may
    /// go, what is, until they take `most` bytes.
    fn fit(&mut self, most: u64, all: bool) {
        if bytes() <= most {
            return;
        }
        let needed = self.needed();
        let mut order: Vec<_> = (self.entries.iter())
            .map(|(source, entry)| (needed.contains(source), entry.used, *source))
            .filter(|(needed, ..)| all || !needed)
            .collect();
        order.sort_unstable();
        for (.., source) in order {
            if bytes() <= most {
                return;
            }
            self.remove(source);
        }
    }
}

/// Gives the memory back on a thread of its own: that takes Windows milliseconds for a
/// 4K picture, and a renderer may be waiting.
fn free(picture: Arc<Compact>) {
    let free = std::thread::Builder::new().name("bae-picture-free".into());
    let _ = free.spawn(move || drop(picture));
}

/// The frame this thread draws next reads the still pictures `sources` (with their
/// bytes), which the card does not keep.
pub(crate) fn needs(sources: HashMap<u64, u64>) {
    let mut pictures = PICTURES.lock();
    if sources.is_empty() && pictures.as_ref().is_none_or(|p| p.needs.is_empty()) {
        return;
    }
    let pictures = pictures.get_or_insert_default();
    let (by, now) = (std::thread::current().id(), Instant::now());
    pictures
        .needs
        .retain(|need| need.by != by && now - need.at < RESTED);
    if !sources.is_empty() {
        pictures.needs.push(Need {
            by,
            at: now,
            sources,
        });
    }
    let all: HashMap<u64, u64> = (pictures.needs.iter())
        .flat_map(|need| need.sources.iter())
        // (One that is there may be smaller than was thought.)
        .map(|(s, b)| (*s, pictures.entries.get(s).map_or(*b, |e| size(&e.picture))))
        .collect();
    let kept = all.values().sum::<u64>().min(budget() / 2);
    KEPT.store(kept, Ordering::Release);
}

/// The picture of `key`, if it is there.
pub(crate) fn get(key: &FrameKey) -> Option<Arc<Compact>> {
    let mut pictures = PICTURES.lock();
    let pictures = pictures.as_mut()?;
    pictures.clock += 1;
    let clock = pictures.clock;
    let entry = pictures.entries.get_mut(&key.source)?;
    if entry.variant != key.variant {
        return None;
    }
    entry.used = clock;
    Some(entry.picture.clone())
}

/// Keeps the picture of `key` where there is room for it: the last way it was asked for.
pub(crate) fn keep(key: &FrameKey, picture: &Arc<Compact>) {
    let source = key.source;
    let mut pictures = PICTURES.lock();
    let pictures = pictures.get_or_insert_default();
    let needed = pictures.needed();
    let is_needed = needed.contains(&source);
    let there = pictures.entries.get(&source).map(|entry| entry.variant);
    if SHARED && !is_needed || there == Some(key.variant) {
        return;
    }
    pictures.remove(source);
    let more = size(picture);
    let ram = crate::memory::preview_ram();
    // What the preview's frames leave now; they leave more ([`kept`]) at their next one.
    let room = budget().saturating_sub(ram.bytes());
    let room = if is_needed { room.min(kept()) } else { room };
    if more > room {
        return;
    }
    // Not for others that are needed: they would only take turns.
    if is_needed {
        pictures.fit(room - more, false);
    }
    if bytes() + more > room {
        return;
    }
    pictures.clock += 1;
    let used = pictures.clock;
    BYTES.fetch_add(more, Ordering::AcqRel);
    let picture = picture.clone();
    let variant = key.variant;
    let entry = Entry {
        picture,
        variant,
        used,
    };
    pictures.entries.insert(source, entry);
}

/// `source` is gone, or another file now.
pub(crate) fn remove(source: u64) {
    if let Some(pictures) = PICTURES.lock().as_mut() {
        pictures.remove(source);
    }
}

/// The preview's frames took more, or there is less memory for all of them.
pub(crate) fn give_way() {
    let most = budget().saturating_sub(crate::memory::preview_ram().bytes());
    if bytes() > most
        && let Some(pictures) = PICTURES.lock().as_mut()
    {
        pictures.fit(most, true);
    }
}

/// The memory of the preview's frames and the pictures together; without a preview
/// (an export) half of what the system has to spare.
fn budget() -> u64 {
    use bae_platform::memory as system;
    match crate::memory::preview_ram().budget() {
        0 => {
            let reserve = system::reserve(system::total_bytes(), 0);
            let free = system::available_bytes().unwrap_or(0);
            (free + bytes()).saturating_sub(reserve) / 2
        }
        budget => budget,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{AlphaMode, ColorInfo, CpuFrame, FrameRequest, PixelAspect, PixelFormat};

    fn key(source: u64) -> FrameKey {
        FrameKey::new(source, &FrameRequest::new(0))
    }

    fn picture(bytes: usize) -> Arc<Compact> {
        let frame = CpuFrame {
            width: bytes as u32 / 4,
            height: 1,
            format: PixelFormat::Rgba8,
            data: vec![7; bytes],
            alpha: AlphaMode::Straight,
            color: ColorInfo::srgb(),
            pixel_aspect: PixelAspect::SQUARE,
        };
        Arc::new(Compact::of(frame, &FrameRequest::new(0)))
    }

    /// One test touches the process-wide state.
    #[test]
    fn pictures_and_the_previews_frames_share_one_budget() {
        const MIB: usize = 1 << 20;
        let mib = |n: u64| n << 20;
        let ram = crate::memory::preview_ram();
        let there = || {
            (0..9)
                .filter(|s| get(&key(*s)).is_some())
                .collect::<Vec<_>>()
        };
        let needed = |sources: std::ops::Range<u64>| needs(sources.map(|s| (s, mib(1))).collect());
        ram.set_budget(mib(8));
        // The preview filled the memory. A picture every frame needs gets room once the
        // preview made some, never before: all together stay within the budget.
        assert!(ram.try_add(mib(8)));
        needed(0..3);
        assert_eq!(kept(), mib(3));
        assert_eq!(ram.limit(ram.budget()), mib(5));
        keep(&key(0), &picture(MIB));
        assert_eq!(bytes(), 0);
        ram.remove(mib(3));
        for source in 0..3 {
            keep(&key(source), &picture(MIB));
        }
        assert_eq!((bytes(), there()), (mib(3), vec![0, 1, 2]));
        assert!(!ram.try_add(mib(1)));
        // At most half, and always the same ones.
        ram.remove(mib(5));
        needed(0..9);
        for source in (0..9).chain(0..9) {
            keep(&key(source), &picture(MIB));
        }
        assert_eq!((kept(), there()), (mib(4), vec![0, 1, 2, 3]));
        // The shot is over: they stay where nothing else wants the memory, and give way
        // to the preview's frames, those used last at the end.
        needed(0..0);
        assert_eq!(kept(), 0);
        assert!(get(&key(1)).is_some());
        // Asked for in another way it is not the one that is there.
        let other = FrameRequest {
            compact: true,
            ..FrameRequest::new(0)
        };
        assert!(get(&FrameKey::new(1, &other)).is_none());
        assert!(ram.try_add(mib(6)));
        assert_eq!((bytes(), there()), (mib(2), vec![1, 3]));
        ram.set_budget(mib(7));
        assert_eq!(bytes(), mib(1));
        // Their file changed.
        (0..9).for_each(remove);
        assert_eq!(bytes(), 0);
        ram.remove(mib(6));
        ram.set_budget(0);
    }
}
