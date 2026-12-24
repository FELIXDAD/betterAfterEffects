//! Apple ProRes decoding, written from SMPTE RDD 36:2022 ("Apple ProRes
//! Bitstream Syntax and Decoding Process"): 422 Proxy, LT, 422 and HQ, 4444
//! and 4444 XQ with 8- or 16-bit alpha, progressive and interlaced. Windows
//! reads ProRes movies with it (Media Foundation has no ProRes decoder);
//! macOS keeps VideoToolbox. The slices of a picture decode in parallel,
//! each straight to full-range RGBA, 16 bit.

use crate::MatrixCoefficients;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

/// What a frame header says (RDD 36 §5.1.1).
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Header {
    pub width: usize,
    pub height: usize,
    /// 4:4:4 (else 4:2:2).
    pub chroma444: bool,
    /// 0 progressive, 1 top field first, 2 bottom field first.
    pub interlace: u8,
    /// 0 none, 1 8-bit, 2 16-bit.
    pub alpha: u8,
    /// H.273 code points (0: unspecified).
    pub primaries: u8,
    pub transfer: u8,
    pub matrix: MatrixCoefficients,
    luma_weights: [u8; 64],
    chroma_weights: [u8; 64],
    /// Where the first picture starts in the frame.
    pictures: usize,
}

pub(crate) type Bad = &'static str;

/// Reads the frame header of the compressed frame `frame` (one QuickTime
/// sample: `frame_size`, `icpf`, header, pictures).
pub(crate) fn header(frame: &[u8]) -> Result<Header, Bad> {
    let byte = |at: usize| frame.get(at).copied().ok_or("short ProRes frame header");
    let word =
        |at: usize| Ok::<_, Bad>(usize::from(u16::from_be_bytes([byte(at)?, byte(at + 1)?])));
    if frame.get(4..8) != Some(b"icpf") {
        return Err("not a ProRes frame");
    }
    let h = 8;
    let size = word(h)?;
    if byte(h + 3)? > 1 {
        return Err("unsupported ProRes bitstream version");
    }
    let format = byte(h + 12)?;
    let chroma = format >> 6;
    if chroma < 2 {
        return Err("reserved ProRes chroma format");
    }
    let flags = byte(h + 19)?;
    let mut luma_weights = [4; 64];
    let mut at = h + 20;
    if flags & 2 != 0 {
        luma_weights.copy_from_slice(frame.get(at..at + 64).ok_or("short quantization matrix")?);
        at += 64;
    }
    let mut chroma_weights = luma_weights;
    if flags & 1 != 0 {
        chroma_weights.copy_from_slice(frame.get(at..at + 64).ok_or("short quantization matrix")?);
    }
    Ok(Header {
        width: word(h + 8)?,
        height: word(h + 10)?,
        chroma444: chroma == 3,
        interlace: (format >> 2) & 3,
        alpha: byte(h + 17)? & 15,
        primaries: byte(h + 14)?,
        transfer: byte(h + 15)?,
        matrix: match byte(h + 16)? {
            0 => MatrixCoefficients::Unspecified,
            code => MatrixCoefficients::from_cicp(code),
        },
        luma_weights,
        chroma_weights,
        pictures: h + size,
    })
}

/// Decodes `frame` into `out`: `width * height` RGBA pixels, 16-bit samples
/// in native byte order, colour converted with the frame's matrix from video
/// range to full range, alpha 65535 without an alpha channel.
pub(crate) fn decode(frame: &[u8], out: &mut [u8], threads: usize) -> Result<Header, Bad> {
    let header = header(frame)?;
    let (w, h) = (header.width, header.height);
    if out.len() != w * h * 8 {
        return Err("ProRes output buffer of the wrong size");
    }
    let (kr, kb) = header.matrix.luma_weights(w as u32, h as u32);
    let colors = Colors::new(kr, kb);
    if header.interlace == 0 {
        decode_picture(
            frame,
            header.pictures,
            &header,
            h,
            split(out, w * 8),
            &colors,
            threads,
        )?;
        return Ok(header);
    }
    // Two field pictures, rows interleaved; the first is the top field
    // unless interlace_mode is 2.
    let top = h.div_ceil(2);
    let mut at = header.pictures;
    for order in 0..2 {
        let is_top = (header.interlace == 1) == (order == 0);
        let rows = if is_top { top } else { h / 2 };
        let mut field = vec![0_u8; w * rows * 8];
        at += decode_picture(
            frame,
            at,
            &header,
            rows,
            split(&mut field, w * 8),
            &colors,
            threads,
        )?;
        let first = usize::from(!is_top);
        for (r, row) in field.chunks_exact(w * 8).enumerate() {
            let y = 2 * r + first;
            out[y * w * 8..(y + 1) * w * 8].copy_from_slice(row);
        }
    }
    Ok(header)
}

