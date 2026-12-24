//! What a blur of a smaller image has to weigh its texels by for the picture to
//! be blurred as by the shape asked for.
//!
//! The image is halved by [1 3 3 1] / 8 along an axis as often as it takes
//! ([`taps`]), blurred there, and enlarged at once with the cubic B-spline ([`share`]). What
//! a source pixel adds to an output pixel is then a sum over the level's
//! weights, so the weights that come closest to the shape, for every place of
//! the two in their texels, are the solution of a small system of equations
//! ([`weights`]). With them the picture is the shape's to within half a level of
//! 255 along a white edge on black from a σ of 2 texels on, and moves smoothly:
//! with averages of 2 x 2 pixels and straight lines between the texels a line
//! one pixel wide flickered by two levels when it moved by a pixel.
//!
//! For a σ of 4 to 6 pixels that is not enough: beside AE's kernel, whose middle has a
//! dent a pixel wide, a half made so flickers by three levels. [`Filter::Eight`] is
//! for those.

use std::sync::Arc;

use parking_lot::Mutex;
use rustc_hash::FxHashMap;

use super::Shape;

/// What makes the first half of an image; those of a half are always [`Self::Four`].
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(super) enum Filter {
    /// [1 3 3 1] / 8 along each axis.
    Four,
    /// Averages of 2 x 2 pixels.
    Averages,
    /// [`EIGHT`] along each axis: next to nothing is left of what a half cannot hold,
    /// that would come and go as the picture moves. Of a half alone, not of a quarter.
    Eight,
}

const FOUR: [f64; 4] = [0.125, 0.375, 0.375, 0.125];
/// (As `halve_wide` in blur.wgsl has it.)
const EIGHT: [f64; 8] = [1.0, 7.0, 21.0, 35.0, 35.0, 21.0, 7.0, 1.0];

/// How far beyond a texel's block of `factor` pixels its weights ([`taps`]) go, at
/// most.
pub(super) fn around(factor: i32, first: Filter) -> i32 {
    match first {
        Filter::Eight if factor > 1 => 3,
        _ => factor - 1,
    }
}

/// The weights of an image `factor` (1, 2, 4, 8) times smaller: of the source pixels
/// of a texel's block and as many before it as after it.
fn taps(factor: i32, first: Filter) -> Vec<f64> {
    match factor {
        ..2 => return vec![1.0],
        2 => match first {
            Filter::Four => return FOUR.to_vec(),
            Filter::Averages => return vec![0.5; 2],
            Filter::Eight => return EIGHT.map(|w| w / 128.0).to_vec(),
        },
        _ => {}
    }
    // A texel's taps, each of which is `factor` / 2 pixels wide.
    let (inner, half) = (taps(factor / 2, first), factor as usize / 2);
    let mut all = vec![0.0; 3 * half + inner.len()];
    for (i, w) in FOUR.iter().enumerate() {
        for (j, v) in inner.iter().enumerate() {
            all[i * half + j] += w * v;
        }
    }
    all
}

/// What a pixel at `at` of a level gets of `texel` of it, as `spline` in blur.wgsl has
/// it: next to the cubic B-spline.
fn share(at: f64, texel: i32) -> f64 {
    let t = at - at.floor();
    let s = 1.0 - t;
    let near = (s * s * s + 4.0 - 3.0 * t * t * (2.0 - t)) / 6.0;
    let whole = |share: f64| (share * 256.0).round() / 256.0;
    let first = whole(1.0 - s * s * s / 6.0 / near);
    let second = whole(t * t * t / 6.0 / (1.0 - near));
    let near = (1.0 + second - t) / (2.0 + second - first);
    match texel - at.floor() as i32 {
        -1 => near * (1.0 - first),
        0 => near * first,
        1 => (1.0 - near) * (1.0 - second),
        2 => (1.0 - near) * second,
        _ => 0.0,
    }
}

/// A finer level than this gives the same weights.
const FINEST: i32 = 8;

