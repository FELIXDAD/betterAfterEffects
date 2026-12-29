//! A whole mix made as loud as it is wanted (loudness normalization): it is listened to once,
//! and what would get louder than it may is held back, a little before it comes already.

use crate::MediaError;
use crate::lufs::{self, Meter};
use crate::mix::AudioMix;

/// What a mix is to be like.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Target {
    /// How loud all of it is, in LUFS.
    pub loudness: f64,
    /// How loud no moment of it may be, in dB (true peak).
    pub most: f64,
}

/// How much louder a mix gets, from one moment to the next.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Level {
    /// The sample it begins with, and how many there are in a second.
    first: i64,
    rate: u32,
    gain: f32,
    /// Of every millisecond, how much of that is left. Empty: all of it, everywhere.
    held: Vec<f32>,
}

// (There is no NaN in it.)
impl Eq for Level {}

/// What is held back is so for so many milliseconds before and after it.
const AROUND: usize = 5;
/// And comes back in about as many.
const COMES_BACK: f64 = 80.0;
/// Nobody wants what is nearly silent to be this much louder, in dB.
const LOUDEST: f64 = 40.0;
/// So often it is tried how much louder it has to get where some of it is held back.
const ROUNDS: usize = 12;

impl Level {
    /// Listens to the samples `from`..`to` of a mix. `goes_on` is told how much of it was
    /// listened to; `None`: it said no, or there is nothing to be heard.
    pub fn of(
        mix: &mut AudioMix,
        (from, to): (i64, i64),
        (rate, mono): (u32, bool),
        target: Target,
        mut goes_on: impl FnMut(f64) -> bool,
    ) -> Result<Option<Self>, MediaError> {
        let mut heard = Heard::new(rate, mono);
        let mut block = Vec::new();
        let mut at = from;
        while at < to {
            if !goes_on((at - from) as f64 / (to - from) as f64) {
                return Ok(None);
            }
            let count = (to - at).min(i64::from(rate));
            block.resize(count as usize, [0.0; 2]);
            mix.render(at, rate, &mut block)?;
            heard.push(&block);
            at += count;
        }
        Ok(heard.level(from, target))
    }

    /// Of a block of the mix that begins with the sample `start`.
    pub fn apply(&self, start: i64, block: &mut [[f32; 2]]) {
        let each = f64::from(self.rate) / 1000.0;
        for (i, frame) in block.iter_mut().enumerate() {
            let at = ((start - self.first) as f64 + i as f64) / each;
            let gain = self.gain * self.left(at);
            *frame = frame.map(|v| v * gain);
        }
    }

    /// How much is left at a time, in milliseconds.
    fn left(&self, at: f64) -> f32 {
        let Some(last) = self.held.len().checked_sub(1) else {
            return 1.0;
        };
        // (What was measured is of the middle of each.)
        let at = (at - 0.5).clamp(0.0, last as f64);
        let (i, part) = (at as usize, at.fract() as f32);
        self.held[i] * (1.0 - part) + self.held[(i + 1).min(last)] * part
    }
}

/// What was heard of a mix.
struct Heard {
    rate: u32,
    mono: bool,
    meter: Meter,
    /// The loudest moment of each millisecond.
    peaks: Vec<f32>,
    /// The last samples of what was before.
    last: Vec<[f32; 2]>,
    count: usize,
    between: [[f32; TAPS]; 3],
}

/// So many samples say what is between the two in their middle.
const TAPS: usize = 16;

impl Heard {
    fn new(rate: u32, mono: bool) -> Self {
        // What is a quarter, a half and three quarters of the way from one sample to the next
        // (the standard measures four times as many as there are).
        let tap = |part: f64, k: usize| {
            let x = k as f64 - (TAPS / 2 - 1) as f64 - part;
            let turn = std::f64::consts::PI * x;
            let window = 0.5 + 0.5 * (turn / (TAPS / 2) as f64).cos();
            (turn.sin() / turn * window) as f32
        };
        Heard {
            rate,
            mono,
            meter: Meter::new(f64::from(rate), if mono { 1 } else { 2 }),
            peaks: Vec::new(),
            last: vec![[0.0; 2]; TAPS - 1],
            count: 0,
            between: [0.25, 0.5, 0.75].map(|part| std::array::from_fn(|k| tap(part, k))),
        }
    }

