//! What a simulation went through: a step can only be made from the one before, so some of
//! them are kept to go on from.
use rustc_hash::FxHasher;
use std::hash::Hasher;
use std::sync::{Arc, Mutex};
use std::time::Instant;

/// How long is worked on it where nothing may wait for that.
const PATIENCE: f64 = 0.012;
/// What is kept at most.
const MOST_BYTES: usize = 48 << 20;

pub(super) fn hash(seed: u64, words: impl IntoIterator<Item = u64>) -> u64 {
    let mut h = FxHasher::default();
    h.write_u64(seed);
    words.into_iter().for_each(|w| h.write_u64(w));
    h.finish()
}

struct Kept<S> {
    step: u32,
    /// Of everything that led to it.
    history: u64,
    bytes: usize,
    state: S,
}

/// The states of the last pictures.
pub(super) struct History<S>(Mutex<Vec<Arc<Kept<S>>>>);

impl<S> Default for History<S> {
    fn default() -> Self {
        Self(Mutex::default())
    }
}

/// How a simulation goes on.
pub(super) struct Course<'a> {
    /// Of what it begins with.
    pub begin: u64,
    /// Of what a step goes by.
    pub weather: &'a dyn Fn(u32) -> u64,
    /// Whether that is another for other steps.
    pub changes: bool,
    /// Whether it may take as long as it takes.
    pub patient: bool,
    /// A state is kept for good every so many steps.
    pub milestone: u32,
}

impl<S: Clone> History<S> {
    /// The state after `steps` steps, each made by `advance`; `None`: there is more to do, or
    /// nobody waits for it any more.
    pub fn at(
        &self,
        course: &Course<'_>,
        steps: u32,
        start: impl FnOnce() -> S,
        mut advance: impl FnMut(&mut S, u32),
        bytes: impl Fn(&S) -> usize,
    ) -> Option<S> {
        let started = Instant::now();
        let mut histories = Vec::with_capacity(steps as usize + 1);
        let mut history = course.begin;
        let mut one = (course.weather)(0);
        for k in 0..=steps {
            histories.push(history);
            if course.changes {
                one = (course.weather)(k);
            }
            history = hash(history, [one]);
        }
        let known = |k: &&Arc<Kept<S>>| histories.get(k.step as usize) == Some(&k.history);
        let nearest = {
            let kept = self.0.lock().unwrap();
            kept.iter().filter(known).max_by_key(|k| k.step).cloned()
        };
        let (mut step, mut state) = match nearest {
            Some(kept) => (kept.step, kept.state.clone()),
            None => (0, start()),
        };
        let keep = |step: u32, state: &S| {
            let kept = Kept {
                step,
                history: histories[step as usize],
                bytes: bytes(state),
                state: state.clone(),
            };
            self.keep(kept, course.milestone);
        };
        let wanted = bae_render::effect::frame_wanted();
        while step < steps {
            if wanted.as_ref().is_some_and(|wanted| !wanted()) {
                keep(step, &state);
                return None;
            }
            advance(&mut state, step);
            step += 1;
            if step.is_multiple_of(course.milestone) {
                keep(step, &state);
            }
            if !course.patient && started.elapsed().as_secs_f64() > PATIENCE {
                keep(step, &state);
                return None;
            }
        }
        keep(step, &state);
        Some(state)
    }

    fn keep(&self, this: Kept<S>, milestone: u32) {
        let mut kept = self.0.lock().unwrap();
        kept.retain(|k| (k.step, k.history) != (this.step, this.history));
        kept.push(Arc::new(this));
        // Of those between the milestones only the last few.
        let between = |k: &Arc<Kept<S>>| !k.step.is_multiple_of(milestone);
        if kept.iter().filter(|k| between(k)).count() > 8
            && let Some(i) = kept.iter().position(between)
        {
            kept.remove(i);
        }
        while kept.len() > 1 && kept.iter().map(|k| k.bytes).sum::<usize>() > MOST_BYTES {
            kept.remove(0);
        }
    }
}
