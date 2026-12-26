//! A round, soft brush, as the benchmarks paint with it, and what becomes of a painted tile.
// (Every benchmark has some of it.)
#![allow(dead_code)]

use std::collections::HashMap;

use rayon::prelude::*;

/// The document, in pixels.
pub const VIEW: [u32; 2] = [3840, 2160];

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
pub struct Dab {
    pub at: [f32; 2],
    pub radius: f32,
    pub flow: f32,
}

/// Pixels from (inclusive) and to (exclusive).
#[derive(Clone, Copy, PartialEq)]
pub struct Area {
    pub from: [u32; 2],
    pub to: [u32; 2],
}

impl Area {
    pub fn of(dabs: &[Dab]) -> Self {
        let mut area = Area {
            from: VIEW,
            to: [0; 2],
        };
        for d in dabs {
            for i in 0..2 {
                let end = VIEW[i] as f32;
                let r = d.radius * REACH;
                area.from[i] = area.from[i].min((d.at[i] - r).floor().clamp(0.0, end) as u32);
                area.to[i] = area.to[i].max((d.at[i] + r).ceil().clamp(0.0, end) as u32);
            }
        }
        area
    }

    pub fn size(self) -> [u32; 2] {
        [0, 1].map(|i| self.to[i].saturating_sub(self.from[i]))
    }

    pub fn is_empty(self) -> bool {
        self.size().contains(&0)
    }
}

/// Where the brush is after `t` seconds at `speed` pixels a second: to and fro over the view.
pub fn pointer(t: f32, speed: f32) -> [f32; 2] {
    let fold = |x: f32, end: f32| {
        let x = x.rem_euclid(2.0 * end);
        if x > end { 2.0 * end - x } else { x }
    };
    let [w, h] = VIEW.map(|v| v as f32);
    [
        fold(w * 0.2 + t * speed * 0.9, w),
        fold(h * 0.3 + t * speed * 0.43, h),
    ]
}

/// The dabs that are due, one every `step` pixels of the way.
pub struct Hand {
    pub at: [f32; 2],
    /// How far it is to the next dab.
    pub left: f32,
    pub step: f32,
    pub radius: f32,
}

impl Hand {
    pub fn go(&mut self, to: [f32; 2]) -> Vec<Dab> {
        let way = [to[0] - self.at[0], to[1] - self.at[1]];
        let length = way[0].hypot(way[1]);
        let mut dabs = Vec::new();
        while self.left <= length {
            let t = if length > 0.0 {
                self.left / length
            } else {
                0.0
            };
            dabs.push(Dab {
                at: [self.at[0] + way[0] * t, self.at[1] + way[1] * t],
                radius: self.radius,
                flow: 0.3,
            });
            self.left += self.step;
        }
        self.left -= length;
        self.at = to;
        dabs
    }
}

/// Dabs on `paint`, 0 to 65535 a pixel, by all cores.
pub fn cover(paint: &mut [u16], dabs: &[Dab], area: Area) {
    let width = VIEW[0] as usize;
    let rows = area.from[1] as usize * width..area.to[1] as usize * width;
    let first = area.from[1];
    paint[rows]
        .par_chunks_mut(width * 16)
        .enumerate()
        .for_each(|(band, lines)| {
            for (i, line) in lines.chunks_exact_mut(width).enumerate() {
                let y = (first as usize + band * 16 + i) as f32 + 0.5;
                for d in dabs {
                    let dy = (y - d.at[1]) / d.radius;
                    let half = REACH * REACH - dy * dy;
                    if half <= 0.0 {
                        continue;
                    }
                    let half = half.sqrt() * d.radius;
                    let from = (d.at[0] - half).floor().clamp(0.0, width as f32) as usize;
                    let to = (d.at[0] + half).ceil().clamp(0.0, width as f32) as usize;
                    row(&mut line[from..to], from as f32 + 0.5 - d.at[0], dy * dy, d);
                }
            }
        });
}

