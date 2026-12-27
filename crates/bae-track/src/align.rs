//! Lays a piece of a reference picture over another picture: all of its pixels at once,
//! from a small copy to the largest, so that also what is plain, or full of lines that
//! run one way, is held by all there is around it. It is done by tiles: those that do not
//! fit (something passes in front, something shines) count for little.
//!
//! Points are in pixels of the pictures' layer; a pixel's middle is at a half.

use bae_anim::glam::{DMat2, DMat3, DVec2, DVec3};

/// How a piece may move.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Freedom {
    Move,
    Turn,
    Scale,
    Skew,
    Perspective,
}

/// The largest copy's longer side, in its pixels.
const FINE: f64 = 160.0;
/// The smallest copy's.
const COARSE: f64 = 24.0;
/// Tiles across, at most.
const TILES: usize = 8;

/// Where `p` is by `warp`.
pub fn point(warp: &DMat3, p: DVec2) -> DVec2 {
    let v = *warp * p.extend(1.0);
    v.truncate() / v.z
}

/// How `warp` turns, scales and shears what is around `p`.
fn around(warp: &DMat3, p: DVec2) -> DMat2 {
    let v = *warp * p.extend(1.0);
    let at = v.truncate() / v.z;
    let column = |c: DVec3| (c.truncate() - at * c.z) / v.z;
    DMat2::from_cols(column(warp.x_axis), column(warp.y_axis))
}

/// How much larger `warp` makes what is around `p`.
pub fn growth(warp: &DMat3, p: DVec2) -> f64 {
    around(warp, p).determinant().abs().sqrt()
}

/// Brightness, row by row.
struct Copy {
    size: [usize; 2],
    light: Vec<f32>,
}

impl Copy {
    /// Between the pixels around `x`, `y`; not a number outside.
    #[inline(always)]
    fn at(&self, x: f32, y: f32) -> f32 {
        let [w, h] = self.size;
        // (Also where `x` or `y` is no number.)
        if !(x >= 0.0 && y >= 0.0 && x <= (w - 1) as f32 && y <= (h - 1) as f32) {
            return f32::NAN;
        }
        let (i, j) = ((x as usize).min(w - 2), (y as usize).min(h - 2));
        let (fx, fy) = (x - i as f32, y - j as f32);
        let row = |j: usize| {
            let at = &self.light[j * w + i..j * w + i + 2];
            at[0] + (at[1] - at[0]) * fx
        };
        let (a, b) = (row(j), row(j + 1));
        a + (b - a) * fy
    }

    fn halved(&self) -> Option<Self> {
        let [w, h] = self.size.map(|n| n / 2);
        if w < 2 || h < 2 {
            return None;
        }
        let mut light = Vec::with_capacity(w * h);
        for y in 0..h {
            let [a, b] = [2 * y, 2 * y + 1].map(|y| &self.light[y * self.size[0]..][..2 * w]);
            let (a, b) = (a.as_chunks::<2>().0, b.as_chunks::<2>().0);
            light.extend(
                a.iter()
                    .zip(b)
                    .map(|(a, b)| 0.25 * (a[0] + a[1] + b[0] + b[1])),
            );
        }
        let size = [w, h];
        Some(Self { size, light })
    }
}

/// A part of a picture, and smaller and smaller copies of it.
pub struct Picture {
    corner: DVec2,
    /// Pixels of the layer to one of the largest copy.
    pixel: f64,
    copies: Vec<Copy>,
}

impl Picture {
    /// `light` row by row, its first pixel at `corner`, each `pixel` wide.
    pub fn new(corner: DVec2, pixel: f64, size: [usize; 2], light: Vec<f32>) -> Option<Self> {
        if size[0] < 2 || size[1] < 2 || light.len() < size[0] * size[1] {
            return None;
        }
        let mut copies = vec![Copy { size, light }];
        while let Some(next) = copies.last().and_then(Copy::halved) {
            copies.push(next);
        }
        Some(Self {
            corner,
            pixel,
            copies,
        })
    }

