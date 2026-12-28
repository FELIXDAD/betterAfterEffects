//! What works on the spectrum of a sound, window after window: less noise, softer s sounds, less
//! echo. How much is taken off was tried on made-up speech with noise and echo in it (the tests
//! are the same ones).
//!
//! A window has to be there before anything of it comes out: these are late by one of them, which
//! the mixer makes up for by giving them what comes so much earlier ([`super::Rack::late`]).

use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use symphonia::core::dsp::complex::Complex;
use symphonia::core::dsp::fft::Fft;

use super::Processor;

/// How many samples a window has: about 43 ms.
fn size_at(rate: u32) -> usize {
    let long = (f64::from(rate) * 0.04).round() as usize;
    long.next_power_of_two().clamp(256, 8192)
}

/// So many windows overlap.
const OVER: usize = 4;

fn decibels(power: f64) -> f64 {
    10.0 * power.max(1e-30).log10()
}

fn gain(decibels: f64) -> f32 {
    10_f64.powf(decibels / 20.0) as f32
}

/// The square root of a Hann window: applied before and after, all of them together are 2.
fn window(size: usize) -> Vec<f32> {
    let one = |i: usize| {
        let part = std::f64::consts::TAU * i as f64 / size as f64;
        (0.5 - 0.5 * part.cos()).sqrt() as f32
    };
    (0..size).map(one).collect()
}

/// How strong each frequency of both channels together is, from the spectrum of the left one with
/// the right one as its imaginary part.
fn powers(spectrum: &[Complex<f32>], out: &mut Vec<f32>) {
    let size = spectrum.len();
    let of = |z: Complex<f32>| z.re * z.re + z.im * z.im;
    out.clear();
    out.extend((0..=size / 2).map(|k| (of(spectrum[k]) + of(spectrum[(size - k) % size])) / 2.0));
}

/// What of each frequency stays.
trait Rule: Default + Send {
    /// It has to know what is heard when nobody speaks.
    const LISTENS: bool = false;

    fn told(&mut self, values: &[f64]);

    /// `rate`: samples a second. `gains` has one place for each of `powers`.
    fn gains(&mut self, powers: &[f32], rate: u32, gains: &mut [f32]);

    /// What comes does not follow what was.
    fn begins_anew(&mut self);

    fn learns(&mut self, _: &Arc<Print>) {}

    fn knows(&self) -> bool {
        true
    }
}

pub(super) struct Spectral<R> {
    rule: R,
    rate: u32,
    fft: Option<Fft>,
    window: Vec<f32>,
    /// The last samples, and what of them comes out: rings, `at` is where the oldest is.
    heard: Vec<[f32; 2]>,
    out: Vec<[f32; 2]>,
    at: usize,
    since: usize,
    spectrum: Vec<Complex<f32>>,
    powers: Vec<f32>,
    gains: Vec<f32>,
}

impl<R: Rule> Default for Spectral<R> {
    fn default() -> Self {
        Spectral {
            rule: R::default(),
            rate: 0,
            fft: None,
            window: Vec::new(),
            heard: Vec::new(),
            out: Vec::new(),
            at: 0,
            since: 0,
            spectrum: Vec::new(),
            powers: Vec::new(),
            gains: Vec::new(),
        }
    }
}

impl<R: Rule> Spectral<R> {
    fn at_rate(&mut self, rate: u32) {
        if self.rate == rate {
            return;
        }
        let size = size_at(rate);
        self.rate = rate;
        self.fft = Some(Fft::new(size));
        self.window = window(size);
        self.heard = vec![[0.0; 2]; size];
        self.out = vec![[0.0; 2]; size];
        self.spectrum = vec![Complex::new(0.0, 0.0); size];
        self.gains = vec![1.0; size / 2 + 1];
        (self.at, self.since) = (0, 0);
    }

    fn one_window(&mut self) {
        let size = self.heard.len();
        let Some(fft) = &mut self.fft else { return };
        for (i, z) in self.spectrum.iter_mut().enumerate() {
            let [left, right] = self.heard[(self.at + i) % size];
            *z = Complex::new(left * self.window[i], right * self.window[i]);
        }
        fft.fft_inplace(&mut self.spectrum);
        powers(&self.spectrum, &mut self.powers);
        self.rule.gains(&self.powers, self.rate, &mut self.gains);
        for (k, z) in self.spectrum.iter_mut().enumerate() {
            let gain = self.gains[k.min(size - k)];
            // (The way back is the way there of the conjugate.)
            *z = Complex::new(z.re * gain, -z.im * gain);
        }
        fft.fft_inplace(&mut self.spectrum);
        let by = 2.0 / (OVER * size) as f32;
        for (i, z) in self.spectrum.iter().enumerate() {
            let weight = self.window[i] * by;
            let out = &mut self.out[(self.at + i) % size];
            out[0] += z.re * weight;
            out[1] -= z.im * weight;
        }
    }
}

