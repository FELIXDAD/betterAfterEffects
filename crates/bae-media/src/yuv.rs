//! Video frames with an interleaved chroma plane (4:2:0 as NV12 and P010,
//! 4:2:2 and 4:4:4), as hardware decoders hand them out, and their conversion
//! to R'G'B'.
//!
//! The GPU pass ([`MediaGpu::upload_yuv`](crate::MediaGpu::upload_yuv)) and
//! the CPU fallback here use the same coefficients and the same chroma
//! placement, so both give the same pixels: co-sited with the even luma
//! columns, and a quarter of a row below the even luma rows. That is where
//! After Effects reads 4:2:0 (measured in #1138; the MPEG-2 placement, half
//! way between two rows, differed from AE by up to 0.1 at horizontal colour
//! edges). 4:2:2 has a chroma row for every luma row, 4:4:4 a chroma sample for
//! every luma sample.
//! Like a decoder's own RGB output the result stays in the source's transfer
//! curve and primaries, full range and clipped to `0..1`.

use crate::frame::PixelFormat;
use crate::meta::{ColorInfo, ColorRange, MatrixCoefficients};

/// Luma columns and rows per chroma sample of a 4:2:0 frame.
pub const HALF: [u8; 2] = [2, 2];

/// The layout of a frame in memory, rows tightly packed: `width × height` luma
/// samples, then the Cb Cr pairs ([`YuvLayout::chroma_size`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct YuvLayout {
    /// Luma samples per row (the decoder's coded width, at least the picture's).
    pub width: u32,
    /// Luma rows (the coded height).
    pub height: u32,
    /// Significant bits per sample: 8 is NV12 (one byte a sample); more is
    /// P010 / P016 (two bytes, little endian, the value in the high bits).
    pub bits: u8,
    /// Luma columns and rows per chroma sample: 2, 2 for 4:2:0 ([`HALF`]),
    /// 2, 1 for 4:2:2, 1, 1 for 4:4:4.
    pub sub: [u8; 2],
}

impl YuvLayout {
    /// Bytes per sample.
    pub fn sample_bytes(&self) -> usize {
        if self.bits > 8 { 2 } else { 1 }
    }

    /// Cb Cr pairs per row and chroma rows.
    pub fn chroma_size(&self) -> (u32, u32) {
        self.chroma_of(self.width, self.height)
    }

    /// [`Self::chroma_size`] of the frame's top-left `width × height`.
    fn chroma_of(&self, width: u32, height: u32) -> (u32, u32) {
        let [x, y] = self.sub.map(u32::from);
        (width.div_ceil(x), height.div_ceil(y))
    }

    /// Bytes of the luma plane.
    pub fn luma_len(&self) -> usize {
        self.width as usize * self.height as usize * self.sample_bytes()
    }

    /// Bytes of the whole frame.
    pub fn len(&self) -> usize {
        let (cw, ch) = self.chroma_size();
        self.luma_len() + 2 * cw as usize * ch as usize * self.sample_bytes()
    }

    /// `true` for an empty frame.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

/// The conversion of one source's code values to R'G'B':
/// `rgb = rows · ((y − y_offset)·y_scale, (cb − c_offset)·c_scale, (cr − c_offset)·c_scale)`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct YuvTransform {
    pub rows: [[f32; 3]; 3],
    pub y_offset: f32,
    pub y_scale: f32,
    pub c_offset: f32,
    pub c_scale: f32,
}

impl YuvTransform {
    /// For `bits`-bit code values tagged `color`, in a `width × height`
    /// picture (untagged video is BT.601 at SD sizes, BT.709 above, as
    /// decoders assume).
    pub fn new(color: &ColorInfo, bits: u8, width: u32, height: u32) -> Self {
        let (kr, kb) = color.matrix.luma_weights(width, height);
        let kg = 1.0 - kr - kb;
        let rows = [
            [1.0, 0.0, 2.0 * (1.0 - kr)],
            [
                1.0,
                -2.0 * kb * (1.0 - kb) / kg,
                -2.0 * kr * (1.0 - kr) / kg,
            ],
            [1.0, 2.0 * (1.0 - kb), 0.0],
        ];
        let bits = bits.clamp(8, 16);
        let step = (1u32 << (bits - 8)) as f32;
        let max = ((1u32 << bits) - 1) as f32;
        let (y_offset, y_scale, c_offset, c_scale) = match color.range {
            ColorRange::Limited => (
                16.0 * step,
                1.0 / (219.0 * step),
                128.0 * step,
                1.0 / (224.0 * step),
            ),
            ColorRange::Full => (0.0, 1.0 / max, (1u32 << (bits - 1)) as f32, 1.0 / max),
        };
        YuvTransform {
            rows,
            y_offset,
            y_scale,
            c_offset,
            c_scale,
        }
    }

