//! Ink on the pixels of a layer or a mask (`docs/spec/photo-model.md` §4–6).
//!
//! What comes out is stored, and is the same to the last bit on every computer: only sums,
//! products and quotients.

use bae_blocks::{Blocks, Record};
use bae_model::tiles::Content;
use bae_model::{BlockName, TileFormat, Tiles};

use crate::blend::{self, Mode};
use crate::compose;
use crate::query::ColorMode;

/// What a stroke leaves where all is ink.
#[derive(Clone, Debug, PartialEq)]
pub enum Paint {
    /// The color channels of the document, 0–1.
    Color(Vec<f32>, Mode),
    /// Nothing of what was there: the eraser.
    Nothing,
}

/// A color of the screen as [`Paint::Color`] in a document of this mode.
pub fn ink(mode: ColorMode, [r, g, b]: [f64; 3]) -> Vec<f64> {
    match mode {
        ColorMode::Rgb => vec![r, g, b],
        ColorMode::Cmyk => {
            // (1 is no ink. As much black as all three have.)
            let black = r.max(g).max(b);
            let of = |v: f64| if black > 0.0 { v / black } else { 1.0 };
            vec![of(r), of(g), of(b), black]
        }
        ColorMode::Lab => {
            let line = [r, g, b].map(|v| match v <= 0.040_45 {
                true => v / 12.92,
                false => ((v + 0.055) / 1.055).powf(2.4),
            });
            let rows = [
                [0.436_07, 0.385_15, 0.143_08],
                [0.222_49, 0.716_87, 0.060_61],
                [0.013_92, 0.097_08, 0.714_10],
            ];
            let white = [0.964_2, 1.0, 0.825_1];
            let xyz: [f64; 3] = std::array::from_fn(|i| {
                let v: f64 = (0..3).map(|c| rows[i][c] * line[c]).sum();
                let v = v / white[i];
                match v > (6.0f64 / 29.0).powi(3) {
                    true => v.cbrt(),
                    false => v / (3.0 * (6.0f64 / 29.0).powi(2)) + 4.0 / 29.0,
                }
            });
            let [x, y, z] = xyz;
            let (l, a, b) = (116.0 * y - 16.0, 500.0 * (x - y), 200.0 * (y - z));
            vec![l / 100.0, (a + 128.0) / 255.0, (b + 128.0) / 255.0]
        }
        _ => vec![0.3 * r + 0.59 * g + 0.11 * b],
    }
}

/// How ink counts.
#[derive(Clone, Debug)]
pub struct Stroke {
    pub paint: Paint,
    /// How much all of the ink covers, 0–1.
    pub opacity: f32,
    /// What is transparent stays so (Lock Transparent Pixels).
    pub keeps_alpha: bool,
    /// Where nobody painted yet it is white, not nothing: a mask that shows what is outside.
    pub on_white: bool,
}

/// Pixels that somebody else painted are on their way still: what is painted on them now would
/// be painted on nothing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NotHere(pub Vec<BlockName>);

impl Stroke {
    /// What there is where nobody painted yet, if it is not nothing. (A block like others: two may
    /// paint first on the same place at the same time.)
    pub fn ground(&self, blocks: &Blocks, format: TileFormat) -> Ground {
        self.on_white.then(|| {
            let count = usize::from(format.side) * usize::from(format.side);
            let count = count * usize::from(format.channels);
            let pixels = match format.bytes {
                4 => 1.0f32.to_le_bytes().repeat(count),
                bytes => vec![255; count * usize::from(bytes)],
            };
            let white = Record::new(format, pixels.clone()).expect("as many as there are");
            (blocks.put(white), pixels)
        })
    }
}

/// [`Stroke::ground`].
pub type Ground = Option<(BlockName, Vec<u8>)>;