impl<R: Rule> Processor for Spectral<R> {
    fn prepare(&mut self, rate: u32, values: &[f64], _: u32) {
        self.at_rate(rate);
        self.rule.told(values);
    }

    fn update(&mut self, values: &[f64], _: u32) {
        self.rule.told(values);
    }

    fn clear_history(&mut self) -> bool {
        self.heard.fill([0.0; 2]);
        self.out.fill([0.0; 2]);
        (self.at, self.since) = (0, 0);
        self.rule.begins_anew();
        true
    }

    fn apply(&mut self, frame: [f32; 2], _: &[f64], rate: u32) -> [f32; 2] {
        self.at_rate(rate);
        let out = std::mem::take(&mut self.out[self.at]);
        self.heard[self.at] = frame;
        self.at = (self.at + 1) % self.heard.len();
        self.since += 1;
        if self.since == self.heard.len() / OVER {
            self.since = 0;
            self.one_window();
        }
        out
    }

    fn late(&self, rate: u32) -> usize {
        size_at(rate)
    }

    fn listens(&self) -> bool {
        R::LISTENS && !self.rule.knows()
    }

    fn learn(&mut self, print: &Arc<Print>) {
        self.rule.learns(print);
    }
}

/// What a recording sounds like when nobody speaks.
#[derive(Debug, Default)]
pub(crate) struct Print {
    /// From one entry to the next, in Hz.
    step: f64,
    /// How strong a window's frequency is, by the samples a second there are.
    noise: Vec<f32>,
    /// Whether there are quiet moments at all: from 0 to 1. (Of music the quietest is music.)
    sure: f64,
}

/// Which part of which file one is of: from when to when in milliseconds, which channels.
pub(crate) type Key = (PathBuf, [i64; 2], Option<[usize; 2]>);

/// Those of the clips that were heard lately. (The mix is made anew at every edit.)
static PRINTS: Mutex<VecDeque<(Key, Arc<Print>)>> = Mutex::new(VecDeque::new());
const KEPT: usize = 128;

pub(crate) fn key(path: PathBuf, (from, to): (f64, f64), pick: Option<[usize; 2]>) -> Key {
    let whole = |seconds: f64| (seconds * 1e3).round() as i64;
    (path, [whole(from), whole(to)], pick)
}

impl Print {
    pub fn known(key: &Key) -> Option<Arc<Self>> {
        let all = PRINTS.lock().unwrap_or_else(|e| e.into_inner());
        let known = all.iter().find(|(k, _)| k == key);
        known.map(|(_, print)| print.clone())
    }

    pub fn keep(self, key: Key) -> Arc<Self> {
        let mut all = PRINTS.lock().unwrap_or_else(|e| e.into_inner());
        let print = Arc::new(self);
        while all.len() >= KEPT {
            all.pop_front();
        }
        all.push_back((key, print.clone()));
        print
    }

    /// Where to listen: all of what is heard from `from` to `to`, or eight seconds of it.
    pub fn moments((from, to): (f64, f64)) -> Vec<(f64, f64)> {
        const MANY: usize = 8;
        let long = (to - from).max(0.0);
        if long <= MANY as f64 {
            return vec![(from, long)];
        }
        let apart = (long - 1.0) / (MANY - 1) as f64;
        (0..MANY).map(|i| (from + apart * i as f64, 1.0)).collect()
    }