/// The length and the row length of the Y, Cb and Cr planes of a frame, in
/// bytes: 16-bit code values, video range.
pub(crate) fn planes(header: &Header) -> [(usize, usize); 3] {
    let chroma = match header.chroma444 {
        true => header.width,
        false => header.width.div_ceil(2),
    };
    [header.width, chroma, chroma].map(|width| (width * 2 * header.height, width * 2))
}

/// [`decode`] of a progressive frame without alpha, for a GPU that converts
/// the colours: `out` takes the three [`planes`] one after another, half as
/// much to upload.
pub(crate) fn decode_planes(frame: &[u8], out: &mut [u8], threads: usize) -> Result<Header, Bad> {
    let header = header(frame)?;
    let [luma, cb, cr] = planes(&header);
    if header.interlace != 0 || header.alpha != 0 || out.len() != luma.0 + cb.0 + cr.0 {
        return Err("not a progressive ProRes frame without alpha");
    }
    let (y, chroma) = out.split_at_mut(luma.0);
    let (u, v) = chroma.split_at_mut(cb.0);
    let rows = |plane: usize| 16 * plane;
    let bands = y.chunks_mut(rows(luma.1));
    let bands = bands.zip(u.chunks_mut(rows(cb.1)).zip(v.chunks_mut(rows(cr.1))));
    let bands = bands.map(|(y, (u, v))| Band::Planes([y, u, v])).collect();
    let colors = Colors::new(0.0, 0.0);
    decode_picture(
        frame,
        header.pictures,
        &header,
        header.height,
        bands,
        &colors,
        threads,
    )?;
    Ok(header)
}