/// The weights by offset (from 0) that blur a level of `factor` so that the
/// picture is blurred by `shape` at `sigma` of its pixels. Those of a shape
/// without negative weights have none either: nothing gets darker than black
/// beside a highlight.
pub(super) fn weights(shape: Shape, sigma: f64, factor: i32, first: Filter) -> Arc<[f32]> {
    type Made = FxHashMap<(Shape, u64, i32, Filter), Arc<[f32]>>;
    static MADE: Mutex<Option<Made>> = Mutex::new(None);
    let key = (shape, sigma.to_bits(), factor, first);
    if let Some(made) = MADE.lock().as_ref().and_then(|made| made.get(&key)) {
        return made.clone();
    }
    let level = factor.min(FINEST);
    let sigma = sigma * f64::from(level) / f64::from(factor);
    let weights: Arc<[f32]> = match first {
        Filter::Eight => solve_steady(shape, sigma).into(),
        _ => solve(shape, sigma, level, first).into(),
    };
    let mut made = MADE.lock();
    let made = made.get_or_insert_default();
    if made.len() >= 256 {
        made.clear();
    }
    made.insert(key, weights.clone());
    weights
}

fn solve(shape: Shape, sigma: f64, factor: i32, first: Filter) -> Vec<f32> {
    let f = factor as usize;
    let r = shape.radius(sigma);
    let target: Vec<f64> = shape.weights(sigma, r).into_iter().map(f64::from).collect();
    // What each of the `f` output pixels of texel 0's block gets from the source
    // pixels from -4 f on, were the level not blurred.
    let (before, span) = (4 * f, 9 * f);
    let down = taps(factor, first);
    let beyond = (down.len() as i32 - factor) / 2;
    let mut got = vec![0.0; f * span];
    for (p, got) in got.chunks_exact_mut(span).enumerate() {
        let at = (p as f64 + 0.5) / f as f64 - 0.5;
        for texel in -2i32..4 {
            let share = share(at, texel);
            let from = before as i32 + texel * factor - beyond;
            for (d, w) in down.iter().enumerate().filter(|_| share > 0.0) {
                got[from as usize + d] += share * w;
            }
        }
    }
    // Weights by |offset|, the least squares' equations: a shift of the level's
    // kernel by a texel shifts what comes of it by `f` pixels.
    let n = (r as usize).div_ceil(f) + 1;
    let alike: Vec<f64> = (0..2 * n)
        .map(|shift| {
            let shift = (shift * f).min(span);
            (got.chunks_exact(span))
                .map(|got| {
                    let pairs = got[shift..].iter().zip(got);
                    pairs.map(|(a, b)| a * b).sum::<f64>()
                })
                .sum()
        })
        .collect();
    let times = |i: usize| if i == 0 { 1.0 } else { 2.0 };
    let mut left = vec![vec![0.0; n]; n];
    let mut right = vec![0.0; n];
    for i in 0..n {
        for (j, left) in left[i].iter_mut().enumerate() {
            let mirrored = if j > 0 { alike[i + j] } else { 0.0 };
            *left = times(i) * (alike[i.abs_diff(j)] + mirrored);
        }
        for (p, got) in got.chunks_exact(span).enumerate() {
            for (y, got) in got.iter().enumerate() {
                let away = (p + before + i * f).abs_diff(y);
                right[i] += times(i) * got * target.get(away).copied().unwrap_or(0.0);
            }
        }
    }
    // They add up to 1.
    let mut used: Vec<usize> = (0..n).collect();
    let mut weights = vec![0.0; n];
    loop {
        let of = |v: &dyn Fn(usize) -> f64| used.iter().map(|&i| v(i)).collect::<Vec<f64>>();
        let rows: Vec<Vec<f64>> = used.iter().map(|&i| of(&|j| left[i][j])).collect();
        let free = solved(&rows, of(&|i| right[i]));
        let level = solved(&rows, of(&times));
        let sum = |v: &[f64]| {
            (used.iter().zip(v))
                .map(|(&i, v)| times(i) * v)
                .sum::<f64>()
        };
        let rest = (1.0 - sum(&free)) / sum(&level);
        weights.fill(0.0);
        for (k, &i) in used.iter().enumerate() {
            weights[i] = free[k] + rest * level[k];
        }
        if shape == Shape::AeGaussianBlur || weights.iter().all(|&w| w >= 0.0) {
            break;
        }
        used.retain(|&i| weights[i] > 0.0);
    }
    weights.into_iter().map(|w| w as f32).collect()
}