    /// Of some moments of a recording. `None`: there is nothing to be heard.
    pub fn of(moments: &[Vec<[f32; 2]>], rate: u32) -> Option<Self> {
        let size = size_at(rate);
        let (mut fft, window) = (Fft::new(size), window(size));
        let mut spectrum = vec![Complex::new(0.0, 0.0); size];
        let mut all: Vec<(f64, Vec<f32>)> = Vec::new();
        for moment in moments {
            for start in (0..moment.len().saturating_sub(size - 1)).step_by(size / 2) {
                let part = moment[start..start + size].iter().zip(&window);
                for (z, ([left, right], w)) in spectrum.iter_mut().zip(part) {
                    *z = Complex::new(left * w, right * w);
                }
                fft.fft_inplace(&mut spectrum);
                let mut own = Vec::new();
                powers(&spectrum, &mut own);
                let total: f64 = own.iter().map(|p| f64::from(*p)).sum();
                // (Nothing at all is not what a room sounds like.)
                if total > size as f64 * 1e-9 {
                    all.push((total, own));
                }
            }
        }
        if all.is_empty() {
            return None;
        }
        all.sort_by(|a, b| a.0.total_cmp(&b.0));
        let quiet = &all[..(all.len() / 8).max(1)];
        let many = quiet.len() as f64;
        let low = quiet.iter().map(|q| q.0).sum::<f64>() / many;
        let loud = all[(all.len() - 1) * 9 / 10].0;
        let mean = |k: usize| {
            let sum: f64 = quiet.iter().map(|q| f64::from(q.1[k])).sum();
            (sum / many / f64::from(rate)) as f32
        };
        Some(Print {
            step: f64::from(rate) / size as f64,
            noise: (0..=size / 2).map(mean).collect(),
            sure: ((decibels(loud) - decibels(low) - 3.0) / 6.0).clamp(0.0, 1.0),
        })
    }

    /// The same for windows of `size` at `rate`.
    fn at(&self, size: usize, rate: u32) -> Vec<f32> {
        let Some(last) = self.noise.len().checked_sub(1) else {
            return vec![0.0; size / 2 + 1];
        };
        let one = |k: usize| {
            let at = k as f64 * f64::from(rate) / size as f64 / self.step;
            let first = (at.floor() as usize).min(last);
            let (a, b) = (self.noise[first], self.noise[(first + 1).min(last)]);
            let part = (at - first as f64).clamp(0.0, 1.0) as f32;
            (a + (b - a) * part) * rate as f32
        };
        (0..=size / 2).map(one).collect()
    }
}

/// What is no louder than when nobody speaks gets quieter: by up to 24 dB.
#[derive(Default)]
pub(super) struct Noise {
    amount: f64,
    print: Option<Arc<Print>>,
    /// The print for the windows here, and how much of each frequency there was in the last one.
    own: Vec<f32>,
    last: Vec<f32>,
}

impl Rule for Noise {
    const LISTENS: bool = true;

    fn told(&mut self, values: &[f64]) {
        self.amount = values[0].clamp(0.0, 100.0);
    }

    fn gains(&mut self, powers: &[f32], rate: u32, gains: &mut [f32]) {
        let Some(print) = &self.print else {
            return gains.fill(1.0);
        };
        if self.own.len() != powers.len() {
            self.own = print.at((powers.len() - 1) * 2, rate);
            self.last = vec![0.0; powers.len()];
        }
        // (Slowly from window to window: else single tones come and go.)
        const STAYS: f32 = 0.96;
        let least = gain(-0.24 * self.amount * print.sure);
        for (k, gain) in gains.iter_mut().enumerate() {
            let over = powers[k] / (self.own[k] * 2.0 + 1e-20);
            let clear = STAYS * self.last[k] + (1.0 - STAYS) * (over - 1.0).max(0.0);
            *gain = (clear / (1.0 + clear)).max(least);
            self.last[k] = (*gain * *gain * over).min(1e12);
        }
    }

    fn begins_anew(&mut self) {
        self.last.fill(0.0);
    }

    fn learns(&mut self, print: &Arc<Print>) {
        self.print = Some(print.clone());
        self.own.clear();
    }

    fn knows(&self) -> bool {
        self.print.is_some()
    }
}

/// Where most is above the voice, that is quieter: by up to 20 dB.
#[derive(Default)]
pub(super) struct Ess {
    amount: f64,
}

impl Rule for Ess {
    fn told(&mut self, values: &[f64]) {
        self.amount = values[0].clamp(0.0, 100.0);
    }

    fn gains(&mut self, powers: &[f32], rate: u32, gains: &mut [f32]) {
        let step = f64::from(rate) / ((powers.len() - 1) * 2) as f64;
        let between = |from: f64, to: f64| -> f64 {
            let at = |hz: f64| ((hz / step).ceil() as usize).min(powers.len());
            powers[at(from)..at(to)].iter().map(|p| f64::from(*p)).sum()
        };
        let (high, voice) = (between(4500.0, 11_000.0), between(200.0, 4000.0));
        let part = high / (high + voice + 1e-9);
        let t = ((part - 0.25) / 0.35).clamp(0.0, 1.0);
        let by = 0.2 * self.amount * t * t * (3.0 - 2.0 * t);
        for (k, out) in gains.iter_mut().enumerate() {
            let hz = k as f64 * step;
            let inside = ((hz - 4000.0) / 1000.0).min((12_500.0 - hz) / 1500.0);
            *out = gain(-by * inside.clamp(0.0, 1.0));
        }
    }