/// 16 rows of the picture to fill.
enum Band<'a> {
    Rgba(&'a mut [u8]),
    Planes([&'a mut [u8]; 3]),
}

fn split(out: &mut [u8], stride: usize) -> Vec<Band<'_>> {
    out.chunks_mut(stride * 16).map(Band::Rgba).collect()
}

/// Decodes the picture at `at` (`rows` luma rows tall) into `bands`; returns
/// its size in bytes.
fn decode_picture(
    frame: &[u8],
    at: usize,
    header: &Header,
    rows: usize,
    bands: Vec<Band<'_>>,
    colors: &Colors,
    threads: usize,
) -> Result<usize, Bad> {
    let picture = frame.get(at..).ok_or("short ProRes picture")?;
    let header_size = usize::from(*picture.first().ok_or("short ProRes picture")? >> 3);
    let size = picture
        .get(1..5)
        .map(|b| u32::from_be_bytes(b.try_into().unwrap()) as usize)
        .ok_or("short ProRes picture header")?;
    let log2_slice = (picture.get(7).ok_or("short ProRes picture header")? >> 4) & 3;
    let width_mb = header.width.div_ceil(16);
    let height_mb = rows.div_ceil(16);
    // Slice sizes along a macroblock row (§6.2): the desired size, then
    // halves for what is left.
    let mut slices = Vec::new();
    let (mut size_mb, mut left) = (1_usize << log2_slice, width_mb);
    while left > 0 {
        while left >= size_mb {
            slices.push(size_mb);
            left -= size_mb;
        }
        size_mb /= 2;
    }
    let table = picture
        .get(header_size..header_size + 2 * height_mb * slices.len())
        .ok_or("short ProRes slice table")?;
    let mut offset = header_size + table.len();
    let mut rows_of_slices = Vec::with_capacity(height_mb);
    for row in table.chunks_exact(2 * slices.len()) {
        let mut spans = Vec::with_capacity(slices.len());
        for &size in row.as_chunks::<2>().0 {
            let size = usize::from(u16::from_be_bytes(size));
            spans.push(
                picture
                    .get(offset..offset + size)
                    .ok_or("short ProRes slice")?,
            );
            offset += size;
        }
        rows_of_slices.push(spans);
    }
    let work = Mutex::new(bands.into_iter().zip(rows_of_slices).enumerate());
    let failed = Mutex::new(None);
    let picture_rows = rows;
    let decode_rows = || {
        let mut scratch = Scratch::default();
        loop {
            let next = work.lock().unwrap().next();
            let Some((i, (mut band, spans))) = next else {
                return;
            };
            let valid = (picture_rows - 16 * i).min(16);
            let mut mb_x = 0;
            for (slice, &mbs) in spans.into_iter().zip(&slices) {
                let place = Place {
                    mb_x,
                    mbs,
                    rows: valid,
                };
                let decoded = decode_slice(slice, header, place, colors, &mut band, &mut scratch);
                if let Err(e) = decoded {
                    *failed.lock().unwrap() = Some(e);
                    return;
                }
                mb_x += mbs;
            }
        }
    };
    let helpers = Helpers::take(threads.min(height_mb).saturating_sub(1), threads);
    crate::timing::Steps::note(|steps| steps.threads = helpers.0 + 1);
    std::thread::scope(|scope| {
        for _ in 0..helpers.0 {
            let thread = std::thread::Builder::new().name("bae-prores".into());
            // Without a thread the others decode its rows.
            let _ = thread.spawn_scoped(scope, decode_rows);
        }
        decode_rows();
    });
    drop(helpers);
    match failed.into_inner().unwrap() {
        Some(e) => Err(e),
        None => Ok(size),
    }
}

/// Threads that help the ones asking for a frame. Several movies at once
/// share as many as there are cores.
struct Helpers(usize);

static HELPING: AtomicUsize = AtomicUsize::new(0);

impl Helpers {
    fn take(wanted: usize, most: usize) -> Self {
        let mut got = 0;
        let _ = HELPING.try_update(Ordering::Relaxed, Ordering::Relaxed, |busy| {
            got = wanted.min(most.saturating_sub(busy));
            Some(busy + got)
        });
        Helpers(got)
    }
}

impl Drop for Helpers {
    fn drop(&mut self) {
        HELPING.fetch_sub(self.0, Ordering::Relaxed);
    }
}

/// A block's coefficients, dequantized, scaled for [`idct`] and transposed.
type Block = [f32; 64];

/// Buffers one slice decodes into (kept per thread).
#[derive(Default)]
struct Scratch {
    blocks: Vec<Block>,
    /// Blocks with more than their DC coefficient.
    ac: Vec<bool>,
    /// Reconstructed samples (−256..256) of the luma, Cb and Cr planes,
    /// `16 * mbs` (chroma 4:2:2: `8 * mbs`) wide and 16 tall.
    planes: [Vec<f32>; 3],
    alpha: Vec<u16>,
}

/// Where a slice is: its first macroblock and how many, in the picture's rows
/// that are there (the last macroblocks can hang over).
#[derive(Clone, Copy)]
struct Place {
    mb_x: usize,
    mbs: usize,
    rows: usize,
}

fn decode_slice(
    slice: &[u8],
    header: &Header,
    Place { mb_x, mbs, rows }: Place,
    colors: &Colors,
    band: &mut Band<'_>,
    s: &mut Scratch,
) -> Result<(), Bad> {
    let byte = |at: usize| slice.get(at).copied().ok_or("short ProRes slice header");
    let word =
        |at: usize| Ok::<_, Bad>(usize::from(u16::from_be_bytes([byte(at)?, byte(at + 1)?])));
    let header_size = usize::from(byte(0)? >> 3);
    let index = byte(1)?;
    let q_scale = match index {
        1..=128 => i32::from(index),
        129..=224 => 128 + 4 * (i32::from(index) - 128),
        _ => return Err("reserved ProRes quantization index"),
    };
    let y_size = word(2)?;
    let cb_size = word(4)?;
    let cr_size = if header.alpha != 0 {
        word(6)?
    } else {
        slice
            .len()
            .checked_sub(header_size + y_size + cb_size)
            .ok_or("short ProRes slice")?
    };
    let part = |from: usize, size: usize| slice.get(from..from + size).ok_or("short ProRes slice");
    let y_data = part(header_size, y_size)?;
    let cb_data = part(header_size + y_size, cb_size)?;
    let cr_data = part(header_size + y_size + cb_size, cr_size)?;
    let chroma_blocks = if header.chroma444 { 4 } else { 2 };
    let luma_width = 16 * mbs;
    let chroma_width = if header.chroma444 {
        luma_width
    } else {
        8 * mbs
    };
    for (plane, (data, blocks, weights)) in [
        (y_data, 4, &header.luma_weights),
        (cb_data, chroma_blocks, &header.chroma_weights),
        (cr_data, chroma_blocks, &header.chroma_weights),
    ]
    .into_iter()
    .enumerate()
    {
        let n = blocks * mbs;
        s.blocks.clear();
        s.blocks.resize(n, [0.0; 64]);
        s.ac.clear();
        s.ac.resize(n, false);
        let scale = scales(weights, q_scale);
        coefficients(
            data,
            header.interlace != 0,
            &scale,
            &mut s.blocks,
            &mut s.ac,
        )?;
        let width = if plane == 0 { luma_width } else { chroma_width };
        let samples = &mut s.planes[plane];
        samples.resize(width * 16, 0.0);
        for (k, (block, &ac)) in s.blocks.iter_mut().zip(&s.ac).enumerate() {
            // Block k: macroblock k / blocks, block k % blocks (Figures 6–8).
            let (m, b) = (k / blocks, k % blocks);
            let (bx, by) = match (plane, blocks) {
                (0, _) => (16 * m + 8 * (b & 1), 8 * (b >> 1)),
                (_, 2) => (8 * m, 8 * b),
                _ => (16 * m + 8 * (b >> 1), 8 * (b & 1)),
            };
            let out = &mut samples[by * width + bx..];
            if ac {
                idct(block, out, width);
            } else {
                for row in out.chunks_mut(width).take(8) {
                    row[..8].fill(block[0]);
                }
            }
        }
    }
    if header.alpha != 0 {
        let from = header_size + y_size + cb_size + cr_size;
        let values = luma_width * rows;
        s.alpha.clear();
        s.alpha.resize(values, 0);
        alpha(
            slice.get(from..).unwrap_or_default(),
            header.alpha,
            &mut s.alpha,
        );
    }
    // Into the band, the excess columns dropped.
    let band = match band {
        Band::Rgba(band) => band,
        Band::Planes(bands) => {
            for (plane, band) in bands.iter_mut().enumerate() {
                let (width, per_mb) = match (plane, header.chroma444) {
                    (0, _) | (_, true) => (header.width, 16),
                    _ => (header.width.div_ceil(2), 8),
                };
                let (x0, wide) = (per_mb * mb_x, per_mb * mbs);
                let columns = width.saturating_sub(x0).min(wide);
                for y in 0..rows {
                    let from = &s.planes[plane][y * wide..][..columns];
                    let to = &mut band[(y * width + x0) * 2..][..columns * 2];
                    code_values(from, to);
                }
            }
            return Ok(());
        }
    };
    let stride = header.width * 8;
    let x0 = 16 * mb_x;
    let columns = header.width.saturating_sub(x0).min(luma_width);
    let [luma, cb, cr] = &s.planes;
    let (mut u, mut v) = ([0.0; WIDEST], [0.0; WIDEST]);
    let mut alpha = [u16::MAX; WIDEST];
    for y in 0..rows {
        for (plane, out) in [(cb, &mut u), (cr, &mut v)] {
            let row = &plane[y * chroma_width..(y + 1) * chroma_width];
            if header.chroma444 {
                out[..luma_width].copy_from_slice(row);
                continue;
            }
            // Co-sited 4:2:2: odd columns sit between two chroma samples.
            for (c, pair) in out[..luma_width]
                .as_chunks_mut::<2>()
                .0
                .iter_mut()
                .enumerate()
            {
                let next = row[(c + 1).min(chroma_width - 1)];
                *pair = [row[c], 0.5 * (row[c] + next)];
            }
        }
        let values = y * luma_width..(y + 1) * luma_width;
        match header.alpha {
            0 => {}
            1 => {
                for (a, &value) in alpha.iter_mut().zip(&s.alpha[values.clone()]) {
                    *a = value * 257;
                }
            }
            _ => alpha[..luma_width].copy_from_slice(&s.alpha[values.clone()]),
        }
        let row = &mut band[y * stride + x0 * 8..y * stride + (x0 + columns) * 8];
        colors.convert(&luma[values], &u, &v, &alpha, row);
    }
    Ok(())
}

/// Reconstructed samples as 16-bit code values, (v + 256) / 512 of 65536.
fn code_values(from: &[f32], to: &mut [u8]) {
    for (&v, to) in from.iter().zip(to.as_chunks_mut::<2>().0) {
        let value = ((v + 256.0) * 128.0).clamp(0.0, 65535.0) + 0.5;
        // SAFETY: between 0.5 and 65535.5, and finite: a sum of finite
        // products.
        let value = unsafe { value.to_int_unchecked::<i32>() };
        *to = (value as u16).to_ne_bytes();
    }
}

/// Columns of the widest slice (8 macroblocks).
const WIDEST: usize = 128;

/// Video-range Y′CbCr (as reconstructed, −256..256) → full-range RGB, 0 to
/// 65535: `gain * y + offset` and the chroma weighted.
struct Colors {
    offset: f32,
    red: f32,
    /// By Cb and by Cr.
    green: [f32; 2],
    blue: f32,
}

/// Code value fraction (v + 256) / 512; black 16/256, white 235/256 (§7.5.1).
const LUMA_GAIN: f32 = 65535.0 / 438.0;

impl Colors {
    fn new(kr: f32, kb: f32) -> Self {
        // Chroma 128/256 ± 112/256.
        let gain = 65535.0 / 448.0;
        let (red, blue) = (2.0 * (1.0 - kr) * gain, 2.0 * (1.0 - kb) * gain);
        let kg = 1.0 - kr - kb;
        Colors {
            offset: 112.0 / 219.0 * 65535.0,
            red,
            green: [kb * blue / kg, kr * red / kg],
            blue,
        }
    }

    /// One row into `out`, 8 bytes each.
    fn convert(
        &self,
        y: &[f32],
        u: &[f32; WIDEST],
        v: &[f32; WIDEST],
        alpha: &[u16; WIDEST],
        out: &mut [u8],
    ) {
        let whole = |value: f32| {
            let value = value.clamp(0.0, 65535.0) + 0.5;
            // SAFETY: between 0.5 and 65535.5, and finite: the samples are
            // sums of finite products.
            unsafe { value.to_int_unchecked::<i32>() as u32 as u64 }
        };
        let out = out.as_chunks_mut::<8>().0;
        for ((((out, &y), &u), &v), &a) in out.iter_mut().zip(y).zip(u).zip(v).zip(alpha) {
            let y = y * LUMA_GAIN + self.offset;
            let r = whole(y + v * self.red);
            let g = whole(y - u * self.green[0] - v * self.green[1]);
            let b = whole(y + u * self.blue);
            let pixel = r | g << 16 | b << 32 | u64::from(a) << 48;
            // Red first in memory on every machine BAE runs on.
            *out = pixel.to_le_bytes();
        }
    }
}

// ---- entropy decoding (§7.1) ---------------------------------------------------

/// A Golomb-Rice / exponential-Golomb combination code: (lastRiceQ, kRice,
/// kExp). EXP_GOLOMB_CODE(k) is (0, k, k + 1).
type Code = (u32, u32, u32);

const fn exp_golomb(k: u32) -> Code {
    (0, k, k + 1)
}

/// Table 9, by |previous DC difference| (3 and above share the last).
const DC_CODES: [Code; 4] = [exp_golomb(0), exp_golomb(1), (1, 2, 3), exp_golomb(3)];
/// Table 10, by the previous run (15 and above share the last).
const RUN_CODES: [Code; 16] = [
    (2, 0, 1),
    (2, 0, 1),
    (1, 0, 1),
    (1, 0, 1),
    exp_golomb(0),
    (1, 1, 2),
    (1, 1, 2),
    (1, 1, 2),
    (1, 1, 2),
    exp_golomb(1),
    exp_golomb(1),
    exp_golomb(1),
    exp_golomb(1),
    exp_golomb(1),
    exp_golomb(1),
    exp_golomb(2),
];
/// Table 11, by the previous level symbol (8 and above share the last).
const LEVEL_CODES: [Code; 9] = [
    (2, 0, 2),
    (1, 0, 1),
    (2, 0, 1),
    exp_golomb(0),
    exp_golomb(1),
    exp_golomb(1),
    exp_golomb(1),
    exp_golomb(1),
    exp_golomb(2),
];

/// Reads bits most significant first; past the end it reads zeros.
struct Bits<'a> {
    data: &'a [u8],
    pos: usize,
}

