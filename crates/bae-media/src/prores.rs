//! Apple ProRes decoding, written from SMPTE RDD 36:2022 ("Apple ProRes
//! Bitstream Syntax and Decoding Process"): 422 Proxy, LT, 422 and HQ, 4444
//! and 4444 XQ with 8- or 16-bit alpha, progressive and interlaced. Windows
//! reads ProRes movies with it (Media Foundation has no ProRes decoder);
//! macOS keeps VideoToolbox. The slices of a picture decode in parallel,
//! each straight to full-range RGBA, 16 bit.

use crate::MatrixCoefficients;
use crate::share::Turn;
use bae_gpu::wgpu::WriteOnly;
use std::sync::Mutex;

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

/// How to decode a frame into RGBA pixels.
#[derive(Clone, Copy, Default)]
pub(crate) struct Wish {
    /// The alpha goes into the colours afterwards: nobody sees those of transparent
    /// pixels (they come out black, where that is less work).
    pub covers: bool,
    /// Half as wide and high ([`has_half`]): each pixel is the mean of four, by their
    /// alpha with `covers`.
    pub half: bool,
}

/// Whether [`Wish::half`] is possible.
pub(crate) fn has_half(header: &Header) -> bool {
    let even = |size: usize| size > 0 && size.is_multiple_of(2);
    header.chroma444 && header.interlace == 0 && even(header.width) && even(header.height)
}

/// Decodes `frame` into `out`: `width * height` RGBA pixels, 16-bit samples
/// in native byte order, colour converted with the frame's matrix from video
/// range to full range, alpha 65535 without an alpha channel. Rows begin
/// `stride` bytes apart.
pub(crate) fn decode<'a>(
    frame: &[u8],
    out: impl Into<WriteOnly<'a, [u8]>>,
    stride: usize,
    threads: usize,
    wish: Wish,
) -> Result<Header, Bad> {
    let header = header(frame)?;
    let (mut w, mut h) = (header.width, header.height);
    if wish.half {
        if !has_half(&header) {
            return Err("this ProRes frame has no half size");
        }
        (w, h) = (w / 2, h / 2);
    }
    let mut out = out.into();
    if out.len() != stride * h || stride < w * 8 {
        return Err("ProRes output buffer of the wrong size");
    }
    let (kr, kb) = header.matrix.luma_weights(w as u32, h as u32);
    let colors = Colors::new(kr, kb);
    let covers = wish.covers && header.alpha != 0;
    if header.interlace == 0 {
        let bands = match wish.half {
            true => split(out, stride, 8, |band| Band::Half(band, covers)),
            false => split(out, stride, 16, |band| Band::Rgba(band, covers)),
        };
        decode_picture(
            frame,
            header.pictures,
            &header,
            header.height,
            bands,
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
            split((&mut *field).into(), w * 8, 16, |band| {
                Band::Rgba(band, covers)
            }),
            &colors,
            threads,
        )?;
        let first = usize::from(!is_top);
        for (r, row) in field.chunks_exact(w * 8).enumerate() {
            let y = 2 * r + first;
            out.slice(y * stride..y * stride + w * 8)
                .copy_from_slice(row);
        }
    }
    Ok(header)
}

/// The row lengths of the Y, Cb and Cr planes of a frame, in bytes: 16-bit code values,
/// video range.
pub(crate) fn planes(header: &Header) -> [usize; 3] {
    let chroma = match header.chroma444 {
        true => header.width,
        false => header.width.div_ceil(2),
    };
    [header.width, chroma, chroma].map(|width| width * 2)
}