/// One line of one dab: `x` is where its first pixel is from the middle, `dy2` the square of how
/// far the line is, a radius being 1.
///
/// 10^-(r / radius)², to [`REACH`] radii, as Photoshop 27.3.1's round brush of hardness 0
/// (docs/reference/ps/interaction/brush-profile.md): within 0.002 of all that was measured.
#[inline(never)]
pub fn row(line: &mut [u16], x: f32, dy2: f32, d: &Dab) {
    let k = 1.0 / d.radius;
    for (i, p) in line.iter_mut().enumerate() {
        let dx = (x + i as i32 as f32) * k;
        let r2 = dx * dx + dy2;
        let inside = if r2 < REACH * REACH { d.flow } else { 0.0 };
        let m = power_of_2(-std::f32::consts::LOG2_10 * r2.min(REACH * REACH)) * inside;
        let c = f32::from(*p);
        // (Within what 16 bits hold: `as` would look for more than that.)
        *p = (c + (65535.0 - c) * m + 0.5) as i32 as u16;
    }
}

/// How far from its middle a soft brush paints, in radii: its size is where a tenth is left.
pub const REACH: f32 = 1.65;

/// 2^x for x from -100 to 0, the same to the last bit on every computer.
#[inline(always)]
fn power_of_2(x: f32) -> f32 {
    let whole = (x - 0.5) as i32;
    let f = x - whole as f32;
    // (2^f for f from -0.5 to 0.5.)
    let p = 1.0
        + f * (std::f32::consts::LN_2 + f * (0.240_226_5 + f * (0.055_504_1 + f * 0.009_618_1)));
    p * f32::from_bits(((whole + 127) << 23) as u32)
}

/// The number that `part` of `times` are below.
pub fn at(times: &mut [f64], part: f64) -> f64 {
    times.sort_by(f64::total_cmp);
    let i = (times.len() as f64 * part) as usize;
    let last = times.len().saturating_sub(1);
    times.get(i.min(last)).copied().unwrap_or(f64::NAN)
}

pub struct Rng(pub u64);

impl Rng {
    pub fn next(&mut self) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 32) as u32
    }
}

/// Something like a photograph: soft shapes of all sizes, and the grain of a camera.
pub fn photograph() -> Vec<u8> {
    let [w, h] = VIEW;
    let lattice = |x: i32, y: i32, n: u32| {
        let mut v = (x as u32).wrapping_mul(0x9E37_79B1) ^ (y as u32).wrapping_mul(0x85EB_CA77) ^ n;
        v = (v ^ (v >> 15)).wrapping_mul(0xC2B2_AE3D);
        (v ^ (v >> 13)) as f32 / u32::MAX as f32
    };
    let soft = |x: f32, y: f32, n: u32| {
        let (i, j) = (x.floor(), y.floor());
        let s = |t: f32| t * t * (3.0 - 2.0 * t);
        let (u, v) = (s(x - i), s(y - j));
        let l = |a, b| lattice(i as i32 + a, j as i32 + b, n);
        let top = l(0, 0) + (l(1, 0) - l(0, 0)) * u;
        let low = l(0, 1) + (l(1, 1) - l(0, 1)) * u;
        top + (low - top) * v
    };
    let mut out = vec![255u8; (w * h * 4) as usize];
    out.par_chunks_exact_mut(w as usize * 4)
        .enumerate()
        .for_each(|(y, line)| {
            let mut rng = Rng(0x1234_5678_9ABC_DEF1 ^ (y as u64 * 0x9E37_79B9));
            for (x, p) in line.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                let mut v = [0.0f32; 3];
                let mut part = 0.5;
                for n in 0..9u32 {
                    let k = (1u32 << n) as f32 / 1024.0;
                    let s = soft(x as f32 * k, y as f32 * k, n);
                    let tint = soft(x as f32 * k, y as f32 * k, n + 100);
                    v[0] += s * part;
                    v[1] += (s * 0.8 + tint * 0.2) * part;
                    v[2] += (s * 0.6 + tint * 0.4) * part;
                    part *= 0.55;
                }
                for (c, v) in v.into_iter().enumerate() {
                    let grain = (rng.next() % 1000 + rng.next() % 1000) as f32 / 1000.0 - 1.0;
                    p[c] = (v * 235.0 + grain * 3.5).clamp(0.0, 255.0) as u8;
                }
            }
        });
    out
}

