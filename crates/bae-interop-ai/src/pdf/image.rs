//! The pictures of a PDF as RGBA (§8.9): samples of any depth in any colour
//! space, JPEG, stencils, and what makes parts of them clear.

use super::color::ColorSpace;
use super::file::PdfFile;
use super::lexer::{Dict, Obj};

/// A picture, straight RGBA from the top left.
pub(crate) struct Image {
    pub size: [usize; 2],
    pub pixels: Vec<u8>,
    pub smooth: bool,
}

/// More pixels than this are not read.
const MOST: usize = 1 << 26;

/// The values of a picture before they are colours.
struct Samples {
    size: [usize; 2],
    /// How many there are for a pixel.
    count: usize,
    bits: usize,
    data: Vec<u8>,
}

impl Samples {
    /// The values of row `y`.
    fn row(&self, y: usize, out: &mut Vec<u16>) {
        out.clear();
        let n = self.size[0] * self.count;
        let bytes = (n * self.bits).div_ceil(8);
        let row = self.data.get(y * bytes..).unwrap_or(&[]);
        let byte = |i: usize| row.get(i).copied().unwrap_or(0);
        out.extend((0..n).map(|i| match self.bits {
            8 => u16::from(byte(i)),
            16 => u16::from_be_bytes([byte(2 * i), byte(2 * i + 1)]),
            bits => {
                let at = i * bits;
                let shift = 8 - bits - at % 8;
                u16::from(byte(at / 8) >> shift) & ((1 << bits) - 1)
            }
        }));
    }

    fn most(&self) -> f64 {
        ((1u32 << self.bits) - 1).into()
    }
}

/// Reads the picture `obj`. `space`: what a colour space's name stands for;
/// `fill`: what a stencil is painted with. `Err`: why not.
pub(crate) fn read(
    pdf: &PdfFile<'_>,
    obj: &Obj,
    space: &mut dyn FnMut(&Obj) -> ColorSpace,
    fill: [u8; 4],
) -> Result<Image, String> {
    let obj = pdf.resolve(obj);
    let dict = obj.as_dict().ok_or("no picture")?;
    let smooth = pdf.dict_get(dict, b"Interpolate") == Obj::Bool(true);
    let mut names = numbers(pdf, dict, b"Decode");
    if pdf.dict_get(dict, b"ImageMask") == Obj::Bool(true) {
        let samples = samples(pdf, &obj, 1, Some(1))?;
        let painted = u16::from(names.first() == Some(&1.0));
        let shows = |v: &u16| if *v == painted { fill } else { [0; 4] };
        let mut pixels = Vec::with_capacity(samples.size[0] * samples.size[1] * 4);
        let mut row = Vec::new();
        for y in 0..samples.size[1] {
            samples.row(y, &mut row);
            pixels.extend(row.iter().flat_map(shows));
        }
        return Ok(Image {
            size: samples.size,
            pixels,
            smooth,
        });
    }
    let of = dict.get(b"ColorSpace").map(&mut *space);
    let count = of.as_ref().map_or(3, ColorSpace::components);
    let samples = samples(pdf, &obj, count, None)?;
    let of = of.unwrap_or(match samples.count {
        1 => ColorSpace::Gray,
        4 => pdf.device_cmyk(),
        _ => ColorSpace::Rgb,
    });
    if of.components() != samples.count {
        return Err("another number of colours than it says".into());
    }
    let most = samples.most();
    if names.len() < 2 * samples.count {
        names = match of {
            ColorSpace::Indexed { .. } => vec![0.0, most],
            ColorSpace::Lab => vec![0.0, 100.0, -128.0, 127.0, -128.0, 127.0],
            _ => [0.0, 1.0].repeat(samples.count),
        };
    }
    // Values that are clear: of each colour the first and the last one.
    let clear: Vec<u16> = match pdf.dict_get(dict, b"Mask") {
        Obj::Array(a) => a.iter().filter_map(Obj::as_i64).map(|v| v as u16).collect(),
        _ => Vec::new(),
    };
    let to_rgb = Colors {
        of: &of,
        decode: &names,
        most,
        clear: &clear,
    };
    let mut out = Image {
        size: samples.size,
        pixels: to_rgb.all(&samples),
        smooth,
    };
    let matte = |mask: &Dict| {
        let matte = numbers(pdf, mask, b"Matte");
        (!matte.is_empty()).then(|| of.to_rgb(&matte))
    };
    if let mask @ Obj::Stream(_) = pdf.dict_get(dict, b"SMask") {
        let read = read(pdf, &mask, space, [255; 4])?;
        out.masked(&read, 0, mask.as_dict().and_then(matte));
    } else if let mask @ Obj::Stream(_) = pdf.dict_get(dict, b"Mask") {
        // (A stencil: what it paints is there.)
        let read = self::read(pdf, &mask, space, [255; 4])?;
        out.masked(&read, 3, None);
    }
    Ok(out)
}