/// [`decode`] of a progressive frame without alpha, for a GPU that converts
/// the colours: `out` takes the three [`planes`] one after another, their rows
/// `strides` apart, half as much to upload.
pub(crate) fn decode_planes(
    frame: &[u8],
    out: WriteOnly<'_, [u8]>,
    strides: [usize; 3],
    threads: usize,
) -> Result<Header, Bad> {
    let header = header(frame)?;
    let fits = strides
        .iter()
        .zip(planes(&header))
        .all(|(&s, row)| s >= row);
    let size = strides.iter().sum::<usize>() * header.height;
    if header.interlace != 0 || header.alpha != 0 || !fits || out.len() != size {
        return Err("not a progressive ProRes frame without alpha");
    }
    let (y, chroma) = out.split_at(strides[0] * header.height);
    let (u, v) = chroma.split_at(strides[1] * header.height);
    let [y, u, v] = [(y, strides[0]), (u, strides[1]), (v, strides[2])]
        .map(|(plane, stride)| split(plane, stride, 16, |band| band).into_iter());
    let bands = y.zip(u.zip(v));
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

/// 16 rows of the picture to fill, or the memory of the graphics card for them: nothing
/// is ever read from there.
enum Band<'a> {
    /// And whether [`Wish::covers`].
    Rgba(Rows<'a>, bool),
    /// 8 rows of it at [`Wish::half`].
    Half(Rows<'a>, bool),
    Planes([Rows<'a>; 3]),
}

/// Rows and how many bytes apart they begin.
struct Rows<'a>(WriteOnly<'a, [u8]>, usize);

// SAFETY: it is the only way to its bytes, like a `&mut [u8]`. (`WriteOnly` says so
// itself, but only of types with a size.)
unsafe impl Send for Rows<'_> {}

impl Rows<'_> {
    /// Pixels of row `y`, from byte `x` on.
    #[inline(always)]
    fn write(&mut self, x: usize, y: usize, pixels: &[u8]) {
        let from = y * self.1 + x;
        self.0
            .slice(from..from + pixels.len())
            .copy_from_slice(pixels);
    }
}

/// `rows` rows each.
fn split<'a, T>(
    mut out: WriteOnly<'a, [u8]>,
    stride: usize,
    rows: usize,
    band: impl Fn(Rows<'a>) -> T,
) -> Vec<T> {
    let mut bands = Vec::new();
    while !out.is_empty() {
        let size = (stride * rows).min(out.len());
        let (now, rest) = out.split_at(size);
        bands.push(band(Rows(now, stride)));
        out = rest;
    }
    bands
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
    let turn = Turn::new(threads.min(height_mb).saturating_sub(1), threads);
    // Where `helps`, until another picture needs this thread more; else `more` can get
    // it help.
    let decode_rows = |helps: bool, more: &dyn Fn(usize)| {
        let mut scratch = Scratch::default();
        loop {
            if helps && turn.leaves() {
                return;
            }
            let (next, left) = {
                let mut work = work.lock().unwrap();
                (work.next(), work.len())
            };
            let Some((i, (mut band, spans))) = next else {
                break;
            };
            more(left);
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
                    break;
                }
                mb_x += mbs;
            }
        }
        if helps {
            turn.ended();
        }
    };
    let help = || decode_rows(true, &|_| ());
    std::thread::scope(|scope| {
        decode_rows(false, &|left| {
            while turn.joins(left) {
                let thread = std::thread::Builder::new().name("bae-prores".into());
                // Without a thread the others decode its rows.
                if thread.spawn_scoped(scope, help).is_err() {
                    turn.ended();
                    break;
                }
            }
        });
    });
    crate::timing::Steps::note(|steps| steps.threads = turn.threads());
    drop(turn);
    match failed.into_inner().unwrap() {
        Some(e) => Err(e),
        None => Ok(size),
    }
}

/// A block's coefficients, dequantized, scaled for [`idct`] and transposed.
type Block = [f32; 64];

