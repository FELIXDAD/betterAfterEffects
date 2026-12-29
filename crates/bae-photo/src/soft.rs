//! Soft edges as Photoshop makes them, of a selection and of a mask (Feather): three means one
//! after the other, which together are as wide as a bell curve of that many pixels. Measured in
//! Photoshop 27.3 with a mask's feather of 12.5: nowhere more than a level of 255 off.
//!
//! It is done by tiles, each from those around it. A wide edge is made of the means of squares,
//! and between their middles it is even: that is less than a level off, too.

use crate::tiles::SIDE;

const SIDE_: usize = SIDE as usize;
const PIXELS: usize = SIDE_ * SIDE_;

/// Of a tile: all of it the same, or its pixels.
pub(crate) enum Piece<'p, T> {
    All(T),
    Some(&'p [T]),
}

/// What is in the tiles, of `side` pixels, from the pixel `corner` on: `to` in rows of `wide`.
/// Where there is no tile it stays as it is.
pub(crate) fn laid<'p, T: Copy + 'p>(
    corner: [i32; 2],
    wide: usize,
    side: usize,
    to: &mut [T],
    of: impl Fn([i32; 2]) -> Option<Piece<'p, T>>,
) {
    let size = [wide, to.len() / wide].map(|v| v as i32);
    let side = side as i32;
    let ends = |i: usize| {
        let last = corner[i] + size[i] - 1;
        corner[i].div_euclid(side)..=last.div_euclid(side)
    };
    for (x, y) in ends(1).flat_map(|y| ends(0).map(move |x| (x, y))) {
        let Some(piece) = of([x, y]) else {
            continue;
        };
        let at = [x * side - corner[0], y * side - corner[1]];
        let [left, top] = at.map(|v| v.max(0));
        let [right, bottom] = [0, 1].map(|i| (at[i] + side).min(size[i]));
        for row in top..bottom {
            let to = &mut to[(row * size[0] + left) as usize..(row * size[0] + right) as usize];
            match piece {
                Piece::All(v) => to.fill(v),
                Piece::Some(all) => {
                    let from = ((row - at[1]) * side + left - at[0]) as usize;
                    to.copy_from_slice(&all[from..from + to.len()]);
                }
            }
        }
    }
}

/// An edge that is so soft.
pub(crate) struct Edge {
    /// So many pixels each way are one square.
    every: usize,
    /// From the middle to one side, all of it one.
    kernel: Vec<f32>,
    /// Of a pixel the two squares it is between, and how far it is to the second.
    between: Vec<(usize, f32)>,
}

impl Edge {
    /// `by`: pixels.
    pub fn new(by: f64) -> Self {
        let every = [128usize, 64, 32, 16, 8, 4, 2].into_iter();
        let every = { every }.find(|n| by >= 6.0 * *n as f64).unwrap_or(1);
        // (The squares and what is between them are as soft as this by themselves.)
        let own = match every {
            1 => 0.0,
            _ => (every * every) as f64 / 4.0,
        };
        let between = |v: usize| {
            let at = (v as f64 + 0.5) / every as f64 + 0.5;
            (at as usize, at.fract() as f32)
        };
        Edge {
            every,
            kernel: kernel((by * by - own).sqrt() / every as f64),
            between: (0..SIDE_).map(between).collect(),
        }
    }

    fn small(&self) -> usize {
        SIDE_ / self.every
    }

    /// So many tiles around one have a part in it.
    pub fn ring(&self) -> i32 {
        (self.kernel.len() * self.every).div_ceil(SIDE_) as i32
    }

    /// Of a tile what [`Edge::grid`] takes.
    pub fn means<T: Copy + Into<f32>>(&self, pixels: &[T]) -> Vec<f32> {
        let (small, every) = (self.small(), self.every);
        let mut sums = vec![0.0f32; small * small];
        for (y, line) in pixels.as_chunks::<SIDE_>().0.iter().enumerate() {
            let sums = &mut sums[y / every * small..][..small];
            for (sum, part) in sums.iter_mut().zip(line.chunks_exact(every)) {
                *sum += part.iter().map(|v| (*v).into()).sum::<f32>();
            }
        }
        let count = (every * every) as f32;
        sums.iter_mut().for_each(|v| *v /= count);
        sums
    }

