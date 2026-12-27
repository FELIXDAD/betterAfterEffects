//! When a clip is there and what of its source it shows. The only place that
//! computes with a clip's `anchor`, `anchor_source`, `head`, `tail`, `speed`
//! and `reverse`, and that says which frame of a source a time falls on
//! (`docs/spec/pr/edit-model.md`, 5.1).

use bae_model::{FrameRate, Time};

/// Where a clip is in its sequence and in its source.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Place {
    /// Sequence time.
    pub anchor: Time,
    /// The source time shown at the anchor.
    pub anchor_source: Time,
    /// From the anchor to where the clip begins.
    pub head: Time,
    /// From the anchor to where it ends.
    pub tail: Time,
    /// Percent, more than 0.
    pub speed: f64,
    pub reverse: bool,
}

impl Place {
    /// From `start` on for `duration`, showing the source from `source_in` on.
    pub fn new(start: Time, source_in: Time, duration: Time) -> Self {
        Place {
            anchor: start,
            anchor_source: source_in,
            head: Time::ZERO,
            tail: duration,
            speed: 100.0,
            reverse: false,
        }
    }

    pub fn start(&self) -> Time {
        self.anchor + self.head
    }

    /// The first moment it is not there any more.
    pub fn end(&self) -> Time {
        self.anchor + self.tail
    }

    pub fn duration(&self) -> Time {
        self.tail - self.head
    }

    pub fn contains(&self, t: Time) -> bool {
        (self.start()..self.end()).contains(&t)
    }

    /// The clip's own time at `t` in the sequence: what its keyframes are in,
    /// and the source's time unless Time Remapping says another. Always from
    /// the anchor and rounded once, so that no error adds up however long the
    /// clip is.
    pub fn clip_time(&self, t: Time) -> Time {
        let way = Time(((t - self.anchor).0 as f64 * self.speed / 100.0).round() as i64);
        if self.reverse {
            self.anchor_source - way
        } else {
            self.anchor_source + way
        }
    }

    /// When the clip's time is `own`: the other way round.
    pub fn time_of(&self, own: Time) -> Time {
        let way = own - self.anchor_source;
        let way = Time((way.0 as f64 * 100.0 / self.speed).round() as i64);
        if self.reverse {
            self.anchor - way
        } else {
            self.anchor + way
        }
    }

    /// What of its source it uses, from the first moment to the last; `frame`:
    /// how long one of the sequence's is. (Backwards it begins that much before
    /// the last moment, whatever the speed and the source's own frames.)
    pub fn source_range(&self, frame: Time) -> (Time, Time) {
        let (first, last) = (self.clip_time(self.start()), self.clip_time(self.end()));
        if self.reverse {
            (last + frame, first + frame)
        } else {
            (first, last)
        }
    }

    // What an editor does changes one number each.

    #[must_use]
    pub fn moved(self, by: Time) -> Self {
        Place {
            anchor: self.anchor + by,
            ..self
        }
    }

    /// Shows its source `by` later.
    #[must_use]
    pub fn slipped(self, by: Time) -> Self {
        Place {
            anchor_source: self.anchor_source + by,
            ..self
        }
    }

    /// Begins at `t`; what it shows stays where it is.
    #[must_use]
    pub fn from(self, t: Time) -> Self {
        Place {
            head: t - self.anchor,
            ..self
        }
    }

    /// Ends at `t`.
    #[must_use]
    pub fn until(self, t: Time) -> Self {
        Place {
            tail: t - self.anchor,
            ..self
        }
    }

    /// Its beginning (`first`) or its end `by` later, and the same part of its source: at another
    /// speed.
    #[must_use]
    pub fn stretched(self, first: bool, by: Time) -> Self {
        let long = self.duration();
        let (start, new) = match first {
            true => (self.start() + by, long - by),
            false => (self.start(), long + by),
        };
        Place {
            anchor: start,
            anchor_source: self.clip_time(self.start()),
            head: Time::ZERO,
            tail: new,
            speed: self.speed * long.0 as f64 / new.0.max(1) as f64,
            reverse: self.reverse,
        }
    }

    /// At another speed, or the other way round: from the same start on, the
    /// same part of its source. It ends on a frame of the sequence and lasts
    /// one at least.
    #[must_use]
    pub fn retimed(self, speed: f64, reverse: bool, sequence: FrameRate) -> Self {
        let frame = sequence.frame_duration();
        let (from, to) = self.source_range(frame);
        let long = Time(((to - from).0 as f64 * 100.0 / speed).round() as i64);
        let start = self.start();
        let end = nearest_frame(sequence, start + long).max(start + frame);
        Place {
            anchor: start,
            anchor_source: if reverse { to - frame } else { from },
            head: Time::ZERO,
            tail: end - start,
            speed,
            reverse,
        }
    }
}

/// `t` on the frame of `rate` that begins nearest to it.
pub fn nearest_frame(rate: FrameRate, t: Time) -> Time {
    let half = Time(rate.frame_duration().0 / 2);
    rate.frame_to_time(rate.time_to_frame(t + half))
}