/// Buffers one slice decodes into (kept per thread).
#[derive(Default)]
struct Scratch {
    /// All 0 between two slices: most blocks have few coefficients or none.
    blocks: Vec<Block>,
    /// Blocks with more than their DC coefficient.
    ac: Vec<bool>,
    /// Reconstructed samples (−256..256) of the luma, Cb and Cr planes,
    /// `16 * mbs` (chroma 4:2:2: `8 * mbs`) wide and 16 tall.
    planes: [Vec<f32>; 3],
    /// 16 bits deep.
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

/// What a slice is made of.
struct Parts<'a> {
    q_scale: i32,
    /// Y, Cb and Cr.
    coefficients: [&'a [u8]; 3],
    alpha: &'a [u8],
}

impl<'a> Parts<'a> {
    fn of(slice: &'a [u8], header: &Header) -> Result<Self, Bad> {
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
        let part =
            |from: usize, size: usize| slice.get(from..from + size).ok_or("short ProRes slice");
        Ok(Parts {
            q_scale,
            coefficients: [
                part(header_size, y_size)?,
                part(header_size + y_size, cb_size)?,
                part(header_size + y_size + cb_size, cr_size)?,
            ],
            alpha: slice
                .get(header_size + y_size + cb_size + cr_size..)
                .unwrap_or_default(),
        })
    }
}

/// Decodes a slice into `band`.
fn decode_slice(
    slice: &[u8],
    header: &Header,
    place: Place,
    colors: &Colors,
    band: &mut Band<'_>,
    s: &mut Scratch,
) -> Result<(), Bad> {
    #[cfg(target_arch = "x86_64")]
    {
        /// [`any_slice`], compiled for processors since 2013: the same result, with
        /// longer vectors and shifts that take one step.
        #[target_feature(enable = "avx2,bmi1,bmi2,lzcnt")]
        fn wide(
            slice: &[u8],
            header: &Header,
            place: Place,
            colors: &Colors,
            band: &mut Band<'_>,
            s: &mut Scratch,
        ) -> Result<(), Bad> {
            any_slice(slice, header, place, colors, band, s)
        }
        if is_x86_feature_detected!("avx2")
            && is_x86_feature_detected!("bmi1")
            && is_x86_feature_detected!("bmi2")
            && is_x86_feature_detected!("lzcnt")
        {
            // SAFETY: the processor has all of it.
            return unsafe { wide(slice, header, place, colors, band, s) };
        }
    }
    any_slice(slice, header, place, colors, band, s)
}

#[inline(always)]
fn any_slice(
    slice: &[u8],
    header: &Header,
    Place { mb_x, mbs, rows }: Place,
    colors: &Colors,
    band: &mut Band<'_>,
    s: &mut Scratch,
) -> Result<(), Bad> {
    let parts = Parts::of(slice, header)?;
    if header.alpha != 0 {
        s.alpha.clear();
        s.alpha.resize(16 * mbs * rows, 0);
        alpha(parts.alpha, header.alpha, &mut s.alpha);
    }
    let whole = Place { mb_x, mbs, rows };
    if let Band::Half(band, covers) = band {
        return halve(&parts, header, whole, colors, *covers, band, s);
    }
    let covers = matches!(band, Band::Rgba(_, true));
    let clear = if covers {
        clear_macroblocks(&s.alpha, mbs)
    } else {
        0
    };
    if clear.count_ones() as usize == mbs {
        let columns = header.width.saturating_sub(16 * mb_x).min(16 * mbs);
        if let Band::Rgba(band, _) = band {
            for y in 0..rows {
                band.write(128 * mb_x, y, &[0; WIDEST * 8][..columns * 8]);
            }
        }
        return Ok(());
    }
    let Scratch {
        blocks, ac, planes, ..
    } = s;
    reconstruct(&parts, header, (mbs, clear), 8, blocks, ac, planes)?;
    let luma_width = 16 * mbs;
    let chroma_width = if header.chroma444 {
        luma_width
    } else {
        8 * mbs
    };
    // Into the band, the excess columns dropped.
    let band = match band {
        Band::Rgba(band, _) | Band::Half(band, _) => band,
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
                    let mut to = [0; WIDEST * 2];
                    code_values(from, &mut to);
                    band.write(x0 * 2, y, &to[..columns * 2]);
                }
            }
            return Ok(());
        }
    };
    let x0 = 16 * mb_x;
    let columns = header.width.saturating_sub(x0).min(luma_width);
    let [luma, cb, cr] = &s.planes;
    let (mut u, mut v) = ([0.0; WIDEST], [0.0; WIDEST]);
    let mut alpha = [u16::MAX; WIDEST];
    let mut row = [0; WIDEST * 8];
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
        if header.alpha != 0 {
            alpha[..luma_width].copy_from_slice(&s.alpha[values.clone()]);
        }
        colors.convert(&luma[values], &u, &v, &alpha, &mut row);
        band.write(8 * x0, y, &row[..columns * 8]);
    }
    Ok(())
}

/// The macroblocks (a bit each) whose `alpha` is 0 everywhere.
#[inline(always)]
fn clear_macroblocks(alpha: &[u16], mbs: usize) -> u8 {
    let mut seen = [0_u16; 8];
    for row in alpha.chunks_exact(16 * mbs) {
        for (seen, values) in seen.iter_mut().zip(row.as_chunks::<16>().0) {
            *seen |= values.iter().fold(0, |all, &a| all | a);
        }
    }
    (0..mbs).fold(0, |clear, m| clear | u8::from(seen[m] == 0) << m)
}