/// What `stroke`, whose ink is `ink` there, makes of the place `at` of `tiles`. `alpha`: the last
/// channel says how much there is of the others. `None`: nothing changes.
pub fn on(
    blocks: &Blocks,
    tiles: &Tiles,
    at: [i32; 2],
    ink: &[u16],
    stroke: &Stroke,
    ground: &Ground,
    alpha: bool,
) -> Result<Option<Record>, NotHere> {
    let format = tiles.format();
    let under = under(blocks, tiles, at, alpha)?.or_else(|| ground.clone());
    let pixels = under.as_ref().map(|(_, pixels)| &pixels[..]);
    let Some((pixels, cover)) = tile(format, pixels, ink, stroke, alpha) else {
        return Ok(None);
    };
    let mut record = Record::new(format, pixels).expect("as many as there were");
    record.was = under.map(|(name, _)| name);
    record.cover = cover.iter().any(|c| *c < 255).then_some(cover);
    Ok(Some(record))
}

/// What is to be seen in a place, and the block it is: where several people painted at the same
/// time, one of what they all made.
fn under(
    blocks: &Blocks,
    tiles: &Tiles,
    at: [i32; 2],
    alpha: bool,
) -> Result<Option<(BlockName, Vec<u8>)>, NotHere> {
    let mut lacks = compose::Lacks::default();
    let mut read = |name: BlockName| blocks.read(name).ok();
    let pixels = compose::laid(tiles, at, alpha, &mut read, &mut lacks);
    if !lacks.missing.is_empty() {
        return Err(NotHere(lacks.missing));
    }
    let Some(pixels) = pixels else {
        return Ok(None);
    };
    if let [one] = tiles.stack(at)
        && let Content::Block(name) = one.content
    {
        return Ok(Some((name, pixels.to_vec())));
    }
    let pixels = pixels.to_vec();
    let all = Record::new(tiles.format(), pixels.clone());
    Ok(all.map(|all| (blocks.put(all), pixels)))
}

/// What is to be seen in a place, as one block of the store: what several people painted there at
/// the same time put together. `None`: nothing is there.
pub fn flat(
    blocks: &Blocks,
    tiles: &Tiles,
    at: [i32; 2],
    alpha: bool,
) -> Result<Option<BlockName>, NotHere> {
    match tiles.stack(at) {
        [one] => Ok(match one.content {
            Content::Block(name) => Some(name),
            Content::Nothing | Content::Beneath => None,
        }),
        _ => Ok(under(blocks, tiles, at, alpha)?.map(|(name, _)| name)),
    }
}

/// The pixels of a tile with the stroke on them, and how much of each is new. `None`: none is.
fn tile(
    format: TileFormat,
    was: Option<&[u8]>,
    ink: &[u16],
    stroke: &Stroke,
    alpha: bool,
) -> Option<(Vec<u8>, Vec<u8>)> {
    let size = usize::from(format.channels) * usize::from(format.bytes);
    let mut out = match was {
        Some(was) => was.to_vec(),
        None => vec![0; ink.len() * size],
    };
    let mut cover = vec![0; ink.len()];
    let some = match format.bytes {
        1 => pixels::<u8>(&mut out, &mut cover, ink, stroke, format, alpha),
        2 => pixels::<u16>(&mut out, &mut cover, ink, stroke, format, alpha),
        _ => pixels::<f32>(&mut out, &mut cover, ink, stroke, format, alpha),
    };
    some.then_some((out, cover))
}

/// A channel as it is stored.
trait Level: Copy {
    const BYTES: usize;
    /// The values there are less one; 0: as many as one likes ([`blend::blend`]).
    const LEVELS: f32;
    fn read(from: &[u8]) -> f32;
    fn write(v: f32, to: &mut [u8]);
}

impl Level for u8 {
    const BYTES: usize = 1;
    const LEVELS: f32 = 255.0;
    fn read(from: &[u8]) -> f32 {
        f32::from(from[0]) / 255.0
    }
    fn write(v: f32, to: &mut [u8]) {
        to[0] = (v * 255.0 + 0.5) as u8;
    }
}

impl Level for u16 {
    const BYTES: usize = 2;
    const LEVELS: f32 = 65535.0;
    fn read(from: &[u8]) -> f32 {
        f32::from(u16::from_le_bytes([from[0], from[1]])) / 65535.0
    }
    fn write(v: f32, to: &mut [u8]) {
        to.copy_from_slice(&((v * 65535.0 + 0.5) as u16).to_le_bytes());
    }
}