    /// R'G'B' of code values `y`, `cb`, `cr`, clipped to `0..1`.
    #[cfg_attr(not(windows), allow(dead_code))] // Windows readback; tested everywhere
    pub fn rgb(&self, y: f32, cb: f32, cr: f32) -> [f32; 3] {
        let v = [
            (y - self.y_offset) * self.y_scale,
            (cb - self.c_offset) * self.c_scale,
            (cr - self.c_offset) * self.c_scale,
        ];
        self.rows
            .map(|r| (r[0] * v[0] + r[1] * v[1] + r[2] * v[2]).clamp(0.0, 1.0))
    }
}

/// The two chroma rows for luma row `y` and the weight of the first: chroma
/// row `j` sits at luma row `2j + 1/4`, so luma row `y` reads at chroma row
/// `y / 2 − 1/8` (where After Effects reads 4:2:0, measured in #1138).
#[cfg_attr(not(any(windows, target_vendor = "apple")), allow(dead_code))] // tested everywhere
pub(crate) fn chroma_rows(y: u32, rows: u32) -> (u32, u32, f32) {
    let last = rows.saturating_sub(1);
    let j = y / 2;
    if y.is_multiple_of(2) {
        (j.saturating_sub(1).min(last), j.min(last), 0.125)
    } else {
        (j.min(last), (j + 1).min(last), 0.625)
    }
}

/// Converts the top-left `width × height` of a frame on the CPU:
/// 8-bit BGRA from 8-bit sources, 16-bit RGBA from deeper ones. Bands of
/// rows convert on all cores. `None` when `data` is shorter than `layout`
/// says or the picture does not fit in it.
#[cfg_attr(not(any(windows, target_vendor = "apple")), allow(dead_code))] // tested everywhere
pub(crate) fn to_rgb(
    data: &[u8],
    layout: YuvLayout,
    width: u32,
    height: u32,
    transform: &YuvTransform,
) -> Option<(PixelFormat, Vec<u8>)> {
    convert_rgb(data, layout, width, height, transform, false)
}

#[cfg(windows)]
pub(crate) fn y210_to_rgb(
    data: &[u8],
    layout: YuvLayout,
    width: u32,
    height: u32,
    transform: &YuvTransform,
) -> Option<(PixelFormat, Vec<u8>)> {
    convert_rgb(data, layout, width, height, transform, true)
}

/// Each Y210 pair is four 16-bit words: Y0, U, Y1, V (10 high bits).
pub(crate) fn y210_len(layout: YuvLayout) -> usize {
    layout.width.div_ceil(2) as usize * 8 * layout.height as usize
}

fn convert_rgb(
    data: &[u8],
    layout: YuvLayout,
    width: u32,
    height: u32,
    transform: &YuvTransform,
    packed_422: bool,
) -> Option<(PixelFormat, Vec<u8>)> {
    let expected = if packed_422 {
        y210_len(layout)
    } else {
        layout.len()
    };
    if data.len() < expected || width > layout.width || height > layout.height {
        return None;
    }
    let deep = layout.bits > 8;
    let shift = 16 - u32::from(layout.bits.clamp(9, 16));
    let sample = move |offset: usize| -> f32 {
        if deep {
            f32::from(u16::from_le_bytes([data[offset], data[offset + 1]]) >> shift)
        } else {
            f32::from(data[offset])
        }
    };
    let bytes = layout.sample_bytes();
    let (cw, ch) = layout.chroma_size();
    let luma_row = if packed_422 {
        cw as usize * 8
    } else {
        layout.width as usize * bytes
    };
    let luma_step = if packed_422 { 4 } else { bytes };
    let chroma_row = 2 * cw as usize * bytes;
    let chroma_start = layout.luma_len();
    let format = if deep {
        PixelFormat::Rgba16
    } else {
        PixelFormat::Bgra8
    };
    let row_bytes = width as usize * format.bytes_per_pixel() as usize;
    let mut out = vec![0u8; row_bytes * height as usize];
    if out.is_empty() {
        return Some((format, out));
    }
    let convert = |first: usize, band: &mut [u8]| {
        // One row of chroma, blended vertically for the current luma row.
        let mut blended = vec![[0f32; 2]; cw as usize];
        for (n, out_row) in band.chunks_exact_mut(row_bytes).enumerate() {
            let y = (first + n) as u32;
            let (a, b, wa) = if layout.sub[1] == 2 {
                chroma_rows(y, ch)
            } else {
                (y, y, 1.0)
            };
            let luma = y as usize * luma_row;
            for (i, pair) in blended.iter_mut().enumerate() {
                if packed_422 {
                    *pair = [sample(luma + 8 * i + 2), sample(luma + 8 * i + 6)];
                    continue;
                }
                let at = |row: u32, c: usize| {
                    sample(chroma_start + row as usize * chroma_row + (2 * i + c) * bytes)
                };
                *pair = [0, 1].map(|c| at(a, c) * wa + at(b, c) * (1.0 - wa));
            }
            for x in 0..width {
                let wide = u32::from(layout.sub[0]);
                let i = (x / wide) as usize;
                let [cb, cr] = if x.is_multiple_of(wide) {
                    blended[i]
                } else {
                    let next = blended[(i + 1).min(cw as usize - 1)];
                    [0, 1].map(|c| (blended[i][c] + next[c]) * 0.5)
                };
                let rgb = transform.rgb(sample(luma + x as usize * luma_step), cb, cr);
                let at = x as usize * format.bytes_per_pixel() as usize;
                if deep {
                    for (c, v) in rgb.into_iter().enumerate() {
                        out_row[at + 2 * c..at + 2 * c + 2]
                            .copy_from_slice(&((v * 65535.0).round() as u16).to_ne_bytes());
                    }
                    out_row[at + 6..at + 8].copy_from_slice(&u16::MAX.to_ne_bytes());
                } else {
                    let [r, g, b] = rgb.map(|v| (v * 255.0).round() as u8);
                    out_row[at..at + 4].copy_from_slice(&[b, g, r, 255]);
                }
            }
        }
    };
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get());
    let rows = (height as usize).div_ceil(threads).max(32);
    let convert = &convert;
    std::thread::scope(|scope| {
        let mut bands = out.chunks_mut(rows * row_bytes).enumerate();
        let first = bands.next();
        for (i, band) in bands {
            scope.spawn(move || convert(i * rows, band));
        }
        if let Some((_, band)) = first {
            convert(0, band);
        }
    });
    Some((format, out))
}

