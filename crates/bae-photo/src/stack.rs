//! What is to be seen where several people painted on the same tile at the same time: each stroke
//! on the ones before it, as if they had come one after the other
//! (`docs/spec/photo-model.md` §5).
//!
//! A stroke is known by the tile it left, the one it was painted on, and how much of each pixel
//! it covers. On something else than what it was painted on it makes
//!
//! ```text
//! left + (1 - covered) * (there - painted on)
//! ```
//!
//! with colors multiplied by their alpha. That is what painting it there would have made, to a
//! level of 8 bits.
//!
//! **This is never changed**: everybody who has the project makes the same of the same strokes,
//! to the last bit, whatever version of BAE they have. In whole numbers therefore, except for
//! 32-bit documents, where only sums, products and quotients are used, which are the same
//! everywhere.

use bae_blocks::Record;
use bae_model::TileFormat;

/// A stroke, with what it was painted on; `None`: that is not known any more, or was nothing.
pub struct Stroke<'r> {
    pub left: &'r Record,
    pub on: Option<&'r Record>,
}

/// The pixels of `strokes`, the lowest first, one on the other. `None`: there are none, or they
/// are not all of one format. `alpha`: the last channel says how much there is of the others.
pub fn lay(strokes: &[Stroke<'_>], alpha: bool) -> Option<Vec<u8>> {
    let (first, more) = strokes.split_first()?;
    let format = first.left.format;
    let mut out = first.left.pixels.clone();
    let mut there = first.left;
    let mut as_it_is = true;
    for stroke in more {
        let left = stroke.left;
        if left.format != format {
            return None;
        }
        // Painted on what is there: nothing to do, as nearly always.
        let on_this = as_it_is && left.was.is_some() && left.was == Some(there.name());
        let covers_all = left.cover.is_none();
        if on_this || covers_all {
            out.copy_from_slice(&left.pixels);
            (there, as_it_is) = (left, true);
            continue;
        }
        let cover = left.cover.as_deref()?;
        let on = stroke.on.filter(|on| on.format == format);
        let on = on.map(|on| &on.pixels[..]);
        match format.bytes {
            1 => on_top::<u8>(&mut out, &left.pixels, on, cover, format, alpha),
            2 => on_top::<u16>(&mut out, &left.pixels, on, cover, format, alpha),
            _ => on_top_float(&mut out, &left.pixels, on, cover, format, alpha),
        }
        as_it_is = false;
    }
    Some(out)
}

trait Level: Copy {
    const BYTES: usize;
    /// White, or all of it.
    const TOP: i64;
    fn read(from: &[u8]) -> i64;
    fn write(v: i64, to: &mut [u8]);
}

impl Level for u8 {
    const BYTES: usize = 1;
    const TOP: i64 = 255;
    fn read(from: &[u8]) -> i64 {
        from[0].into()
    }
    fn write(v: i64, to: &mut [u8]) {
        to[0] = v as u8;
    }
}

impl Level for u16 {
    const BYTES: usize = 2;
    const TOP: i64 = 65535;
    fn read(from: &[u8]) -> i64 {
        u16::from_le_bytes([from[0], from[1]]).into()
    }
    fn write(v: i64, to: &mut [u8]) {
        to.copy_from_slice(&(v as u16).to_le_bytes());
    }
}

/// To the nearest whole number, halves away from zero; `b` is more than 0.
fn divide(a: i64, b: i64) -> i64 {
    if a >= 0 {
        (a + b / 2) / b
    } else {
        -((b / 2 - a) / b)
    }
}

fn on_top<L: Level>(
    out: &mut [u8],
    left: &[u8],
    on: Option<&[u8]>,
    cover: &[u8],
    format: TileFormat,
    alpha: bool,
) {
    let channels = usize::from(format.channels);
    let size = channels * L::BYTES;
    let colors = channels - usize::from(alpha);
    let at = |pixels: &[u8], c: usize| L::read(&pixels[c * L::BYTES..][..L::BYTES]);
    for (i, out) in out.chunks_exact_mut(size).enumerate() {
        let covered = i64::from(cover[i]);
        let new = &left[i * size..][..size];
        if covered == 255 {
            out.copy_from_slice(new);
            continue;
        }
        let was = on.map(|on| &on[i * size..][..size]);
        if covered == 0 && was == Some(new) {
            continue;
        }
        // (Colors times alpha: up to TOP² each.)
        let of = |pixel: &[u8]| if alpha { at(pixel, colors) } else { L::TOP };
        let (there_a, new_a) = (of(out), of(new));
        let was_a = was.map_or(0, of);
        let sum =
            |new: i64, there: i64, was: i64| new + divide((there - was) * (255 - covered), 255);
        let a = if alpha {
            sum(new_a, there_a, was_a).clamp(0, L::TOP)
        } else {
            L::TOP
        };
        for c in 0..colors {
            let was = was.map_or(0, |was| at(was, c) * was_a);
            let v = sum(at(new, c) * new_a, at(out, c) * there_a, was);
            // (A pixel that is not there keeps the color it had: so nothing is lost if it comes
            // back.)
            let v = match a {
                0 => at(new, c),
                a => divide(v, a).clamp(0, L::TOP),
            };
            L::write(v, &mut out[c * L::BYTES..][..L::BYTES]);
        }
        if alpha {
            L::write(a, &mut out[colors * L::BYTES..][..L::BYTES]);
        }
    }
}

/// [`on_top`] of 32-bit numbers, which may be more than 1.
fn on_top_float(
    out: &mut [u8],
    left: &[u8],
    on: Option<&[u8]>,
    cover: &[u8],
    format: TileFormat,
    alpha: bool,
) {
    let channels = usize::from(format.channels);
    let size = channels * 4;
    let colors = channels - usize::from(alpha);
    let at = |pixels: &[u8], c: usize| {
        let mut bytes = [0; 4];
        bytes.copy_from_slice(&pixels[c * 4..][..4]);
        f32::from_le_bytes(bytes)
    };
    for (i, out) in out.chunks_exact_mut(size).enumerate() {
        let new = &left[i * size..][..size];
        if cover[i] == 255 {
            out.copy_from_slice(new);
            continue;
        }
        let was = on.map(|on| &on[i * size..][..size]);
        if cover[i] == 0 && was == Some(new) {
            continue;
        }
        let stays = f32::from(255 - cover[i]) / 255.0;
        let of = |pixel: &[u8]| if alpha { at(pixel, colors) } else { 1.0 };
        let (there_a, new_a) = (of(out), of(new));
        let was_a = was.map_or(0.0, of);
        let a = match alpha {
            true => (new_a + (there_a - was_a) * stays).clamp(0.0, 1.0),
            false => 1.0,
        };
        for c in 0..colors {
            let was = was.map_or(0.0, |was| at(was, c) * was_a);
            let v = at(new, c) * new_a + (at(out, c) * there_a - was) * stays;
            let v = if a > 0.0 { v / a } else { at(new, c) };
            out[c * 4..][..4].copy_from_slice(&v.to_le_bytes());
        }
        if alpha {
            out[colors * 4..][..4].copy_from_slice(&a.to_le_bytes());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIDE: usize = 32;

    struct Rng(u64);

    impl Rng {
        fn below(&mut self, n: u64) -> u64 {
            self.0 = (self.0.wrapping_mul(6_364_136_223_846_793_005))
                .wrapping_add(1_442_695_040_888_963_407);
            (self.0 >> 33) % n
        }
    }

    fn format(bytes: u8) -> TileFormat {
        TileFormat {
            side: SIDE as u16,
            channels: 4,
            bytes,
        }
    }

    /// Straight RGBA, 0–1, as a record's pixels and back.
    fn pack(pixels: &[[f64; 4]], bytes: u8) -> Vec<u8> {
        let one = |v: &f64| -> Vec<u8> {
            match bytes {
                1 => vec![(v * 255.0).round() as u8],
                2 => ((v * 65535.0).round() as u16).to_le_bytes().to_vec(),
                _ => (*v as f32).to_le_bytes().to_vec(),
            }
        };
        pixels.iter().flatten().flat_map(one).collect()
    }

    fn unpack(bytes_: &[u8], bytes: u8) -> Vec<[f64; 4]> {
        let one = |b: &[u8]| match bytes {
            1 => f64::from(b[0]) / 255.0,
            2 => f64::from(u16::from_le_bytes([b[0], b[1]])) / 65535.0,
            _ => f64::from(f32::from_le_bytes([b[0], b[1], b[2], b[3]])),
        };
        let all: Vec<f64> = bytes_.chunks_exact(bytes.into()).map(one).collect();
        all.as_chunks::<4>().0.to_vec()
    }

    fn paint(on: [f64; 4], color: [f64; 3], covered: f64) -> [f64; 4] {
        let a = covered + on[3] * (1.0 - covered);
        let part = if a > 0.0 { covered / a } else { 0.0 };
        let mix = |c: usize| on[c] + (color[c] - on[c]) * part;
        [mix(0), mix(1), mix(2), a]
    }

    /// `color` with a random cover on the pixels of `on`.
    fn stroke(rng: &mut Rng, on: &Record) -> (Record, [f64; 3], Vec<u8>) {
        let bytes = on.format.bytes;
        let color = [0; 3].map(|_| rng.below(256) as f64 / 255.0);
        let kinds = [0, 255, 128];
        let cover: Vec<u8> = (0..SIDE * SIDE)
            .map(|i| {
                if i % 5 < 3 {
                    kinds[i % 5]
                } else {
                    rng.below(256) as u8
                }
            })
            .collect();
        let was = unpack(&on.pixels, bytes);
        let now: Vec<_> = (was.iter().zip(&cover))
            .map(|(p, c)| paint(*p, color, f64::from(*c) / 255.0))
            .collect();
        let mut record = Record::new(on.format, pack(&now, bytes)).unwrap();
        record.was = Some(on.name());
        record.cover = Some(cover.clone());
        (record, color, cover)
    }

    fn picture(rng: &mut Rng, bytes: u8) -> Record {
        let pixel = |i: usize| {
            let a = match i % 4 {
                0 => 1.0,
                1 => 0.0,
                _ => rng.below(256) as f64 / 255.0,
            };
            let mut c = || rng.below(256) as f64 / 255.0;
            [c(), c(), c(), a]
        };
        let pixels: Vec<_> = (0..SIDE * SIDE).map(pixel).collect();
        Record::new(format(bytes), pack(&pixels, bytes)).unwrap()
    }

    /// Of two who paint on the same: as if one had painted on what the other left.
    #[test]
    fn two_strokes_at_once_are_as_one_after_the_other() {
        let mut rng = Rng(5);
        for bytes in [1, 2, 4] {
            // What rounding does is worst where little is there: so in light times alpha.
            let (mut worst, mut far, mut all) = (0.0f64, 0, 0);
            for _ in 0..40 {
                let ground = picture(&mut rng, bytes);
                let (one, ..) = stroke(&mut rng, &ground);
                let (two, color, cover) = stroke(&mut rng, &ground);
                let laid = lay(
                    &[
                        Stroke {
                            left: &one,
                            on: Some(&ground),
                        },
                        Stroke {
                            left: &two,
                            on: Some(&ground),
                        },
                    ],
                    true,
                );
                let got = unpack(&laid.unwrap(), bytes);
                let there = unpack(&one.pixels, bytes);
                for (i, got) in got.iter().enumerate() {
                    let want = paint(there[i], color, f64::from(cover[i]) / 255.0);
                    for c in 0..4 {
                        let (g, w) = match c {
                            3 => (got[3], want[3]),
                            c => (got[c] * got[3], want[c] * want[3]),
                        };
                        worst = worst.max((g - w).abs() * 255.0);
                        far += usize::from((g - w).abs() * 255.0 > 1.01);
                        all += 1;
                    }
                }
            }
            let most = [1.6, 0.01, 0.001][usize::from(bytes / 2)];
            assert!(worst < most, "{bytes}: {worst} levels");
            assert!(far * 100 < all, "{bytes}: {far} of {all}");
        }
    }

    #[test]
    fn a_stroke_on_what_it_was_painted_on_is_as_it_was_left() {
        let mut rng = Rng(9);
        let ground = picture(&mut rng, 2);
        let (one, ..) = stroke(&mut rng, &ground);
        let (two, ..) = stroke(&mut rng, &one);
        let laid = |strokes: &[Stroke<'_>]| lay(strokes, true).unwrap();
        // (Also if nobody has what it was painted on any more.)
        for on in [None, Some(&one)] {
            let strokes = [
                Stroke {
                    left: &one,
                    on: None,
                },
                Stroke { left: &two, on },
            ];
            assert!(laid(&strokes) == two.pixels);
        }
        // What covers all does not ask what was there.
        let all = picture(&mut rng, 2);
        let strokes = [
            Stroke {
                left: &one,
                on: None,
            },
            Stroke {
                left: &all,
                on: None,
            },
        ];
        assert!(laid(&strokes) == all.pixels);
        assert!(lay(&[], true).is_none());
        let other = picture(&mut rng, 1);
        let mixed = [
            Stroke {
                left: &one,
                on: None,
            },
            Stroke {
                left: &other,
                on: None,
            },
        ];
        assert!(lay(&mixed, true).is_none());
    }

    /// Somebody takes their stroke back under one that was painted on it.
    #[test]
    fn a_stroke_taken_back_leaves_the_one_on_it() {
        let mut rng = Rng(11);
        let ground = picture(&mut rng, 1);
        let (mine, ..) = stroke(&mut rng, &ground);
        let (theirs, color, cover) = stroke(&mut rng, &mine);
        let strokes = [
            Stroke {
                left: &ground,
                on: None,
            },
            Stroke {
                left: &theirs,
                on: Some(&mine),
            },
        ];
        let got = unpack(&lay(&strokes, true).unwrap(), 1);
        let there = unpack(&ground.pixels, 1);
        let mut far = 0;
        for (i, got) in got.iter().enumerate() {
            let want = paint(there[i], color, f64::from(cover[i]) / 255.0);
            let d = (0..3).map(|c| (got[c] * got[3] - want[c] * want[3]).abs());
            let d = d.fold((got[3] - want[3]).abs(), f64::max) * 255.0;
            assert!(d < 2.1, "{i}: {d}");
            far += usize::from(d > 1.01);
        }
        assert!(far * 20 < SIDE * SIDE, "{far}");
    }

    /// What it makes is the same for good: a change of the arithmetic is found here.
    #[test]
    fn the_arithmetic_is_as_it_always_was() {
        let mut names = Vec::new();
        for bytes in [1, 2, 4] {
            let mut rng = Rng(77);
            let ground = picture(&mut rng, bytes);
            let (one, ..) = stroke(&mut rng, &ground);
            let (two, ..) = stroke(&mut rng, &ground);
            let strokes = [
                Stroke {
                    left: &one,
                    on: Some(&ground),
                },
                Stroke {
                    left: &two,
                    on: Some(&ground),
                },
            ];
            let laid = Record::new(format(bytes), lay(&strokes, true).unwrap());
            names.push(laid.unwrap().name().to_string());
        }
        let always = [
            "6e67b5287d4964deb7968416cf467f31",
            "c34e8a2b56d052d17a5da005cdc5cf1e",
            "81362e4f30faac093ba20f561c79661e",
        ];
        assert_eq!(names, always);
    }
}
