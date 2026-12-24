//! A plug-in that takes ever more memory is stopped before the whole computer stands
//! still: macOS ends the user's session then, with everything in it that was not saved.
//!
//! While a runner works on something its memory is looked at every [`EVERY`], by the
//! thread that waits for it: what answers sooner is never looked at.

use std::process::Child;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use bae_platform::memory::{Pressure, pressure, reclaimable_bytes, reserve, total_bytes};
use bae_platform::process;

/// How often a working runner's memory is looked at.
pub(crate) const EVERY: Duration = Duration::from_millis(250);
/// How often what it has of the graphics memory is, where that is asked apart (a few ms).
const GRAPHICS_EVERY: Duration = Duration::from_secs(1);
/// How long the computer is short of memory before a runner is stopped for that, and how
/// long while runners that do nothing are stopped first.
const SHORT_FOR: Duration = Duration::from_secs(1);
const SHORT_FOR_OTHERS: Duration = Duration::from_secs(3);

/// Fewer bytes a runner is never stopped for while others use the memory up: the most any
/// plug-in took for a 4K frame with its own values was 2.3 GB (of 22 that need much: Deep
/// Glow 2 in 32 bits; the next one 1.5).
const LARGE: u64 = 3 << 30;

/// Environment variable with the most a runner may hold, in MB, for measurements.
pub const MOST_ENV: &str = "BAE_AEX_MEMORY";
/// [`limit_to`].
static MOST: AtomicU64 = AtomicU64::new(0);
/// [`make_room_with`].
static MAKE_ROOM: OnceLock<fn() -> bool> = OnceLock::new();
/// The runners that work: what each held when last looked at.
static WORKING: Mutex<Vec<(u32, u64, Instant)>> = Mutex::new(Vec::new());

/// The most a runner may hold from now on, for tests.
#[cfg(any(test, feature = "testing"))]
pub fn limit_to(bytes: u64) {
    MOST.store(bytes, Ordering::Relaxed);
}

/// `make_room` stops runners that hold memory and do nothing, without waiting, and says
/// whether there were any: it is asked before one that works is stopped for want of memory.
pub fn make_room_with(make_room: fn() -> bool) {
    let _ = MAKE_ROOM.set(make_room);
}

/// Whether a runner whose memory reached `bytes` is not to go on: seven tenths of the
/// computer's.
pub fn too_much(bytes: u64) -> bool {
    most().is_some_and(|most| bytes > most)
}

fn most() -> Option<u64> {
    static SET: OnceLock<Option<u64>> = OnceLock::new();
    let set = SET.get_or_init(|| {
        let set: u64 = std::env::var(MOST_ENV).ok()?.parse().ok()?;
        Some(set << 20)
    });
    match MOST.load(Ordering::Relaxed) {
        0 => set.or_else(|| Some(total_bytes()? / 10 * 7)),
        most => Some(most),
    }
}

/// `bytes` as the user reads it.
pub fn gigabytes(bytes: u64) -> String {
    format!("{:.1} GB", bytes as f64 / f64::from(1 << 30))
}

/// Whether the computer has next to no memory left. BAE's own frames in memory leave more
/// than that free, and give way before it comes to this.
fn short() -> bool {
    let (free, reserve) = (reclaimable_bytes(), reserve(total_bytes(), 0));
    pressure(free, reserve) == Pressure::Critical || free.is_some_and(|free| free < reserve / 2)
}

/// Whether no other runner that works holds more than `pid`, which holds `bytes`.
fn largest(working: &mut Vec<(u32, u64, Instant)>, pid: u32, bytes: u64, now: Instant) -> bool {
    // (One that is done is not looked at any more.)
    working.retain(|(p, _, at)| *p != pid && now.saturating_duration_since(*at) < 4 * EVERY);
    working.push((pid, bytes, now));
    working.iter().all(|(_, others, _)| *others <= bytes)
}

/// The memory of a runner during one request.
#[derive(Default)]
pub(crate) struct Watch {
    /// [`process::graphics_memory`], and when that was.
    graphics: Option<([u64; 2], Instant)>,
    /// The computer is short of memory: until when it may be.
    short: Option<Instant>,
}

