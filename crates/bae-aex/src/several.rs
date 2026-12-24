//! In how many runners at once an effect's frames are soonest there. A plug-in
//! that works on the graphics card gains little or nothing by several
//! (Sapphire's S_Glow at 4K: two at once 91 ms, one after another 98;
//! S_WarpChroma: 66 and 78, but three 125 for the 117 of one after another), and
//! each holds the plug-in's memory once more. Only the clock says so: while it is
//! not known of a plug-in, its frames are rendered in turns, one alone and then
//! two at once, and what comes out is kept ([`crate::learned::Learned`]) until the
//! plug-in or the graphics card is another one.
//!
//! The turns lose nothing against one runner (every frame rendered is used),
//! and need one runner more.

use std::time::{Duration, Instant};

use bae_model::{PrimPath, Time};
use parking_lot::Mutex;

use crate::learned::{AtOnce, Found};

/// Frames of less are over before another process would help (at 6 ms it still does:
/// FMT Glyph Flow on 4K, 4.5 ms a frame for 9.5).
pub(crate) const CHEAP: Duration = Duration::from_millis(2);

/// Two at once are worth their memory from this many times the frames of one.
const WORTH: f64 = 1.1;
/// From this many times the frames, seen in one round, more than two are.
const PLAIN: f64 = 1.5;
/// Rounds looked at, after a first one in which the second runner is new to
/// frames of this size.
const ROUNDS: usize = 3;
/// Rounds after which nothing was found out: as if they were worth it.
const MOST_ROUNDS: u32 = 12;
/// Frames another effect renders while the one tried renders none: that one is
/// not in what is rendered now.
const GONE_AFTER: u32 = 3;
/// Frames in which the one tried got no second runner (it is still starting, or
/// there is no memory for it): the next one's turn.
const PATIENCE: u32 = 100;
/// A plug-in known to gain nothing is tried again when its frames take this many
/// times what they took then: other settings may be another kind of work.
const DEARER: f64 = 4.0;

/// When a frame was in its runner.
pub(crate) type Span = (Instant, Instant);

/// An effect whose frames of a size are tried.
#[derive(Clone, PartialEq, Debug)]
pub(crate) struct Of {
    /// The plug-in effect's match name.
    pub plugin: String,
    pub effect: PrimPath,
    /// [`size_of`] its frames.
    pub size: u32,
}

/// Which of every `of` frames the one at `now` is, `next` coming after it. Whether one is
/// rendered beside the next goes by this alone: a preview plans several frames while those
/// before them are still rendered.
pub(crate) fn place(now: Time, next: Time, of: i64) -> i64 {
    let step = next.flicks() - now.flicks();
    match step {
        0 => 0,
        _ => ((now.flicks() as f64 / step as f64).round() as i64).rem_euclid(of),
    }
}

/// Frames up to four times as large are one size; 960×540, 1920×1080 and
/// 3840×2160 are each in the middle of theirs.
pub(crate) fn size_of(pixels: u64) -> u32 {
    pixels.max(1).ilog2() / 2
}

/// The one trial there is at a time: other plug-ins' frames ahead would be in
/// its measurements.
pub(crate) static TRIAL: Mutex<Trial> = Mutex::new(Trial::new());

pub(crate) struct Trial {
    of: Option<Of>,
    /// How long the last frame took that was rendered alone.
    alone: Option<Duration>,
    /// The frame rendered beside one ahead.
    beside: Option<Span>,
    /// How long one took alone before two at once, and when these were rendered.
    two: Option<(Duration, [Span; 2])>,
    /// How many times the frames of one two at once were, by round.
    rounds: Vec<f64>,
    tried: u32,
    /// Its frames since two were last rendered at once, or since its turn began.
    waited: u32,
    /// Two were rendered at once.
    began: bool,
    /// Another effect's frames since the last of this one.
    others: Option<(PrimPath, u32)>,
}

impl Trial {
    const fn new() -> Self {
        Trial {
            of: None,
            alone: None,
            beside: None,
            two: None,
            rounds: Vec::new(),
            tried: 0,
            waited: 0,
            began: false,
            others: None,
        }
    }

