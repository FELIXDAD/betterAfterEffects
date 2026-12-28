//! Two recordings of the same thing laid over each other, by how loud they are: what one
//! microphone hears another one hears too, louder or softer.

use bae_model::Time;

use crate::peaks::Peaks;

/// How finely they are compared: less than half a frame of any film.
const STEP: Time = Time(Time::FLICKS_PER_SECOND / 100);
/// They have to go on together for so long.
const LEAST: usize = 300;
/// How alike they are at least: 1 is the same, 0 nothing in common.
const ALIKE: f32 = 0.15;

/// When of `b` it is what it is in `a` at its beginning (negative: `b` began later). `None`: they
/// have nothing in common.
pub fn shift(a: &Peaks, b: &Peaks) -> Option<Time> {
    let steps = best(&rises(a), &rises(b))?;
    Some(Time(steps * STEP.0))
}

/// By how much louder it gets from one step to the next. (How loud it is all along says little:
/// each microphone is at another place.)
fn rises(peaks: &Peaks) -> Vec<f32> {
    let level = peaks.level(STEP);
    let count = peaks.duration().0 / STEP.0;
    let loud = |i: i64| (level.loudest(Time(i * STEP.0), Time((i + 1) * STEP.0)) + 0.01).ln();
    let all: Vec<f32> = (0..count).map(loud).collect();
    let rises = all.windows(2).map(|w| (w[1] - w[0]).max(0.0));
    let mut rises: Vec<f32> = rises.collect();
    // (What hisses rises a little everywhere: that is nothing in common.)
    let usual = rises.iter().sum::<f32>() / rises.len().max(1) as f32;
    rises.iter_mut().for_each(|r| *r -= usual);
    rises
}

/// The shift by which `b` is most like `a`, in steps.
fn best(a: &[f32], b: &[f32]) -> Option<i64> {
    let least = LEAST.min(a.len() / 2).min(b.len() / 2);
    if least == 0 {
        return None;
    }
    let size = (a.len() + b.len()).next_power_of_two();
    let together = correlation(a, b, size);
    let (a_sums, b_sums) = (sums(a), sums(b));
    let mut found: Option<(f32, i64)> = None;
    for shift in -(a.len() as i64 - least as i64)..=(b.len() as i64 - least as i64) {
        // What both have then: of `a` from here, and so long.
        let from = (-shift).max(0) as usize;
        let to = (b.len() as i64 - shift).min(a.len() as i64) as usize;
        if to < from + least {
            continue;
        }
        let part = |sums: &[f64], from: usize, to: usize| sums[to] - sums[from];
        let other = |i: usize| (i as i64 + shift) as usize;
        let loud = part(&a_sums, from, to) * part(&b_sums, other(from), other(to));
        if loud <= 0.0 {
            continue;
        }
        let at = shift.rem_euclid(size as i64) as usize;
        let alike = together[at] / loud.sqrt() as f32;
        if found.is_none_or(|(best, _)| alike > best) {
            found = Some((alike, shift));
        }
    }
    found.filter(|(alike, _)| *alike >= ALIKE).map(|(_, s)| s)
}

/// The sums of the squares before each place.
fn sums(of: &[f32]) -> Vec<f64> {
    let mut sum = 0.0;
    let all = of.iter().map(|v| {
        sum += f64::from(*v) * f64::from(*v);
        sum
    });
    std::iter::once(0.0).chain(all).collect()
}

/// For every shift the sum of `a[i] * b[i + shift]`, those below nothing from the end.
fn correlation(a: &[f32], b: &[f32], size: usize) -> Vec<f32> {
    let wave = |of: &[f32]| {
        let mut out: Vec<[f32; 2]> = of.iter().map(|v| [*v, 0.0]).collect();
        out.resize(size, [0.0; 2]);
        transform(&mut out, false);
        out
    };
    let (a, b) = (wave(a), wave(b));
    let both = a.iter().zip(&b).map(|(a, b)| {
        // (The first one the other way round.)
        [a[0] * b[0] + a[1] * b[1], a[0] * b[1] - a[1] * b[0]]
    });
    let mut both: Vec<[f32; 2]> = both.collect();
    transform(&mut both, true);
    both.into_iter().map(|v| v[0] / size as f32).collect()
}