impl Watch {
    /// What `runner` holds if that is too much: over [`too_much`], or the most of all
    /// that work, and over a quarter of the computer's, while that has none left.
    pub(crate) fn look(&mut self, runner: &Child) -> Option<u64> {
        let own = process::memory(runner)?;
        let now = Instant::now();
        let known = self
            .graphics
            .filter(|(_, at)| now.saturating_duration_since(*at) < GRAPHICS_EVERY);
        let ([card, shared], _) = *self.graphics.insert(known.unwrap_or_else(|| {
            let graphics = process::graphics_memory(runner.id());
            (graphics.unwrap_or_default(), now)
        }));
        // A full graphics card is no matter of the computer's memory: what no longer
        // fits on it is.
        let held = own + shared;
        let all = held + card;
        let largest = {
            let mut working = WORKING.lock().unwrap_or_else(PoisonError::into_inner);
            largest(&mut working, runner.id(), all, now)
        };
        if too_much(held) {
            return Some(all);
        }
        let large = total_bytes().is_some_and(|total| all > (total / 4).max(LARGE));
        let short = largest && large && short();
        let make_room = || MAKE_ROOM.get().is_some_and(|make_room| make_room());
        self.short_for_long(short, now, make_room).then_some(all)
    }

    /// Whether the computer is `short` of memory for longer than a runner may go on:
    /// `make_room` says whether others give some back.
    fn short_for_long(
        &mut self,
        short: bool,
        now: Instant,
        make_room: impl FnOnce() -> bool,
    ) -> bool {
        if !short {
            self.short = None;
            return false;
        }
        let until = *self.short.get_or_insert_with(|| {
            now + match make_room() {
                true => SHORT_FOR_OTHERS,
                false => SHORT_FOR,
            }
        });
        now >= until
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const GB: u64 = 1 << 30;

    /// Seven tenths of the computer's memory, whoever holds the rest.
    #[test]
    fn the_most_follows_the_computers_memory() {
        let total = total_bytes().unwrap();
        assert!(!too_much(total / 2) && too_much(total / 4 * 3));
        assert_eq!(gigabytes(28 * GB + GB / 2), "28.5 GB");
    }

    /// While the computer is out of memory only the runner that holds most goes; one that
    /// is not looked at any more is done, and none of them.
    #[test]
    fn only_the_largest_that_works_is_stopped_for_others() {
        let now = Instant::now();
        let mut working = Vec::new();
        assert!(largest(&mut working, 1, 5 * GB, now));
        assert!(!largest(&mut working, 2, 4 * GB, now));
        assert!(largest(&mut working, 2, 6 * GB, now));
        assert!(!largest(&mut working, 1, 5 * GB, now));
        let later = now + 5 * EVERY;
        assert!(largest(&mut working, 1, 5 * GB, later));
        assert_eq!(working.len(), 1);
    }

    /// A moment without memory is none: others give some back first, and get longer for it
    /// when there are runners to stop that do nothing.
    #[test]
    fn a_runner_is_stopped_when_the_memory_stays_short() {
        let t0 = Instant::now();
        let at = |ms| t0 + Duration::from_millis(ms);
        let asked = std::cell::Cell::new(0);
        let make_room = |any: bool| {
            let asked = &asked;
            move || {
                asked.set(asked.get() + 1);
                any
            }
        };
        let mut watch = Watch::default();
        assert!(!watch.short_for_long(true, at(0), make_room(false)));
        assert!(!watch.short_for_long(true, at(750), make_room(false)));
        // It was only a moment.
        assert!(!watch.short_for_long(false, at(1000), make_room(false)));
        assert!(!watch.short_for_long(true, at(1250), make_room(false)));
        assert!(watch.short_for_long(true, at(2250), make_room(false)));
        assert_eq!(asked.get(), 2);
        let mut watch = Watch::default();
        assert!(!watch.short_for_long(true, at(0), make_room(true)));
        assert!(!watch.short_for_long(true, at(2750), make_room(true)));
        assert!(watch.short_for_long(true, at(3000), make_room(true)));
    }
}
