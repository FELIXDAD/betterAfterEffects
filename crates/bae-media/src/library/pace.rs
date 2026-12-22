//! Per-sequence feedback for the two queues. Short windows compare the bytes
//! delivered by concurrent readers. A pause starts a fresh comparison.
use crate::sequence::SequencePlayback;
use crate::{FrameRate, Time};
use std::time::{Duration, Instant};

/// The members to have ready next, after the visible one.
#[derive(Debug, Default, PartialEq)]
pub(super) struct Plan {
    /// Different members a second while playing, 0 for a scrub.
    pub fps: f64,
    /// Those the renderer asks for next, in its order.
    pub members: Vec<i64>,
    /// How far a scrub moves from one request to the next, backward below 0.
    /// 0 while playing.
    pub step: i64,
}

/// Map scheduled comp times through the local slope of the layer's
/// time mapping, including reverse and nested or stretched footage.
/// Quantize only at the end: several comp times can name one member.
pub(super) fn planned(
    clock: &SequencePlayback,
    previous: Option<(Time, Time)>,
    source: Time,
    rate: FrameRate,
) -> Plan {
    let current = rate.time_to_frame(source);
    let next_two = |toward: i64| Plan {
        members: (1..=2)
            .map(|n| current.saturating_add(n * toward))
            .collect(),
        step: toward,
        fps: 0.,
    };
    let Some((prior, then)) = previous else {
        // Just started: which way and how fast is known from the next frame on.
        return match clock.upcoming.first() {
            Some(next) => next_two(if *next < Time::ZERO { -1 } else { 1 }),
            None => Plan::default(),
        };
    };
    let dt = (clock.at - prior).as_seconds();
    let ds = (source - then).as_seconds();
    if dt == 0. || ds == 0. {
        return Plan::default();
    }
    let moved = current.saturating_sub(rate.time_to_frame(then));
    // A jump says nothing about the next one: stay close.
    if dt.abs() > 0.25 || ds.abs() > 0.5 {
        return match moved.signum() {
            0 => Plan::default(),
            toward => next_two(toward),
        };
    }
    // A scrub has no timeline: as far as anyone can tell it goes on like its
    // last move.
    if clock.fps == 0. {
        return match moved.signum() {
            0 => Plan::default(),
            toward if moved.unsigned_abs() > SCRUB_AHEAD as u64 => next_two(toward),
            _ => Plan {
                fps: 0.,
                members: (1..=SCRUB_AHEAD as i64)
                    .map(|n| current.saturating_add(n * moved))
                    .collect(),
                step: moved,
            },
        };
    }
    let slope = ds / dt;
    let fps = clock
        .fps
        .min(rate.as_f64() * clock.speed * slope.abs())
        .clamp(0., 240.);
    let mut members = Vec::with_capacity(clock.upcoming.len());
    for offset in &clock.upcoming {
        let time = Time::from_seconds(source.as_seconds() + offset.as_seconds() * slope);
        let index = rate.time_to_frame(time);
        if index != current && !members.contains(&index) {
            members.push(index);
        }
    }
    Plan {
        fps,
        members,
        step: 0,
    }
}

impl Plan {
    /// What to read, in order: first the `decode` members asked for next, to
    /// have as pictures, then with `all` every one on a scrub's way, which
    /// may stop elsewhere.
    pub(super) fn reads(
        &self,
        current: i64,
        distance: usize,
        decode: usize,
        all: bool,
    ) -> Vec<i64> {
        let mut reads: Vec<i64> = self.members.iter().copied().take(decode).collect();
        let toward = self.step.signum();
        let near = (1..=distance as i64).map(|n| current.saturating_add(n * toward));
        let rest = self.members.iter().copied().skip(decode);
        for index in near.filter(|_| all && toward != 0).chain(rest) {
            if reads.len() >= distance {
                break;
            }
            if index != current && !reads.contains(&index) {
                reads.push(index);
            }
        }
        reads
    }
}

pub(super) const MAX_READERS: usize = 32;
/// As many members as there are decode workers at most.
pub(super) const MAX_DECODES: usize = 16;

#[derive(Default)]
pub(super) struct Pace {
    read: Duration,
    /// A read with no other at the same time.
    solo: Duration,
    decode: Duration,
    bytes: u64,
    sample: Option<Sample>,
    previous: Option<(usize, f64)>,
    limit: Option<Limit>,
}

