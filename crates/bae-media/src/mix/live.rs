//! A sequence's mix while it is heard: what somebody holds in a mixer is in it before it is
//! written into the project, and how loud each track is can be asked for. A mix without a
//! [`Live`] knows nothing of all this.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};

use bae_model::PrimPath;

use super::loudness::Loudness;

/// What can be held.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Knob {
    /// dB.
    Level,
    /// From -100, left, to 100.
    Balance,
}

/// A fader or a knob in somebody's hand: whose it is, a clip or a track, and what it says.
#[derive(Clone, Debug, PartialEq)]
pub struct Held {
    pub of: PrimPath,
    pub knob: Knob,
    pub value: f64,
}

/// Between a mixer and the mix that is heard. The mix looks at it once for every block.
#[derive(Default)]
pub struct Live {
    holds: AtomicBool,
    held: Mutex<Option<Held>>,
    /// Of each track, and under `None` of all together.
    peaks: Mutex<HashMap<Option<PrimPath>, Peaks>>,
}

/// How loud the last blocks were, and which of them comes next. So long that no picture of a
/// meter misses one, and who asks takes nothing from others who do.
#[derive(Clone, Copy, Default)]
struct Peaks {
    blocks: [[f32; 2]; 4],
    next: usize,
}

fn lock<T>(of: &Mutex<T>) -> MutexGuard<'_, T> {
    of.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Live {
    /// What is held now; `None`: nothing, the project says it all.
    pub fn hold(&self, held: Option<Held>) {
        self.holds.store(held.is_some(), Ordering::Release);
        *lock(&self.held) = held;
    }

    /// How loud a track is, left and right; `None`: all of them together.
    pub fn peaks(&self, track: Option<&PrimPath>) -> [f32; 2] {
        let known = lock(&self.peaks).get(&track.cloned()).copied();
        let known = known.unwrap_or_default().blocks;
        let louder = |a: [f32; 2], b: [f32; 2]| [a[0].max(b[0]), a[1].max(b[1])];
        known.into_iter().fold([0.0; 2], louder)
    }

    pub(super) fn held(&self) -> Option<Held> {
        let holds = self.holds.load(Ordering::Acquire);
        holds.then(|| lock(&self.held).clone()).flatten()
    }

    /// `of` was this loud in a block.
    pub(super) fn heard(&self, of: Option<&PrimPath>, block: &[[f32; 2]]) {
        let mut new = [0.0_f32; 2];
        for frame in block {
            for (peak, sample) in new.iter_mut().zip(frame) {
                *peak = peak.max(sample.abs());
            }
        }
        let mut all = lock(&self.peaks);
        let known = all.entry(of.cloned()).or_default();
        known.blocks[known.next] = new;
        known.next = (known.next + 1) % known.blocks.len();
    }
}

impl std::fmt::Debug for Live {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Live").finish_non_exhaustive()
    }
}

/// How loud a clip is, of what that is made: dB, and the balances from -1 to 1.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Parts {
    pub gain: f64,
    pub clip: f64,
    pub track: f64,
    pub pan: f64,
    pub track_pan: f64,
}

impl Parts {
    /// Left and right. (The balance: the side it goes away from gets quieter.)
    pub fn levels(&self) -> [f64; 2] {
        let side = |away: f64| 20.0 * (1.0 - away.max(0.0)).max(1e-6).log10();
        let level = self.gain + self.clip + self.track;
        let one = |sign: f64| level + side(sign * self.pan) + side(sign * self.track_pan);
        [one(1.0), one(-1.0)]
    }
}

/// Whose a sound is, and what its loudness is made of.
#[derive(Debug)]
pub(super) struct Whose {
    pub clip: PrimPath,
    pub track: PrimPath,
    pub parts: Parts,
}

impl Whose {
    /// How loud it is while `held` is in somebody's hand; `None`: as without it.
    pub fn with(&self, held: &Held, was: &Loudness) -> Option<Loudness> {
        let of_clip = held.of == self.clip;
        if !of_clip && held.of != self.track {
            return None;
        }
        let (mut parts, mut now) = (self.parts, was.clone());
        match (held.knob, of_clip) {
            (Knob::Level, true) => {
                parts.clip = held.value;
                now.clip = None;
            }
            (Knob::Level, false) => {
                parts.track = held.value;
                now.track = None;
            }
            (Knob::Balance, true) => parts.pan = held.value / 100.0,
            (Knob::Balance, false) => parts.track_pan = held.value / 100.0,
        }
        now.levels = parts.levels();
        Some(now)
    }
}
