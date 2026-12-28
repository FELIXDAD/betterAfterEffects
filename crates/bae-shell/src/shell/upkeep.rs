//! How often the window's thread does what keeps the menu bar right.
//!
//! What a menu item can do is asked of the project, and there are hundreds of items:
//! with 300 layers selected that took longer than drawing the whole window, before
//! every picture. While the hand only moves nothing of it changes. So it is done
//! again after a while that depends on how long it takes, and at once after a key, a
//! click or a command.

use std::time::{Duration, Instant};

/// It has one part in this many of the thread's time.
const SHARE: u32 = 20;
/// Pictures after a key, a click or a command in which it is done all the same: what
/// they change comes with the one after, or the next.
const FOLLOWING: u8 = 3;

#[derive(Debug, Default)]
pub(super) struct Upkeep {
    /// When it was done last, and how long it took.
    last: Option<(Instant, Duration)>,
    following: u8,
}

impl Upkeep {
    /// Something was pressed, or a command ran.
    pub fn asked(&mut self) {
        self.following = FOLLOWING;
    }

    /// `None`: it is to be done now. Else when, if nothing happens before.
    pub fn later(&mut self, now: Instant) -> Option<Instant> {
        if self.following > 0 {
            self.following -= 1;
            return None;
        }
        let (at, took) = self.last?;
        let next = at + took * SHARE;
        (now < next).then_some(next)
    }

    /// It was done, begun at `began`.
    pub fn done(&mut self, began: Instant) {
        let now = Instant::now();
        self.last = Some((now, now - began));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MS: Duration = Duration::from_millis(1);

    #[test]
    fn what_takes_long_is_done_less_often_and_at_once_after_a_click() {
        let mut menus = Upkeep::default();
        let start = Instant::now();
        assert_eq!(menus.later(start), None, "never done");
        menus.last = Some((start, 10 * MS));
        // While the hand moves: once in 200 ms.
        assert_eq!(menus.later(start + 7 * MS), Some(start + 200 * MS));
        assert_eq!(menus.later(start + 199 * MS), Some(start + 200 * MS));
        assert_eq!(menus.later(start + 200 * MS), None);
        // A click: with the next pictures, then as before.
        menus.asked();
        for _ in 0..FOLLOWING {
            assert_eq!(menus.later(start + 8 * MS), None);
        }
        assert!(menus.later(start + 9 * MS).is_some());
    }
}