    /// The copy with pixels of about `wide`, and what takes the layer's points to its.
    fn copy(&self, wide: f64) -> (&Copy, DMat3) {
        let n = (wide / self.pixel).max(1.0).log2().round() as usize;
        let n = n.min(self.copies.len() - 1);
        let to = 1.0 / (self.pixel * (1u64 << n) as f64);
        let to = DMat3::from_translation(DVec2::splat(-0.5))
            * DMat3::from_scale(DVec2::splat(to))
            * DMat3::from_translation(-self.corner);
        (&self.copies[n], to)
    }
}

/// The largest picture pixel to look at a mask of this size with, its warp growing it so.
pub fn pixel(size: DVec2, growth: f64) -> u32 {
    let wide = size.max_element() / FINE * growth;
    1 << (wide.max(1.0).log2().round() as u32).min(6)
}

const MOST: usize = 8;

/// Parts of a piece, a bit for each of 8 by 8.
pub type Cells = u64;

/// What is known of a tile before anything is laid over it.
struct Tile {
    from: usize,
    to: usize,
    /// Which [`Cells`] it is in.
    cells: Cells,
    /// Sums over its pixels: brightness, its square, the slopes, those times brightness.
    t: f64,
    tt: f64,
    j: [f64; MOST],
    jt: [f64; MOST],
    jj: [[f64; MOST]; MOST],
}

/// A copy of the piece.
struct Level {
    /// Its pixels, in the layer's.
    wide: f64,
    freedom: Freedom,
    /// Its middle and half its longer side.
    middle: DVec2,
    unit: f64,
    /// By tiles, the pixels inside the mask: where they are, how bright, and how much
    /// brighter it gets there for every way the piece can move.
    x: Vec<f32>,
    y: Vec<f32>,
    light: Vec<f32>,
    slopes: Vec<[f32; MOST]>,
    tiles: Vec<Tile>,
}

/// What one laying-over showed.
#[derive(Clone, Copy, Debug)]
pub struct Fit {
    pub warp: DMat3,
    /// How much alike the two are, up to 1, by the tiles that fit.
    pub alike: f64,
    /// The share of the tiles that do.
    pub share: f64,
    /// Where they do not; nothing where that is most of it.
    pub unfit: Cells,
}

impl Level {
    fn new(
        picture: &Picture,
        (outline, without): (&[DVec2], Cells),
        wide: f64,
        freedom: Freedom,
    ) -> Option<Self> {
        let (lo, hi) = bounds(outline);
        let size = (hi - lo).max(DVec2::splat(1e-6));
        let [w, h] = (size / wide).to_array().map(|n| (n.ceil() as usize).max(2));
        let step = size / DVec2::new(w as f64, h as f64);
        let (copy, to) = picture.copy(wide);
        let place = |x: usize, y: usize| lo + (DVec2::new(x as f64, y as f64) + 0.5) * step;
        let mut light = Vec::with_capacity(w * h);
        for y in 0..h {
            for x in 0..w {
                let p = point(&to, place(x, y));
                light.push(copy.at(p.x as f32, p.y as f32));
            }
        }
        let (middle, unit) = ((lo + hi) * 0.5, (size.max_element() * 0.5).max(1.0));
        let across = [w, h].map(|n| (n / 4).clamp(1, TILES));
        let mut tiles: Vec<Vec<[usize; 2]>> = vec![Vec::new(); across[0] * across[1]];
        let within = Spans::new(outline);
        for y in 0..h {
            let row = within.at(place(0, y).y);
            for x in 0..w {
                if row.contains(place(x, y).x) && without & cell([x, y], [w, h]) == 0 {
                    let tile = y * across[1] / h * across[0] + x * across[0] / w;
                    tiles[tile].push([x, y]);
                }
            }
        }
        let mut level = Self {
            wide,
            freedom,
            middle,
            unit,
            x: Vec::new(),
            y: Vec::new(),
            light: Vec::new(),
            slopes: Vec::new(),
            tiles: Vec::new(),
        };
        for pixels in tiles {
            level.add(&pixels, [w, h], &light, step, place);
        }
        (level.x.len() >= 12).then_some(level)
    }