fn numbers(pdf: &PdfFile<'_>, dict: &Dict, key: &[u8]) -> Vec<f64> {
    match pdf.dict_get(dict, key) {
        Obj::Array(a) => a.iter().filter_map(|v| pdf.resolve(v).as_f64()).collect(),
        _ => Vec::new(),
    }
}

fn samples(
    pdf: &PdfFile<'_>,
    obj: &Obj,
    count: usize,
    bits: Option<usize>,
) -> Result<Samples, String> {
    let dict = obj.as_dict().ok_or("no picture")?;
    let number = |key: &[u8]| {
        let v = pdf.dict_get(dict, key).as_i64();
        v.and_then(|v| usize::try_from(v).ok()).filter(|v| *v > 0)
    };
    let size = [number(b"Width"), number(b"Height")];
    let size = size.map(|v| v.unwrap_or(0));
    if size[0]
        .checked_mul(size[1])
        .is_none_or(|n| n == 0 || n > MOST)
    {
        return Err("its size".into());
    }
    let (data, filter) = pdf.unfiltered(obj).map_err(|e| e.to_string())?;
    match filter.as_deref() {
        None => {
            let bits = bits.or_else(|| number(b"BitsPerComponent")).unwrap_or(8);
            if !matches!(bits, 1 | 2 | 4 | 8 | 16) {
                return Err(format!("{bits} bits"));
            }
            Ok(Samples {
                size,
                count,
                bits,
                data,
            })
        }
        Some(b"DCTDecode" | b"DCT") => jpeg(data),
        Some(b"JPXDecode") => Err("JPEG 2000".into()),
        Some(b"JBIG2Decode") => Err("JBIG2".into()),
        Some(b"CCITTFaxDecode" | b"CCF") => Err("fax".into()),
        Some(other) => Err(String::from_utf8_lossy(other).into_owned()),
    }
}

fn jpeg(data: Vec<u8>) -> Result<Samples, String> {
    use zune_jpeg::zune_core::{
        bytestream::ZCursor, colorspace::ColorSpace as Space, options::DecoderOptions,
    };
    let options = DecoderOptions::default()
        .set_strict_mode(false)
        .set_max_width(1 << 16)
        .set_max_height(1 << 16);
    let mut decoder = zune_jpeg::JpegDecoder::new_with_options(ZCursor::new(data), options);
    let why = |e: zune_jpeg::errors::DecodeErrors| format!("JPEG: {e:?}");
    decoder.decode_headers().map_err(why)?;
    let space = decoder.input_colorspace();
    let (out, count) = match space {
        Some(Space::Luma) => (Space::Luma, 1),
        Some(Space::CMYK) => (Space::CMYK, 4),
        Some(Space::YCCK) => (Space::YCCK, 4),
        _ => (Space::RGB, 3),
    };
    decoder.set_options(options.jpeg_set_out_colorspace(out));
    let mut data = decoder.decode().map_err(why)?;
    let (w, h) = decoder.dimensions().ok_or("JPEG without a size")?;
    if w * h > MOST || data.len() < w * h * count {
        return Err("a JPEG that is not whole".into());
    }
    if space == Some(Space::YCCK) {
        for p in data.as_chunks_mut::<4>().0 {
            let [y, cb, cr] = [p[0], p[1], p[2]].map(f32::from);
            let (cb, cr) = (cb - 128.0, cr - 128.0);
            let rgb = [
                y + 1.402 * cr,
                y - 0.344_136 * cb - 0.714_136 * cr,
                y + 1.772 * cb,
            ];
            (0..3).for_each(|k| p[k] = 255 - (rgb[k] + 0.5) as u8);
        }
    }
    Ok(Samples {
        size: [w, h],
        count,
        bits: 8,
        data,
    })
}

/// How values become colours.
struct Colors<'c> {
    of: &'c ColorSpace,
    decode: &'c [f64],
    most: f64,
    clear: &'c [u16],
}

