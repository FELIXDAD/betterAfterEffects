//! The sound of a preview and the preview's clock. The device is the clock
//! while it plays. Until it does (its files are opened and read, on a network
//! drive for seconds) and when it stalls, the clock runs on without it, and
//! the sound comes in at the place the clock has reached by then.

use std::time::{Duration, Instant};

/// A cued sound this late still starts from its first sample.
const LATE: Duration = Duration::from_millis(30);
/// The sound comes in this far ahead of the clock, or further when it took
/// longer to get ready the last time.
const JOIN: Duration = Duration::from_millis(80);
const JOIN_MAX: Duration = Duration::from_secs(3);
/// Nothing new heard for this long: the decoder does not keep up.
const STALLED: Duration = Duration::from_millis(300);

/// What the device reports.
#[derive(Clone, Copy, Debug)]
pub(super) struct Device {
    pub ready: bool,
    /// Heard of the sound cued last.
    pub heard: Duration,
}

/// What to do about it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Step {
    /// The clock runs on.
    Run,
    /// Play what is cued.
    Play,
    /// The clock is at this time.
    Clock(Duration),
    /// Cue the sound of this time on the clock.
    Cue(Duration),
}

#[derive(Clone, Debug)]
pub(super) struct Sound {
    /// Where on the clock its first sample belongs.
    due: Duration,
    /// Cued at / last heard something new at.
    since: Instant,
    /// Heard so far; `None` while it is only cued.
    heard: Option<Duration>,
    /// How far ahead of the clock to cue it.
    join: Duration,
}

impl Sound {
    pub fn cued(due: Duration, now: Instant) -> Self {
        Self {
            due,
            since: now,
            heard: None,
            join: JOIN,
        }
    }

    /// It was held for a late picture until `now`: that was no stall.
    pub fn resumed(&mut self, now: Instant) {
        self.since = now;
    }

    /// Cued again for `clock`, as far ahead as it needs.
    pub fn next_due(&self, clock: Duration) -> Duration {
        clock + self.join
    }

    /// The clock is at `clock`.
    pub fn step(&mut self, clock: Duration, now: Instant, device: Device) -> Step {
        match self.heard {
            None if !device.ready => Step::Run,
            None if clock > self.due + LATE => {
                let took = now.saturating_duration_since(self.since);
                self.join = (took * 3 / 2).clamp(JOIN, JOIN_MAX);
                self.again(clock, now)
            }
            // Cued ahead of time.
            None if clock + LATE < self.due => Step::Run,
            None => {
                self.heard = Some(Duration::ZERO);
                self.since = now;
                Step::Play
            }
            Some(heard) if device.heard > heard => {
                self.heard = Some(device.heard);
                self.since = now;
                Step::Clock(self.due + device.heard)
            }
            Some(_) if now.saturating_duration_since(self.since) > STALLED => {
                self.again(clock, now)
            }
            Some(_) => Step::Run,
        }
    }

    fn again(&mut self, clock: Duration, now: Instant) -> Step {
        self.due = self.next_due(clock);
        self.since = now;
        self.heard = None;
        Step::Cue(self.due)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MS: Duration = Duration::from_millis(1);

    /// A device whose files take `open` to get ready after each cue.
    struct Fake {
        open: Duration,
        cued: Duration,
        playing: Option<Duration>,
    }

    /// Plays for `length` with a tick every 10 ms: when the sound was first
    /// heard, and the largest step the clock took.
    fn play(open: Duration, length: Duration) -> (Option<Duration>, Duration, u32) {
        let start = Instant::now();
        let mut fake = Fake {
            open,
            cued: Duration::ZERO,
            playing: None,
        };
        let mut sound = Sound::cued(Duration::ZERO, start);
        // The clock starts with the wall's.
        let mut started = Duration::ZERO;
        let (mut heard_at, mut jump, mut cues) = (None, Duration::ZERO, 0);
        let mut wall = Duration::ZERO;
        while wall < length {
            let clock = wall.saturating_sub(started);
            let device = Device {
                ready: wall >= fake.cued + fake.open,
                // The device takes 20 ms to be heard.
                heard: fake
                    .playing
                    .map_or(Duration::ZERO, |at| wall.saturating_sub(at + 20 * MS)),
            };
            match sound.step(clock, start + wall, device) {
                Step::Run => {}
                Step::Play => fake.playing = Some(wall),
                Step::Clock(at) => {
                    heard_at.get_or_insert(wall);
                    jump = jump.max(at.abs_diff(clock));
                    started = wall.saturating_sub(at);
                }
                Step::Cue(due) => {
                    cues += 1;
                    assert!(due > clock);
                    fake.cued = wall;
                    fake.playing = None;
                }
            }
            wall += 10 * MS;
        }
        (heard_at, jump, cues)
    }

    #[test]
    fn a_ready_sound_starts_with_the_picture() {
        let (heard, jump, cues) = play(5 * MS, 1000 * MS);
        assert!(heard.unwrap() <= 60 * MS, "{heard:?}");
        assert!(jump <= 40 * MS, "{jump:?}");
        assert_eq!(cues, 0);
    }

    /// Seconds to open the files: the clock does not wait, and the sound
    /// comes in where it is by then, also when it takes as long again.
    #[test]
    fn a_slow_sound_comes_in_later_at_the_right_place() {
        for open in [200 * MS, 1500 * MS] {
            let (heard, jump, cues) = play(open, 10_000 * MS);
            assert!(heard.is_some_and(|at| at < open * 4), "{open:?}: {heard:?}");
            assert!(jump <= 60 * MS, "{open:?}: the clock jumped {jump:?}");
            assert!((1..=2).contains(&cues), "{open:?}: {cues}");
        }
    }

    #[test]
    fn a_stalled_sound_lets_the_clock_go_on() {
        let now = Instant::now();
        let mut sound = Sound::cued(Duration::ZERO, now);
        let device = |heard| Device { ready: true, heard };
        assert_eq!(
            sound.step(Duration::ZERO, now, device(Duration::ZERO)),
            Step::Play
        );
        let at = |ms: u32| (ms * MS, now + ms * MS);
        let (clock, t) = at(100);
        assert_eq!(sound.step(clock, t, device(90 * MS)), Step::Clock(90 * MS));
        let (clock, t) = at(300);
        assert_eq!(sound.step(clock, t, device(90 * MS)), Step::Run);
        let (clock, t) = at(500);
        assert_eq!(
            sound.step(clock, t, device(90 * MS)),
            Step::Cue(clock + JOIN)
        );
    }

    /// Held while a picture was late: nothing new was heard, but the sound is
    /// where it was and goes on from there.
    #[test]
    fn a_held_sound_has_not_stalled() {
        let now = Instant::now();
        let mut sound = Sound::cued(Duration::ZERO, now);
        let device = |heard| Device { ready: true, heard };
        let first = sound.step(Duration::ZERO, now, device(Duration::ZERO));
        assert_eq!(first, Step::Play);
        let heard = sound.step(100 * MS, now + 100 * MS, device(90 * MS));
        assert_eq!(heard, Step::Clock(90 * MS));
        // A second later, the clock where it was.
        let later = now + 1100 * MS;
        sound.resumed(later);
        assert_eq!(sound.step(100 * MS, later, device(90 * MS)), Step::Run);
        let on = sound.step(120 * MS, later + 20 * MS, device(110 * MS));
        assert_eq!(on, Step::Clock(110 * MS));
    }
}