    /// Whether `of` is what is tried.
    fn is(&self, of: &Of) -> bool {
        self.of.as_ref() == Some(of)
    }

    /// Whether another effect than `of` is being tried: no frames ahead for this
    /// one meanwhile.
    pub(crate) fn has_other(&self, of: &Of) -> bool {
        let tries = self.began && self.waited <= PATIENCE;
        tries && self.of.as_ref().is_some_and(|now| now != of)
    }

    /// A frame of `of` is about to be rendered in a preview or export. Unless its
    /// result is `known`, it is tried when nothing else is.
    pub(crate) fn frame(&mut self, of: &Of, known: bool) {
        if self.is(of) {
            self.others = None;
            self.waited += 1;
            return;
        }
        if self.of.is_none() && known {
            return;
        }
        if self.of.is_some() && self.waited <= PATIENCE {
            match &mut self.others {
                Some((effect, n)) if *effect == of.effect => *n += 1,
                Some(_) => {}
                None => self.others = Some((of.effect.clone(), 1)),
            }
            if self.others.as_ref().is_none_or(|(_, n)| *n < GONE_AFTER) {
                return;
            }
        }
        *self = Trial {
            of: (!known).then(|| of.clone()),
            ..Trial::new()
        };
    }

    /// Whether the frame of `of` at `now` is to be rendered beside the one at
    /// `next`: of three one is alone, and the next two are rendered at once.
    pub(crate) fn wants_two(&self, of: &Of, now: Time, next: Time) -> bool {
        self.is(of) && place(now, next, 3) == 1
    }

    /// A frame of `of` was rendered with no other of its at the same time: what was
    /// found out with it.
    pub(crate) fn alone(&mut self, of: &Of, span: Span) -> Option<Found> {
        if !self.is(of) {
            return None;
        }
        let took = span.1 - span.0;
        self.alone = Some(took);
        self.beside = None;
        let (before, spans) = self.two.take()?;
        self.tried += 1;
        // (The frames before and after them: a simulation's take longer and longer.)
        if let Some(times) = times_the_frames(before + took, spans)
            && self.tried > 1
        {
            self.rounds.push(times);
        }
        let ms = (before + took).as_secs_f64() * 500.0;
        let last = self.rounds.last().copied().unwrap_or_default();
        let (at_once, times) = if last >= PLAIN || self.tried >= MOST_ROUNDS {
            (AtOnce::Many, last)
        } else if self.rounds.len() < ROUNDS {
            return None;
        } else {
            self.rounds.sort_by(f64::total_cmp);
            match self.rounds[ROUNDS / 2] {
                times if times >= WORTH => (AtOnce::Two, times),
                times => (AtOnce::One, times),
            }
        };
        self.of = None;
        Some(Found { at_once, ms, times })
    }

    /// The frame of `of` was rendered while the one after it was.
    pub(crate) fn beside(&mut self, of: &Of, span: Span) {
        if self.is(of) {
            self.beside = Some(span);
            (self.began, self.waited) = (true, 0);
        }
    }

    /// The frame of `of` ahead was rendered (`None`: it was not).
    pub(crate) fn ahead(&mut self, of: &Of, span: Option<Span>) {
        if !self.is(of) {
            return;
        }
        let (alone, beside) = (self.alone.take(), self.beside.take());
        self.two = match (alone, beside, span) {
            (Some(before), Some(beside), Some(ahead)) => Some((before, [beside, ahead])),
            _ => None,
        };
    }
}

/// An effect known to gain nothing whose last frames took much longer than then.
#[derive(Default)]
pub(crate) struct Dearer(Option<(PrimPath, u32)>);

impl Dearer {
    /// A frame of `effect` took `took`: whether what was `found` out is to be found
    /// out again (several in a row were as dear: not a plug-in's first one).
    pub(crate) fn again(&mut self, effect: &PrimPath, found: Found, took: Duration) -> bool {
        let dearer = took.as_secs_f64() * 1e3 > found.ms * DEARER;
        let same = self.0.as_ref().filter(|(e, _)| e == effect);
        let times = same.map_or(0, |(_, n)| *n);
        if dearer {
            self.0 = Some((effect.clone(), times + 1));
        } else if same.is_some() {
            self.0 = None;
        }
        dearer && times + 1 >= ROUNDS as u32
    }
}

