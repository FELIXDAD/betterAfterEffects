//! The images of Illustrator's own data. Their pixels stand between the lines of text, as they
//! are: `%%BeginData: length`, `XI`, the colours, then the opacities.

use std::path::PathBuf;

use bae_vector::BlendMode;
use bae_vector::kurbo::Affine;

use super::look::{Ink, Setup, list, numbers};
use crate::doc::AiImage;

/// The text of `data`, and the pixels of each image in it. An image's header stays in the text,
/// up to its pixels; after `%AI5_BeginRaster` it says which of them it has.
///
/// The lines of the text end with one character. Illustrator ends them with CR on a Mac and with
/// CR LF on Windows; there `XI` has LF alone after it, although the length counts two, and nothing is
/// between the pixels and `%%EndData`.
pub(super) fn split(data: &[u8]) -> (String, Vec<&[u8]>) {
    let first = data.iter().position(|b| matches!(b, b'\r' | b'\n'));
    let line_end = match first.map(|at| &data[at..]) {
        Some([b'\r', b'\n', ..]) => b"\r\n".as_slice(),
        Some([b'\n', ..]) => b"\n",
        _ => b"\r",
    };
    let mut text = Vec::with_capacity(data.len().min(1 << 20));
    let mut images = Vec::new();
    let mut from = 0;
    while let Some(at) = find(data, from, b"%AI5_Begin") {
        let rest = &data[at + 10..];
        let end: &[u8] = if rest.starts_with(b"Raster") {
            b"%AI5_EndRaster"
        } else if rest.starts_with(b"Place") {
            b"%AI5_EndPlace"
        } else {
            text.extend_from_slice(&data[from..at + 10]);
            from = at + 10;
            continue;
        };
        let mut upto = at;
        if end.ends_with(b"Raster") {
            let Some(pixels) = pixels(data, at, line_end) else {
                break;
            };
            // (`Begin` is two letters longer than `End`.)
            let header = at + end.len() + 2;
            text.extend_from_slice(&data[from..header]);
            text.extend_from_slice(format!(" {}", images.len()).as_bytes());
            text.extend_from_slice(&data[header.min(pixels.0)..pixels.0]);
            // The pixels hold any bytes at all: past them by their length.
            let close = find(data, pixels.1, b"%%EndData")
                .or_else(|| find(data, pixels.1, end))
                .unwrap_or(data.len());
            // What is between them and the mark: the end of the line, and `%_`. (Opacities come
            // after the colours whose length is known; tiny images have fewer than that.)
            let read = &data[..close];
            let read = read.strip_suffix(b"%_").unwrap_or(read);
            let read = read.strip_suffix(line_end).unwrap_or(read);
            images.push(&data[pixels.0..read.len().max(pixels.0)]);
            upto = close;
        } else {
            // (A preview follows the header.)
            let header = find(data, at, b"%%IncludeFile").unwrap_or(at);
            text.extend_from_slice(&data[from..header]);
        }
        from = find(data, upto, end).unwrap_or(data.len());
        text.extend_from_slice(b"\r");
        // An object as it was before an effect is in comments.
        if data[..at].ends_with(b"%_") {
            text.extend_from_slice(b"%_");
        }
    }
    text.extend_from_slice(&data[from..]);
    let text = match String::from_utf8(text) {
        Ok(text) => text,
        Err(e) => String::from_utf8_lossy(e.as_bytes()).into_owned(),
    };
    // Whoever reads the line after another one does not find an empty one there.
    let text = match text.contains("\r\n") {
        true => text.replace("\r\n", "\r"),
        false => text,
    };
    (text, images)
}