/// More reads at once than `slots` bring nothing: `rate` members a second is
/// what the disk or the network gives.
#[derive(Clone, Copy, Debug)]
struct Limit {
    slots: usize,
    rate: f64,
    until: Instant,
    /// How long it holds; longer when the link was full again right after.
    holds: Duration,
}

/// After this long (at most, for a link that stays full) a [`Limit`] is tried
/// again: the bottleneck, or somebody else using it, can change.
const LIMITED: Duration = Duration::from_secs(2);
const LIMITED_MOST: Duration = Duration::from_secs(8);
/// Quicker reads come from a cache and say nothing about the disk.
const CACHED: Duration = Duration::from_millis(2);

struct Sample {
    start: Instant,
    last: Instant,
    slots: usize,
    count: usize,
    /// All reads together.
    took: Duration,
}

fn smooth(old: Duration, new: Duration) -> Duration {
    if old.is_zero() {
        new
    } else {
        (old * 3 + new) / 4
    }
}

impl Pace {
    pub(super) fn decoded(&mut self, elapsed: Duration) {
        self.decode = smooth(self.decode, elapsed);
    }

    /// A read is over, `slots` were on their way when it began. `bytes`: how
    /// many it brought, 0 when nobody wanted them any more.
    pub(super) fn read(&mut self, now: Instant, elapsed: Duration, bytes: u64, slots: usize) {
        self.read = smooth(self.read, elapsed);
        if slots <= 1 && elapsed >= CACHED {
            self.solo = smooth(self.solo, elapsed);
        }
        self.bytes = match (self.bytes, bytes) {
            (old, 0) => old,
            (0, new) => new,
            (old, new) => (3 * old + new) / 4,
        };
        let start = now - elapsed;
        let limit = self.limit(now);
        if limit.is_some_and(|limit| slots > limit.slots) {
            // Started before the limit: they still wait for each other.
            self.sample = None;
            return;
        }
        let fresh = Sample {
            start: now,
            last: now,
            slots: 0,
            count: 0,
            took: Duration::ZERO,
        };
        // Counted from the end of the read before: from the start of its
        // first one a window would hold the time of two.
        let Some(sample) = self
            .sample
            .as_mut()
            .filter(|sample| start <= sample.last + Duration::from_millis(100))
        else {
            self.sample = Some(fresh);
            self.previous = None;
            return;
        };
        sample.count += 1;
        sample.took += elapsed;
        sample.last = now;
        sample.slots = sample.slots.max(slots);
        if sample.count < 8 || now - sample.start < Duration::from_millis(100) {
            return;
        }
        let rate = sample.count as f64 / (now - sample.start).as_secs_f64();
        let slots = sample.slots;
        // They take much longer than one alone.
        let took = sample.took / sample.count as u32;
        let crowded = !self.solo.is_zero() && took > 2 * self.solo;
        self.sample = Some(fresh);
        let holds = match self.limit {
            Some(last) if now < last.until + LIMITED => (last.holds * 2).min(LIMITED_MOST),
            _ => LIMITED,
        };
        let limited = |slots, rate| {
            Some(Limit {
                slots,
                rate,
                until: now + holds,
                holds,
            })
        };
        if let Some(limit) = limit {
            let at_once = rate * took.as_secs_f64();
            if at_once > slots as f64 * 0.7 && rate < limit.rate * 0.75 {
                // Fewer at once bring less: it is not the link that is full,
                // the one alone was only lucky.
                self.solo = took;
                self.limit = None;
            }
        } else if crowded {
            // They wait for each other. As many as arrive while one is on its
            // way keep the link busy; the visible one has fewer before it.
            let busy = (rate * self.solo.as_secs_f64() * 1.5).ceil() as usize + 1;
            self.limit = limited(busy.min(slots), rate);
        } else if let Some((old, baseline)) = self.previous
            && slots > old
            && rate < baseline * 0.9
        {
            self.limit = limited(old, baseline);
        }
        self.previous = Some((slots, rate));
    }

    fn limit(&self, now: Instant) -> Option<Limit> {
        self.limit.filter(|limit| now < limit.until)
    }

    /// Of `slots` reads at once, how many the link can take now.
    pub(super) fn allowed(&self, now: Instant, slots: usize) -> usize {
        self.limit(now)
            .map_or(slots, |limit| slots.min(limit.slots))
    }