/// The samples of a slice into `planes`: `side` (8 or, at half size, 4) by each block.
/// Those of `clear` macroblocks (a bit each) are not looked at: 0.
#[inline(always)]
fn reconstruct(
    parts: &Parts<'_>,
    header: &Header,
    (mbs, clear): (usize, u8),
    side: usize,
    out: &mut Vec<Block>,
    ac: &mut Vec<bool>,
    planes: &mut [Vec<f32>; 3],
) -> Result<(), Bad> {
    let chroma_blocks = if header.chroma444 { 4 } else { 2 };
    let all = (4 + 2 * chroma_blocks) * mbs;
    if out.len() < all {
        out.resize(all, [0.0; 64]);
    }
    let out = &mut out[..all];
    ac.clear();
    ac.resize(all, false);
    let read = {
        let (y, chroma) = out.split_at_mut(4 * mbs);
        let (cb, cr) = chroma.split_at_mut(chroma_blocks * mbs);
        let (y_ac, chroma) = ac.split_at_mut(4 * mbs);
        let (cb_ac, cr_ac) = chroma.split_at_mut(chroma_blocks * mbs);
        let [y_data, cb_data, cr_data] = parts.coefficients;
        let lane = |data, weights, out, ac| {
            let scale = scales(weights, parts.q_scale);
            Lane::new(data, header.interlace != 0, scale, out, ac)
        };
        let lanes = [
            lane(y_data, &header.luma_weights, y, y_ac),
            lane(cb_data, &header.chroma_weights, cb, cb_ac),
            lane(cr_data, &header.chroma_weights, cr, cr_ac),
        ];
        match lanes {
            [Ok(y), Ok(cb), Ok(cr)] => coefficients([y, cb, cr]),
            [y, cb, cr] => y.and(cb).and(cr).map(|_| ()),
        }
    };
    if read.is_err() {
        out.fill([0.0; 64]);
        return read;
    }
    let (mut out, mut ac) = (out, ac.as_slice());
    for (plane, samples) in planes.iter_mut().enumerate() {
        let blocks = if plane == 0 { 4 } else { chroma_blocks };
        let width = blocks / 2 * side * mbs;
        samples.resize(width * 2 * side, 0.0);
        let (now, rest) = out.split_at_mut(blocks * mbs);
        let (now_ac, rest_ac) = ac.split_at(blocks * mbs);
        (out, ac) = (rest, rest_ac);
        for (k, (block, &ac)) in now.iter_mut().zip(now_ac).enumerate() {
            // Block k: macroblock k / blocks, block k % blocks (Figures 6–8).
            let (m, b) = (k / blocks, k % blocks);
            let (bx, by) = match (plane, blocks) {
                (0, _) => (2 * m + (b & 1), b >> 1),
                (_, 2) => (m, b),
                _ => (2 * m + (b >> 1), b & 1),
            };
            let to = &mut samples[(by * width + bx) * side..];
            let hidden = clear >> m & 1 == 1;
            if ac && !hidden {
                match side {
                    8 => idct(block, to, width),
                    _ => idct_half(block, to, width),
                }
            } else {
                let value = if hidden { 0.0 } else { block[0] };
                for row in to.chunks_mut(width).take(side) {
                    row[..side].fill(value);
                }
            }
            match ac {
                true => block.fill(0.0),
                false => block[0] = 0.0,
            }
        }
    }
    Ok(())
}