impl Bits<'_> {
    fn left(&self) -> usize {
        (self.data.len() * 8).saturating_sub(self.pos)
    }

    /// The next 57 bits at least, in the top of the word.
    fn peek(&self) -> u64 {
        let at = self.pos / 8;
        let word = match self.data.get(at..at + 8) {
            Some(bytes) => u64::from_be_bytes(bytes.try_into().unwrap()),
            None => self.last_word(at),
        };
        word << (self.pos % 8)
    }

    #[cold]
    fn last_word(&self, at: usize) -> u64 {
        let mut window = [0_u8; 8];
        let rest = self.data.get(at..).unwrap_or_default();
        window[..rest.len()].copy_from_slice(rest);
        u64::from_be_bytes(window)
    }

    /// `n` (≤ 56) bits.
    fn read(&mut self, n: u32) -> u64 {
        if n == 0 {
            return 0;
        }
        let v = self.peek() >> (64 - n);
        self.pos += n as usize;
        v
    }

    /// endOfData(): 31 bits or fewer left, all zero.
    fn at_end(&self) -> bool {
        let left = self.left();
        left <= 31 && self.peek() >> (64 - left.max(1)) == 0
    }

    fn code(&mut self, (last_rice_q, k_rice, k_exp): Code) -> Result<u32, Bad> {
        // The longest code is 3 + 24 + 1 + 24 + 3 bits: one look has it all.
        let word = self.peek();
        let q = word.leading_zeros();
        if q <= last_rice_q {
            self.pos += (q + 1 + k_rice) as usize;
            let low = (word << (q + 1)) >> 1 >> (63 - k_rice);
            return Ok((q << k_rice) | low as u32);
        }
        let word = word << (last_rice_q + 1);
        let q = word.leading_zeros();
        if q > 24 {
            return Err("broken ProRes codeword");
        }
        let bits = 2 * q + k_exp + 1;
        self.pos += (last_rice_q + 1 + bits) as usize;
        let n = (word >> (64 - bits)) as u32 - (1 << k_exp);
        Ok(n + ((last_rice_q + 1) << k_rice))
    }
}

