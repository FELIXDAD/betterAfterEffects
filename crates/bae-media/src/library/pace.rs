//! Per-sequence feedback for the two queues. Short windows compare the bytes
//! delivered by concurrent readers. A pause starts a fresh comparison.
use std::time::{Duration, Instant};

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
        if fps <= 0. || free == 0 {
            return (1, 0, 0);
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
    fn latency_sizes_the_read_window_but_not_the_decode_window() {
        let mut pace = Pace::default();
        let now = Instant::now();
        pace.read(now, Duration::from_millis(74), 432526, 1);
        pace.decoded(Duration::from_millis(12));
        assert_eq!(pace.window(now, 240., 768 << 20), (18, 22, 4));
        assert_eq!(pace.window(now, 240., 432526 * 3), (3, 2, 2));
        assert_eq!(pace.window(now, 0., 768 << 20), (1, 0, 0));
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