/// The Fourier transform of a power of two of numbers, in place.
fn transform(all: &mut [[f32; 2]], back: bool) {
    let n = all.len();
    let bits = n.trailing_zeros();
    if bits == 0 {
        return;
    }
    for i in 0..n {
        let j = i.reverse_bits() >> (usize::BITS - bits);
        if i < j {
            all.swap(i, j);
        }
    }
    let turn = std::f64::consts::TAU * if back { 1.0 } else { -1.0 };
    let roots: Vec<[f32; 2]> = (0..n / 2)
        .map(|k| {
            let (sin, cos) = (turn * k as f64 / n as f64).sin_cos();
            [cos as f32, sin as f32]
        })
        .collect();
    let mut long = 2;
    while long <= n {
        let (half, stride) = (long / 2, n / long);
        for part in all.chunks_exact_mut(long) {
            let (low, high) = part.split_at_mut(half);
            for (k, (a, b)) in low.iter_mut().zip(high).enumerate() {
                let w = roots[k * stride];
                let c = [b[0] * w[0] - b[1] * w[1], b[0] * w[1] + b[1] * w[0]];
                (*a, *b) = ([a[0] + c[0], a[1] + c[1]], [a[0] - c[0], a[1] - c[1]]);
            }
        }
        long *= 2;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Waveform;

    /// Claps at times that nobody could guess, in seconds, as a microphone hears them.
    fn heard(claps: &[f64], began: f64, long: f64, loud: f32, noise: f32) -> Peaks {
        let (rate, each) = (48_000_u32, 256_u32);
        let count = (long * f64::from(rate) / f64::from(each)) as usize;
        let mut seed = 7_u32;
        let peaks = (0..count).map(|i| {
            let at = i as f64 * f64::from(each) / f64::from(rate) + began;
            seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            let hiss = noise * (seed >> 16 & 0xff) as f32 / 255.0;
            let clap = claps.iter().filter(|c| **c <= at && at < **c + 0.2);
            let clap = clap.map(|c| loud * (1.0 - (at - c) as f32 * 5.0));
            let level = clap.fold(hiss, f32::max);
            [-level, level]
        });
        Peaks::of(&Waveform {
            sample_rate: rate,
            frames_per_bucket: each,
            channels: 1,
            peaks: peaks.collect(),
        })
    }

    #[test]
    fn two_microphones() {
        let claps = [1.31, 2.02, 3.77, 4.1, 6.93, 7.5, 9.21, 11.0, 12.64, 13.05];
        let near = heard(&claps, 0.0, 15.0, 0.9, 0.02);
        // Further away, begun two and a half seconds later and ended earlier.
        let far = heard(&claps, 2.5, 9.0, 0.3, 0.03);
        let found = shift(&near, &far).unwrap().as_seconds();
        assert!((found + 2.5).abs() < 0.015, "{found}");
        let back = shift(&far, &near).unwrap().as_seconds();
        assert!((back - 2.5).abs() < 0.015, "{back}");
        let silent = heard(&[], 0.0, 15.0, 0.0, 0.0);
        assert_eq!(shift(&near, &silent), None);
    }

    #[test]
    fn there_and_back() {
        let all: Vec<[f32; 2]> = (0..16).map(|i| [(i * i % 7) as f32, 0.0]).collect();
        let mut other = all.clone();
        transform(&mut other, false);
        transform(&mut other, true);
        for (a, b) in all.iter().zip(&other) {
            assert!((a[0] - b[0] / 16.0).abs() < 1e-4 && b[1].abs() < 1e-3);
        }
        let a = [0.0, 1.0, 2.0, 0.0];
        let b = [0.0, 0.0, 0.0, 1.0, 2.0];
        let all = correlation(&a, &b, 16);
        let most = all.iter().enumerate().max_by(|a, b| a.1.total_cmp(b.1));
        assert_eq!(most.unwrap().0, 2);
    }
}