/// By the next 8 bits, the length of the code they begin with and its value;
/// 0 for a longer one.
type Short = [(u8, u8); 256];

struct ShortCodes {
    runs: [Short; 16],
    levels: [Short; 9],
}

fn short_codes() -> &'static ShortCodes {
    static CODES: std::sync::OnceLock<ShortCodes> = std::sync::OnceLock::new();
    let table = |code: Code| -> Short {
        std::array::from_fn(|byte| {
            let data = [byte as u8, 0, 0, 0, 0, 0, 0, 0];
            let mut bits = Bits {
                data: &data,
                pos: 0,
            };
            match bits.code(code) {
                Ok(value) if bits.pos <= 8 => (bits.pos as u8, value as u8),
                _ => (0, 0),
            }
        })
    };
    CODES.get_or_init(|| ShortCodes {
        runs: RUN_CODES.map(table),
        levels: LEVEL_CODES.map(table),
    })
}

/// The inverse of S(n) (Table 8).
fn signed(symbol: u32) -> i32 {
    if symbol.is_multiple_of(2) {
        (symbol / 2) as i32
    } else {
        -(symbol.div_ceil(2) as i32)
    }
}

/// Block scan patterns (Figures 4 and 5): the scanned index of each
/// coefficient, row by row.
const PROGRESSIVE_SCAN: [u8; 64] = [
    0, 1, 4, 5, 16, 17, 21, 22, //
    2, 3, 6, 7, 18, 20, 23, 28, //
    8, 9, 12, 13, 19, 24, 27, 29, //
    10, 11, 14, 15, 25, 26, 30, 31, //
    32, 33, 37, 38, 45, 46, 53, 54, //
    34, 36, 39, 44, 47, 52, 55, 60, //
    35, 40, 43, 48, 51, 56, 59, 61, //
    41, 42, 49, 50, 57, 58, 62, 63,
];
const INTERLACED_SCAN: [u8; 64] = [
    0, 2, 8, 10, 32, 34, 35, 41, //
    1, 3, 9, 11, 33, 36, 40, 42, //
    4, 6, 12, 14, 37, 39, 43, 49, //
    5, 7, 13, 15, 38, 44, 48, 50, //
    16, 18, 19, 25, 45, 47, 51, 57, //
    17, 20, 24, 26, 46, 52, 56, 58, //
    21, 23, 27, 30, 53, 55, 59, 62, //
    22, 28, 29, 31, 54, 60, 61, 63,
];