    fn push(&mut self, block: &[[f32; 2]]) {
        let block: Vec<[f32; 2]> = match self.mono {
            true => {
                let one = |[l, r]: &[f32; 2]| [(l + r) * 0.5; 2];
                block.iter().map(one).collect()
            }
            false => block.to_vec(),
        };
        match self.mono {
            true => {
                let one: Vec<f32> = block.iter().map(|[l, _]| *l).collect();
                self.meter.push(&one);
            }
            false => self.meter.push(block.as_flattened()),
        }
        // The middle of the window is eight samples back.
        let mut all = std::mem::take(&mut self.last);
        all.extend_from_slice(&block);
        for window in all.windows(TAPS) {
            let own = window[TAPS / 2 - 1];
            let mut most = own[0].abs().max(own[1].abs());
            for taps in &self.between {
                let (mut l, mut r) = (0.0_f32, 0.0_f32);
                for (tap, frame) in taps.iter().zip(window) {
                    l += tap * frame[0];
                    r += tap * frame[1];
                }
                most = most.max(l.abs()).max(r.abs());
            }
            let at = self.count.saturating_sub(TAPS / 2);
            let bin = at * 1000 / self.rate.max(1) as usize;
            if self.peaks.len() <= bin {
                self.peaks.resize(bin + 1, 0.0);
            }
            self.peaks[bin] = self.peaks[bin].max(most);
            self.count += 1;
        }
        self.last = all.split_off(all.len() - (TAPS - 1));
    }

    fn level(self, first: i64, target: Target) -> Option<Level> {
        let loud = |held: &[f32]| {
            let left = |i: usize| held.get(i).map_or(1.0, |g| f64::from(*g));
            lufs::of_tenths(&[&self.meter.tenths(left)])
        };
        let before = loud(&[])?;
        let most = 10_f64.powf(target.most / 20.0);
        let mut db = (target.loudness - before).min(LOUDEST);
        let mut held = Vec::new();
        // (What is held back makes it quieter, so all of it has to get louder, and so on.)
        for round in 0..=ROUNDS {
            held = holding(&self.peaks, 10_f64.powf(db / 20.0), most);
            if held.is_empty() || round == ROUNDS {
                break;
            }
            let Some(now) = loud(&held).map(|l| l + db) else {
                break;
            };
            let missing = target.loudness - now;
            if missing < 0.05 || db >= LOUDEST {
                break;
            }
            db = (db + missing).min(LOUDEST);
        }
        Some(Level {
            first,
            rate: self.rate,
            gain: 10_f64.powf(db / 20.0) as f32,
            held,
        })
    }
}