/// How many times the frames of one two at once are, which would take `both` one after
/// another and were rendered at `spans`. `None` when they hardly were at the same time.
fn times_the_frames(both: Duration, spans: [Span; 2]) -> Option<f64> {
    let [(a0, a1), (b0, b1)] = spans;
    let (from, to) = (a0.max(b0), a1.min(b1));
    let together = to.checked_duration_since(from)?.as_secs_f64();
    let all = (a1.max(b1) - a0.min(b0)).as_secs_f64();
    let both = both.as_secs_f64();
    // While only one of them was rendered, it went as fast as alone.
    let rest = both - (all - together);
    (together >= both / 6.0).then(|| rest / together)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn of(effect: &str, size: u32) -> Of {
        Of {
            plugin: "S_Glow".into(),
            effect: PrimPath::new(effect).unwrap(),
            size,
        }
    }

    /// Plays frames of `cost` ms (by frame) to a trial, two at once taking what
    /// `two` makes of their costs, the second starting 2 ms after the first: what is
    /// found out, and after how many frames.
    fn play(
        trial: &mut Trial,
        cost: impl Fn(i64) -> f64,
        two: impl Fn(f64, f64) -> [f64; 2],
    ) -> Option<(Found, i64)> {
        let of = of("/a/b", 11);
        let start = Instant::now();
        let at = |ms: f64| start + Duration::from_secs_f64((ms + 1.0) / 1e3);
        let time = |i: i64| Time::from_flicks(i * 1000);
        let mut i = 0;
        while i < 200 {
            trial.frame(&of, false);
            if !trial.wants_two(&of, time(i), time(i + 1)) {
                if let Some(found) = trial.alone(&of, (at(0.0), at(cost(i)))) {
                    return Some((found, i));
                }
                i += 1;
                continue;
            }
            let [own, ahead] = two(cost(i), cost(i + 1));
            trial.beside(&of, (at(2.0), at(2.0 + own)));
            trial.frame(&of, false);
            assert!(!trial.wants_two(&of, time(i + 1), time(i + 2)));
            trial.ahead(&of, Some((at(0.0), at(ahead))));
            i += 2;
        }
        None
    }

    /// Two that share the graphics card: neither is done before both nearly are.
    fn shared(a: f64, b: f64) -> [f64; 2] {
        [a + b - 2.0, a + b - 2.0]
    }

    /// A plug-in that only waits its turn is found out in a dozen frames, one that
    /// gets a core for each frame after a few, also when its frames take longer and
    /// longer.
    #[test]
    fn the_clock_says_whether_two_are_faster() {
        let (found, frames) = play(&mut Trial::new(), |_| 60.0, shared).unwrap();
        assert!(
            found.at_once == AtOnce::One && frames == 12,
            "{found:?} {frames}"
        );
        assert!((found.ms - 60.0).abs() < 0.1);
        let own_core = |a, b| [a, b];
        for growing in [0.0, 8.0] {
            let cost = |i: i64| 10.0 + growing * i as f64;
            let (found, frames) = play(&mut Trial::new(), cost, own_core).unwrap();
            assert!(
                found.at_once == AtOnce::Many && frames == 6,
                "{found:?} {frames}"
            );
            let (found, _) = play(&mut Trial::new(), cost, shared).unwrap();
            assert_eq!(found.at_once, AtOnce::One);
        }
        // A third more frames are worth a second one, no third.
        let third = |a: f64, b: f64| [(a + b) / 1.33, (a + b) / 1.33];
        let (found, frames) = play(&mut Trial::new(), |_| 200.0, third).unwrap();
        assert!(
            found.at_once == AtOnce::Two && frames == 12,
            "{found:?} {frames}"
        );
    }

    /// Frames ahead that fail, or are over before the other begins, say nothing.
    #[test]
    fn what_was_not_at_the_same_time_does_not_count() {
        let mut trial = Trial::new();
        let short = |_: f64, _: f64| [5.0, 1.5];
        let (found, _) = play(&mut trial, |_| 5.0, short).unwrap();
        assert!(found.at_once == AtOnce::Many && trial.rounds.is_empty());
        let (mut trial, of) = (Trial::new(), of("/a/b", 11));
        let now = Instant::now();
        let span = (now, now + Duration::from_millis(9));
        trial.frame(&of, false);
        trial.alone(&of, span);
        trial.beside(&of, span);
        trial.ahead(&of, None);
        assert_eq!(trial.alone(&of, span), None);
        assert_eq!(trial.tried, 0);
    }

    /// One effect is tried at a time; the next one's turn comes when the first is
    /// known, or no longer in what is rendered.
    #[test]
    fn one_at_a_time() {
        let mut trial = Trial::new();
        let (a, b, c) = (of("/a/b", 11), of("/a/c", 11), of("/a/d", 11));
        let now = Instant::now();
        trial.frame(&a, false);
        // (Until it has its second runner, those that are known go on.)
        assert!(!trial.has_other(&b));
        trial.beside(&a, (now, now));
        for _ in 0..9 {
            for other in [&b, &c] {
                trial.frame(other, false);
                assert!(trial.has_other(other) && !trial.has_other(&a));
            }
            trial.frame(&a, false);
        }
        for _ in 0..2 {
            trial.frame(&b, false);
            trial.frame(&c, true);
            assert!(trial.is(&a));
        }
        trial.frame(&b, false);
        assert!(trial.is(&b));
        // One that gets no second runner is not waited for.
        for _ in 0..PATIENCE {
            trial.frame(&c, false);
            assert!(trial.is(&b));
            trial.frame(&b, false);
        }
        trial.frame(&b, false);
        trial.frame(&c, false);
        assert!(trial.is(&c));
        let (b, c) = (c, b);
        trial.beside(&b, (now, now));
        // Nothing is tried after an effect that is known.
        for _ in 0..3 {
            trial.frame(&c, true);
        }
        assert!(!trial.has_other(&c) && !trial.has_other(&a));
    }

    /// By its number, forward, backward and at a rate of 29.97.
    #[test]
    fn a_frame_has_its_place_whenever_it_is_planned() {
        let time = |i: i64| Time::from_flicks(i * 23_543_520);
        let places =
            |step: i64, of| [-2, -1, 0, 1, 2, 3].map(|i| place(time(i), time(i + step), of));
        assert_eq!(places(1, 3), [1, 2, 0, 1, 2, 0]);
        assert_eq!(places(-1, 3), [2, 1, 0, 2, 1, 0]);
        assert_eq!(places(1, 2), [0, 1, 0, 1, 0, 1]);
        assert_eq!(place(time(5), time(5), 3), 0);
    }

    /// Much dearer frames, several in a row, are tried again.
    #[test]
    fn other_settings_are_tried_again() {
        let mut dearer = Dearer::default();
        let found = Found {
            at_once: AtOnce::One,
            ms: 10.0,
            times: 1.0,
        };
        let [a, b] = ["/a/b", "/a/c"].map(|p| PrimPath::new(p).unwrap());
        let again = [50, 50, 11, 50, 50, 50].map(|ms| {
            assert!(!dearer.again(&b, found, Duration::from_millis(12)));
            dearer.again(&a, found, Duration::from_millis(ms))
        });
        assert_eq!(again, [false, false, false, false, false, true]);
    }

    #[test]
    fn usual_frames_are_in_the_middle_of_their_size() {
        let sizes = [(960, 540), (1920, 1080), (3840, 2160)].map(|(w, h)| size_of(w * h));
        assert_eq!(sizes, [9, 10, 11]);
        let around = [(1536, 864), (2560, 1440)].map(|(w, h)| size_of(w * h));
        assert_eq!(around, [10, 10]);
    }
}