/// The raster position of each scanned index.
/// By scanned index, the place of a coefficient in a [`Block`].
const fn raster_of(scan: [u8; 64]) -> [u8; 64] {
    let mut raster = [0; 64];
    let mut i = 0;
    while i < 64 {
        raster[scan[i] as usize] = (i % 8 * 8 + i / 8) as u8;
        i += 1;
    }
    raster
}
const PROGRESSIVE_RASTER: [u8; 64] = raster_of(PROGRESSIVE_SCAN);
const INTERLACED_RASTER: [u8; 64] = raster_of(INTERLACED_SCAN);

/// scanned_coefficients(): the blocks' quantized coefficients times `scale`
/// into `out` (zeroed), and which have more than the first.
fn coefficients(
    data: &[u8],
    interlaced: bool,
    scale: &Block,
    out: &mut [Block],
    ac: &mut [bool],
) -> Result<(), Bad> {
    let raster = if interlaced {
        &INTERLACED_RASTER
    } else {
        &PROGRESSIVE_RASTER
    };
    let mut bits = Bits { data, pos: 0 };
    let mut dc = signed(bits.code(exp_golomb(5))?);
    out[0][0] = dc as f32 * scale[0];
    let mut previous = 3_i32;
    for block in &mut out[1..] {
        let n = signed(bits.code(DC_CODES[previous.unsigned_abs().min(3) as usize])?);
        let difference = if previous >= 0 { n } else { -n };
        dc += difference;
        block[0] = dc as f32 * scale[0];
        previous = difference;
    }
    // AC: index = frequency * blocks + block (slice scanning, §7.2.1); a
    // slice has 1, 2, 4 or 8 macroblocks, so both are bits of it.
    let blocks = out.len();
    if !blocks.is_power_of_two() {
        return Err("ProRes slice of an odd size");
    }
    let shift = blocks.trailing_zeros();
    let short = short_codes();
    let (mut index, mut run, mut level) = (blocks, 4_u32, 1_u32);
    while !bits.at_end() {
        let (run_before, level_before) = (run.min(15) as usize, level.min(8) as usize);
        // Nearly every pair is two short codes.
        let word = bits.peek();
        let (n, first) = short.runs[run_before][(word >> 56) as usize];
        let (m, second) = short.levels[level_before][(word << n >> 56) as usize];
        let sign = if n > 0 && m > 0 {
            (run, level) = (u32::from(first), u32::from(second));
            bits.pos += usize::from(n + m) + 1;
            word << (n + m) >> 63
        } else {
            run = bits.code(RUN_CODES[run_before])?;
            level = bits.code(LEVEL_CODES[level_before])?;
            bits.read(1)
        };
        index += run as usize;
        let Some(&at) = raster.get(index >> shift) else {
            return Err("ProRes coefficients past the slice");
        };
        // Negative with the sign bit, without a branch.
        let sign = sign as i32;
        let value = ((level as i32 + 1) ^ -sign) + sign;
        let (block, at) = (index & (blocks - 1), usize::from(at & 63));
        out[block][at] = value as f32 * scale[at];
        ac[block] = true;
        index += 1;
    }
    Ok(())
}