    /// How long a read takes, without the ones it waits for on a full link:
    /// more reads at once because they take longer would only fill it more.
    fn latency(&self, now: Instant) -> f64 {
        let most = match self.limit(now) {
            _ if self.solo.is_zero() => self.read,
            Some(_) => self.solo,
            None => 2 * self.solo,
        };
        self.read.min(most).as_secs_f64()
    }

    /// Parallel reads, distance to read, distance to decode. A renderer can
    /// consume compressed input much farther ahead than full GPU frames.
    /// `late`: the renderer has been waiting for them. As many as it takes
    /// to keep up would never get ahead of it again; twice as many do.
    pub(super) fn window(
        &self,
        now: Instant,
        fps: f64,
        late: bool,
        free: u64,
    ) -> (usize, usize, usize) {
        if free == 0 {
            return (1, 0, 0);
        }
        if fps <= 0. {
            return (2, 2, 2);
        }
        let limit = self.limit(now).map_or(MAX_READERS, |limit| limit.slots);
        let slots = (self.latency(now) * fps).ceil() as usize;
        let slots = if late { 2 * slots } else { slots }.clamp(1, limit);
        let buffers = (free / self.bytes.max(1)).min((MAX_READERS + 4) as u64) as usize;
        let decoding = (self.decode.as_secs_f64() * fps).ceil() as usize;
        let decoding = 1 + if late { 2 * decoding } else { decoding };
        // A disk quicker than the decoder: those to decode set how far.
        let distance = (slots + slots.clamp(2, 4))
            .max(decoding.min(MAX_DECODES))
            .min(buffers.saturating_sub(1));
        let decoding = decoding.max(2).min(distance);
        (slots.min(buffers.max(1)), distance, decoding)
    }

    /// Whether reading every member brings each in time.
    pub(super) fn keeps_up(&self, now: Instant, fps: f64) -> bool {
        match self.limit(now) {
            Some(limit) => limit.rate >= fps,
            None => self.latency(now) * fps <= MAX_READERS as f64,
        }
    }

    /// A scrub's [`Pace::window`] while the playhead passes `speed` members a
    /// second (0 when it just moved after a rest), and whether to read all of
    /// them: what it reaches before a read started now is there, and half as
    /// much again. A link that cannot bring every member on the way only gets
    /// the ones where the playhead should stop, `step` apart.
    pub(super) fn scrub_window(
        &self,
        now: Instant,
        speed: f64,
        step: i64,
        free: u64,
    ) -> ((usize, usize, usize), bool) {
        if free == 0 {
            return ((1, 0, 0), false);
        }
        let all = self.keeps_up(now, speed);
        let buffers = (free / self.bytes.max(1)).min(SCRUB_AHEAD as u64) as usize;
        let limit = self.limit(now).map_or(SCRUB_AHEAD, |limit| limit.slots);
        let step = step.unsigned_abs().max(1) as usize;
        let passed = |seconds: f64| (speed * seconds).ceil() as usize;
        let passes = passed(self.latency(now) * 1.5);
        let distance = if all {
            passes + 2
        } else {
            passes.div_ceil(step) + 1
        };
        let distance = distance.min(buffers.max(1)).min(limit.max(2));
        let decode = passed(self.decode.as_secs_f64() * 1.5 + SCRUB_DRAW);
        let decode = decode.div_ceil(step) + 1;
        let decode = decode.clamp(2, SCRUB_DECODE).min(distance);
        ((distance, distance, decode), all)
    }
}