/// The largest half float not above `value` (`0 ≤ value ≤ 1`).
fn half_toward_zero(value: f32) -> half::f16 {
    let nearest = half::f16::from_f32(value);
    if nearest.to_f32() > value {
        half::f16::from_bits(nearest.to_bits() - 1)
    } else {
        nearest
    }
}

/// Converts the top-left `width × height` of a frame to half-float
/// R'G'B'A (opaque, rows tightly packed), computed the way the GPU pass
/// ([`crate::MediaGpu::upload_yuv`] at full size, from `R16Uint` /
/// `R8Uint` planes) computes it: code values scaled by powers of two, the
/// same bilinear chroma positions and weights (every blend exact in `f32`,
/// so their order does not matter), the same transform, clipped, and rounded
/// toward zero to half floats as the GPU's `rgba16float` stores do (measured
/// on Apple GPUs: never above the round-to-nearest value). CPU frames of a
/// source then match its GPU frames to the byte. Bands of rows convert on
/// all cores. `None` when `data` is shorter than `layout` says or the
/// picture does not fit in it.
#[cfg_attr(not(target_vendor = "apple"), allow(dead_code))]
pub(crate) fn to_rgba_half(
    data: &[u8],
    layout: YuvLayout,
    width: u32,
    height: u32,
    transform: &YuvTransform,
) -> Option<Vec<u8>> {
    if data.len() < layout.len() || width > layout.width || height > layout.height {
        return None;
    }
    let row_bytes = width as usize * 8;
    let mut out = vec![0u8; row_bytes * height as usize];
    if out.is_empty() {
        return Some(out);
    }
    let deep = layout.bits > 8;
    // A 16-bit texel holds the value in its high bits: texel / 2^(16 − bits).
    let to_code = if deep {
        1.0 / f32::from(1u16 << (16 - u32::from(layout.bits.clamp(9, 16))))
    } else {
        1.0
    };
    // Sample `i` of a plane, as a code value.
    let sample = move |plane: &[u8], i: usize| -> f32 {
        let texel = if deep {
            f32::from(u16::from_le_bytes([plane[2 * i], plane[2 * i + 1]]))
        } else {
            f32::from(plane[i])
        };
        texel * to_code
    };
    let (luma, chroma) = data.split_at(layout.luma_len());
    let luma_row = layout.width as usize;
    let chroma_row = 2 * layout.chroma_size().0 as usize;
    // The picture's last chroma column and row (the shader clamps there).
    let last = layout.chroma_of(width, height);
    let last = (last.0 as usize - 1, last.1 as usize - 1);
    let [wide, tall] = layout.sub.map(usize::from);
    let convert = |first: usize, band: &mut [u8]| {
        // Cb Cr of each chroma column, blended between two chroma rows.
        let mut blended = vec![[0f32; 2]; last.0 + 1];
        for (n, out_row) in band.chunks_exact_mut(row_bytes).enumerate() {
            let y = first + n;
            // Chroma row j sits at luma row 2j + 1/4 (where After Effects
            // reads 4:2:0, #1138), so luma row y reads at chroma row y/2 − 1/8.
            let k = y / 2;
            let (y0, y1, f_y) = if tall == 1 {
                (y, y, 0.0)
            } else if y.is_multiple_of(2) {
                (k.saturating_sub(1), k, 0.875)
            } else {
                (k, k + 1, 0.375)
            };
            let (y0, y1) = (y0.min(last.1) * chroma_row, y1.min(last.1) * chroma_row);
            for (x, pair) in blended.iter_mut().enumerate() {
                *pair = [0, 1].map(|c| {
                    let (a, b) = (
                        sample(chroma, y0 + 2 * x + c),
                        sample(chroma, y1 + 2 * x + c),
                    );
                    a + (b - a) * f_y
                });
            }
            for (x, pixel) in out_row.as_chunks_mut::<8>().0.iter_mut().enumerate() {
                // Chroma column j sits at luma column 2j.
                let k = x / wide;
                let c = if x.is_multiple_of(wide) {
                    blended[k]
                } else {
                    let (a, b) = (blended[k], blended[(k + 1).min(last.0)]);
                    [0, 1].map(|c| a[c] + (b[c] - a[c]) * 0.5)
                };
                let v = [
                    (sample(luma, y * luma_row + x) - transform.y_offset) * transform.y_scale,
                    (c[0] - transform.c_offset) * transform.c_scale,
                    (c[1] - transform.c_offset) * transform.c_scale,
                ];
                for (channel, row) in pixel.as_chunks_mut::<2>().0.iter_mut().zip(transform.rows) {
                    // Metal compiles the shader's `dot` into this chain of
                    // fused multiply-adds; the same order gives its bits.
                    let dot = row[2].mul_add(v[2], row[1].mul_add(v[1], row[0] * v[0]));
                    *channel = half_toward_zero(dot.clamp(0.0, 1.0)).to_ne_bytes();
                }
                pixel[6..].copy_from_slice(&half::f16::ONE.to_ne_bytes());
            }
        }
    };
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get());
    let rows = (height as usize).div_ceil(threads).max(32);
    let convert = &convert;
    std::thread::scope(|scope| {
        let mut bands = out.chunks_mut(rows * row_bytes).enumerate();
        let first = bands.next();
        for (i, band) in bands {
            scope.spawn(move || convert(i * rows, band));
        }
        if let Some((_, band)) = first {
            convert(0, band);
        }
    });
    Some(out)
}