/// scanned_alpha(): the slice's raster-scanned alpha values.
fn alpha(data: &[u8], kind: u8, out: &mut [u16]) {
    let mut bits = Bits { data, pos: 0 };
    let (mask, small, escape) = if kind == 1 {
        (0xff, 3, 8)
    } else {
        (0xffff, 6, 16)
    };
    let mut previous = -1_i32;
    let mut n = 0;
    while n < out.len() {
        let difference = if bits.read(1) == 0 {
            let magnitude = bits.read(small) as i32 + 1;
            if bits.read(1) == 1 {
                -magnitude
            } else {
                magnitude
            }
        } else {
            bits.read(escape) as i32
        };
        let value = (previous + difference) & mask;
        previous = value;
        let run = if bits.read(1) == 1 {
            1
        } else {
            match bits.read(4) {
                0 => bits.read(11) as usize + 1,
                v => v as usize + 1,
            }
        };
        // Some encoders go on below the picture, to the macroblock's end.
        let end = (n + run).min(out.len());
        out[n..end].fill(value as u16);
        n = end;
    }
}

// ---- inverse quantization and transform (§7.3, §7.4) ----------------------------

/// What each coefficient is multiplied by, transposed: its weight and the
/// slice's scale (§7.3), and the factors [`idct`] leaves to its input.
fn scales(weights: &[u8; 64], q_scale: i32) -> Block {
    // cos(k π / 16) · √2, the first 1.
    const FACTORS: [f32; 8] = [
        1.0,
        1.387_039_8,
        1.306_563,
        1.175_875_6,
        1.0,
        0.785_694_96,
        0.541_196_1,
        0.275_899_38,
    ];
    std::array::from_fn(|at| {
        let (u, v) = (at / 8, at % 8);
        let weight = f32::from(weights[v * 8 + u]) * q_scale as f32 / 8.0;
        weight * FACTORS[u] * FACTORS[v] / 8.0
    })
}

/// One dimension of the inverse DCT for eight rows or columns at once
/// (Arai, Agui and Nakajima's, on scaled input).
#[inline(always)]
fn idct_1d(r: &mut [[f32; 8]; 8]) {
    for x in 0..8 {
        // Even coefficients.
        let (a, b) = (r[0][x] + r[4][x], r[0][x] - r[4][x]);
        let c = r[2][x] + r[6][x];
        let d = (r[2][x] - r[6][x]) * std::f32::consts::SQRT_2 - c;
        let (e0, e3) = (a + c, a - c);
        let (e1, e2) = (b + d, b - d);
        // Odd ones.
        let (z13, z10) = (r[5][x] + r[3][x], r[5][x] - r[3][x]);
        let (z11, z12) = (r[1][x] + r[7][x], r[1][x] - r[7][x]);
        let z5 = (z10 + z12) * 1.847_759_1;
        let o7 = z11 + z13;
        let o6 = z5 - z10 * 2.613_126 - o7;
        let o5 = (z11 - z13) * std::f32::consts::SQRT_2 - o6;
        let o4 = z5 - z12 * 1.082_392_2 - o5;
        (r[0][x], r[7][x]) = (e0 + o7, e0 - o7);
        (r[1][x], r[6][x]) = (e1 + o6, e1 - o6);
        (r[2][x], r[5][x]) = (e2 + o5, e2 - o5);
        (r[3][x], r[4][x]) = (e3 + o4, e3 - o4);
    }
}

/// The inverse transform of `block` ([`scales`]) into the first 8 columns of
/// the first 8 rows of `out`, each `width` long.
fn idct(block: &Block, out: &mut [f32], width: usize) {
    let mut r: [[f32; 8]; 8] = std::array::from_fn(|u| std::array::from_fn(|v| block[u * 8 + v]));
    idct_1d(&mut r);
    let mut r: [[f32; 8]; 8] = std::array::from_fn(|y| std::array::from_fn(|x| r[x][y]));
    idct_1d(&mut r);
    for (row, r) in out.chunks_mut(width).zip(&r) {
        row[..8].copy_from_slice(r);
    }
}