    fn begins_anew(&mut self) {}
}

/// What is left of what was a twentieth of a second ago is taken off: by up to 18 dB.
#[derive(Default)]
pub(super) struct Echo {
    amount: f64,
    /// How strong each frequency was lately, and before that.
    now: Vec<f32>,
    past: VecDeque<Vec<f32>>,
}

/// How long it is there in the rooms this is meant for: until it is 60 dB quieter, in seconds.
const ROOM: f64 = 0.6;
const AGO: f64 = 0.05;

impl Rule for Echo {
    fn told(&mut self, values: &[f64]) {
        self.amount = values[0].clamp(0.0, 100.0);
    }

    fn gains(&mut self, powers: &[f32], rate: u32, gains: &mut [f32]) {
        let hop = ((powers.len() - 1) * 2 / OVER) as f64;
        let ago = ((AGO * f64::from(rate) / hop).round() as usize).max(1);
        if self.now.len() != powers.len() {
            self.now = vec![0.0; powers.len()];
            self.past.clear();
        }
        for (now, p) in self.now.iter_mut().zip(powers) {
            *now = 0.7 * *now + 0.3 * p;
        }
        let mut old = match self.past.len() >= ago {
            true => self.past.pop_front(),
            false => None,
        };
        let left = (-2.0 * 6.9 / ROOM * AGO).exp() * 2.0 * self.amount / 100.0;
        let least = gain(-0.18 * self.amount);
        for (k, gain) in gains.iter_mut().enumerate() {
            let late = old.as_ref().map_or(0.0, |old| f64::from(old[k])) * left;
            let part = (late / (f64::from(powers[k]) + 1e-20)).min(1.0);
            *gain = ((1.0 - part.sqrt()) as f32).max(least);
        }
        let mut next = old.take().unwrap_or_default();
        next.clone_from(&self.now);
        self.past.push_back(next);
    }