/// A color on straight RGBA.
#[inline(always)]
pub fn over(was: [f32; 4], color: [f32; 3], a: f32) -> [f32; 4] {
    let all = a + was[3] * (1.0 - a);
    let part = if all > 0.0 { a / all } else { 0.0 };
    let mix = |c: usize| was[c] + (color[c] - was[c]) * part;
    [mix(0), mix(1), mix(2), all]
}

/// One plane after the other, the high bytes of 16 bits before the low ones, and every line less
/// the one above it: more of it is alike.
pub fn sorted_out(tile: &[u8], side: usize, deep: usize) -> Vec<u8> {
    let mut out = vec![0u8; tile.len()];
    let plane = side * side;
    if deep == 1 {
        for c in 0..4 {
            let out = &mut out[c * plane..][..plane];
            for y in 0..side {
                let line = &tile[y * side * 4..][..side * 4];
                let out = &mut out[y * side..][..side];
                if y == 0 {
                    for (o, p) in out.iter_mut().zip(line.as_chunks::<4>().0.iter()) {
                        *o = p[c];
                    }
                } else {
                    let above = &tile[(y - 1) * side * 4..][..side * 4];
                    let pairs = line
                        .as_chunks::<4>()
                        .0
                        .iter()
                        .zip(above.as_chunks::<4>().0.iter());
                    for (o, (p, a)) in out.iter_mut().zip(pairs) {
                        *o = p[c].wrapping_sub(a[c]);
                    }
                }
            }
        }
    } else {
        for c in 0..4 {
            let (high, low) = out[c * 2 * plane..][..2 * plane].split_at_mut(plane);
            for y in 0..side {
                let line = &tile[y * side * 8..][..side * 8];
                let above = (y > 0).then(|| &tile[(y - 1) * side * 8..][..side * 8]);
                let high = &mut high[y * side..][..side];
                let low = &mut low[y * side..][..side];
                for x in 0..side {
                    let get =
                        |l: &[u8]| u16::from_le_bytes([l[x * 8 + c * 2], l[x * 8 + c * 2 + 1]]);
                    let d = get(line).wrapping_sub(above.map_or(0, get));
                    [low[x], high[x]] = d.to_le_bytes();
                }
            }
        }
    }
    out
}

/// The paint of one stroke in tiles of [`SIDE`]: for documents too large to have it in one piece.
#[derive(Default)]
pub struct Sparse {
    pub tiles: HashMap<[i32; 2], Vec<u16>>,
}

pub const SIDE: usize = 256;

impl Sparse {
    pub fn cover(&mut self, dabs: &[Dab]) {
        let side = SIDE as f32;
        for d in dabs {
            let ends = |i: usize, r: f32| ((d.at[i] + r) / side).floor() as i32;
            let r = d.radius * REACH;
            for y in ends(1, -r)..=ends(1, r) {
                for x in ends(0, -r)..=ends(0, r) {
                    let tile = self.tiles.entry([x, y]);
                    tile.or_insert_with(|| vec![0; SIDE * SIDE]);
                }
            }
        }
        let mut tiles: Vec<_> = self.tiles.iter_mut().collect();
        tiles.par_iter_mut().for_each(|(at, tile)| {
            let from = [at[0] as f32 * side, at[1] as f32 * side];
            let near = |i: usize, d: &Dab| {
                let r = d.radius * REACH;
                d.at[i] + r > from[i] && d.at[i] - r < from[i] + side
            };
            for d in dabs.iter().filter(|d| near(0, d) && near(1, d)) {
                for (y, line) in tile.as_chunks_mut::<SIDE>().0.iter_mut().enumerate() {
                    let dy = (from[1] + y as f32 + 0.5 - d.at[1]) / d.radius;
                    if dy * dy < REACH * REACH {
                        row(line, from[0] + 0.5 - d.at[0], dy * dy, d);
                    }
                }
            }
        });
    }
}