/// [`solve`] for a half made by [`Filter::Eight`]. What two pixels beside each other get
/// from the pixels around them is to be alike, or the picture flickers as it moves by
/// one; and more so where there is little of it, which shows the most in the light an
/// image is stored in. And it is to be the shape's: more weight on the first makes a
/// picture flicker that moves by parts of a pixel, less one that moves by whole ones.
fn solve_steady(shape: Shape, sigma: f64) -> Vec<f32> {
    /// From this share of the middle's weight down an error counts as much as there.
    const LEAST: [f64; 2] = [1e-1, 1e-4];
    const ALIKE: f64 = 4.0;
    let r = shape.radius(sigma);
    let target: Vec<f64> = shape.weights(sigma, r).into_iter().map(f64::from).collect();
    let n = (r as usize).div_ceil(2) + 2;
    let down = taps(2, Filter::Eight);
    // What an output pixel at each of the two places in a texel's block gets, by offset
    // from it, of each weight.
    let far = 2 * n as i32 + 12;
    let mut got = [0, 1].map(|_| vec![vec![0.0; n]; 2 * far as usize + 1]);
    for (p, got) in (0..).zip(&mut got) {
        let at = (f64::from(p) + 0.5) / 2.0 - 0.5;
        for texel in -2i32..4 {
            let share = share(at, texel);
            for k in 1 - n as i32..n as i32 {
                for (d, w) in (0..).zip(&down) {
                    let away = 2 * (texel + k) - 3 + d - p;
                    got[(away + far) as usize][k.unsigned_abs() as usize] += share * w;
                }
            }
        }
    }
    let mut left = vec![vec![0.0; n]; n];
    let mut right = vec![0.0; n];
    let mut add = |row: &[f64], aim: f64, weight: f64| {
        for (i, a) in row.iter().enumerate().filter(|(_, a)| **a != 0.0) {
            right[i] += weight * a * aim;
            for (left, b) in left[i].iter_mut().zip(row) {
                *left += weight * a * b;
            }
        }
    };
    for (away, (one, other)) in (-far..).zip(got[0].iter().zip(&got[1])) {
        let aim = target.get(away.unsigned_abs() as usize).copied();
        let aim = aim.unwrap_or(0.0);
        let [fits, alike] = LEAST.map(|least| target[0] / aim.abs().max(least * target[0]));
        add(one, aim, fits * fits);
        add(other, aim, fits * fits);
        let apart: Vec<f64> = one.iter().zip(other).map(|(a, b)| a - b).collect();
        add(&apart, 0.0, (ALIKE * alike).powi(2));
    }
    // They add up to 1.
    let times = |i: usize| if i == 0 { 1.0 } else { 2.0 };
    let sum = |v: &[f64]| v.iter().enumerate().map(|(i, v)| times(i) * v).sum::<f64>();
    let free = solved(&left, right);
    let level = solved(&left, (0..n).map(times).collect());
    let rest = (1.0 - sum(&free)) / sum(&level);
    (free.iter().zip(&level))
        .map(|(free, level)| (free + rest * level) as f32)
        .collect()
}

