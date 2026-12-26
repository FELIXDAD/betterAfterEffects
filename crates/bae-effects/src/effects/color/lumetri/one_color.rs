//! One colour through Basic Correction and Creative, as the shaders have it: AE takes the key of
//! HSL Secondary from the source, and what it then looks for is that colour after those two
//! (26.2.1: with a graded picture it selects what it was asked for, and not what is that colour
//! now). A LUT in between is not followed.

use super::{BLACKS, KNOTS, color, tone_curve, white_balance};
use crate::params::Params;

type Rgb = [f64; 3];

const LUMA: Rgb = [0.2126, 0.7152, 0.0722];

fn dot(c: Rgb) -> f64 {
    c.iter().zip(LUMA).map(|(v, w)| v * w).sum()
}

fn least(c: Rgb) -> f64 {
    c.into_iter().fold(f64::MAX, f64::min)
}

fn greatest(c: Rgb) -> f64 {
    c.into_iter().fold(f64::MIN, f64::max)
}

fn linear(v: f64) -> f64 {
    v.signum() * v.abs().powf(2.4)
}

fn encoded(v: f64) -> f64 {
    v.signum() * v.abs().powf(1.0 / 2.4)
}

/// Colour `v` of HSL Secondary (70) as it is when that comes, display values.
pub(super) fn key(v: Params<'_>) -> [f32; 3] {
    let mut c = color(v, 70).map(|v| linear(f64::from(v)));
    if v.b(3) {
        c = basic(v, c);
    }
    if v.b(23) {
        c = vibrance(film(c, v.f(28)), v.f(30) * 0.01);
        c = saturation(c, v.f(31) * 0.01);
    }
    c.map(|v| encoded(v) as f32)
}

fn basic(v: Params<'_>, c: Rgb) -> Rgb {
    let blacks = v.f(16) * 0.01 * BLACKS;
    let c = c.map(|x| {
        let x = x * (v.f(15) * 0.01).exp2();
        x + blacks * (1.0 - x)
    });
    let curves: [_; 3] = std::array::from_fn(|i| tone_curve(i, v.f([12, 13, 14][i])));
    let exposure = v.f(11).exp2();
    let tone = |x: f64| {
        let x = match x {
            _ if exposure <= 1.0 => x * exposure,
            x if x > 0.0 && x <= 1.0 => 1.0 - (1.0 - x).powf(exposure),
            x => x,
        };
        linear(
            curves
                .iter()
                .fold(encoded(x), |x, curve| response(x, curve)),
        )
    };
    let mapped = between(
        c,
        [least(c), greatest(c)],
        [tone(least(c)), tone(greatest(c))],
    );
    let gain = white_balance(v.f(7), v.f(8)).map(|v| linear(f64::from(v)));
    let balanced = std::array::from_fn(|i| mapped[i] * gain[i]);
    saturation(balanced, v.f(20) * 0.01).map(|v| v.max(0.0))
}

/// The channels where the two ends go to `to`.
fn between(c: Rgb, from: [f64; 2], to: [f64; 2]) -> Rgb {
    let slope = (to[1] - to[0]) / (from[1] - from[0]).max(1e-12);
    c.map(|v| to[0] + (v - from[0]) * slope)
}

fn response(x: f64, curve: &[f64; KNOTS]) -> f64 {
    if x <= 0.0 || x >= 1.0 {
        return x;
    }
    let at = x * (KNOTS - 1) as f64;
    let i = (at as usize).min(KNOTS - 2);
    curve[i] + (curve[i + 1] - curve[i]) * (at - i as f64)
}

fn saturation(c: Rgb, s: f64) -> Rgb {
    let y = dot(c);
    let mut k = s;
    if s > 1.0 {
        let shown = c.map(|v| v.clamp(0.0, 1.0));
        let light = dot(shown);
        let low = (light - least(shown)) / light.max(1e-8);
        let high = (greatest(shown) - light) / (1.0 - light).max(1e-8);
        let chroma = low.max(high);
        let knee = (0.5 / s + 0.13 * (1.8 - s).max(0.0)).min(0.98);
        if chroma > knee {
            let t = ((chroma - knee) / (1.0 - knee)).clamp(0.0, 1.0);
            let h = t * t * (3.0 - 2.0 * t);
            let bend = (1.0 - knee) * t * (1.0 - t) * (s * (1.0 - t) - 0.15 * t);
            k = ((1.0 - h) * knee * s + h + bend) / chroma;
        }
    }
    c.map(|v| y + (v - y) * k)
}