    fn add(
        &mut self,
        pixels: &[[usize; 2]],
        [w, h]: [usize; 2],
        light: &[f32],
        step: DVec2,
        place: impl Fn(usize, usize) -> DVec2,
    ) {
        let from = self.x.len();
        let at = |x: usize, y: usize| f64::from(light[y * w + x]);
        for &[x, y] in pixels {
            let (left, right) = (x.saturating_sub(1), (x + 1).min(w - 1));
            let (up, down) = (y.saturating_sub(1), (y + 1).min(h - 1));
            let gx = (at(right, y) - at(left, y)) / ((right - left) as f64 * step.x) * self.unit;
            let gy = (at(x, down) - at(x, up)) / ((down - up) as f64 * step.y) * self.unit;
            if !(gx.is_finite() && gy.is_finite() && at(x, y).is_finite()) {
                continue;
            }
            let p = place(x, y);
            let q = (p - self.middle) / self.unit;
            let along = q.x * gx + q.y * gy;
            let slopes = match self.freedom {
                Freedom::Move => [gx, gy, 0., 0., 0., 0., 0., 0.],
                Freedom::Turn => [gx, gy, q.x * gy - q.y * gx, 0., 0., 0., 0., 0.],
                Freedom::Scale => [gx, gy, q.x * gy - q.y * gx, along, 0., 0., 0., 0.],
                Freedom::Skew | Freedom::Perspective => [
                    gx,
                    gy,
                    q.x * gx,
                    q.y * gx,
                    q.x * gy,
                    q.y * gy,
                    -q.x * along,
                    -q.y * along,
                ],
            };
            self.x.push(p.x as f32);
            self.y.push(p.y as f32);
            self.light.push(at(x, y) as f32);
            self.slopes.push(slopes.map(|v| v as f32));
        }
        let to = self.x.len();
        if to == from {
            return;
        }
        let mut tile = Tile {
            from,
            to,
            cells: pixels.iter().fold(0, |all, at| all | cell(*at, [w, h])),
            t: 0.0,
            tt: 0.0,
            j: [0.0; MOST],
            jt: [0.0; MOST],
            jj: [[0.0; MOST]; MOST],
        };
        for (t, s) in self.light[from..].iter().zip(&self.slopes[from..]) {
            let (t, s) = (f64::from(*t), s.map(f64::from));
            tile.t += t;
            tile.tt += t * t;
            for a in 0..MOST {
                tile.j[a] += s[a];
                tile.jt[a] += s[a] * t;
                for b in 0..=a {
                    tile.jj[a][b] += s[a] * s[b];
                }
            }
        }
        self.tiles.push(tile);
    }

    fn unknowns(&self) -> usize {
        match self.freedom {
            Freedom::Move => 2,
            Freedom::Turn => 3,
            Freedom::Scale => 4,
            Freedom::Skew => 6,
            Freedom::Perspective => 8,
        }
    }

    /// The move of the piece that `d` stands for.
    fn moved(&self, d: &[f64; MOST]) -> DMat3 {
        let own = match self.freedom {
            Freedom::Move | Freedom::Turn | Freedom::Scale => {
                let (sin, cos) = d[2].sin_cos();
                let (sin, cos) = (sin * (1.0 + d[3]), cos * (1.0 + d[3]));
                DMat3::from_cols(
                    DVec3::new(cos, sin, 0.0),
                    DVec3::new(-sin, cos, 0.0),
                    DVec3::new(d[0], d[1], 1.0),
                )
            }
            Freedom::Skew | Freedom::Perspective => DMat3::from_cols(
                DVec3::new(1.0 + d[2], d[4], d[6]),
                DVec3::new(d[3], 1.0 + d[5], d[7]),
                DVec3::new(d[0], d[1], 1.0),
            ),
        };
        let out = DMat3::from_translation(self.middle) * DMat3::from_scale(DVec2::splat(self.unit));
        out * own * out.inverse()
    }

