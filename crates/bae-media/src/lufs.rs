//! How loud a sound is to people, all of it together, in LUFS: ITU-R BS.1770-4 with its two
//! gates, as broadcasters ask for it.

use crate::{AudioSource, MediaError};

/// So many samples are read at once.
const BLOCK: u64 = 48_000;
/// Quieter than this counts as silence, and so much below what is left counts as a pause.
const SILENT: f64 = -70.0;
const PAUSE: f64 = -10.0;

/// One filter of second order, for one channel.
#[derive(Clone, Copy, Debug, Default)]
struct Filter {
    b: [f64; 3],
    a: [f64; 2],
    z: [f64; 2],
}

impl Filter {
    fn new(b: [f64; 3], a: [f64; 3]) -> Self {
        Filter {
            b: b.map(|v| v / a[0]),
            a: [a[1] / a[0], a[2] / a[0]],
            z: [0.0; 2],
        }
    }

    /// The first of the two of the standard: what a head does, louder from 1.5 kHz on. (The
    /// standard has numbers for 48 kHz only; these are the filter they are of.)
    fn head(rate: f64) -> Self {
        let (hz, q) = (1_681.974_450_955_533, 0.707_175_236_955_419_6);
        let gain: f64 = 3.999_843_853_973_347;
        let k = (std::f64::consts::PI * hz / rate).tan();
        let high = 10_f64.powf(gain / 20.0);
        let band = high.powf(0.499_666_774_154_541_6);
        let b = [
            high + band * k / q + k * k,
            2.0 * (k * k - high),
            high - band * k / q + k * k,
        ];
        let a = [
            1.0 + k / q + k * k,
            2.0 * (k * k - 1.0),
            1.0 - k / q + k * k,
        ];
        Filter::new(b, a)
    }

    /// The second one: less of what is very low.
    fn low(rate: f64) -> Self {
        let (hz, q) = (38.135_470_876_024_44, 0.500_327_037_323_877_3);
        let k = (std::f64::consts::PI * hz / rate).tan();
        let a = [
            1.0 + k / q + k * k,
            2.0 * (k * k - 1.0),
            1.0 - k / q + k * k,
        ];
        let mut own = Filter::new([0.0; 3], a);
        own.b = [1.0, -2.0, 1.0];
        own
    }

    fn next(&mut self, x: f64) -> f64 {
        let y = self.b[0] * x + self.z[0];
        self.z[0] = self.b[1] * x - self.a[0] * y + self.z[1];
        self.z[1] = self.b[2] * x - self.a[1] * y;
        y
    }
}

fn level(power: f64) -> f64 {
    -0.691 + 10.0 * power.log10()
}

/// The loudness of the parts `from`..`to` of a sound, in its samples, all of them together.
/// `None`: there is nothing to be heard, or less than four tenths of a second.
pub fn integrated(
    source: &mut dyn AudioSource,
    parts: &[(u64, u64)],
) -> Result<Option<f64>, MediaError> {
    let info = source.info();
    let (rate, channels) = (f64::from(info.sample_rate.max(1)), info.channels.max(1));
    let channels = usize::from(channels);
    let mut all = Vec::new();
    for &(from, to) in parts {
        let mut meter = Meter::new(rate, channels);
        let mut at = from;
        while at < to {
            let read = source.read(at, BLOCK.min(to - at))?;
            let got = (read.samples.len() / channels) as u64;
            if got == 0 {
                break;
            }
            meter.push(&read.samples);
            at += got;
        }
        all.push(meter.tenths(|_| 1.0));
    }
    let all: Vec<&[f64]> = all.iter().map(Vec::as_slice).collect();
    Ok(of_tenths(&all))
}

/// Listens to one sound from its beginning on.
pub(crate) struct Meter {
    filters: Vec<(Filter, Filter)>,
    weights: Vec<f64>,
    rate: usize,
    count: usize,
    /// The power of all samples of every millisecond.
    powers: Vec<f64>,
}

impl Meter {
    pub fn new(rate: f64, channels: usize) -> Self {
        // (Left, right, middle, the one for the low: that does not count; those behind count
        // more.)
        let weight = |c: usize| match (channels, c) {
            (6.., 3) => 0.0,
            (6.., 4..) | (4 | 5, 3..) => 1.41,
            _ => 1.0,
        };
        Meter {
            filters: vec![(Filter::head(rate), Filter::low(rate)); channels],
            weights: (0..channels).map(weight).collect(),
            rate: rate.round().max(1.0) as usize,
            count: 0,
            powers: Vec::new(),
        }
    }