/// The frame of a source of `rate` that shows at `at`, a time in the source
/// from its first frame on: the one that has begun, whichever way the clip
/// runs. Every part of BAE that shows a source asks here.
///
/// So it was measured, in each of a thousand frames (`tests/premiere.rs`). Three frames at 33.33 % come to a hair less than one,
/// and it is not the next one yet.
pub fn source_frame(at: Time, rate: FrameRate) -> i64 {
    // In exact numbers: 23.976 is 24000/1001. (A time is rounded when it is
    // stored and when it is worked out, by a flick at most.)
    let frame = i128::from(Time::FLICKS_PER_SECOND) * i128::from(rate.den);
    let at = i128::from(at.0 + 1) * i128::from(rate.num);
    at.div_euclid(frame) as i64
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATES: [FrameRate; 4] = [
        FrameRate::FPS_23_976,
        FrameRate::FPS_25,
        FrameRate::FPS_29_97,
        FrameRate::new(60, 1),
    ];
    /// As parts of a hundred, exactly, and as the number that is stored.
    const SPEEDS: [(i128, i128, f64); 6] = [
        (100, 1, 100.0),
        (50, 1, 50.0),
        (200, 1, 200.0),
        (3333, 100, 33.33),
        (100, 3, 100.0 / 3.0),
        (905, 10, 90.5),
    ];

    /// Two hours of every mixture, against exact fractions.
    #[test]
    fn the_frame_at_every_frame() {
        for (sequence, source) in RATES.iter().flat_map(|a| RATES.iter().map(move |b| (a, b))) {
            for (part, of, speed) in SPEEDS {
                for reverse in [false, true] {
                    let start = sequence.frame_to_time(1000);
                    let first = source.frame_to_time(if reverse { 500_000 } else { 7 });
                    let mut place = Place::new(start, first, Time::MAX);
                    (place.speed, place.reverse) = (speed, reverse);
                    // Source frames a sequence frame.
                    let up = i128::from(source.num) * i128::from(sequence.den) * part;
                    let down = i128::from(source.den) * i128::from(sequence.num) * of * 100;
                    let frames = (0..2000).chain((2000..432_000).step_by(997));
                    for n in frames {
                        let t = sequence.frame_to_time(1000 + n);
                        let shown = source_frame(place.clip_time(t), *source);
                        let gone = i128::from(n) * up;
                        let wanted = match reverse {
                            true => 500_000 + (-gone).div_euclid(down),
                            false => 7 + gone.div_euclid(down),
                        };
                        let at = format!("{source} in {sequence} at {speed} {reverse}: {n}");
                        assert_eq!(i128::from(shown), wanted, "{at}");
                    }
                }
            }
        }
    }

    #[test]
    fn half_a_frame() {
        let rate = FrameRate::FPS_25;
        let at = |frames: f64| Time((frames * rate.frame_duration().0 as f64) as i64);
        let shown = [2.0, 2.5, 2.99, 3.0, -0.5].map(|f| source_frame(at(f), rate));
        assert_eq!(shown, [2, 2, 2, 3, -1]);
        // At half the speed each is there twice; backwards the first one once.
        let mut slow = Place::new(Time::ZERO, at(9.0), at(100.0));
        slow.speed = 50.0;
        let run = |p: Place| -> Vec<i64> {
            let times = (0..6).map(|n| rate.frame_to_time(n));
            times.map(|t| source_frame(p.clip_time(t), rate)).collect()
        };
        assert_eq!(run(slow), [9, 9, 10, 10, 11, 11]);
        slow.reverse = true;
        assert_eq!(run(slow), [9, 8, 8, 7, 7, 6]);
    }

    #[test]
    fn one_number_for_each_thing_done() {
        let s = |n: i64| Time(n * Time::FLICKS_PER_SECOND);
        let clip = Place::new(s(10), s(2), s(5));
        let same = |p: Place| (p.start(), p.end(), p.clip_time(s(12)));
        assert_eq!(same(clip), (s(10), s(15), s(4)));
        // Trimmed, the picture stays where it is in the sequence.
        assert_eq!(same(clip.from(s(11)).until(s(13))), (s(11), s(13), s(4)));
        assert_eq!(same(clip.from(s(9))), (s(9), s(15), s(4)));
        assert_eq!(same(clip.slipped(s(1))), (s(10), s(15), s(5)));
        assert_eq!(same(clip.moved(s(1))), (s(11), s(16), s(3)));
        // All of them, in any order: what two people do at the same time.
        let all = clip.moved(s(3)).from(s(14)).slipped(s(1)).until(s(17));
        let other = clip.until(s(14)).slipped(s(1)).from(s(11)).moved(s(3));
        assert_eq!(all, other);
        for t in [s(3), s(12), s(40)] {
            assert_eq!(clip.time_of(clip.clip_time(t)), t);
        }
    }

    #[test]
    fn another_speed_shows_the_same_part() {
        let (rate, s) = (FrameRate::FPS_25, |n: i64| {
            Time(n * Time::FLICKS_PER_SECOND)
        });
        let frame = rate.frame_duration();
        let clip = Place::new(s(10), s(2), s(4)).from(s(11));
        let part = clip.source_range(frame);
        assert_eq!(part, (s(3), s(6)));
        for (speed, reverse, long) in [(200.0, false, 38), (50.0, true, 150), (100.0, true, 75)] {
            let other = clip.retimed(speed, reverse, rate);
            assert_eq!(other.start(), s(11));
            assert_eq!(other.duration(), Time(long * frame.0), "{speed}");
            let shown = source_frame(other.clip_time(s(11)), rate);
            assert_eq!(shown, if reverse { 149 } else { 75 });
            // And back again.
            let back = other.retimed(100.0, false, rate);
            assert_eq!(back.start(), s(11));
            assert!((back.duration() - s(3)).0.abs() <= frame.0);
        }
        // Not gone, however fast.
        assert_eq!(clip.retimed(1e6, false, rate).duration(), frame);
    }
}