    /// Betters `warp` (from the reference picture to this one) in up to `rounds` rounds.
    fn fit(&self, picture: &Picture, mut warp: DMat3, rounds: usize) -> Option<Fit> {
        let n = self.unknowns();
        let mut found = None;
        for round in 0..rounds {
            let growth = growth(&warp, self.middle);
            let (copy, to) = picture.copy(self.wide * growth);
            let seen = self.lay(copy, to * warp);
            let parts = self.weigh(&seen)?;
            found = Some((parts.alike, parts.share, parts.unfit));
            // The step: the normal equations of the slopes, brightness and contrast
            // taken out.
            let (mut j, mut jt, mut ji) = ([0.0; MOST], [0.0; MOST], [0.0; MOST]);
            let mut h = [[0.0; MOST]; MOST];
            // (Of a tile partly outside the picture the sums are no numbers.)
            let tiles = self.tiles.iter().zip(&seen).zip(&parts.weights);
            for ((tile, s), w) in tiles.filter(|(_, w)| **w > 0.0) {
                for a in 0..n {
                    j[a] += w * tile.j[a];
                    jt[a] += w * tile.jt[a];
                    ji[a] += w * f64::from(s.ji[a]);
                    for b in 0..=a {
                        h[a][b] += w * tile.jj[a][b];
                    }
                }
            }
            let mut e = [0.0; MOST];
            for a in 0..n {
                for b in 0..=a {
                    h[a][b] -= j[a] * j[b] / parts.count;
                }
                h[a][a] = h[a][a] * 1.0001 + 1e-6;
                e[a] = parts.gain * (ji[a] - parts.i * j[a]) - (jt[a] - parts.t * j[a]);
            }
            let d = solved(h, e, n)?;
            let far = d.iter().fold(0.0, |m: f64, v| m.max(v.abs()));
            let d = d.map(|v| v * (0.3 / far.max(1e-9)).min(1.0));
            warp *= self.moved(&d).inverse();
            let sane = warp.is_finite()
                && (0.02..50.0).contains(&around(&warp, self.middle).determinant());
            if !sane {
                return None;
            }
            if far * self.unit < 0.02 * self.wide && round + 1 < rounds {
                break;
            }
        }
        let (alike, share, unfit) = found?;
        Some(Fit {
            warp,
            alike,
            share,
            unfit,
        })
    }

    /// The sums over every tile of what lies under it in `copy`, by `to` its pixels.
    fn lay(&self, copy: &Copy, to: DMat3) -> Vec<Laid> {
        let m = to.to_cols_array().map(|v| v as f32);
        let flat = m[2] == 0.0 && m[5] == 0.0 && m[8] == 1.0;
        let mut under = Vec::new();
        self.tiles
            .iter()
            .map(|tile| {
                let range = tile.from..tile.to;
                let places = self.x[range.clone()].iter().zip(&self.y[range.clone()]);
                under.clear();
                under.extend(places.map(|(&x, &y)| {
                    let u = m[0] * x + m[3] * y + m[6];
                    let v = m[1] * x + m[4] * y + m[7];
                    if flat {
                        return copy.at(u, v);
                    }
                    let z = 1.0 / (m[2] * x + m[5] * y + m[8]);
                    copy.at(u * z, v * z)
                }));
                let mut sums = Laid::default();
                let own = self.light[range.clone()].iter().zip(&self.slopes[range]);
                for (&i, (&t, s)) in under.iter().zip(own) {
                    sums.i += i;
                    sums.ii += i * i;
                    sums.ti += t * i;
                    for (sum, s) in sums.ji.iter_mut().zip(s) {
                        *sum += s * i;
                    }
                }
                sums
            })
            .collect()
    }