impl Level for f32 {
    const BYTES: usize = 4;
    const LEVELS: f32 = 0.0;
    fn read(from: &[u8]) -> f32 {
        f32::from_le_bytes([from[0], from[1], from[2], from[3]])
    }
    fn write(v: f32, to: &mut [u8]) {
        to.copy_from_slice(&v.to_le_bytes());
    }
}

/// Whether anything changes.
fn pixels<L: Level>(
    out: &mut [u8],
    cover: &mut [u8],
    ink: &[u16],
    stroke: &Stroke,
    format: TileFormat,
    alpha: bool,
) -> bool {
    let channels = usize::from(format.channels);
    let colors = channels - usize::from(alpha);
    let size = channels * L::BYTES;
    let mut some = false;
    for ((pixel, cover), ink) in out.chunks_exact_mut(size).zip(cover).zip(ink) {
        if *ink == 0 {
            continue;
        }
        let a = f32::from(*ink) / 65535.0 * stroke.opacity;
        let at = |c: usize| c * L::BYTES..(c + 1) * L::BYTES;
        let there = if alpha {
            L::read(&pixel[at(colors)])
        } else {
            1.0
        };
        let covered = (a * 255.0 + 0.5) as u8;
        match &stroke.paint {
            Paint::Nothing => {
                if there <= 0.0 || !alpha || stroke.keeps_alpha {
                    continue;
                }
                L::write(there * (1.0 - a), &mut pixel[at(colors)]);
            }
            Paint::Color(color, mode) => {
                if stroke.keeps_alpha && there <= 0.0 {
                    continue;
                }
                let all = match stroke.keeps_alpha {
                    true => there,
                    false => a + there * (1.0 - a),
                };
                if all <= 0.0 {
                    continue;
                }
                let part = if stroke.keeps_alpha { a } else { a / all };
                // (The color of a pixel that is not there does not count.)
                let mixed =
                    (*mode != Mode::Normal && there > 0.0 && matches!(colors, 1 | 3)).then(|| {
                        let of = |c: usize| c.min(colors - 1);
                        let b = [0, 1, 2].map(|c| L::read(&pixel[at(of(c))]));
                        let s = [0, 1, 2].map(|c| color[of(c)]);
                        blend::blend(*mode, b, s, L::LEVELS)
                    });
                let beneath = if stroke.keeps_alpha { 1.0 } else { there };
                for (c, color) in color.iter().enumerate().take(colors) {
                    let new = match mixed {
                        Some(mixed) => color + (mixed[c] - color) * beneath,
                        None => *color,
                    };
                    let was = L::read(&pixel[at(c)]);
                    L::write(was + (new - was) * part, &mut pixel[at(c)]);
                }
                if alpha && !stroke.keeps_alpha {
                    L::write(all, &mut pixel[at(colors)]);
                }
            }
        }
        *cover = covered;
        some = true;
    }
    some
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ink_looks_like_the_color_it_is_of() {
        for of in [
            [1.0, 0.0, 0.0],
            [0.2, 0.6, 0.4],
            [0.0; 3],
            [1.0; 3],
            [0.1, 0.2, 0.9],
        ] {
            for mode in [ColorMode::Rgb, ColorMode::Cmyk, ColorMode::Lab] {
                let ink = ink(mode, of);
                let all = ink.iter().chain(&[1.0]);
                let bytes: Vec<u8> = all.flat_map(|v| (*v as f32).to_le_bytes()).collect();
                let [r, g, b, _] = compose::color(&bytes, mode, 4);
                for (is, of) in [r, g, b].into_iter().zip(of) {
                    assert!((f64::from(is) - of).abs() < 0.004, "{mode:?} {of} {is}");
                }
            }
            let [gray] = ink(ColorMode::Gray, of)[..] else {
                panic!("one channel");
            };
            assert!((0.0..=1.0).contains(&gray));
        }
    }
}
