//! At which other times plug-ins ask what their comp is: a frame that was drawn without an
//! answer is planned again with it, and the next ones come with it.

use std::collections::HashMap;

use bae_aex_host::ipc::MOST_MOMENTS;
use bae_model::PrimPath;

/// How often a frame is planned again for that: one that asks elsewhere every time stays
/// without.
const MOST_ROUNDS: u32 = 2;

/// What an effect asked about.
#[derive(Debug, Default)]
struct Asked {
    /// How far from the frame's time, in seconds of the comp.
    off: Vec<f64>,
    /// The times it asks about in whichever frame.
    at: Vec<f64>,
    /// What it asked about lately: the frame's time, and which.
    lately: Vec<(f64, f64)>,
}

#[derive(Debug, Default)]
pub(super) struct Moments {
    asked: HashMap<PrimPath, Asked>,
    /// Frames planned again, and how often.
    again: HashMap<(PrimPath, i64), u32>,
}

fn same(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-6
}

impl Asked {
    fn note(&mut self, now: f64, times: &[f64]) {
        for &t in times {
            if self.at.iter().any(|a| same(*a, t)) {
                continue;
            }
            let before = self
                .lately
                .iter()
                .find(|(n, a)| !same(*n, now) && same(*a, t));
            if let Some(&(then, _)) = before {
                // Another frame asked about the same time: it is not as far from each.
                self.off.retain(|o| !same(*o, t - then));
                self.at.push(t);
            } else if !self.off.iter().any(|o| same(*o, t - now)) {
                self.off.push(t - now);
            }
            self.lately.push((now, t));
        }
        // What it asked about with other settings goes in time.
        for all in [&mut self.off, &mut self.at] {
            let old = all.len().saturating_sub(MOST_MOMENTS);
            all.drain(..old);
        }
        let old = self.lately.len().saturating_sub(4 * MOST_MOMENTS);
        self.lately.drain(..old);
    }
}

impl Moments {
    /// The times `effect` is to be told of in its frame at `now`.
    pub(super) fn of(&self, effect: &PrimPath, now: f64) -> Vec<f64> {
        let Some(asked) = self.asked.get(effect) else {
            return Vec::new();
        };
        let off = asked.off.iter().map(|o| now + o);
        let mut all: Vec<f64> = off.chain(asked.at.iter().copied()).collect();
        all.retain(|t| !same(*t, now));
        all.sort_unstable_by(f64::total_cmp);
        all.dedup_by(|a, b| same(*a, *b));
        all.truncate(MOST_MOMENTS);
        all
    }

    /// Whether `effect` asks about others at all.
    pub(super) fn any(&self, effect: &PrimPath) -> bool {
        self.asked.contains_key(effect)
    }

    /// `effect` asked about `times` in its frame at `now`, and was not told of them.
    pub(super) fn note(&mut self, effect: &PrimPath, now: f64, times: &[f64]) {
        let asked = self.asked.entry(effect.clone()).or_default();
        asked.note(now, times);
    }

    /// [`Self::note`]: whether the frame is to be planned again. `None`: it was, and asks
    /// elsewhere each time.
    pub(super) fn again(&mut self, effect: &PrimPath, now: f64, times: &[f64]) -> Option<bool> {
        let frame = (effect.clone(), (now * 1e6).round() as i64);
        if times.is_empty() {
            self.again.remove(&frame);
            return Some(false);
        }
        self.note(effect, now, times);
        // (Only those that never came are left in it.)
        if self.again.len() > 1000 {
            self.again.clear();
        }
        let rounds = self.again.entry(frame).or_default();
        *rounds += 1;
        if *rounds <= MOST_ROUNDS {
            return Some(true);
        }
        *rounds = MOST_ROUNDS;
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_come_with_what_the_ones_before_asked_about() {
        let effect = PrimPath::new("/comps/main/layers/a/effects/b").unwrap();
        let mut all = Moments::default();
        assert_eq!(all.of(&effect, 2.0), [0.0; 0]);
        // A frame before and after each, and where the comp starts.
        assert_eq!(all.again(&effect, 2.0, &[1.5, 2.5, 0.0]), Some(true));
        assert_eq!(all.of(&effect, 2.0), [0.0, 1.5, 2.5]);
        assert_eq!(all.again(&effect, 2.0, &[]), Some(false));
        assert_eq!(all.of(&effect, 3.0), [1.0, 2.5, 3.5]);
        assert_eq!(all.again(&effect, 3.0, &[0.0]), Some(true));
        assert_eq!(all.of(&effect, 4.0), [0.0, 3.5, 4.5]);
        // Elsewhere in every try.
        assert_eq!(all.again(&effect, 5.0, &[1.1]), Some(true));
        assert_eq!(all.again(&effect, 5.0, &[1.2]), Some(true));
        assert_eq!(all.again(&effect, 5.0, &[1.3]), None);
        // Never more than are told.
        let many: Vec<f64> = (0..500).map(|i| 10.0 + f64::from(i) / 7.0).collect();
        all.again(&effect, 9.0, &many);
        assert_eq!(all.of(&effect, 9.0).len(), MOST_MOMENTS);
    }
}