/// One red frame from ffmpeg: color=red:s=16x16, prores_ks profile 4,
/// -quant_mat default -pix_fmt yuva444p10le -f rawvideo.
#[cfg(test)]
pub(crate) fn red_frame() -> [u8; 60] {
    [
        0, 0, 0, 60, 105, 99, 112, 102, 0, 20, 0, 1, 76, 97, 118, 99, 0, 16, 0, 16, 192, 0, 2, 2,
        2, 2, 0, 0, 64, 0, 0, 0, 32, 0, 1, 48, 0, 22, 64, 4, 0, 3, 0, 3, 0, 3, 12, 62, 48, 9, 254,
        48, 7, 32, 140, 128, 0, 0, 127, 128,
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn untagged_sd_red_uses_bt601_but_an_explicit_matrix_wins() {
        let mut frame = red_frame();
        for (matrix, expected) in [
            (2, [254, 0, 0, 255]),
            (0, [254, 0, 0, 255]),
            (1, [255, 24, 0, 255]),
            (6, [254, 0, 0, 255]),
        ] {
            frame[24] = matrix;
            let mut rgba = [0; 16 * 16 * 8];
            decode(&frame, &mut rgba, 1).unwrap();
            let pixel = [0, 2, 4, 6].map(|i| {
                let value = u16::from_ne_bytes([rgba[i], rgba[i + 1]]);
                ((u32::from(value) + 128) / 257) as u8
            });
            assert_eq!(pixel, expected, "matrix {matrix}");
        }
    }

    /// Annex A in short: random coefficient blocks against a reference IDCT in
    /// f64; the peak error stays under 0.15.
    #[test]
    fn idct_is_accurate_enough() {
        let mut seed = 0x1234_5678_u64;
        let mut next = || {
            seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
            (seed >> 33) as i32
        };
        let mut worst = 0.0_f64;
        for _ in 0..2000 {
            let block: Vec<i32> = (0..64).map(|_| next() % 512 - 256).collect();
            let mut plane = vec![0.0_f32; 64];
            let scale = scales(&[8; 64], 1);
            let scaled = std::array::from_fn(|at| block[at % 8 * 8 + at / 8] as f32 * scale[at]);
            idct(&scaled, &mut plane, 8);
            for y in 0..8 {
                for x in 0..8 {
                    let mut sum = 0.0;
                    for v in 0..8 {
                        for u in 0..8 {
                            let cu = if u == 0 {
                                std::f64::consts::FRAC_1_SQRT_2
                            } else {
                                1.0
                            };
                            let cv = if v == 0 {
                                std::f64::consts::FRAC_1_SQRT_2
                            } else {
                                1.0
                            };
                            let f = f64::from(block[v * 8 + u]); // weight 8, scale 1: ÷ 8 × 8
                            sum += cu
                                * cv
                                * f
                                * ((2 * x + 1) as f64 * u as f64 * std::f64::consts::PI / 16.0)
                                    .cos()
                                * ((2 * y + 1) as f64 * v as f64 * std::f64::consts::PI / 16.0)
                                    .cos();
                        }
                    }
                    let reference = (sum / 4.0).clamp(-256.0, 256.0);
                    let test = f64::from(plane[y * 8 + x]).clamp(-256.0, 256.0);
                    worst = worst.max((reference - test).abs());
                }
            }
        }
        assert!(worst < 0.15, "peak IDCT error {worst}");
    }

    #[test]
    fn golomb_codes() {
        // EXP_GOLOMB_CODE(0): 1 → 0, 010 → 1, 011 → 2, 00100 → 3.
        let mut bits = Bits {
            data: &[0b1010_0110, 0b0100_0000],
            pos: 0,
        };
        let got: Vec<u32> = (0..4).map(|_| bits.code(exp_golomb(0)).unwrap()).collect();
        assert_eq!(got, [0, 1, 2, 3]);
        // RICE_EXP_COMBO_CODE(1, 2, 3): Rice order 2 up to q = 1 (n < 8), then
        // two zeros and exp-Golomb order 3 of n − 8: 001000 → 8.
        let mut bits = Bits {
            data: &[0b1110_1110, 0b0100_0000],
            pos: 0,
        };
        let got: Vec<u32> = (0..3).map(|_| bits.code((1, 2, 3)).unwrap()).collect();
        assert_eq!(got, [3, 7, 8]);
        assert_eq!([0, 1, 2, 3, 4].map(signed), [0, -1, 1, -2, 2]);
    }

    #[test]
    fn alpha_runs_and_differences() {
        // 8-bit: escape 0xff (alpha −1 + 255 = 254 & 0xff → 254), run 2
        // (00001); +1 → 255, run 1.
        let mut bits = Vec::new();
        let mut push = |v: u32, n: u32| bits.extend((0..n).rev().map(|i| (v >> i) & 1));
        push(1, 1);
        push(0xff, 8);
        push(0b00001, 5);
        push(0b0000, 5);
        push(1, 1);
        let bytes: Vec<u8> = bits
            .chunks(8)
            .map(|c| {
                c.iter()
                    .enumerate()
                    .fold(0, |b, (i, &v)| b | (v as u8) << (7 - i))
            })
            .collect();
        let mut out = [0_u16; 3];
        alpha(&bytes, 1, &mut out);
        assert_eq!(out, [254, 254, 255]);
        // The picture ends within a run.
        let mut out = [0_u16; 1];
        alpha(&bytes, 1, &mut out);
        assert_eq!(out, [254]);
    }
}