/// How much of `gain` is left in every millisecond so that no moment gets louder than `most`.
/// Empty: all of it.
fn holding(peaks: &[f32], gain: f64, most: f64) -> Vec<f32> {
    let may = |peak: &f32| (most / (f64::from(*peak) * gain).max(1e-9)).min(1.0);
    let may: Vec<f64> = peaks.iter().map(may).collect();
    if may.iter().all(|m| *m >= 1.0) {
        return Vec::new();
    }
    let around = |i: usize, by: usize| i.saturating_sub(by)..(i + by + 1).min(may.len());
    // The least around each (one more, for what is between two of them); it comes back slowly.
    let back = 1.0 - (-1.0 / COMES_BACK).exp();
    let mut last = 1.0_f64;
    let slow = (0..may.len()).map(|i| {
        let least = may[around(i, AROUND + 1)]
            .iter()
            .copied()
            .fold(1.0, f64::min);
        last = least.min(last + (1.0 - last) * back);
        last
    });
    let slow: Vec<f64> = slow.collect();
    // The mean around each: none of those is more than it may be in the middle.
    let mean = |i: usize| {
        let own = &slow[around(i, AROUND)];
        (own.iter().sum::<f64>() / own.len() as f64) as f32
    };
    (0..slow.len()).map(mean).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: u32 = 48_000;

    fn tone(seconds: f64, hz: f64, db: f64) -> Vec<[f32; 2]> {
        let much = 10_f64.powf(db / 20.0);
        let turn = std::f64::consts::TAU * hz / f64::from(RATE);
        let one = |i: usize| ((i as f64 * turn).sin() * much) as f32;
        let count = (f64::from(RATE) * seconds) as usize;
        (0..count).map(|i| [one(i); 2]).collect()
    }

    /// The level of a sound, the sound with it, and how loud that is with its loudest moment.
    fn levelled(sound: &[[f32; 2]], target: Target) -> (Level, Vec<[f32; 2]>, f64, f64) {
        let listen = |sound: &[[f32; 2]]| {
            let mut heard = Heard::new(RATE, false);
            for block in sound.chunks(RATE as usize) {
                heard.push(block);
            }
            heard
        };
        let level = listen(sound).level(0, target).unwrap();
        let mut out = sound.to_vec();
        // (In blocks of another length than those it was listened to in.)
        for (i, block) in out.chunks_mut(7001).enumerate() {
            level.apply(i as i64 * 7001, block);
        }
        let after = listen(&out);
        let loud = lufs::of_tenths(&[&after.meter.tenths(|_| 1.0)]).unwrap();
        let most = after.peaks.iter().copied().fold(0.0, f32::max);
        (level, out, loud, 20.0 * f64::from(most).log10())
    }

    #[test]
    fn it_gets_as_loud_as_it_is_wanted() {
        let target = Target {
            loudness: -16.0,
            most: -1.0,
        };
        for db in [-40.0, -23.0, -6.0] {
            let (level, _, loud, most) = levelled(&tone(4.0, 1000.0, db), target);
            assert!((loud + 16.0).abs() < 0.1, "{db}: {loud}");
            assert!(level.held.is_empty(), "nothing is too loud");
            assert!(most < -10.0);
        }
    }

    #[test]
    fn what_is_too_loud_is_held_back() {
        let target = Target {
            loudness: -14.0,
            most: -1.0,
        };
        // Quiet, with a loud beat of ten milliseconds every second.
        let mut sound = tone(8.0, 500.0, -32.0);
        for second in 0..8 {
            let from = second * RATE as usize + 20_000;
            for (frame, beat) in sound[from..].iter_mut().zip(tone(0.01, 900.0, -1.0)) {
                *frame = beat;
            }
        }
        let (level, out, loud, most) = levelled(&sound, target);
        assert!(!level.held.is_empty());
        assert!(most < -0.95, "{most}");
        assert!((loud + 14.0).abs() < 0.3, "{loud}");
        // Before the first beat nothing is held back; there it is.
        assert!(level.left(300.0) > 0.99 && level.left(421.0) < 0.5);
        // It does not jump: from one sample to the next less than a tenth of it.
        let steps = (0..80_000).map(|i| level.left(f64::from(i) / 10.0));
        let steps: Vec<f32> = steps.collect();
        let jump = steps.windows(2).map(|w| (w[0] - w[1]).abs());
        assert!(jump.fold(0.0, f32::max) < 0.05);
        assert_eq!(out.len(), sound.len());
    }

    /// Between two samples it can be louder than at any of them.
    #[test]
    fn what_is_between_the_samples_counts() {
        // A quarter of the rate, an eighth of a turn late: every sample is 3 dB less.
        let turn = std::f64::consts::FRAC_PI_2;
        let one = |i: usize| ((i as f64 + 0.5) * turn).sin() as f32;
        let sound: Vec<[f32; 2]> = (0..RATE as usize).map(|i| [one(i); 2]).collect();
        let mut heard = Heard::new(RATE, false);
        heard.push(&sound);
        let most = heard.peaks[500];
        assert!((most - 1.0).abs() < 0.02, "{most}");
        let samples = sound.iter().map(|f| f[0].abs()).fold(0.0, f32::max);
        assert!((samples - 0.707).abs() < 0.001);
    }

    #[test]
    fn silence_stays_silent() {
        let mut heard = Heard::new(RATE, false);
        heard.push(&vec![[0.0; 2]; RATE as usize]);
        let target = Target {
            loudness: -16.0,
            most: -1.0,
        };
        assert_eq!(heard.level(0, target), None);
    }
}