/// Two half floats at `i` of a row of `film.bin`.
fn film_at(row: usize, i: usize) -> [f64; 2] {
    let at = 4 * (row * 64 + i);
    let b = &include_bytes!("film.bin")[at..at + 4];
    [[b[0], b[1]], [b[2], b[3]]].map(|b| half::f16::from_le_bytes(b).to_f64())
}

fn film(c: Rgb, amount: f64) -> Rgb {
    if amount <= 0.0 {
        return c;
    }
    let row = (amount * 0.1).clamp(0.0, 14.0).floor();
    let of = (amount * 0.1 - row).min(1.0);
    let x = encoded(dot(c).max(0.0)).clamp(0.0, 1.0) * 63.0;
    let i = (x as usize).min(62);
    let [gain, lift] = std::array::from_fn(|k| {
        let along = |row| {
            let (a, b) = (film_at(row, i)[k], film_at(row, i + 1)[k]);
            a + (b - a) * (x - i as f64)
        };
        let (a, b) = (along(row as usize), along(row as usize + 1));
        a + (b - a) * of
    });
    c.map(|v| match gain * v + lift {
        out if v >= 1.0 && (out - 1.0).abs() < 0.02 => v,
        out => out,
    })
}

fn vibrance(c: Rgb, amount: f64) -> Rgb {
    let shown = c.map(|v| v.clamp(0.0, 1.0));
    let (lo, hi) = (least(shown), greatest(shown));
    if amount == 0.0 || hi <= lo {
        return c;
    }
    let data = crate::packed::file("vibrance.bin");
    let [x, y] = [encoded(lo), encoded(hi)].map(|v| v * 31.0);
    let (i, j) = ((x as usize).min(30), (y as usize).min(30));
    let (fx, fy) = (x - i as f64, y - j as f64);
    // What the lowest and the highest become, in table `row`.
    let ends = |row: usize| -> [f64; 2] {
        let at = |hi: usize, lo: usize, k: usize| {
            f64::from(data[2 * (528 * row + hi * (hi + 1) / 2 + lo) + k]) / 255.0
        };
        std::array::from_fn(|k| {
            let (a, b) = (at(j, i, k), at(j + 1, i + 1, k));
            match fy >= fx {
                true => a * (1.0 - fy) + at(j + 1, i, k) * (fy - fx) + b * fx,
                false => a * (1.0 - fx) + at(j, (i + 1).min(j), k) * (fx - fy) + b * fy,
            }
        })
    };
    let at = (amount * 4.0 + 4.0).clamp(0.0, 8.0);
    let row = at.floor().min(7.0);
    // How much of it is the skin's.
    let hue = hue(c.map(encoded));
    let t = ((((hue + 0.46).fract() - 0.5).abs() - 0.06) / 0.11).clamp(0.0, 1.0);
    let skin = 1.0 - t * t * (3.0 - 2.0 * t);
    let r = 2 * row as usize;
    let (base, red) = ([ends(r), ends(r + 2)], [ends(r + 1), ends(r + 3)]);
    let to: [f64; 2] = std::array::from_fn(|k| {
        let of = |[a, b]: [[f64; 2]; 2]| a[k] + (b[k] - a[k]) * (at - row);
        linear(of(base) + (of(red) - of(base)) * skin)
    });
    between(c, [lo, hi], to)
}

/// Around once.
fn hue(c: Rgb) -> f64 {
    let (lo, hi) = (least(c), greatest(c));
    let [r, g, b] = c;
    let turn = match hi - lo {
        d if d <= 0.0 => 0.0,
        d if hi == r => (g - b) / d,
        d if hi == g => 2.0 + (b - r) / d,
        d => 4.0 + (r - g) / d,
    };
    (turn / 6.0).rem_euclid(1.0)
}