/// 10-bit 4:2:0 (P010, [`YuvLayout`] with `bits` 10) of an opaque
/// `Rgba16Float` frame: limited range YCbCr with `color`'s matrix (by the
/// frame's size when untagged), each chroma sample the mean of its 2 × 2
/// pixels. What Windows' encoders take for HEVC Main 10.
#[cfg_attr(not(windows), allow(dead_code))] // Windows encoding; tested everywhere
pub(crate) fn p010_from_rgba_half(frame: &crate::CpuFrame, color: &ColorInfo) -> Vec<u8> {
    debug_assert_eq!(frame.format, PixelFormat::Rgba16Float);
    let (w, h) = (frame.width as usize, frame.height as usize);
    let (kr, kb) = color.matrix.luma_weights(frame.width, frame.height);
    let kg = 1.0 - kr - kb;
    let data = &frame.data;
    let rgb = |x: usize, y: usize| -> [f32; 3] {
        let i = (y * w + x) * 8;
        let c = |k: usize| {
            half::f16::from_ne_bytes([data[i + 2 * k], data[i + 2 * k + 1]])
                .to_f32()
                .clamp(0.0, 1.0)
        };
        [c(0), c(1), c(2)]
    };
    // Code values in the high 10 bits of little-endian u16s.
    let code = |v: f32, lo: f32, hi: f32| ((v.round().clamp(lo, hi) as u16) << 6).to_le_bytes();
    let layout = YuvLayout {
        width: frame.width,
        height: frame.height,
        bits: 10,
        sub: HALF,
    };
    let (cw, ch) = layout.chroma_size();
    let (cw, ch) = (cw as usize, ch as usize);
    let mut out = vec![0u8; layout.len()];
    let (luma, chroma) = out.split_at_mut(layout.luma_len());
    let bands = std::thread::available_parallelism()
        .map_or(1, |n| n.get())
        .min(16);
    std::thread::scope(|scope| {
        let rows = h.div_ceil(bands).max(1);
        for (i, band) in luma.chunks_mut(rows * w * 2).enumerate() {
            scope.spawn(move || {
                for (r, row) in band.chunks_mut(w * 2).enumerate() {
                    let y = i * rows + r;
                    for (x, sample) in row.chunks_mut(2).enumerate() {
                        let [r, g, b] = rgb(x, y);
                        let v = kr * r + kg * g + kb * b;
                        sample.copy_from_slice(&code(64.0 + 876.0 * v, 64.0, 940.0));
                    }
                }
            });
        }
        let rows = ch.div_ceil(bands).max(1);
        for (i, band) in chroma.chunks_mut(rows * cw * 4).enumerate() {
            scope.spawn(move || {
                for (r, row) in band.chunks_mut(cw * 4).enumerate() {
                    let cy = i * rows + r;
                    for (cx, pair) in row.chunks_mut(4).enumerate() {
                        let mut sum = [0.0f32; 3];
                        let mut n = 0.0;
                        for y in [2 * cy, 2 * cy + 1].into_iter().filter(|y| *y < h) {
                            for x in [2 * cx, 2 * cx + 1].into_iter().filter(|x| *x < w) {
                                let p = rgb(x, y);
                                for k in 0..3 {
                                    sum[k] += p[k];
                                }
                                n += 1.0;
                            }
                        }
                        let [r, g, b] = sum.map(|v| v / n);
                        let luma = kr * r + kg * g + kb * b;
                        let cb = (b - luma) / (2.0 * (1.0 - kb));
                        let cr = (r - luma) / (2.0 * (1.0 - kr));
                        pair[..2].copy_from_slice(&code(512.0 + 896.0 * cb, 64.0, 960.0));
                        pair[2..].copy_from_slice(&code(512.0 + 896.0 * cr, 64.0, 960.0));
                    }
                }
            });
        }
    });
    out
}