/// A slice of a frame with full chroma at half its size ([`Wish::half`]) into `band`.
/// The transform goes to half the size directly: that is exactly the mean of each four
/// samples. The mean of four colours by their alpha is only the same as long as the
/// alpha is, so a slice that has it otherwise is decoded whole.
#[inline(always)]
fn halve(
    parts: &Parts<'_>,
    header: &Header,
    Place { mb_x, mbs, rows }: Place,
    colors: &Colors,
    covers: bool,
    band: &mut Rows<'_>,
    s: &mut Scratch,
) -> Result<(), Bad> {
    /// Four alpha values are the same up to here: a 64th of the whole. The colour is
    /// wrong by less than a 256th then even if black and white pixels were next to
    /// each other.
    const SAME: u16 = 1 << 10;
    let (width, wide) = (header.width / 2, 8 * mbs);
    let columns = width.saturating_sub(8 * mb_x).min(wide);
    let mut means = [[u16::MAX; WIDEST]; 8];
    let mut clear = 0;
    let mut same = true;
    if header.alpha != 0 {
        clear = clear_macroblocks(&s.alpha, mbs);
        if !covers {
            clear = 0;
        } else if clear.count_ones() as usize == mbs {
            for y in 0..rows / 2 {
                band.write(64 * mb_x, y, &[0; WIDEST * 8][..columns * 8]);
            }
            return Ok(());
        }
        let mut most = 0;
        for (means, two) in means.iter_mut().zip(s.alpha.chunks_exact(32 * mbs)) {
            let (upper, lower) = two.split_at(16 * mbs);
            let pairs = upper
                .as_chunks::<2>()
                .0
                .iter()
                .zip(lower.as_chunks::<2>().0);
            for (mean, (&[a, b], &[c, d])) in means.iter_mut().zip(pairs) {
                most = most.max(a.max(b).max(c.max(d)) - a.min(b).min(c.min(d)));
                *mean =
                    ((u32::from(a) + u32::from(b) + u32::from(c) + u32::from(d) + 2) / 4) as u16;
            }
        }
        same = !covers || most <= SAME;
    }
    let Scratch {
        blocks,
        ac,
        planes,
        alpha,
    } = s;
    let row_of = |plane: &[f32], y: usize, wide: usize| {
        let mut row = [0.0; WIDEST];
        row[..wide].copy_from_slice(&plane[y * wide..][..wide]);
        row
    };
    let side = if same { 4 } else { 8 };
    reconstruct(parts, header, (mbs, clear), side, blocks, ac, planes)?;
    let [luma, cb, cr] = &*planes;
    let mut row = [0; WIDEST * 8];
    for y in 0..rows / 2 {
        if same {
            let (u, v) = (row_of(cb, y, wide), row_of(cr, y, wide));
            colors.convert(&luma[y * wide..][..wide], &u, &v, &means[y], &mut row);
            band.write(64 * mb_x, y, &row[..columns * 8]);
            continue;
        }
        let mut sums = [[0.0; WIDEST]; 4];
        for y in [2 * y, 2 * y + 1] {
            let of = |plane: &'_ [f32]| -> [f32; WIDEST] { row_of(plane, y, 2 * wide) };
            let alpha = &alpha[2 * wide * y..][..2 * wide];
            colors.weigh(&of(luma), &of(cb), &of(cr), alpha, &mut sums);
        }
        mix(&sums, &means[y], &mut row);
        band.write(64 * mb_x, y, &row[..columns * 8]);
    }
    Ok(())
}

/// Colours by their alpha and that, summed over two rows ([`Colors::weigh`]), as one
/// pixel for each two columns; `means` is their alpha.
#[inline(always)]
fn mix(sums: &[[f32; WIDEST]; 4], means: &[u16; WIDEST], out: &mut [u8; WIDEST * 8]) {
    let [r, g, b, a] = sums.each_ref().map(|sums| sums.as_chunks::<2>().0);
    let colours = r.iter().zip(g).zip(b).zip(a).zip(means);
    for (out, ((((r, g), b), a), &mean)) in out.as_chunks_mut::<8>().0.iter_mut().zip(colours) {
        let all = 1.0 / (a[0] + a[1]).max(1.0);
        let whole = |c: &[f32; 2]| {
            let value = (c[0] + c[1]) * all + 0.5;
            // SAFETY: a mean of values up to 65535: positive, finite and far below what
            // an `i32` holds.
            unsafe { value.to_int_unchecked::<i32>() as u32 as u64 }
        };
        let pixel = whole(r) | whole(g) << 16 | whole(b) << 32 | u64::from(mean) << 48;
        *out = pixel.to_le_bytes();
    }
}

