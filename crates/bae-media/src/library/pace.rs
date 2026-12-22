//! Per-sequence feedback for the two queues. Short windows compare the bytes
//! delivered by concurrent readers. A pause starts a fresh comparison.
use crate::sequence::SequencePlayback;
use crate::{FrameRate, Time};
use std::time::{Duration, Instant};

/// Map scheduled comp times through the local slope of the layer's
/// time mapping, including reverse and nested or stretched footage.
/// Quantize only at the end: several comp times can name one member.
pub(super) fn planned(
    clock: &SequencePlayback,
    previous: Option<(Time, Time)>,
    source: Time,
    rate: FrameRate,
) -> (f64, Vec<i64>) {
    let current = rate.time_to_frame(source);
    let Some((prior, then)) = previous else {
        return (0., Vec::new());
    };
    let dt = (clock.at - prior).as_seconds();
    let ds = (source - then).as_seconds();
    if dt == 0. || ds == 0. {
        return (0., Vec::new());
    }
    let moved = current.saturating_sub(rate.time_to_frame(then));
    // A scrub has no queued timeline. Stay close to the last gesture,
    // never extrapolating a jump across the composition.
    if clock.fps == 0. || dt.abs() > 0.25 || ds.abs() > 0.5 {
        if moved == 0 {
            return (0., Vec::new());
        }
        let step = if moved.unsigned_abs() <= super::READ_AHEAD_SKIP as u64 {
            moved
        } else {
            moved.signum()
        };
        return (
            0.,
            vec![
                current.saturating_add(step),
                current.saturating_add(2 * step),
            ],
        );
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
    (fps, members)
}

pub(super) const MAX_READERS: usize = 32;

#[derive(Default)]
pub(super) struct Pace {
    read: Duration,
    decode: Duration,
    bytes: u64,
    sample: Option<Sample>,
    previous: Option<(usize, f64)>,
    backoff: Option<(usize, Instant)>,
}

struct Sample {
    start: Instant,
    last: Instant,
    slots: usize,
    count: usize,
    bytes: u64,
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

    pub(super) fn read(&mut self, now: Instant, elapsed: Duration, bytes: u64, slots: usize) {
        if bytes == 0 {
            return;
        }
        self.read = smooth(self.read, elapsed);
        self.bytes = if self.bytes == 0 {
            bytes
        } else {
            (3 * self.bytes + bytes) / 4
        };
        let start = now - elapsed;
        let sample = self.sample.get_or_insert(Sample {
            start,
            last: now,
            slots,
            count: 0,
            bytes: 0,
        });
        if start > sample.last + Duration::from_millis(100) {
            *sample = Sample {
                start,
                last: now,
                slots,
                count: 0,
                bytes: 0,
            };
            self.previous = None;
        }
        sample.bytes += bytes;
        sample.count += 1;
        sample.last = now;
        sample.slots = sample.slots.max(slots);
        if sample.count < sample.slots.max(8) || now - sample.start < Duration::from_millis(100) {
            return;
        }
        let rate = sample.bytes as f64 / (now - sample.start).as_secs_f64();
        if let Some((old, baseline)) = self.previous
            && sample.slots > old
            && rate < baseline * 0.9
        {
            // Reprobe after the bottleneck (or a competing reader) can change.
            self.backoff = Some((old, now + Duration::from_secs(2)));
        }
        self.previous = Some((sample.slots, rate));
        self.sample = None;
    }

    /// Parallel reads, distance to read, distance to decode. A renderer can
    /// consume compressed input much farther ahead than full GPU frames.
    pub(super) fn window(&self, now: Instant, fps: f64, free: u64) -> (usize, usize, usize) {
        if free == 0 {
            return (1, 0, 0);
        }
        if fps <= 0. {
            return (2, 2, 2);
        }
        let limit = self
            .backoff
            .filter(|(_, until)| now < *until)
            .map_or(MAX_READERS, |(n, _)| n);
        let slots = ((self.read.as_secs_f64() * fps).ceil() as usize).clamp(1, limit);
        let buffers = (free / self.bytes.max(1)).min((MAX_READERS + 4) as u64) as usize;
        let distance = (slots + slots.clamp(2, 4)).min(buffers.saturating_sub(1));
        let decoding = (1 + (self.decode.as_secs_f64() * fps).ceil() as usize)
            .max(2)
            .min(distance);
        (slots.min(buffers.max(1)), distance, decoding)
    }
}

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
        assert_eq!(planned(&c, prev, t(28), comp), (240., vec![42, 58, 76]));
        assert_eq!(
            planned(&c, Some((t(8), t(108))), t(100), comp).1,
            vec![93, 85, 76]
        );
        c.upcoming = (1..=240).map(t).collect();
        let (fps, ahead) = planned(&c, Some((t(8), t(8))), t(16), FrameRate::FPS_29_97);
        assert!((fps - 29.97).abs() < 0.001);
        assert_eq!(ahead.len(), 30);
        assert!(ahead.windows(2).all(|w| w[1] == w[0] + 1));
        c.upcoming.clear();
        assert!(planned(&c, prev, t(28), comp).1.is_empty());
        c.fps = 0.;
        assert_eq!(
            planned(&c, Some((t(14), t(14))), t(16), comp).1,
            vec![18, 20]
        );
        assert_eq!(
            planned(&c, Some((t(18), t(18))), t(16), comp).1,
            vec![14, 12]
        );
        assert!(planned(&c, Some((t(8), t(16))), t(16), comp).1.is_empty());
        assert_eq!(
            planned(&c, Some((t(0), t(0))), t(300), comp).1,
            vec![301, 302]
        );
    }

    #[test]
    fn latency_sizes_the_read_window_but_not_the_decode_window() {
        let mut pace = Pace::default();
        let now = Instant::now();
        pace.read(now, Duration::from_millis(74), 432526, 1);
        pace.decoded(Duration::from_millis(12));
        assert_eq!(pace.window(now, 240., 768 << 20), (18, 22, 4));
        assert_eq!(pace.window(now, 240., 432526 * 3), (3, 2, 2));
        assert_eq!(pace.window(now, 0., 768 << 20), (2, 2, 2));
        assert_eq!(pace.window(now, 240., 0), (1, 0, 0));
        pace.read = Duration::from_millis(410);
        assert_eq!(pace.window(now, 240., 768 << 20).0, 32);
        pace.read = Duration::from_micros(500);
        assert_eq!(pace.window(now, 240., 768 << 20).0, 1);
    }

    #[test]
    fn slower_parallel_reads_back_off_then_reprobe() {
        let mut pace = Pace::default();
        let mut now = Instant::now();
        for (slots, ms) in [(2, 15), (4, 40)] {
            for _ in 0..8 {
                now += Duration::from_millis(ms);
                pace.read(now, Duration::from_millis(ms), 400000, slots);
            }
        }
        assert_eq!(pace.window(now, 240., 768 << 20).0, 2);
        assert!(pace.window(now + Duration::from_secs(3), 240., 768 << 20).0 > 2);
    }
}