impl Colors<'_> {
    /// Straight RGBA of all of them, on as many threads as it is worth.
    fn all(&self, samples: &Samples) -> Vec<u8> {
        let [w, h] = samples.size;
        let mut out = vec![0; w * h * 4];
        let threads = match w * h {
            0..0x4_0000 => 1,
            _ => std::thread::available_parallelism().map_or(1, |n| n.get().min(8)),
        };
        let rows = h.div_ceil(threads);
        std::thread::scope(|s| {
            for (i, part) in out.chunks_mut(rows * w * 4).enumerate() {
                let mut work = move || self.some(samples, i * rows, part);
                if threads == 1 {
                    work();
                } else {
                    s.spawn(work);
                }
            }
        });
        out
    }

    fn some(&self, samples: &Samples, first: usize, out: &mut [u8]) {
        let [w, n] = [samples.size[0], samples.count];
        let plain = samples.bits == 8
            && self
                .decode
                .as_chunks::<2>()
                .0
                .iter()
                .all(|d| *d == [0.0, 1.0]);
        let mut known = vec![(u64::MAX, [0; 3]); 1 << 12];
        let mut row = Vec::new();
        for (y, out) in out.chunks_exact_mut(w * 4).enumerate() {
            samples.row(first + y, &mut row);
            for (values, out) in row.chunks_exact(n).zip(out.as_chunks_mut::<4>().0) {
                let rgb = match (self.of, values) {
                    (ColorSpace::Rgb, [r, g, b]) if plain => [*r as u8, *g as u8, *b as u8],
                    (ColorSpace::Gray, [v]) if plain => [*v as u8; 3],
                    _ => self.remembered(values, &mut known),
                };
                let pairs = self.clear.as_chunks::<2>().0;
                let clear = pairs.len() >= n
                    && values
                        .iter()
                        .zip(pairs)
                        .all(|(v, [a, b])| (a..=b).contains(&v));
                let [r, g, b] = rgb;
                *out = [r, g, b, if clear { 0 } else { 255 }];
            }
        }
    }

    /// Neighbours are often alike, and a colour of a profile takes long.
    fn remembered(&self, values: &[u16], known: &mut [(u64, [u8; 3])]) -> [u8; 3] {
        let one = || {
            let comps: Vec<f64> = (values.iter().zip(self.decode.as_chunks::<2>().0))
                .map(|(v, [a, b])| a + f64::from(*v) / self.most * (b - a))
                .collect();
            let rgb = self.of.to_rgb(&comps);
            rgb.map(|v| (v.clamp(0.0, 1.0) * 255.0).round() as u8)
        };
        if values.len() > 4 {
            return one();
        }
        let key = values.iter().fold(0u64, |k, v| k << 16 | u64::from(*v));
        let at = (key.wrapping_mul(0x9E37_79B9_7F4A_7C15) >> 52) as usize;
        if known[at].0 != key || key == u64::MAX {
            known[at] = (key, one());
        }
        known[at].1
    }
}

impl Image {
    /// Clear where `mask` is dark in its `channel`. `matte`: what the colours were
    /// mixed with beforehand.
    fn masked(&mut self, mask: &Image, channel: usize, matte: Option<[f64; 3]>) {
        let size = [0, 1].map(|k| self.size[k].max(mask.size[k]));
        if size != self.size {
            *self = self.resized(size);
        }
        let mask = &mask.resized(size);
        let pixels = self.pixels.as_chunks_mut::<4>().0;
        for (p, m) in pixels.iter_mut().zip(mask.pixels.as_chunks::<4>().0) {
            let a = m[channel];
            p[3] = (u16::from(p[3]) * u16::from(a) / 255) as u8;
            if let (Some(matte), 1..) = (matte, a) {
                for (v, m) in p.iter_mut().zip(matte) {
                    let m = m * 255.0;
                    let plain = m + (f64::from(*v) - m) * 255.0 / f64::from(a);
                    *v = plain.round().clamp(0.0, 255.0) as u8;
                }
            }
        }
    }

    /// As large as `size`, the same squares. (Masks are often finer than what they are on.)
    fn resized(&self, size: [usize; 2]) -> Image {
        let from = |k: usize| -> Vec<usize> {
            let one = |i: usize| (2 * i + 1) * self.size[k] / (2 * size[k]);
            (0..size[k]).map(one).collect()
        };
        let (across, down) = (from(0), from(1));
        let mut pixels = Vec::with_capacity(size[0] * size[1] * 4);
        for y in down {
            let row = &self.pixels[y * self.size[0] * 4..][..self.size[0] * 4];
            pixels.extend(across.iter().flat_map(|x| &row[x * 4..][..4]));
        }
        Image {
            size,
            pixels,
            smooth: self.smooth,
        }
    }
}