/// Reconstructed samples as 16-bit code values, (v + 256) / 512 of 65536.
#[inline(always)]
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

    /// Adds the colours of a row, each times its alpha, and the alpha to `sums`.
    #[inline(always)]
    fn weigh(
        &self,
        y: &[f32; WIDEST],
        u: &[f32; WIDEST],
        v: &[f32; WIDEST],
        alpha: &[u16],
        sums: &mut [[f32; WIDEST]; 4],
    ) {
        let [red, green, blue, all] = sums;
        for (x, &a) in alpha.iter().enumerate().take(WIDEST) {
            let a = f32::from(a);
            let y = y[x] * LUMA_GAIN + self.offset;
            let seen = |value: f32| value.clamp(0.0, 65535.0) * a;
            red[x] += seen(y + v[x] * self.red);
            green[x] += seen(y - u[x] * self.green[0] - v[x] * self.green[1]);
            blue[x] += seen(y + u[x] * self.blue);
            all[x] += a;
        }
    }

    /// One row into `out`, 8 bytes each.
    #[inline(always)]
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
    #[inline(always)]
    fn left(&self) -> usize {
        (self.data.len() * 8).saturating_sub(self.pos)
    }

    /// The next 57 bits at least, in the top of the word.
    #[inline(always)]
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
    #[inline(always)]
    fn read(&mut self, n: u32) -> u64 {
        if n == 0 {
            return 0;
        }
        let v = self.peek() >> (64 - n);
        self.pos += n as usize;
        v
    }

    /// endOfData(): 31 bits or fewer left, all zero.
    #[inline(always)]
    fn at_end(&self) -> bool {
        let left = self.left();
        left <= 31 && self.peek() >> (64 - left.max(1)) == 0
    }

    #[inline(always)]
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

/// A code by the zeros it begins with: `bits` more follow the first 1, and the value is
/// those and `first`. It is `length` long; 255 for one that is broken.
#[derive(Clone, Copy)]
struct Prefix {
    first: u32,
    bits: u8,
    length: u8,
}

/// By the zeros a code begins with.
type Prefixes = [Prefix; 32];

const fn prefixes((last_rice_q, k_rice, k_exp): Code) -> Prefixes {
    let mut all = [Prefix {
        first: 0,
        bits: 0,
        length: 255,
    }; 32];
    let mut q = 0_u32;
    while q < 32 {
        // (More than 24 zeros are no code.)
        let more = q.saturating_sub(last_rice_q + 1);
        if more <= 24 {
            let (first, bits) = if q <= last_rice_q {
                (q << k_rice, k_rice)
            } else {
                let bits = more + k_exp;
                let rice = (last_rice_q + 1) << k_rice;
                (rice + (1 << bits) - (1 << k_exp), bits)
            };
            all[q as usize] = Prefix {
                first,
                bits: bits as u8,
                length: (q + 1 + bits) as u8,
            };
        }
        q += 1;
    }
    all
}

static RUNS: [Prefixes; 16] = {
    let mut all = [prefixes(RUN_CODES[0]); 16];
    let mut i = 0;
    while i < 16 {
        all[i] = prefixes(RUN_CODES[i]);
        i += 1;
    }
    all
};
static LEVELS: [Prefixes; 16] = {
    let mut all = [prefixes(LEVEL_CODES[8]); 16];
    let mut i = 0;
    while i < 9 {
        all[i] = prefixes(LEVEL_CODES[i]);
        i += 1;
    }
    all
};

/// The inverse of S(n) (Table 8).
#[inline(always)]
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

/// scanned_coefficients() of one plane, being read: its blocks' quantized coefficients
/// times `scale` into `out` (zeroed), and into `ac` which have more than the first.
struct Lane<'a> {
    bits: Bits<'a>,
    raster: &'static [u8; 64],
    scale: Block,
    out: &'a mut [Block],
    ac: &'a mut [bool],
    /// frequency * blocks + block (slice scanning, §7.2.1); a slice has 1, 2, 4 or 8
    /// macroblocks, so both are bits of it.
    index: usize,
    run: u32,
    level: u32,
}

impl<'a> Lane<'a> {
    /// With the first coefficients.
    #[inline(always)]
    fn new(
        data: &'a [u8],
        interlaced: bool,
        scale: Block,
        out: &'a mut [Block],
        ac: &'a mut [bool],
    ) -> Result<Self, Bad> {
        let raster = if interlaced {
            &INTERLACED_RASTER
        } else {
            &PROGRESSIVE_RASTER
        };
        if !out.len().is_power_of_two() || ac.len() != out.len() {
            return Err("ProRes slice of an odd size");
        }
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
        let index = out.len();
        Ok(Lane {
            bits,
            raster,
            scale,
            out,
            ac,
            index,
            run: 4,
            level: 1,
        })
    }