    /// How well every tile fits.
    fn weigh(&self, laid: &[Laid]) -> Option<Weighed> {
        // Of a tile: how much its brightness varies, that of what is under it, and both
        // together; nothing where it is not all inside the picture.
        let varied: Vec<Option<[f64; 3]>> = self
            .tiles
            .iter()
            .zip(laid)
            .map(|(tile, s)| {
                let n = (tile.to - tile.from) as f64;
                let [i, ii, ti] = [s.i, s.ii, s.ti].map(f64::from);
                let of = [
                    tile.tt / n - (tile.t / n).powi(2),
                    ii / n - (i / n).powi(2),
                    ti / n - tile.t * i / (n * n),
                ];
                i.is_finite().then_some(of)
            })
            .collect();
        let mut own: Vec<f64> = varied.iter().flatten().map(|v| v[0]).collect();
        if own.is_empty() {
            return None;
        }
        let sum = |k: usize| varied.iter().flatten().map(|v| v[k]).sum::<f64>();
        let gain = (sum(0).max(1e-9) / sum(1).max(1e-9)).sqrt();
        own.sort_by(f64::total_cmp);
        let usual = own[own.len() / 2];
        let weights: Vec<f64> = varied
            .iter()
            .map(|v| {
                let Some([t, i, ti]) = v else { return 0.0 };
                let off = t + gain * gain * i - 2.0 * gain * ti;
                let off = off / (t + 0.3 * usual + 1e-6);
                1.0 / (1.0 + (off / 0.35).powi(2))
            })
            .collect();
        let (mut all, mut good) = (0, 0);
        let (mut unfit, mut fits) = (0, 0);
        for ((v, w), tile) in varied.iter().zip(&weights).zip(&self.tiles) {
            match *w > 0.4 {
                true => fits += 1,
                false => unfit |= tile.cells,
            }
            // (Of those outside the picture nothing is known.)
            if v.is_some_and(|v| v[0] > 0.15 * usual) {
                all += 1;
                good += u32::from(*w > 0.4);
            }
        }
        let part = varied.iter().flatten().count() as f64 / varied.len() as f64;
        let of = |f: &dyn Fn(&Tile, &Laid) -> f64| -> f64 {
            let tiles = self.tiles.iter().zip(laid).zip(&weights);
            tiles
                .filter(|(_, w)| **w > 0.0)
                .map(|((tile, s), w)| w * f(tile, s))
                .sum()
        };
        let count = of(&|t, _| (t.to - t.from) as f64);
        if count < 8.0 {
            return None;
        }
        let (t, i) = (of(&|t, _| t.t) / count, of(&|_, s| f64::from(s.i)) / count);
        let tt = of(&|t, _| t.tt) - t * t * count;
        let ii = of(&|_, s| f64::from(s.ii)) - i * i * count;
        let ti = of(&|_, s| f64::from(s.ti)) - t * i * count;
        Some(Weighed {
            alike: ti / (tt * ii).max(1e-12).sqrt(),
            share: f64::from(good) / f64::from(all.max(1)) * part.min(0.5) * 2.0,
            gain: (tt.max(1e-12) / ii.max(1e-12)).sqrt(),
            t,
            i,
            count,
            unfit: if 10 * fits < 3 * weights.len() {
                0
            } else {
                unfit
            },
            weights,
        })
    }

    /// How much alike the piece and what lies under it are, all of it.
    fn alike(&self, copy: &Copy, to: DMat3) -> Option<f64> {
        let laid = self.lay(copy, to);
        let (mut n, mut t, mut tt, mut i, mut ii, mut ti) = (0.0, 0.0, 0.0, 0.0, 0.0, 0.0);
        for (tile, s) in self.tiles.iter().zip(&laid) {
            if !s.i.is_finite() {
                continue;
            }
            n += (tile.to - tile.from) as f64;
            t += tile.t;
            tt += tile.tt;
            i += f64::from(s.i);
            ii += f64::from(s.ii);
            ti += f64::from(s.ti);
        }
        if n < 0.4 * self.x.len() as f64 {
            return None;
        }
        let spread = (tt - t * t / n) * (ii - i * i / n);
        Some((ti - t * i / n) / spread.max(1e-12).sqrt())
    }
}

/// Sums over a tile's pixels of what lies under them.
#[derive(Clone, Copy, Debug, Default)]
struct Laid {
    i: f32,
    ii: f32,
    ti: f32,
    ji: [f32; MOST],
}

struct Weighed {
    weights: Vec<f64>,
    /// Pixels, by weight, the mean brightness of both, and how much more the reference's
    /// varies.
    count: f64,
    t: f64,
    i: f64,
    gain: f64,
    alike: f64,
    share: f64,
    unfit: Cells,
}

/// `h` x = `e` for the first `n`, `h` symmetric with its lower half filled in (Cholesky).
fn solved(mut h: [[f64; MOST]; MOST], mut e: [f64; MOST], n: usize) -> Option<[f64; MOST]> {
    for r in 0..n {
        for c in 0..=r {
            let mut v = h[r][c];
            for m in 0..c {
                v -= h[r][m] * h[c][m];
            }
            if r == c {
                if v <= 0.0 {
                    return None;
                }
                h[r][r] = v.sqrt();
            } else {
                h[r][c] = v / h[c][c];
            }
        }
        for m in 0..r {
            e[r] -= h[r][m] * e[m];
        }
        e[r] /= h[r][r];
    }
    for r in (0..n).rev() {
        for m in r + 1..n {
            e[r] -= h[m][r] * e[m];
        }
        e[r] /= h[r][r];
    }
    e.iter().all(|v| v.is_finite()).then_some(e)
}