/// Where the pixels of the image at `at` start, and where its colours end, in data whose lines end
/// with `line_end`.
fn pixels(data: &[u8], at: usize, line_end: &[u8]) -> Option<(usize, usize)> {
    let mark = find(data, at, b"%%BeginData:")?;
    let line = data[mark..]
        .iter()
        .position(|b| matches!(b, b'\r' | b'\n'))?;
    let length = std::str::from_utf8(&data[mark + 12..mark + line]).ok()?;
    let length: usize = numbers(length.trim()).next()? as usize;
    // The operator is part of it: `XI`, and the end of its line. (Where that should be two bytes
    // it is one, and the length says too much.)
    let operator = find(data, mark + line, b"XI")?;
    let whole = line_end.len() == 1 || data[operator + 2..].starts_with(line_end);
    let counted = 2 + line_end.len();
    let start = operator + if whole { counted } else { 3 };
    let end = start.checked_add(length.checked_sub(counted)?)?;
    (end <= data.len()).then_some((start, end))
}

fn find(data: &[u8], from: usize, what: &[u8]) -> Option<usize> {
    let mut at = from;
    loop {
        at += data.get(at..)?.iter().position(|b| *b == what[0])?;
        if data[at..].starts_with(what) {
            return Some(at);
        }
        at += 1;
    }
}

/// Where an image is: from its pixels to the page, y down.
pub(super) fn to_page([a, b, c, d, x, y]: [f64; 6]) -> Affine {
    Affine::new([a, -b, -c, d, x, -y])
}

/// The pixels of an embedded image, as they are in the data.
#[derive(Clone, Copy, Debug)]
pub(super) struct Raw<'d> {
    colors: &'d [u8],
    opacities: Option<&'d [u8]>,
    channels: usize,
    width: usize,
    /// What a grey image is printed with; white stays white.
    black: Ink,
}

/// The image that the header `lines` make, and its pixels, which are among the data `pixels`.
pub(super) fn embedded<'t, 'd>(
    lines: impl Iterator<Item = &'t str>,
    pixels: &'d [u8],
    setup: &Setup,
) -> Option<(AiImage, Raw<'d>)> {
    let mut name = None;
    let mut format = None;
    // What a grey image is printed with; white stays white.
    let mut black = setup.black();
    for line in lines {
        if let Some(file) = line.strip_suffix(" 1 XG") {
            name = file_name(file);
        } else if let Some(color) = line.strip_suffix(" XC") {
            black = match color.rsplit_once(' ')? {
                (rgb, "/DeviceRGB") => Ink::Rgb(list(rgb)?),
                (inks, "/DeviceCMYK") => Ink::Cmyk(list(inks)?),
                (grey, "/DeviceGray") => list(grey).map(|[v]: [f64; 1]| Ink::Rgb([v; 3]))?,
                _ => return None,
            };
        } else if line.starts_with('[')
            && let Some((m, rest)) = matrix(line)
        {
            let numbers: Vec<f64> = rest.split(' ').filter_map(|v| v.parse().ok()).collect();
            // `0 0 w h w h bits channels …`
            if let [_, _, w, h, _, _, bits, channels, ..] = numbers[..] {
                format = Some((m, [w, h], bits, channels));
            }
        }
    }
    let (m, [w, h], bits, channels) = format?;
    let (w, h, channels) = (w as usize, h as usize, channels as usize);
    let count = w.checked_mul(h)?;
    if bits != 8.0 || count == 0 || !matches!(channels, 1 | 3 | 4) {
        return None;
    }
    let colors = pixels.get(..count.checked_mul(channels)?)?;
    let raw = Raw {
        colors,
        opacities: pixels.get(colors.len()..colors.len() + count),
        channels,
        width: w,
        black,
    };
    let image = AiImage {
        name,
        size: [w as u32, h as u32],
        pixels: None,
        file: None,
        to_board: to_page(m),
        opacity: 1.0,
        blend: BlendMode::Normal,
        hidden: false,
        clips: Vec::new(),
        tile: None,
        blends: false,
    };
    Some((image, raw))
}