    /// The squares of the tile `at` and one more on each side, soft. `of`: [`Edge::means`] of a
    /// tile; where there is none there is `ground`.
    pub fn grid<'p>(
        &self,
        at: [i32; 2],
        ground: f32,
        of: impl Fn([i32; 2]) -> Option<Piece<'p, f32>>,
    ) -> Vec<f32> {
        let (small, reach) = (self.small(), self.kernel.len());
        let wide = small + 2 * reach;
        let mut from = vec![ground; wide * wide];
        let corner = at.map(|v| v * small as i32 - reach as i32);
        laid(corner, wide, small, &mut from, of);
        let some = small + 2;
        let mut across = vec![0.0f32; some * wide];
        for (from, to) in from.chunks_exact(wide).zip(across.chunks_exact_mut(some)) {
            for (n, k) in self.kernel.iter().enumerate() {
                let sides = [reach - 1 - n, reach - 1 + n].map(|at| &from[at..at + some]);
                add(to, sides, if n == 0 { k / 2.0 } else { *k });
            }
        }
        let mut soft = vec![0.0f32; some * some];
        for (y, to) in soft.chunks_exact_mut(some).enumerate() {
            for (n, k) in self.kernel.iter().enumerate() {
                let sides = [reach - 1 + y - n, reach - 1 + y + n];
                let sides = sides.map(|row| &across[row * some..(row + 1) * some]);
                add(to, sides, if n == 0 { k / 2.0 } else { *k });
            }
        }
        soft
    }

    /// The pixels of the tile.
    pub fn pixels<T>(&self, grid: &[f32], of: impl Fn(f32) -> T) -> Vec<T> {
        let some = self.small() + 2;
        let mut out = Vec::with_capacity(PIXELS);
        let mut line = vec![0.0f32; some];
        for (row, part) in &self.between {
            let rows = [*row, row + 1].map(|row| &grid[row * some..(row + 1) * some]);
            for (v, (a, b)) in line.iter_mut().zip(rows[0].iter().zip(rows[1])) {
                *v = a + (b - a) * part;
            }
            out.extend(self.between.iter().map(|(at, part)| {
                let [a, b] = [line[*at], line[at + 1]];
                of(a + (b - a) * part)
            }));
        }
        out
    }
}

/// So much of both more.
fn add(to: &mut [f32], [a, b]: [&[f32]; 2], much: f32) {
    for (to, (a, b)) in to.iter_mut().zip(a.iter().zip(b)) {
        *to += (a + b) * much;
    }
}

/// From the middle to one side, all of it one.
fn kernel(by: f64) -> Vec<f32> {
    // Each of the three has a third of the width, squared: how far it goes to each side, and how
    // much of its last pixel makes it exactly as wide.
    let square = by * by / 3.0;
    let is_enough = |far: &u32| f64::from(far * (far + 1)) / 3.0 >= square;
    let far = (1u32..).find(is_enough).unwrap_or(1);
    let inside = f64::from((far - 1) * far * (2 * far - 1)) / 6.0;
    let (f, far) = (f64::from(far), far as usize);
    let last = (square * (2.0 * f - 1.0) - 2.0 * inside) / (2.0 * (f * f - square));
    let one: Vec<f64> = (0..=2 * far)
        .map(|i| if i.abs_diff(far) < far { 1.0 } else { last })
        .collect();
    let both = |a: &[f64], b: &[f64]| {
        let mut out = vec![0.0; a.len() + b.len() - 1];
        for (i, a) in a.iter().enumerate() {
            b.iter()
                .zip(&mut out[i..])
                .for_each(|(b, out)| *out += a * b);
        }
        out
    };
    let all = both(&both(&one, &one), &one);
    let sum: f64 = all.iter().sum();
    all[3 * far..].iter().map(|v| (v / sum) as f32).collect()
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use rayon::prelude::*;

    /// `from` with a soft edge, pixel by pixel, as [`kernel`] says it.
    pub(crate) fn by_the_pixel(
        size: [usize; 2],
        by: f64,
        from: impl Fn([i32; 2]) -> f64 + Sync,
    ) -> impl Fn([i32; 2]) -> f64 {
        let kernel = kernel(by);
        let side = move |n: usize, at: &dyn Fn(i32) -> f64| -> f64 {
            let both = |(i, k): (usize, &f32)| match i as i32 {
                0 => f64::from(*k) * at(n as i32),
                i => f64::from(*k) * (at(n as i32 - i) + at(n as i32 + i)),
            };
            kernel.iter().enumerate().map(both).sum()
        };
        let [wide, high] = size;
        let far = (by * 3.2) as i32 + 4;
        let rows = high + 2 * far as usize;
        let mut across = vec![0.0; wide * rows];
        across.par_iter_mut().enumerate().for_each(|(i, v)| {
            let row = (i / wide) as i32 - far;
            *v = side(i % wide, &|x| from([x, row]));
        });
        move |[x, y]| {
            side(y as usize, &|y| {
                across[(y + far) as usize * wide + x as usize]
            })
        }
    }

    #[test]
    fn an_edge_is_as_wide_as_it_says_and_ends() {
        for by in [0.3f64, 1.0, 5.0, 12.5, 40.0] {
            let half = kernel(by);
            let all: f64 = half.iter().skip(1).map(|v| f64::from(*v) * 2.0).sum();
            assert!((all + f64::from(half[0]) - 1.0).abs() < 1e-5);
            let square = |(i, k): (usize, &f32)| (i * i) as f64 * f64::from(*k) * 2.0;
            let wide = half.iter().enumerate().map(square).sum::<f64>().sqrt();
            assert!((wide / by - 1.0).abs() < 1e-3, "{by}: {wide}");
            assert!((half.len() as f64) < by * 3.0 + 4.0, "{by}: {}", half.len());
        }
    }
}