    pub fn push(&mut self, samples: &[f32]) {
        for frame in samples.chunks_exact(self.filters.len()) {
            let mut sum = 0.0;
            let all = frame.iter().zip(&mut self.filters).zip(&self.weights);
            for ((x, (head, low)), weight) in all {
                let y = low.next(head.next(f64::from(*x)));
                sum += weight * y * y;
            }
            let at = self.count * 1000 / self.rate;
            if self.powers.len() <= at {
                self.powers.push(0.0);
            }
            self.powers[at] += sum;
            self.count += 1;
        }
    }

    /// The power of every tenth of a second, with `left` of what is heard in a millisecond.
    pub fn tenths(&self, left: impl Fn(usize) -> f64) -> Vec<f64> {
        let tenth = self.rate as f64 / 10.0;
        let whole = (self.count as f64 / tenth) as usize;
        let all = self.powers.chunks_exact(100).take(whole).enumerate();
        let one = |(n, own): (usize, &[f64])| {
            let own = own.iter().enumerate();
            own.map(|(i, power)| power * left(n * 100 + i).powi(2))
                .sum::<f64>()
                / tenth
        };
        all.map(one).collect()
    }
}

/// The loudness of parts of which the power of every tenth of a second is known.
pub(crate) fn of_tenths(parts: &[&[f64]]) -> Option<f64> {
    // (Four of them are one block, three of those the next.)
    let blocks = parts.iter().flat_map(|tenths| tenths.windows(4));
    let blocks: Vec<f64> = blocks.map(|w| w.iter().sum::<f64>() / 4.0).collect();
    let mean = |least: f64| {
        let own = blocks.iter().filter(|p| level(**p) > least);
        let (sum, count) = own.fold((0.0, 0_usize), |(s, n), p| (s + p, n + 1));
        (count > 0).then(|| sum / count as f64)
    };
    let least = (level(mean(SILENT)?) + PAUSE).max(SILENT);
    mean(least).map(level)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::MemoryAudio;

    fn tone(rate: u32, seconds: f64, hz: f64, amplitude: f64) -> Vec<f32> {
        let count = (f64::from(rate) * seconds) as usize;
        let turn = std::f64::consts::TAU * hz / f64::from(rate);
        let one = |i: usize| ((i as f64 * turn).sin() * amplitude) as f32;
        (0..count).flat_map(|i| [one(i); 2]).collect()
    }

    fn loud(rate: u32, samples: Vec<f32>) -> Option<f64> {
        let count = samples.len() as u64 / 2;
        let mut source = MemoryAudio::new(rate, 2, samples);
        integrated(&mut source, &[(0, count)]).unwrap()
    }

    /// A tone of 1 kHz in both channels is as loud as its peak says (EBU Tech 3341, 1 and 2), at
    /// every rate; what is silent before and after it, or much quieter, does not count (3).
    #[test]
    fn as_the_standard_has_it() {
        for rate in [44_100, 48_000, 96_000] {
            for db in [-23.0, -33.0] {
                let own = loud(rate, tone(rate, 5.0, 1000.0, 10_f64.powf(db / 20.0)));
                assert!((own.unwrap() - db).abs() < 0.1, "{rate} {db}: {own:?}");
            }
        }
        let part = |seconds, db: f64| tone(48_000, seconds, 1000.0, 10_f64.powf(db / 20.0));
        let all = [part(5.0, -36.0), part(20.0, -23.0), part(5.0, -36.0)].concat();
        assert!((loud(48_000, all).unwrap() + 23.0).abs() < 0.1);
        let all = [vec![0.0; 960_000], part(10.0, -23.0)].concat();
        assert!((loud(48_000, all).unwrap() + 23.0).abs() < 0.1);
        assert_eq!(loud(48_000, vec![0.0; 480_000]), None);
        // Low ones are quieter to people, high ones louder.
        let one = |hz| loud(48_000, tone(48_000, 3.0, hz, 0.1)).unwrap();
        assert!(one(40.0) < one(1000.0) - 3.0 && one(5000.0) > one(1000.0) + 2.0);
    }
}