/// A scrub reads and decodes this many members ahead at most: the playhead
/// can turn around any time.
const SCRUB_AHEAD: usize = 24;
const SCRUB_DECODE: usize = 4;
/// About how long drawing the next picture of a scrub takes, in seconds.
const SCRUB_DRAW: f64 = 1. / 60.;

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn scheduled_frames_follow_stretch_reverse_and_slow_footage() {
        let comp = FrameRate::new(240, 1);
        let t = |i| comp.frame_to_time(i);
        let mut c = SequencePlayback {
            at: t(16),
            fps: 240.,
            speed: 1.,
            upcoming: vec![t(7), t(15), t(15), t(24)],
        };
        let prev = Some((t(8), t(12)));
        let plan = planned(&c, prev, t(28), comp);
        assert_eq!(plan.fps, 240.);
        assert_eq!(plan.members, [42, 58, 76]);
        assert_eq!(
            planned(&c, Some((t(8), t(108))), t(100), comp).members,
            [93, 85, 76]
        );
        c.upcoming = (1..=240).map(t).collect();
        let plan = planned(&c, Some((t(8), t(8))), t(16), FrameRate::FPS_29_97);
        assert!((plan.fps - 29.97).abs() < 0.001);
        assert_eq!(plan.members.len(), 30);
        assert!(plan.members.windows(2).all(|w| w[1] == w[0] + 1));
        c.upcoming.clear();
        assert!(planned(&c, prev, t(28), comp).members.is_empty());
    }

    /// The viewer asks for every fourth frame, the ones between are drawn for
    /// the cache after those, and the loop's start comes up: as asked for.
    #[test]
    fn reads_follow_the_order_of_the_renderer() {
        let comp = FrameRate::new(240, 1);
        let t = |i| comp.frame_to_time(i);
        let c = SequencePlayback {
            at: t(20),
            fps: 240.,
            speed: 1.,
            upcoming: [24, 28, 17, 18, 19, 21, 0].map(|i| t(i - 20)).to_vec(),
        };
        let plan = planned(&c, Some((t(23), t(23))), t(20), comp);
        assert_eq!(plan.members, [24, 28, 17, 18, 19, 21, 0]);
        assert_eq!(plan.reads(20, 8, 2, false), plan.members);
        assert_eq!(plan.reads(20, 3, 2, false), [24, 28, 17]);
    }

    #[test]
    fn scrubs_and_jumps_stay_close() {
        let comp = FrameRate::new(240, 1);
        let t = |i| comp.frame_to_time(i);
        let mut c = SequencePlayback {
            at: t(16),
            fps: 0.,
            speed: 0.,
            upcoming: Vec::new(),
        };
        let from = |c: &SequencePlayback, i, source| planned(c, Some((t(i), t(i))), source, comp);
        // Where it stops next if it goes on like that, whichever way, and
        // every member until there.
        let plan = from(&c, 14, t(16));
        assert_eq!((&plan.members[..3], plan.step), (&[18, 20, 22][..], 2));
        assert_eq!(plan.reads(16, 4, 2, true), [18, 20, 17, 19]);
        assert_eq!(plan.reads(16, 3, 2, false), [18, 20, 22]);
        let plan = from(&c, 19, t(16));
        assert_eq!((&plan.members[..2], plan.step), (&[13, 10][..], -3));
        assert_eq!(plan.reads(16, 5, 2, true), [13, 10, 15, 14, 12]);
        // The same member, a big step and a jump.
        assert_eq!(
            planned(&c, Some((t(8), t(16))), t(16), comp),
            Plan::default()
        );
        c.at = t(56);
        assert_eq!(from(&c, 16, t(56)).members, [57, 58]);
        c.at = t(300);
        assert_eq!(from(&c, 0, t(300)).members, [301, 302]);
        // Playback that just started.
        assert_eq!(planned(&c, None, t(300), comp), Plan::default());
        c.upcoming = vec![t(-1), t(-2)];
        assert_eq!(planned(&c, None, t(300), comp).members, [299, 298]);
    }

    /// The longer a read takes and the faster the playhead goes, the farther
    /// ahead it must start; after a rest only the next ones are read.
    #[test]
    fn a_scrub_reads_as_far_as_the_playhead_gets_meanwhile() {
        let mut pace = Pace::default();
        let now = Instant::now();
        pace.read(now, Duration::from_millis(80), 400_000, 1);
        pace.decoded(Duration::from_millis(10));
        let window = |speed, free| pace.scrub_window(now, speed, 3, free);
        assert_eq!(window(90., 768 << 20), ((13, 13, 2), true));
        assert_eq!(window(30., 768 << 20), ((6, 6, 2), true));
        assert_eq!(window(0., 768 << 20), ((2, 2, 2), true));
        assert_eq!(window(90., 900_000), ((2, 2, 2), true));
        assert_eq!(window(90., 0), ((1, 0, 0), false));
        // 48 at once would be needed: only where it stops.
        assert_eq!(window(600., 768 << 20), ((24, 24, 4), false));
        // Decoding is slow: farther ahead.
        pace.decode = Duration::from_millis(60);
        let window = pace.scrub_window(now, 90., 3, 768 << 20);
        assert_eq!(window, ((13, 13, 4), true));
    }

    #[test]
    fn latency_sizes_the_read_window_but_not_the_decode_window() {
        let mut pace = Pace::default();
        let now = Instant::now();
        pace.read(now, Duration::from_millis(74), 432526, 1);
        pace.decoded(Duration::from_millis(12));
        assert_eq!(pace.window(now, 240., false, 768 << 20), (18, 22, 4));
        assert_eq!(pace.window(now, 60., false, 768 << 20), (5, 9, 2));
        assert_eq!(pace.window(now, 60., true, 768 << 20), (10, 14, 3));
        assert_eq!(pace.window(now, 240., false, 432526 * 3), (3, 2, 2));
        assert_eq!(pace.window(now, 0., false, 768 << 20), (2, 2, 2));
        assert_eq!(pace.window(now, 240., false, 0), (1, 0, 0));
        // Quick reads, slow decoding: many decode at once all the same.
        let mut quick = Pace::default();
        quick.read(now, Duration::from_millis(3), 432526, 1);
        quick.decoded(Duration::from_millis(40));
        assert_eq!(quick.window(now, 240., false, 768 << 20), (1, 11, 11));
        assert_eq!(quick.window(now, 240., true, 768 << 20), (2, 16, 16));
        pace.read = Duration::from_millis(410);
        assert_eq!(pace.window(now, 240., false, 768 << 20).0, 32);
        pace.read = Duration::from_micros(500);
        assert_eq!(pace.window(now, 240., false, 768 << 20).0, 1);
    }

    #[test]
    fn slower_parallel_reads_back_off_then_reprobe() {
        let mut pace = Pace::default();
        let mut now = Instant::now();
        for (slots, ms) in [(2, 15), (4, 40)] {
            for _ in 0..9 {
                now += Duration::from_millis(ms);
                pace.read(now, Duration::from_millis(ms), 400000, slots);
            }
        }
        assert_eq!(pace.window(now, 240., false, 768 << 20).0, 2);
        let later = now + LIMITED;
        assert!(pace.window(later, 240., false, 768 << 20).0 > 2);
    }

    /// `n` reads done, `at_once` of them on their way at a time, `rate` a
    /// second in all.
    fn reads(pace: &mut Pace, now: &mut Instant, n: usize, at_once: usize, rate: f64) {
        for _ in 0..n {
            *now += Duration::from_secs_f64(1. / rate);
            let took = Duration::from_secs_f64(at_once as f64 / rate);
            pace.read(*now, took, 400_000, at_once);
        }
    }

    /// A link that gives 40 members a second, 70 ms away: ten reads at once
    /// only wait for each other. Not every member can come in time then.
    #[test]
    fn a_full_link_gets_as_many_reads_as_it_can_answer() {
        let mut pace = Pace::default();
        let mut now = Instant::now();
        pace.read(now, Duration::from_millis(70), 400_000, 1);
        assert!(pace.keeps_up(now, 240.));
        reads(&mut pace, &mut now, 20, 10, 40.);
        let (slots, distance, _) = pace.window(now, 60., true, 768 << 20);
        assert_eq!((slots, distance), (6, 10));
        assert!(!pace.keeps_up(now, 60.) && pace.keeps_up(now, 30.));
        let (window, all) = pace.scrub_window(now, 90., 3, 768 << 20);
        assert_eq!((window, all), ((5, 5, 2), false));
        // The same rate with that many: it is the link, and tried again later
        // each time.
        assert_eq!(pace.allowed(now, 24), 6);
        reads(&mut pace, &mut now, 60, 6, 40.);
        assert_eq!(pace.allowed(now, 24), 6);
        now += LIMITED / 2;
        assert_eq!(pace.allowed(now, 24), 24);
        reads(&mut pace, &mut now, 10, 24, 40.);
        assert_eq!(pace.allowed(now + LIMITED, 24), 6);
        assert_eq!(pace.allowed(now + 2 * LIMITED, 24), 24);
    }

    /// One quick answer from the server's own cache, then its disks: many
    /// reads at once are what brings the pictures, so they stay.
    #[test]
    fn a_lucky_first_read_does_not_hold_the_others_back() {
        let mut pace = Pace::default();
        let mut now = Instant::now();
        pace.read(now, Duration::from_millis(5), 400_000, 1);
        // 16 at once, each 80 ms: 200 a second.
        reads(&mut pace, &mut now, 24, 16, 200.);
        let few = pace.window(now, 240., false, 768 << 20).0;
        assert!(few < 8, "{few}");
        // With those few it is far less.
        reads(&mut pace, &mut now, 12, few, few as f64 / 0.08);
        assert!(pace.window(now, 240., false, 768 << 20).0 >= 16);
    }
}