    fn begins_anew(&mut self) {
        self.now.fill(0.0);
        self.past.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: u32 = 24_000;

    /// Syllables of three tenths of a second, each half a second, and nothing between them.
    fn speech(seconds: f64) -> Vec<f32> {
        let one = |i: usize| {
            let t = i as f64 / f64::from(RATE);
            let inside = t % 0.5;
            if inside >= 0.3 {
                return 0.0;
            }
            let loud = (std::f64::consts::PI * inside / 0.3).sin().sqrt();
            let tone = 120.0 * (1.0 + 0.05 * (std::f64::consts::TAU * 3.0 * t).sin());
            let each = (1..30).map(|n| {
                let hz = tone * f64::from(n);
                let near = |at: f64, wide: f64| (-((hz - at) / wide).powi(2)).exp();
                let much = near(500.0, 250.0) + 0.5 * near(1800.0, 400.0) + 0.05;
                (std::f64::consts::TAU * hz * t).sin() * much
            });
            (0.12 * loud * each.sum::<f64>()) as f32
        };
        (0..(seconds * f64::from(RATE)) as usize).map(one).collect()
    }

    /// Numbers that are all over the place, from -1 to 1, always the same.
    fn noise(many: usize) -> Vec<f32> {
        let mut state = 0x2545_f491_u32;
        let mut next = || {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            state as f32 / u32::MAX as f32 * 2.0 - 1.0
        };
        (0..many).map(|_| next()).collect()
    }

    fn level(x: &[f32], from: f64, to: f64) -> f64 {
        let at = |t: f64| (t * f64::from(RATE)) as usize;
        let part = &x[at(from)..at(to)];
        let sum: f64 = part.iter().map(|v| f64::from(*v).powi(2)).sum();
        decibels(sum / part.len() as f64)
    }

    fn off(a: &[f32], b: &[f32], from: f64, to: f64) -> f64 {
        let each: Vec<f32> = a.iter().zip(b).map(|(a, b)| a - b).collect();
        level(&each, from, to)
    }

    /// Through it, with what it is late taken off.
    fn through<R: Rule>(rule: &mut Spectral<R>, amount: f64, x: &[f32]) -> Vec<f32> {
        let values = [amount];
        rule.prepare(RATE, &values, 0);
        let late = rule.late(RATE);
        let after = std::iter::repeat_n(0.0, late);
        let all = x.iter().copied().chain(after);
        let out: Vec<f32> = all
            .map(|v| {
                let [left, right] = rule.apply([v, v * 0.5], &values, RATE);
                assert!((right - left * 0.5).abs() < 1e-4);
                left
            })
            .collect();
        out[late..].to_vec()
    }

    #[test]
    fn nothing_changes_where_nothing_is_asked_for() {
        let x = speech(1.0);
        for out in [
            through(&mut Spectral::<Noise>::default(), 100.0, &x),
            through(&mut Spectral::<Ess>::default(), 0.0, &x),
            through(&mut Spectral::<Echo>::default(), 0.0, &x),
        ] {
            assert!(off(&x, &out, 0.0, 1.0) < -90.0);
        }
    }

    #[test]
    fn what_is_heard_in_the_pauses_gets_quieter() {
        let clean = speech(3.0);
        let hiss = noise(clean.len());
        let mix: Vec<f32> = clean
            .iter()
            .zip(&hiss)
            .map(|(a, b)| a + 0.0173 * b)
            .collect();
        let heard: Vec<[f32; 2]> = mix.iter().map(|v| [*v, *v * 0.5]).collect();
        let print = Arc::new(Print::of(&[heard], RATE).unwrap());
        assert_eq!(print.sure, 1.0);
        let mut rule = Spectral::<Noise>::default();
        assert!(rule.listens());
        rule.learn(&print);
        assert!(!rule.listens());
        let out = through(&mut rule, 100.0, &mix);
        // (-40 dB before, in a pause.)
        let (before, after) = (level(&mix, 1.36, 1.46), level(&out, 1.36, 1.46));
        assert!(before > -42.0 && after < before - 20.0, "{before} {after}");
        // The voice is as it was, and nearer to what it was without the noise.
        let (loud, was) = (level(&clean, 1.05, 1.25), level(&out, 1.05, 1.25));
        assert!((loud - was).abs() < 0.3, "{loud} {was}");
        assert!(off(&clean, &out, 1.05, 1.25) < off(&clean, &mix, 1.05, 1.25) - 3.0);
        // Of what never pauses nothing is taken: nobody knows what of it is noise.
        let even: Vec<[f32; 2]> = hiss.iter().map(|v| [*v; 2]).collect();
        assert!(Print::of(&[even], RATE).unwrap().sure < 0.1);
        assert!(Print::of(&[vec![[0.0; 2]; 9000]], RATE).is_none());
    }

    #[test]
    fn an_s_gets_softer_and_a_vowel_does_not() {
        let mut x = speech(2.0);
        let hiss = noise(x.len());
        for i in 2..x.len() {
            let inside = (i as f64 / f64::from(RATE)) % 0.5;
            if (0.33..0.42).contains(&inside) {
                x[i] += 0.09 * (hiss[i] - 2.0 * hiss[i - 1] + hiss[i - 2]);
            }
        }
        let out = through(&mut Spectral::<Ess>::default(), 100.0, &x);
        let (before, after) = (level(&x, 1.35, 1.40), level(&out, 1.35, 1.40));
        assert!(after < before - 10.0, "{before} {after}");
        assert!(off(&x, &out, 1.05, 1.25) < -60.0);
    }

    #[test]
    fn a_room_is_heard_less() {
        let clean = speech(2.0);
        let turns = noise(150);
        let mut wet = clean.clone();
        for (n, turn) in turns.iter().enumerate() {
            let ago = 0.012 + 0.5 * (n as f64 + 0.5) / 150.0;
            let by = 0.22 * 10_f64.powf(-3.0 * ago / ROOM) as f32 * turn.signum();
            let ago = (ago * f64::from(RATE)) as usize;
            for i in ago..clean.len() {
                wet[i] += by * clean[i - ago];
            }
        }
        let out = through(&mut Spectral::<Echo>::default(), 100.0, &wet);
        let (before, after) = (level(&wet, 1.38, 1.46), level(&out, 1.38, 1.46));
        assert!(after < before - 10.0, "{before} {after}");
        assert!(off(&clean, &out, 1.05, 1.25) < off(&clean, &wet, 1.05, 1.25));
    }

    #[test]
    fn it_is_listened_to_all_along() {
        assert_eq!(Print::moments((2.0, 6.0)), [(2.0, 4.0)]);
        let all = Print::moments((0.0, 71.0));
        assert_eq!((all.len(), all[0], all[7]), (8, (0.0, 1.0), (70.0, 1.0)));
        let key = key("/a.wav".into(), (0.0, 1.0), None);
        assert!(Print::known(&key).is_none());
        let heard: Vec<[f32; 2]> = noise(9000).iter().map(|v| [*v; 2]).collect();
        Print::of(&[heard], RATE).unwrap().keep(key.clone());
        assert!(Print::known(&key).is_some());
    }
}