/// Solves `rows` · x = `right` (Gauss, without pivots: the rows are those of a
/// positive definite matrix, times 1 or 2).
fn solved(rows: &[Vec<f64>], mut right: Vec<f64>) -> Vec<f64> {
    let mut rows = rows.to_vec();
    let n = right.len();
    for i in 0..n {
        for j in i + 1..n {
            let m = rows[j][i] / rows[i][i];
            if m == 0.0 {
                continue;
            }
            for k in i..n {
                rows[j][k] -= m * rows[i][k];
            }
            right[j] -= m * right[i];
        }
    }
    for i in (0..n).rev() {
        let known: f64 = (i + 1..n).map(|k| rows[i][k] * right[k]).sum();
        right[i] = (right[i] - known) / rows[i][i];
    }
    right
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn taps_halve_again_and_again() {
        let whole = |f: i32, by: f64| {
            taps(f, Filter::Four)
                .iter()
                .map(|w| w * by)
                .collect::<Vec<_>>()
        };
        assert_eq!(whole(2, 8.0), [1.0, 3.0, 3.0, 1.0]);
        for (f, first) in [2, 4, 8]
            .into_iter()
            .flat_map(|f| [(f, Filter::Four), (f, Filter::Averages)])
            .chain([(2, Filter::Eight)])
        {
            let taps = taps(f, first);
            assert!((taps.len() as i32) <= f + 2 * around(f, first));
            assert_eq!(taps.iter().sum::<f64>(), 1.0);
        }
    }

    /// What an output pixel gets from each source pixel, against the shape:
    /// (along an edge, of a line, of a line that moves by a pixel), in levels
    /// of 255.
    fn error(shape: Shape, sigma: f64, factor: i32, first: Filter) -> [f64; 3] {
        let made = weights(shape, sigma, factor, first);
        let r = shape.radius(sigma);
        let target = shape.weights(sigma, r);
        let (f, n) = (factor, made.len() as i32);
        let down = taps(factor, first);
        let beyond = (down.len() as i32 - factor) / 2;
        let far = r.max((n + 3) * f) + 3 * f;
        let mut rows = Vec::new();
        for p in 0..f {
            let at = (f64::from(p) + 0.5) / f64::from(f) - 0.5;
            let row: Vec<f64> = (p - far..=p + far)
                .map(|x| {
                    let mut got = 0.0;
                    for texel in -2..4 {
                        let share = share(at, texel);
                        for k in 1 - n..n {
                            let d = x - (texel + k) * f + beyond;
                            let w = usize::try_from(d).ok().and_then(|d| down.get(d));
                            let weight = f64::from(made[k.unsigned_abs() as usize]);
                            got += share * weight * w.copied().unwrap_or(0.0);
                        }
                    }
                    let aim = target.get(p.abs_diff(x) as usize).copied();
                    got - f64::from(aim.unwrap_or(0.0))
                })
                .collect();
            rows.push(row);
        }
        let most = |v: &mut dyn Iterator<Item = f64>| 255.0 * v.fold(0f64, |m, e| m.max(e.abs()));
        let steps = rows.iter().flat_map(|row| {
            row.iter().scan(0.0, |sum, e| {
                *sum += e;
                Some(*sum)
            })
        });
        let moves = rows
            .iter()
            .flat_map(|a| rows.iter().flat_map(move |b| a.iter().zip(b)));
        [
            most(&mut { steps }),
            most(&mut rows.iter().flatten().copied()),
            most(&mut moves.map(|(a, b)| a - b)),
        ]
    }

    #[test]
    fn a_blurred_level_makes_the_shape() {
        let mut wrong = Vec::new();
        // (From one σ to another.)
        for (shape, from, to, most) in [
            (Shape::AeGaussianBlur, 4.0, 6.0, [0.6, 1.1, 0.07]),
            (Shape::AeGaussianBlur, 6.0, 100.0, [0.45, 0.75, 0.3]),
            (Shape::Gaussian, 6.0, 100.0, [0.2, 0.12, 0.06]),
            (Shape::Boxes, 4.0, 70.0, [0.2, 0.2, 0.2]),
        ] {
            let mut worst = [(0.0, 0.0); 3];
            for i in 0..24 {
                let sigma = from * (to / from * 0.9999f64).powf(f64::from(i) / 23.0);
                let factor = super::super::halved(shape, sigma);
                assert!(factor > 1, "{shape:?} {sigma}");
                let first = super::super::first_half(shape, [factor; 2]);
                let made = weights(shape, sigma, factor, first);
                let sum = made[0] + 2.0 * made[1..].iter().sum::<f32>();
                assert!((sum - 1.0).abs() < 1e-5, "{shape:?} {sigma}: {sum}");
                let positive = made.iter().all(|&w| w >= 0.0);
                assert!(
                    positive || shape == Shape::AeGaussianBlur,
                    "{shape:?} {sigma}"
                );
                for (worst, e) in worst.iter_mut().zip(error(shape, sigma, factor, first)) {
                    if e > worst.0 {
                        *worst = (e, sigma);
                    }
                }
            }
            if worst.iter().zip(most).any(|(w, most)| w.0 >= most) {
                wrong.push((shape, from, worst, most));
            }
        }
        assert!(wrong.is_empty(), "{wrong:.3?}");
    }
}