    /// The next coefficient that is not 0, unless there is none.
    #[inline(always)]
    fn step(&mut self) -> Result<bool, Bad> {
        if self.bits.at_end() {
            return Ok(false);
        }
        let word = self.bits.peek();
        let code = |table: &Prefixes, word: u64| {
            let zeros = word.leading_zeros();
            let code = table[(zeros & 31) as usize];
            let low = (word << (zeros & 31) << 1) >> 1 >> (63 - (code.bits & 63));
            (code.first.wrapping_add(low as u32), code.length, zeros)
        };
        let (run, n, zeros) = code(&RUNS[self.run.min(15) as usize], word);
        let rest = word << (n & 63);
        let (level, m, more) = code(&LEVELS[self.level.min(15) as usize], rest);
        let length = u32::from(n) + u32::from(m) + 1;
        let sign = if length <= 57 && zeros.max(more) < 32 {
            (self.run, self.level) = (run, level);
            self.bits.pos += length as usize;
            rest << (m & 63) >> 63
        } else {
            self.long()?
        };
        self.index += self.run as usize;
        let shift = self.out.len().trailing_zeros();
        let Some(&at) = self.raster.get(self.index >> shift) else {
            return Err("ProRes coefficients past the slice");
        };
        // Negative with the sign bit, without a branch.
        let sign = sign as i32;
        let value = ((self.level as i32 + 1) ^ -sign) + sign;
        let (block, at) = (self.index & (self.out.len() - 1), usize::from(at & 63));
        self.out[block][at] = value as f32 * self.scale[at];
        self.ac[block] = true;
        self.index += 1;
        Ok(true)
    }

    /// Codes that are too long for one look; returns the sign.
    #[cold]
    fn long(&mut self) -> Result<u64, Bad> {
        self.run = self.bits.code(RUN_CODES[self.run.min(15) as usize])?;
        self.level = self.bits.code(LEVEL_CODES[self.level.min(8) as usize])?;
        Ok(self.bits.read(1))
    }
}