/// The pixels as an [`AiImage`] has them.
pub(super) fn decoded(raw: &Raw<'_>, setup: &Setup) -> Vec<u8> {
    let Raw {
        colors,
        opacities,
        channels,
        width: w,
        black,
    } = *raw;
    let count = colors.len() / channels;
    let h = count / w;
    let greys: Vec<[u8; 3]> = match channels {
        1 => (0..=255)
            .map(|v| setup.tint(black, f64::from(v) / 255.0))
            .collect(),
        _ => Vec::new(),
    };
    let greys = greys.as_slice();
    let mut out = vec![255; count * 4];
    // Rows on every core: converting inks takes a while.
    let threads = std::thread::available_parallelism().map_or(1, usize::from);
    let rows = h.div_ceil(threads.min(1 + count / 200_000)) * w;
    std::thread::scope(|scope| {
        let parts = out.chunks_mut(rows * 4).zip(colors.chunks(rows * channels));
        for (part, (out, colors)) in parts.enumerate() {
            let opacities = opacities.map(|o| &o[part * rows..]);
            scope.spawn(move || {
                // Inks as the pixel before had them are the colour it had.
                let mut last = None;
                for (i, color) in colors.chunks_exact(channels).enumerate() {
                    let [r, g, b] = match *color {
                        [v] => greys[usize::from(v)],
                        [r, g, b] => [r, g, b],
                        [c, m, y, k] => match last {
                            Some((inks, rgb)) if inks == [c, m, y, k] => rgb,
                            _ => {
                                let rgb = setup.cmyk8([c, m, y, k]);
                                last = Some(([c, m, y, k], rgb));
                                rgb
                            }
                        },
                        _ => [0; 3],
                    };
                    let alpha = opacities.map_or(255, |o| o[i]);
                    out[i * 4..i * 4 + 4].copy_from_slice(&[r, g, b, alpha]);
                }
            });
        }
    });
    out
}

/// A linked file: `[a b c d x y] x0 y0 x1 y1 … (path)`, the corners in the numbers of the
/// matrix.
pub(super) fn linked<'t>(lines: impl Iterator<Item = &'t str>) -> Option<AiImage> {
    let mut place = None;
    let mut file = None;
    for line in lines {
        if line.starts_with('[') {
            place = matrix(line);
        } else if line.starts_with('(') {
            // (`\\` for each of Windows's.)
            let path = line.rfind(')').and_then(|end| super::quoted(&line[..=end]));
            file = path.map(PathBuf::from);
        }
    }
    let ([a, b, c, d, x, y], rest) = place?;
    let [x0, y0, x1, y1] = list(rest)?;
    let (w, h) = (x1 - x0, y1 - y0);
    // From the corner that is the image's first pixel; its rows go down already.
    let at = [a * x0 + c * y0 + x, b * x0 + d * y0 + y];
    let to_board = Affine::new([a, -b, c, -d, at[0], -at[1]]);
    let file = file.filter(|f| f.is_absolute())?;
    let name = file.file_stem().map(|n| n.to_string_lossy().into_owned());
    (w >= 1.0 && h >= 1.0).then(|| AiImage {
        name,
        size: [w.round() as u32, h.round() as u32],
        pixels: None,
        file: Some(file),
        to_board,
        opacity: 1.0,
        blend: BlendMode::Normal,
        hidden: false,
        clips: Vec::new(),
        tile: None,
        blends: false,
    })
}

/// `[a b c d x y]`, and what follows it.
fn matrix(line: &str) -> Option<([f64; 6], &str)> {
    let (inside, rest) = line.strip_prefix('[')?.split_once(']')?;
    Some((list(inside.trim())?, rest.trim()))
}

/// The name of the file in `(path)` without its extension.
fn file_name(path: &str) -> Option<String> {
    let path = path.trim().strip_prefix('(')?.strip_suffix(')')?;
    let name = path.rsplit(['/', '\\', ':']).next()?;
    let stem = name.rsplit_once('.').map_or(name, |(stem, _)| stem);
    (!stem.is_empty()).then(|| stem.to_owned())
}