/// The cell of a piece `w` by `h` pixels large that a pixel is in.
fn cell([x, y]: [usize; 2], [w, h]: [usize; 2]) -> Cells {
    1 << (y * 8 / h * 8 + x * 8 / w)
}

pub fn bounds(outline: &[DVec2]) -> (DVec2, DVec2) {
    let (lo, hi) = (DVec2::splat(f64::MAX), DVec2::splat(f64::MIN));
    (outline.iter()).fold((lo, hi), |(lo, hi), p| (lo.min(*p), hi.max(*p)))
}

/// Which parts of a row are inside an outline.
struct Spans<'a>(&'a [DVec2]);
struct Row(Vec<f64>);

impl<'a> Spans<'a> {
    fn new(outline: &'a [DVec2]) -> Self {
        Self(outline)
    }
    fn at(&self, y: f64) -> Row {
        let next = self.0.iter().skip(1).chain(self.0.first());
        let crossed = |(a, b): (&DVec2, &DVec2)| {
            ((a.y > y) != (b.y > y)).then(|| a.x + (b.x - a.x) * (y - a.y) / (b.y - a.y))
        };
        Row(self.0.iter().zip(next).filter_map(crossed).collect())
    }
}
impl Row {
    fn contains(&self, x: f64) -> bool {
        self.0.iter().filter(|v| **v > x).count() % 2 == 1
    }
}

/// A piece of a picture, to be found in others.
pub struct Piece {
    /// From small to large.
    levels: Vec<Level>,
}

impl Piece {
    /// What is inside `outline` in `picture`, but for what is `without`.
    pub fn new(
        picture: &Picture,
        outline: &[DVec2],
        without: Cells,
        freedom: Freedom,
    ) -> Option<Self> {
        let (lo, hi) = bounds(outline);
        let long = (hi - lo).max_element();
        let mut wide = (long / FINE).max(1.0);
        let mut levels = Vec::new();
        loop {
            // A small copy does not tell how a thing is sheared.
            let few = match freedom {
                Freedom::Skew | Freedom::Perspective if long / wide <= 30.0 => Freedom::Scale,
                other => other,
            };
            levels.extend(Level::new(picture, (outline, without), wide, few));
            if long / wide <= COARSE {
                break;
            }
            wide *= 2.0;
        }
        levels.reverse();
        (!levels.is_empty()).then_some(Self { levels })
    }

    /// The best place for it within `reach` of where `guess` puts it, by the smallest copy
    /// moved about; `guess` takes it from its picture to `picture`.
    pub fn find(&self, picture: &Picture, guess: DMat3, reach: f64) -> DMat3 {
        let level = &self.levels[0];
        let growth = growth(&guess, level.middle);
        let (copy, to) = picture.copy(level.wide * growth);
        let step = (level.wide * growth).max(reach / 40.0);
        let n = (reach / step).ceil() as i32;
        let mut best = (f64::MIN, guess);
        for y in -n..=n {
            for x in -n..=n {
                let by = DVec2::new(f64::from(x), f64::from(y));
                let there = DMat3::from_translation(by * step) * guess;
                let Some(alike) = level.alike(copy, to * there) else {
                    continue;
                };
                // Between equals, the nearest.
                let score = alike - 0.02 * by.length() / f64::from(n.max(1));
                if score > best.0 {
                    best = (score, there);
                }
            }
        }
        best.1
    }

    /// Lays it over `picture`, from `guess` on.
    pub fn align(&self, picture: &Picture, guess: DMat3) -> Option<Fit> {
        let mut fit = None;
        let mut warp = guess;
        for (i, level) in self.levels.iter().enumerate() {
            let rounds = if i + 1 < self.levels.len() { 8 } else { 5 };
            let found = level.fit(picture, warp, rounds)?;
            warp = found.warp;
            fit = Some(found);
        }
        fit
    }
}