/// Reads the lanes together: the processor does something for one while it waits for the
/// bits of another. Two at a time; all three where there are registers enough for them.
#[inline(always)]
fn coefficients(mut lanes: [Lane<'_>; 3]) -> Result<(), Bad> {
    let mut going = [true; 3];
    if cfg!(target_arch = "aarch64") {
        while going == [true; 3] {
            for (going, lane) in going.iter_mut().zip(&mut lanes) {
                *going = lane.step()?;
            }
        }
    }
    let mut left = (lanes.into_iter().zip(going)).filter_map(|(lane, going)| going.then_some(lane));
    let Some(mut one) = left.next() else {
        return Ok(());
    };
    for mut other in left {
        loop {
            if !one.step()? {
                one = other;
                break;
            }
            if !other.step()? {
                break;
            }
        }
    }
    while one.step()? {}
    Ok(())
}

/// scanned_alpha(): the slice's raster-scanned alpha values, 16 bits deep.
#[inline(always)]
fn alpha(data: &[u8], kind: u8, out: &mut [u16]) {
    let mut bits = Bits { data, pos: 0 };
    let (mask, small, escape, deep) = if kind == 1 {
        (0xff, 3, 8, 257)
    } else {
        (0xffff, 6, 16, 1)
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
        out[n..end].fill(value as u16 * deep);
        n = end;
    }
}

// ---- inverse quantization and transform (§7.3, §7.4) ----------------------------

/// What each coefficient is multiplied by, transposed: its weight and the
/// slice's scale (§7.3), and the factors [`idct`] leaves to its input.
#[inline(always)]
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
#[inline(always)]
fn idct(block: &Block, out: &mut [f32], width: usize) {
    let mut r: [[f32; 8]; 8] = std::array::from_fn(|u| std::array::from_fn(|v| block[u * 8 + v]));
    idct_1d(&mut r);
    let mut r: [[f32; 8]; 8] = std::array::from_fn(|y| std::array::from_fn(|x| r[x][y]));
    idct_1d(&mut r);
    for (row, r) in out.chunks_mut(width).zip(&r) {
        row[..8].copy_from_slice(r);
    }
}

/// [`idct`] at half the size, into the first 4 columns of the first 4 rows of `out`: the
/// means of each 2 × 2 of its samples. Those have half as many frequencies: 8 − k looks
/// like k in them, but for the sign, and nothing is left of 4. ([`scales`]'s factors,
/// cos(k π / 16) · √2, are just what taking the mean leaves of each.)
#[inline(always)]
fn idct_half(block: &Block, out: &mut [f32], width: usize) {
    // cos(π / 8), cos(π / 4), cos(3 π / 8).
    const C: [f32; 3] = [0.923_879_5, std::f32::consts::FRAC_1_SQRT_2, 0.382_683_43];
    let pass = |r: [[f32; 4]; 4]| -> [[f32; 4]; 4] {
        let mut out = [[0.0; 4]; 4];
        for x in 0..4 {
            let even = r[2][x] * C[1];
            let (e0, e1) = (r[0][x] + even, r[0][x] - even);
            let o0 = r[1][x] * C[0] + r[3][x] * C[2];
            let o1 = r[1][x] * C[2] - r[3][x] * C[0];
            (out[0][x], out[1][x], out[2][x], out[3][x]) = (e0 + o0, e1 + o1, e1 - o1, e0 - o0);
        }
        out
    };
    let from = block.as_chunks::<8>().0;
    let folded: [[f32; 8]; 4] = std::array::from_fn(|u| match u {
        0 => from[0],
        _ => std::array::from_fn(|v| from[u][v] - from[8 - u][v]),
    });
    let columns = pass(folded.map(|r| [r[0], r[1] - r[7], r[2] - r[6], r[3] - r[5]]));
    let rows = pass(std::array::from_fn(|y| {
        std::array::from_fn(|x| columns[x][y])
    }));
    for (row, r) in out.chunks_mut(width).zip(&rows) {
        row[..4].copy_from_slice(r);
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
            decode(&frame, &mut rgba[..], 16 * 8, 1, Wish::default()).unwrap();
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

    /// Every code read by its [`Prefix`] is what the reader of long ones makes of it.
    #[test]
    fn prefixes_are_the_codes() {
        for (code, table) in (RUN_CODES.iter().zip(&RUNS)).chain(LEVEL_CODES.iter().zip(&LEVELS)) {
            for (q, prefix) in table.iter().enumerate() {
                for low in [0, 0x5a5a_5a5a_5a5a_5a5a, u64::MAX] {
                    let word = (1 << 63 | low >> 1) >> q;
                    let mut bits = Bits {
                        data: &word.to_be_bytes(),
                        pos: 0,
                    };
                    let value = bits.code(*code);
                    if prefix.length == 255 {
                        assert!(value.is_err());
                        continue;
                    }
                    let more = (word << q << 1) >> 1 >> (63 - prefix.bits);
                    assert_eq!(value, Ok(prefix.first + more as u32));
                    assert_eq!(bits.pos, usize::from(prefix.length));
                }
            }
        }
    }

    /// Whatever is wrong with a frame, it only gives an error or a wrong picture.
    #[test]
    fn damaged_frames_do_no_harm() {
        let movie = include_bytes!("../tests/fixtures/prores4444-alpha.mov");
        let at = movie.windows(4).position(|w| w == b"icpf").unwrap() - 4;
        let size = u32::from_be_bytes(movie[at..at + 4].try_into().unwrap()) as usize;
        let whole = &movie[at..at + size];
        let mut seed = 1_u64;
        for i in 0..200 {
            let mut frame = whole.to_vec();
            for _ in 0..=i % 6 {
                seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
                let at = 160 + (seed >> 33) as usize % (size - 160);
                frame[at] ^= 1 << (seed >> 29 & 7);
            }
            for half in [false, true] {
                let mut out = vec![0; 160 * 96 * if half { 2 } else { 8 }];
                let row = if half { 80 * 8 } else { 160 * 8 };
                let _ = decode(&frame, &mut out[..], row, 1, Wish { covers: half, half });
            }
        }
    }

    #[test]
    fn half_the_size_is_the_mean_of_each_four_samples() {
        let block: Block = std::array::from_fn(|at| ((at * 37 + 11) % 64) as f32 - 31.0);
        let scale = scales(&[8; 64], 1);
        let whole: Block = std::array::from_fn(|at| block[at] * scale[at]);
        let (mut all, mut half) = ([0.0; 64], [0.0; 16]);
        idct(&whole, &mut all, 8);
        idct_half(&whole, &mut half, 4);
        for (i, half) in half.into_iter().enumerate() {
            let at = i / 4 * 16 + i % 4 * 2;
            let mean = (all[at] + all[at + 1] + all[at + 8] + all[at + 9]) / 4.0;
            assert!((mean - half).abs() < 1e-3, "{i}: {mean} {half}");
        }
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
        assert_eq!(out, [254 * 257, 254 * 257, 65535]);
        // The picture ends within a run.
        let mut out = [0_u16; 1];
        alpha(&bytes, 1, &mut out);
        assert_eq!(out, [254 * 257]);
    }
}
