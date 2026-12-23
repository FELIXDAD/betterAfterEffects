//! What the runners of some plug-ins cannot do at the same time.

use std::sync::{Condvar, Mutex, PoisonError};
use std::time::{Duration, Instant};

/// One runner at a time has a turn, a pause after the one before.
pub struct Turns {
    state: Mutex<State>,
    free: Condvar,
    pause: Duration,
}

struct State {
    taken: bool,
    /// The end of the last turn.
    ended: Option<Instant>,
}

/// A turn, until it is dropped.
pub struct Turn<'a>(&'a Turns);

impl Turns {
    /// Turns with `pause` between them.
    pub const fn new(pause: Duration) -> Self {
        Turns {
            state: Mutex::new(State {
                taken: false,
                ended: None,
            }),
            free: Condvar::new(),
            pause,
        }
    }

    /// Waits for a turn, but not longer than `within` (`None`): one that hangs
    /// does not keep the others.
    pub fn take(&self, within: Duration) -> Option<Turn<'_>> {
        let state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        let waited = self.free.wait_timeout_while(state, within, |s| s.taken);
        let (mut state, _) = waited.unwrap_or_else(PoisonError::into_inner);
        if std::mem::replace(&mut state.taken, true) {
            return None;
        }
        let since = state.ended.map(|t| t.elapsed());
        drop(state);
        let turn = Turn(self);
        if let Some(rest) = since.and_then(|since| self.pause.checked_sub(since)) {
            std::thread::sleep(rest);
        }
        Some(turn)
    }
}

impl Drop for Turn<'_> {
    fn drop(&mut self) {
        let mut state = self.0.state.lock().unwrap_or_else(PoisonError::into_inner);
        state.taken = false;
        state.ended = Some(Instant::now());
        self.0.free.notify_one();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};

    #[test]
    fn one_has_a_turn_at_a_time_and_a_pause_after_it() {
        static TURNS: Turns = Turns::new(Duration::from_millis(1));
        let at_once = AtomicU32::new(0);
        let began = Instant::now();
        std::thread::scope(|s| {
            for _ in 0..4 {
                s.spawn(|| {
                    for _ in 0..50 {
                        let _turn = TURNS.take(Duration::from_secs(60)).unwrap();
                        assert_eq!(at_once.fetch_add(1, Ordering::Relaxed), 0);
                        std::thread::yield_now();
                        at_once.fetch_sub(1, Ordering::Relaxed);
                    }
                });
            }
        });
        assert!(began.elapsed() >= Duration::from_millis(199));
        // One that takes too long is not waited for, and keeps its turn.
        let long = TURNS.take(Duration::ZERO).unwrap();
        assert!(TURNS.take(Duration::from_millis(1)).is_none());
        assert!(TURNS.take(Duration::ZERO).is_none());
        drop(long);
        assert!(TURNS.take(Duration::ZERO).is_some());
    }
}