/// Where [`nv12_from_bgra`] writes: two planes and their row strides.
#[cfg_attr(not(target_vendor = "apple"), allow(dead_code))]
pub(crate) struct Nv12<'a> {
    pub luma: &'a mut [u8],
    pub luma_stride: usize,
    /// Cb and Cr interleaved.
    pub chroma: &'a mut [u8],
    pub chroma_stride: usize,
}

/// 8-bit limited range 4:2:0 (NV12) of opaque BGRA rows `stride` bytes apart,
/// rounded to the nearest code: VideoToolbox's own conversion rounds down,
/// which leaves the movie about half a level darker. Chroma is sited as
/// decoders assume it, at the left pixel of each pair and between the two
/// rows. `width` and `height` are even. Large frames take a few threads.
#[cfg_attr(not(target_vendor = "apple"), allow(dead_code))]
pub(crate) fn nv12_from_bgra(
    bytes: &[u8],
    stride: usize,
    [width, height]: [u32; 2],
    matrix: MatrixCoefficients,
    out: Nv12<'_>,
) {
    let (w, h) = (width as usize, height as usize);
    debug_assert!(w.is_multiple_of(2) && h.is_multiple_of(2));
    let weights = NvWeights::new(matrix.luma_weights(width, height));
    let threads = if w * h < 1280 * 720 {
        1
    } else {
        std::thread::available_parallelism().map_or(1, |n| n.get().min(4))
    };
    // Bands of row pairs.
    let pairs = (h / 2).div_ceil(threads).max(1);
    let bands = out
        .luma
        .chunks_mut(pairs * 2 * out.luma_stride)
        .zip(out.chroma.chunks_mut(pairs * out.chroma_stride))
        .zip(bytes.chunks(pairs * 2 * stride))
        .take((h / 2).div_ceil(pairs));
    let (luma_stride, chroma_stride) = (out.luma_stride, out.chroma_stride);
    let convert = |((luma, chroma), rgb): ((&mut [u8], &mut [u8]), &[u8]), pairs: usize| {
        let mut sums = [(); 3].map(|()| vec![0_u16; w + 2]);
        for ((luma, chroma), rgb) in luma
            .chunks_mut(2 * luma_stride)
            .zip(chroma.chunks_mut(chroma_stride))
            .zip(rgb.chunks(2 * stride))
            .take(pairs)
        {
            let (top, bottom) = (&rgb[..w * 4], &rgb[stride..stride + w * 4]);
            let (first, second) = luma.split_at_mut(luma_stride);
            weights.luma(top, &mut first[..w]);
            weights.luma(bottom, &mut second[..w]);
            weights.chroma(top, bottom, &mut sums, &mut chroma[..w]);
        }
    };
    std::thread::scope(|scope| {
        let mut own = None;
        for (i, band) in bands.enumerate() {
            let count = pairs.min(h / 2 - i * pairs);
            if i == 0 {
                own = Some((band, count));
            } else {
                scope.spawn(move || convert(band, count));
            }
        }
        if let Some((band, count)) = own {
            convert(band, count);
        }
    });
}

/// B, G, R weights of [`nv12_from_bgra`], in 1/65536 of a code.
#[cfg_attr(not(target_vendor = "apple"), allow(dead_code))]
struct NvWeights {
    y: [i32; 3],
    cb: [i32; 3],
    cr: [i32; 3],
}

#[cfg_attr(not(target_vendor = "apple"), allow(dead_code))]
impl NvWeights {
    fn new((kr, kb): (f32, f32)) -> Self {
        let (kr, kb) = (f64::from(kr), f64::from(kb));
        let k = [kb, 1.0 - kr - kb, kr];
        let fixed = |v: f64| (v * 65536.0 / 255.0).round() as i32;
        let mut y = k.map(|v| fixed(219.0 * v));
        // White is exactly 235, grey has no chroma.
        y[1] = fixed(219.0) - y[0] - y[2];
        let chroma = |own: usize, range: f64| {
            let mut c = k.map(|v| fixed(-224.0 * v / range));
            c[own] = 0;
            c[own] = -c.iter().sum::<i32>();
            c
        };
        Self {
            y,
            cb: chroma(0, 2.0 * (1.0 - kb)),
            cr: chroma(2, 2.0 * (1.0 - kr)),
        }
    }

