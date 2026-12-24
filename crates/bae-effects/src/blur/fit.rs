//! What a blur of a smaller image has to weigh its texels by for the picture to
//! be blurred as by the shape asked for.
//!
//! The image is halved by [1 3 3 1] / 8 along an axis as often as it takes
//! ([`taps`]), blurred there, and enlarged at once with the cubic B-spline. What
//! a source pixel adds to an output pixel is then a sum over the level's
//! weights, so the weights that come closest to the shape, for every place of
//! the two in their texels, are the solution of a small system of equations
//! ([`weights`]). With them the picture is the shape's to within half a level of
//! 255 along a white edge on black from a σ of 2 texels on, and moves smoothly:
//! with averages of 2 x 2 pixels and straight lines between the texels a line
//! one pixel wide flickered by two levels when it moved by a pixel.

use std::sync::Arc;

use parking_lot::Mutex;
use rustc_hash::FxHashMap;

use super::Shape;

/// How far beyond a texel's block of `factor` pixels its weights ([`taps`]) go, at
/// most.
pub(super) fn around(factor: i32) -> i32 {
    factor - 1
}

/// The weights of an image `factor` (1, 2, 4, 8) times smaller: of the source pixels
/// of a texel's block and as many before it as after it. `averaged`: the first half
/// of an image is of averages of 2 x 2 pixels.
fn taps(factor: i32, averaged: bool) -> Vec<f64> {
    const HALF: [f64; 4] = [0.125, 0.375, 0.375, 0.125];
    match factor {
        ..2 => return vec![1.0],
        2 if averaged => return vec![0.5; 2],
        _ => {}
    }
    // A texel's taps, each of which is `factor` / 2 pixels wide.
    let (inner, half) = (taps(factor / 2, averaged), factor as usize / 2);
    let mut all = vec![0.0; 3 * half + inner.len()];
    for (i, w) in HALF.iter().enumerate() {
        for (j, v) in inner.iter().enumerate() {
            all[i * half + j] += w * v;
        }
    }
    all
}

/// The cubic B-spline.
fn spline(t: f64) -> f64 {
    let t = t.abs();
    match t {
        t if t < 1.0 => 2.0 / 3.0 - t * t + t * t * t / 2.0,
        t if t < 2.0 => (2.0 - t).powi(3) / 6.0,
        _ => 0.0,
    }
}

/// A finer level than this gives the same weights.
const FINEST: i32 = 8;

/// The weights by offset (from 0) that blur a level of `factor` so that the
/// picture is blurred by `shape` at `sigma` of its pixels. Those of a shape
/// without negative weights have none either: nothing gets darker than black
/// beside a highlight.
pub(super) fn weights(shape: Shape, sigma: f64, factor: i32, averaged: bool) -> Arc<[f32]> {
    type Made = FxHashMap<(Shape, u64, i32, bool), Arc<[f32]>>;
    static MADE: Mutex<Option<Made>> = Mutex::new(None);
    let key = (shape, sigma.to_bits(), factor, averaged);
    if let Some(made) = MADE.lock().as_ref().and_then(|made| made.get(&key)) {
        return made.clone();
    }
    let level = factor.min(FINEST);
    let sigma = sigma * f64::from(level) / f64::from(factor);
    let weights: Arc<[f32]> = solve(shape, sigma, level, averaged).into();
    let mut made = MADE.lock();
    let made = made.get_or_insert_default();
    if made.len() >= 256 {
        made.clear();
    }
    made.insert(key, weights.clone());
    weights
}

fn solve(shape: Shape, sigma: f64, factor: i32, averaged: bool) -> Vec<f32> {
    let f = factor as usize;
    let r = shape.radius(sigma);
    let target: Vec<f64> = shape.weights(sigma, r).into_iter().map(f64::from).collect();
    // What each of the `f` output pixels of texel 0's block gets from the source
    // pixels from -4 f on, were the level not blurred.
    let (before, span) = (4 * f, 9 * f);
    let down = taps(factor, averaged);
    let beyond = (down.len() as i32 - factor) / 2;
    let mut got = vec![0.0; f * span];
    for (p, got) in got.chunks_exact_mut(span).enumerate() {
        let at = (p as f64 + 0.5) / f as f64 - 0.5;
        for texel in -2i32..4 {
            let share = spline(at - f64::from(texel));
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
        let whole = |f: i32, by: f64| taps(f, false).iter().map(|w| w * by).collect::<Vec<_>>();
        assert_eq!(whole(2, 8.0), [1.0, 3.0, 3.0, 1.0]);
        for f in [2, 4, 8] {
            for averaged in [false, true] {
                let taps = taps(f, averaged);
                assert!((taps.len() as i32) <= f + 2 * around(f));
                assert_eq!(taps.iter().sum::<f64>(), 1.0);
            }
        }
    }

    /// What an output pixel gets from each source pixel, against the shape:
    /// (along an edge, of a line, of a line that moves by a pixel), in levels
    /// of 255.
    fn error(shape: Shape, sigma: f64, factor: i32, averaged: bool) -> [f64; 3] {
        let made = weights(shape, sigma, factor, averaged);
        let r = shape.radius(sigma);
        let target = shape.weights(sigma, r);
        let (f, n) = (factor, made.len() as i32);
        let down = taps(factor, averaged);
        let beyond = (down.len() as i32 - factor) / 2;
        let far = r.max((n + 3) * f) + 3 * f;
        let mut rows = Vec::new();
        for p in 0..f {
            let at = (f64::from(p) + 0.5) / f64::from(f) - 0.5;
            let row: Vec<f64> = (p - far..=p + far)
                .map(|x| {
                    let mut got = 0.0;
                    for texel in -2..4 {
                        let share = spline(at - f64::from(texel));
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
        // (Averaged first from a factor of ... on.)
        for (shape, least, from, most) in [
            (Shape::AeGaussianBlur, 6.0, 8, [0.45, 0.75, 0.3]),
            (Shape::Gaussian, 6.0, i32::MAX, [0.2, 0.12, 0.06]),
            (Shape::Boxes, 4.0, i32::MAX, [0.2, 0.2, 0.2]),
        ] {
            let mut worst = [(0.0, 0.0); 3];
            for i in 0..24 {
                let sigma = least * 1.13f64.powi(i);
                let factor = super::super::halved(shape, sigma);
                assert!(factor > 1, "{shape:?} {sigma}");
                let averaged = factor >= from;
                let made = weights(shape, sigma, factor, averaged);
                let sum = made[0] + 2.0 * made[1..].iter().sum::<f32>();
                assert!((sum - 1.0).abs() < 1e-5, "{shape:?} {sigma}: {sum}");
                let positive = made.iter().all(|&w| w >= 0.0);
                assert!(
                    positive || shape == Shape::AeGaussianBlur,
                    "{shape:?} {sigma}"
                );
                for (worst, e) in worst.iter_mut().zip(error(shape, sigma, factor, averaged)) {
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
