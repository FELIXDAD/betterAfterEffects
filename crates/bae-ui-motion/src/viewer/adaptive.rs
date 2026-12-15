//! Fast Previews ▸ Adaptive Resolution: while something is dragged, the
//! viewer renders at the finest resolution whose frames keep up, never
//! coarser than Preferences ▸ Previews ▸ Adaptive Resolution's limit (AE 26
//! measured: 1/1 at Quality … 1/16 at Interactivity, 1/6 by default). When
//! the pointer rests, the frame renders at the viewer's own resolution
//! again, like AE.

use std::time::Duration;

use crate::frame_cost::Cost;

/// An interactive frame should render within this.
const BUDGET: Duration = Duration::from_millis(33);
/// A finer factor is taken only when its estimate leaves this share of the
/// budget unused, so the factor does not flip between two.
const FINER: f64 = 0.7;
/// A new cost's weight in the running estimate (AE 26's
/// `AdaptiveResolution_GPU_TimeEstimateDampenInfluence` default).
const WEIGHT: f64 = 0.75;
/// The pointer resting this long while dragging renders the viewer's own
/// resolution (AE 26's `AdaptiveResolution_SecondsBeforeUpressing` default).
pub(super) const REST: Duration = Duration::from_millis(750);

/// The lowest resolution Adaptive Resolution may use, from the Prioritize
/// slider position: 1/16 at the Interactivity end (0) … 1/1 at the Quality
/// end (15). AE stores the denominator.
pub(crate) fn limit(position: f64) -> u32 {
    16 - position.round().clamp(0.0, 15.0) as u32
}

/// The resolution controller of one viewer.
#[derive(Debug, Default)]
pub(super) struct Adaptive {
    /// The comp the estimate is for.
    comp: Option<bae_model::PrimPath>,
    /// Running estimate of a frame's render time at Full resolution, seconds.
    full: Option<f64>,
    /// The factor dragged frames render at (each axis).
    factor: u32,
}

impl Adaptive {
    /// Take in a frame's render time (any renderer, any resolution).
    pub fn observe(&mut self, comp: &bae_model::PrimPath, cost: Option<Cost>) {
        if self.comp.as_ref() != Some(comp) {
            *self = Self {
                comp: Some(comp.clone()),
                ..Self::default()
            };
        }
        if let Some(cost) = cost {
            let full = cost.full().as_secs_f64();
            self.full = Some(self.full.map_or(full, |f| f + WEIGHT * (full - f)));
        }
    }

    /// The factor a dragged frame renders at: at least `base` (the viewer's
    /// resolution), at most `limit` unless `base` is coarser.
    pub fn factor(&mut self, base: u32, limit: u32) -> u32 {
        let Some(full) = self.full else {
            return base;
        };
        let budget = BUDGET.as_secs_f64();
        let time = |n: u32| full / f64::from(n * n);
        let mut n = self.factor.clamp(1, limit.max(1));
        while n < limit && time(n) > budget {
            n += 1;
        }
        while n > 1 && time(n - 1) <= budget * FINER {
            n -= 1;
        }
        self.factor = n;
        n.max(base)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    fn cost(scale: u32, ms: u64) -> Option<Cost> {
        Some(Cost {
            scale,
            took: Duration::from_millis(ms),
            at: Instant::now(),
        })
    }

    #[test]
    fn the_slider_runs_from_one_sixteenth_to_full() {
        assert_eq!(limit(0.0), 16);
        assert_eq!(limit(10.0), 6);
        assert_eq!(limit(15.0), 1);
        assert_eq!(limit(18.0), 1);
    }

    #[test]
    fn slow_frames_drop_to_the_resolution_that_keeps_up() {
        let comp = bae_model::PrimPath::new("/comps/Main").unwrap();
        let mut a = Adaptive::default();
        // Nothing measured yet: the viewer's resolution.
        assert_eq!(a.factor(1, 6), 1);
        // 120 ms at Full: 1/2 takes 30 ms.
        a.observe(&comp, cost(1, 120));
        assert_eq!(a.factor(1, 6), 2);
        // Never below the limit, never finer than the viewer.
        a.observe(&comp, cost(4, 2000));
        assert_eq!(a.factor(1, 6), 6);
        assert_eq!(a.factor(8, 6), 8);
        // Fast frames come back to Full.
        for _ in 0..8 {
            a.observe(&comp, cost(36, 0));
        }
        assert_eq!(a.factor(1, 6), 1);
    }

    #[test]
    fn the_factor_does_not_flip_at_the_edge() {
        let comp = bae_model::PrimPath::new("/comps/Main").unwrap();
        let mut a = Adaptive::default();
        // 40 ms at Full: 1/2 (10 ms) keeps up, and Full (40 ms) does not.
        a.observe(&comp, cost(1, 40));
        assert_eq!(a.factor(1, 16), 2);
        // 1/2 measured at 7 ms (31 ms at Full, averaged): Full is within the budget
        // but without room to spare.
        a.observe(&comp, cost(4, 7));
        assert_eq!(a.factor(1, 16), 2);
    }

    #[test]
    fn another_comp_starts_over() {
        let mut a = Adaptive::default();
        a.observe(&bae_model::PrimPath::new("/comps/A").unwrap(), cost(1, 500));
        assert_eq!(a.factor(1, 16), 4);
        a.observe(&bae_model::PrimPath::new("/comps/B").unwrap(), None);
        assert_eq!(a.factor(1, 16), 1);
    }
}