    fn luma(&self, row: &[u8], out: &mut [u8]) {
        let [b, g, r] = self.y;
        for (p, y) in row.as_chunks::<4>().0.iter().zip(out) {
            let sum = b * i32::from(p[0]) + g * i32::from(p[1]) + r * i32::from(p[2]);
            *y = ((sum + (16 << 16) + (1 << 15)) >> 16) as u8;
        }
    }

    /// `sums` holds the two rows added up, with the edge pixels repeated.
    fn chroma(&self, top: &[u8], bottom: &[u8], sums: &mut [Vec<u16>; 3], out: &mut [u8]) {
        let w = out.len();
        for (k, sums) in sums.iter_mut().enumerate() {
            for ((a, b), s) in top
                .as_chunks::<4>()
                .0
                .iter()
                .zip(bottom.as_chunks::<4>().0)
                .zip(&mut sums[1..=w])
            {
                *s = u16::from(a[k]) + u16::from(b[k]);
            }
            sums[0] = sums[1];
        }
        let [b, g, r] = &*sums;
        // Two rows by 1, 2, 1 columns: eighths.
        let at = |s: &[u16; 3]| i32::from(s[0]) + 2 * i32::from(s[1]) + i32::from(s[2]);
        let code = |k: [i32; 3], v: [i32; 3]| {
            let sum = k[0] * v[0] + k[1] * v[1] + k[2] * v[2];
            ((sum + (128 << 19) + (1 << 18)) >> 19) as u8
        };
        for (i, pair) in out.as_chunks_mut::<2>().0.iter_mut().enumerate() {
            let window = |s: &[u16]| at(s[2 * i..2 * i + 3].try_into().expect("three"));
            let v = [window(b), window(g), window(r)];
            *pair = [code(self.cb, v), code(self.cr, v)];
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn limited(matrix: MatrixCoefficients) -> ColorInfo {
        ColorInfo {
            matrix,
            range: ColorRange::Limited,
            ..ColorInfo::default()
        }
    }

    #[cfg(windows)]
    #[test]
    fn y210_holds_ten_bit_luma_and_distinct_chroma_on_every_row() {
        let layout = YuvLayout {
            width: 2,
            height: 2,
            bits: 10,
            sub: HALF,
        };
        let t = YuvTransform::new(&limited(MatrixCoefficients::Bt709), 10, 2, 2);
        let data = [64u16, 512, 940, 512, 252, 408, 252, 960]
            .into_iter()
            .flat_map(|n| (n << 6).to_le_bytes())
            .collect::<Vec<_>>();
        let (format, pixels) = y210_to_rgb(&data, layout, 2, 2, &t).unwrap();
        assert_eq!(format, PixelFormat::Rgba16);
        let rgb = |at| u16::from_ne_bytes([pixels[at], pixels[at + 1]]);
        assert_eq!(rgb(0), 0);
        assert_eq!(rgb(8), u16::MAX);
        assert!(rgb(16) > 64000 && rgb(18) < 1024 && rgb(20) < 1024);
        assert!(y210_to_rgb(&data[..15], layout, 2, 2, &t).is_none());
    }

    #[test]
    fn limited_range_extremes_and_primaries() {
        let near = |a: [f32; 3], b: f32| a.iter().all(|v| (v - b).abs() < 1e-5);
        let t = YuvTransform::new(&limited(MatrixCoefficients::Bt709), 8, 1920, 1080);
        assert!(near(t.rgb(16.0, 128.0, 128.0), 0.0));
        assert!(near(t.rgb(235.0, 128.0, 128.0), 1.0));
        // BT.709 red: Y 63, Cb 102, Cr 240.
        let [r, g, b] = t.rgb(63.0, 102.0, 240.0);
        assert!(r > 0.99 && g < 0.01 && b < 0.01, "{r} {g} {b}");
        // 10-bit codes scale by 4.
        let t10 = YuvTransform::new(&limited(MatrixCoefficients::Bt709), 10, 1920, 1080);
        assert!(near(t10.rgb(940.0, 512.0, 512.0), 1.0));
        let full = ColorInfo {
            range: ColorRange::Full,
            ..limited(MatrixCoefficients::Bt601)
        };
        let white = YuvTransform::new(&full, 8, 640, 480).rgb(255.0, 128.0, 128.0);
        assert!(near(white, 1.0));
    }

    #[test]
    fn untagged_matrix_follows_the_picture_size() {
        let sd = YuvTransform::new(&limited(MatrixCoefficients::Unspecified), 8, 720, 480);
        let hd = YuvTransform::new(&limited(MatrixCoefficients::Unspecified), 8, 1280, 720);
        assert_eq!(
            sd,
            YuvTransform::new(&limited(MatrixCoefficients::Bt601), 8, 1, 1)
        );
        assert_eq!(
            hd,
            YuvTransform::new(&limited(MatrixCoefficients::Bt709), 8, 1, 1)
        );
    }

    /// A 4×4 NV12 / P010 frame: luma ramps by column, chroma by pair.
    fn frame(bits: u8) -> (YuvLayout, Vec<u8>) {
        let layout = YuvLayout {
            width: 4,
            height: 4,
            bits,
            sub: HALF,
        };
        let luma = [16u16, 80, 160, 235];
        let chroma = [[128u16, 128], [90, 200], [128, 128], [90, 200]];
        let mut data = Vec::new();
        let mut push = |v: u16| {
            if bits > 8 {
                data.extend_from_slice(&((v << 2) << 6).to_le_bytes());
            } else {
                data.push(v as u8);
            }
        };
        for _ in 0..4 {
            luma.iter().for_each(|&v| push(v));
        }
        for pair in chroma {
            pair.iter().for_each(|&v| push(v));
        }
        (layout, data)
    }

    #[test]
    fn nv12_and_p010_agree() {
        let color = limited(MatrixCoefficients::Bt709);
        let (layout8, data8) = frame(8);
        let (layout10, data10) = frame(10);
        assert_eq!(data8.len(), layout8.len());
        assert_eq!(data10.len(), layout10.len());
        let t8 = YuvTransform::new(&color, 8, 4, 4);
        let t10 = YuvTransform::new(&color, 10, 4, 4);
        let (f8, rgb8) = to_rgb(&data8, layout8, 3, 3, &t8).unwrap();
        let (f10, rgb10) = to_rgb(&data10, layout10, 3, 3, &t10).unwrap();
        assert_eq!((f8, f10), (PixelFormat::Bgra8, PixelFormat::Rgba16));
        assert_eq!(rgb8.len(), 3 * 3 * 4);
        for (i, bgra) in rgb8.as_chunks::<4>().0.iter().enumerate() {
            let rgba = &rgb10[i * 8..i * 8 + 8];
            let deep =
                |c: usize| f32::from(u16::from_ne_bytes([rgba[2 * c], rgba[2 * c + 1]])) / 65535.0;
            for (c, &byte) in [bgra[2], bgra[1], bgra[0]].iter().enumerate() {
                assert!(
                    (f32::from(byte) / 255.0 - deep(c)).abs() < 0.003,
                    "pixel {i}"
                );
            }
        }
        // Column 0, first row: black, neutral chroma.
        assert_eq!(&rgb8[..4], &[0, 0, 0, 255]);
        assert!(to_rgb(&data8[..10], layout8, 4, 4, &t8).is_none());
    }

    /// The half-float conversion gives `to_rgb`'s colors (within half-float
    /// precision), never above the exact value, and rejects short data.
    fn half_frame(width: u32, height: u32, rgb: impl Fn(u32, u32) -> [f32; 3]) -> crate::CpuFrame {
        let mut data = Vec::new();
        for y in 0..height {
            for x in 0..width {
                let [r, g, b] = rgb(x, y);
                for v in [r, g, b, 1.0] {
                    data.extend(half::f16::from_f32(v).to_ne_bytes());
                }
            }
        }
        crate::CpuFrame {
            width,
            height,
            format: PixelFormat::Rgba16Float,
            data,
            alpha: crate::AlphaMode::Opaque,
            color: ColorInfo::default(),
            pixel_aspect: crate::PixelAspect::SQUARE,
        }
    }

    #[test]
    fn p010_encoding_codes_and_round_trip() {
        let color = limited(MatrixCoefficients::Bt709);
        let sample = |data: &[u8], i: usize| u16::from_le_bytes([data[2 * i], data[2 * i + 1]]);
        // White, black and out of range values: luma 940 / 64, neutral chroma.
        let frame = half_frame(3, 3, |x, _| {
            [[1.0; 3], [0.0; 3], [2.0, 2.0, -1.0]][x as usize]
        });
        let p010 = p010_from_rgba_half(&frame, &color);
        let layout = YuvLayout {
            width: 3,
            height: 3,
            bits: 10,
            sub: HALF,
        };
        assert_eq!(p010.len(), layout.len());
        assert_eq!(sample(&p010, 0), 940 << 6);
        assert_eq!(sample(&p010, 1), 64 << 6);
        assert_eq!(sample(&p010, 2) & 0x3f, 0);
        // Solid colours come back through the decoder's own conversion.
        for rgb in [[0.25, 0.5, 0.75], [1.0, 0.0, 0.0], [0.1, 0.9, 0.3]] {
            let frame = half_frame(5, 3, |_, _| rgb);
            let p010 = p010_from_rgba_half(&frame, &color);
            let t = YuvTransform::new(&color, 10, 5, 3);
            let layout = YuvLayout {
                width: 5,
                height: 3,
                bits: 10,
                sub: HALF,
            };
            let back = to_rgba_half(&p010, layout, 5, 3, &t).unwrap();
            for (i, px) in back.chunks(8).enumerate() {
                for k in 0..3 {
                    let v = half::f16::from_ne_bytes([px[2 * k], px[2 * k + 1]]).to_f32();
                    assert!((v - rgb[k]).abs() < 0.004, "{rgb:?} pixel {i}: {v}");
                }
            }
        }
    }

    #[test]
    fn half_float_conversion_matches_to_rgb() {
        let color = limited(MatrixCoefficients::Bt709);
        let (layout, data) = frame(10);
        let t = YuvTransform::new(&color, 10, 3, 3);
        let (_, rgb) = to_rgb(&data, layout, 3, 3, &t).unwrap();
        let half = to_rgba_half(&data, layout, 3, 3, &t).unwrap();
        assert_eq!(half.len(), 3 * 3 * 8);
        for (i, (deep, half)) in rgb.chunks(2).zip(half.chunks(2)).enumerate() {
            let deep = f32::from(u16::from_ne_bytes([deep[0], deep[1]])) / 65535.0;
            let half = half::f16::from_ne_bytes([half[0], half[1]]).to_f32();
            assert!((deep - half).abs() < 0.001, "value {i}: {deep} {half}");
        }
        assert_eq!(half_toward_zero(1.0).to_f32(), 1.0);
        let third = half_toward_zero(1.0 / 3.0).to_f32();
        assert!(third <= 1.0 / 3.0 && 1.0 / 3.0 - third < 0.0003);
        assert!(to_rgba_half(&data[..10], layout, 4, 4, &t).is_none());
        assert_eq!(to_rgba_half(&data, layout, 0, 0, &t), Some(Vec::new()));
    }

    #[test]
    fn chroma_rows_sit_a_quarter_row_below_even_luma_rows() {
        assert_eq!(chroma_rows(0, 2), (0, 0, 0.125));
        assert_eq!(chroma_rows(1, 2), (0, 1, 0.625));
        assert_eq!(chroma_rows(2, 2), (0, 1, 0.125));
        assert_eq!(chroma_rows(3, 2), (1, 1, 0.625));
    }

    /// Every code is the nearest one, at any stride and in every band.
    #[test]
    fn nv12_is_rounded_to_the_nearest_code() {
        for (w, h, matrix, kr, kb) in [
            (64_u32, 32_u32, MatrixCoefficients::Bt601, 0.299, 0.114),
            (1280, 726, MatrixCoefficients::Bt709, 0.2126, 0.0722),
        ] {
            let stride = w as usize * 4 + 64;
            let mut seed = 1_u32;
            let mut bgra = vec![0_u8; stride * h as usize];
            for v in &mut bgra {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                *v = (seed >> 24) as u8;
            }
            let (ys, cs) = (w as usize + 32, w as usize + 16);
            let mut luma = vec![7_u8; ys * h as usize];
            let mut chroma = vec![7_u8; cs * h as usize / 2];
            nv12_from_bgra(
                &bgra,
                stride,
                [w, h],
                matrix,
                Nv12 {
                    luma: &mut luma,
                    luma_stride: ys,
                    chroma: &mut chroma,
                    chroma_stride: cs,
                },
            );
            let rgb = |x: usize, y: usize| {
                let p = &bgra[y * stride + x * 4..];
                [2, 1, 0].map(|k| f64::from(p[k]) / 255.0)
            };
            let luma_of = |[r, g, b]: [f64; 3]| kr * r + (1.0 - kr - kb) * g + kb * b;
            let near = |got: u8, want: f64| (f64::from(got) - want).abs() < 0.505;
            for y in 0..h as usize {
                for x in 0..w as usize {
                    let want = 16.0 + 219.0 * luma_of(rgb(x, y));
                    assert!(near(luma[y * ys + x], want), "{x},{y}");
                }
                assert_eq!(luma[y * ys + w as usize], 7, "past the row");
            }
            for cy in 0..h as usize / 2 {
                for cx in 0..w as usize / 2 {
                    let mut mean = [0.0; 3];
                    for (dx, weight) in [(-1, 0.125), (0, 0.25), (1, 0.125)] {
                        let x = (2 * cx as isize + dx).max(0) as usize;
                        for y in [2 * cy, 2 * cy + 1] {
                            let p = rgb(x, y);
                            for k in 0..3 {
                                mean[k] += weight * p[k];
                            }
                        }
                    }
                    let l = luma_of(mean);
                    let cb = 128.0 + 224.0 * (mean[2] - l) / (2.0 * (1.0 - kb));
                    let cr = 128.0 + 224.0 * (mean[0] - l) / (2.0 * (1.0 - kr));
                    let at = cy * cs + 2 * cx;
                    assert!(near(chroma[at], cb), "cb {cx},{cy}");
                    assert!(near(chroma[at + 1], cr), "cr {cx},{cy}");
                }
            }
        }
        // Greys have no chroma; black and white are 16 and 235.
        let weights = NvWeights::new(MatrixCoefficients::Bt709.luma_weights(1920, 1080));
        assert_eq!(weights.cb.iter().sum::<i32>(), 0);
        assert_eq!(weights.cr.iter().sum::<i32>(), 0);
        let mut out = [0; 2];
        weights.luma(&[0, 0, 0, 255, 255, 255, 255, 255], &mut out);
        assert_eq!(out, [16, 235]);
    }
}
