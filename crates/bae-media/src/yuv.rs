//! 4:2:0 video frames with an interleaved chroma plane (NV12, P010), as
//! hardware decoders hand them out, and their conversion to R'G'B'.
//!
//! The GPU pass ([`MediaGpu::upload_yuv`](crate::MediaGpu::upload_yuv)) and
//! the CPU fallback here use the same coefficients and the same chroma
//! placement (MPEG-2 / H.264 / HEVC default: co-sited with the even luma
//! columns, centred between two luma rows), so both give the same pixels.
//! Like a decoder's own RGB output the result stays in the source's transfer
//! curve and primaries, full range and clipped to `0..1`.

use crate::frame::{CpuFrame, PixelFormat};
use crate::meta::{ColorInfo, ColorRange, MatrixCoefficients};

/// The layout of a 4:2:0 frame in memory, rows tightly packed: `width ×
/// height` luma samples, then `ceil(width / 2) × ceil(height / 2)` Cb Cr
/// pairs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct YuvLayout {
    /// Luma samples per row (the decoder's coded width, at least the picture's).
    pub width: u32,
    /// Luma rows (the coded height).
    pub height: u32,
    /// Significant bits per sample: 8 is NV12 (one byte a sample); more is
    /// P010 / P016 (two bytes, little endian, the value in the high bits).
    pub bits: u8,
}

impl YuvLayout {
    /// Bytes per sample.
    pub fn sample_bytes(&self) -> usize {
        if self.bits > 8 { 2 } else { 1 }
    }

    /// Cb Cr pairs per row and chroma rows.
    pub fn chroma_size(&self) -> (u32, u32) {
        (self.width.div_ceil(2), self.height.div_ceil(2))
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
        let (kr, kb) = luma_weights(color, width, height);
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

/// The red and blue weights of luma (Kr, Kb) for video tagged `color` in a
/// `width × height` picture.
fn luma_weights(color: &ColorInfo, width: u32, height: u32) -> (f32, f32) {
    match color.matrix {
        MatrixCoefficients::Bt601 => (0.299, 0.114),
        MatrixCoefficients::Bt2020Ncl | MatrixCoefficients::Bt2020Cl => (0.2627, 0.0593),
        MatrixCoefficients::Unspecified if width <= 720 && height <= 576 => (0.299, 0.114),
        _ => (0.2126, 0.0722),
    }
}

/// `frame` (opaque R'G'B') as a P010 frame for an encoder: 10-bit limited
/// range with `color`'s matrix, chroma sited as [`to_rgb`] reads it (with
/// the even luma columns, between two luma rows). The layout is
/// `frame.width × frame.height`, 10 bits.
#[cfg_attr(not(windows), allow(dead_code))] // Windows 10-bit HEVC; tested everywhere
pub(crate) fn to_p010(frame: &CpuFrame, color: &ColorInfo) -> Vec<u8> {
    let (width, height) = (frame.width, frame.height);
    let (kr, kb) = luma_weights(color, width, height);
    let kg = 1.0 - kr - kb;
    let layout = YuvLayout {
        width,
        height,
        bits: 10,
    };
    let ycbcr = |x: u32, y: u32| {
        let [r, g, b, _] = frame.pixel_f32(x, y).map(|v| v.clamp(0.0, 1.0));
        let luma = kr * r + kg * g + kb * b;
        [
            luma,
            (b - luma) / (2.0 * (1.0 - kb)),
            (r - luma) / (2.0 * (1.0 - kr)),
        ]
    };
    let mut out = Vec::with_capacity(layout.len());
    let mut push = |code: f32| {
        out.extend_from_slice(&((code.round().clamp(0.0, 1023.0) as u16) << 6).to_le_bytes());
    };
    for y in 0..height {
        for x in 0..width {
            push(64.0 + 876.0 * ycbcr(x, y)[0]);
        }
    }
    let (cw, ch) = layout.chroma_size();
    for j in 0..ch {
        let rows = [2 * j, (2 * j + 1).min(height - 1)];
        for i in 0..cw {
            let mut c = [0.0; 2];
            for (dx, weight) in [(-1, 0.125), (0, 0.25), (1, 0.125)] {
                let x = (2 * i as i64 + dx).clamp(0, i64::from(width) - 1) as u32;
                for row in rows {
                    let [_, cb, cr] = ycbcr(x, row);
                    c[0] += cb * weight;
                    c[1] += cr * weight;
                }
            }
            push(512.0 + 896.0 * c[0]);
            push(512.0 + 896.0 * c[1]);
        }
    }
    out
}

/// The two chroma rows for luma row `y` and the weight of the first: chroma
/// row `j` sits between luma rows `2j` and `2j + 1`, at `y / 2 − 1/4`.
#[cfg_attr(not(windows), allow(dead_code))] // Windows readback; tested everywhere
fn chroma_rows(y: u32, rows: u32) -> (u32, u32, f32) {
    let last = rows.saturating_sub(1);
    let j = y / 2;
    if y.is_multiple_of(2) {
        (j.saturating_sub(1).min(last), j.min(last), 0.25)
    } else {
        (j.min(last), (j + 1).min(last), 0.75)
    }
}

/// Converts the top-left `width × height` of a 4:2:0 frame on the CPU:
/// 8-bit BGRA from 8-bit sources, 16-bit RGBA from deeper ones. `None` when
/// `data` is shorter than `layout` says or the picture does not fit in it.
#[cfg_attr(not(windows), allow(dead_code))] // Windows readback; tested everywhere
pub(crate) fn to_rgb(
    data: &[u8],
    layout: YuvLayout,
    width: u32,
    height: u32,
    transform: &YuvTransform,
) -> Option<(PixelFormat, Vec<u8>)> {
    if data.len() < layout.len() || width > layout.width || height > layout.height {
        return None;
    }
    let deep = layout.bits > 8;
    let shift = 16 - u32::from(layout.bits.clamp(9, 16));
    let sample = |offset: usize| -> f32 {
        if deep {
            f32::from(u16::from_le_bytes([data[offset], data[offset + 1]]) >> shift)
        } else {
            f32::from(data[offset])
        }
    };
    let bytes = layout.sample_bytes();
    let (cw, ch) = layout.chroma_size();
    let luma_row = layout.width as usize * bytes;
    let chroma_row = 2 * cw as usize * bytes;
    let chroma_start = layout.luma_len();
    let format = if deep {
        PixelFormat::Rgba16
    } else {
        PixelFormat::Bgra8
    };
    let mut out =
        Vec::with_capacity(width as usize * height as usize * format.bytes_per_pixel() as usize);
    // One row of chroma, blended vertically for the current luma row.
    let mut blended = vec![[0f32; 2]; cw as usize];
    for y in 0..height {
        let (a, b, wa) = chroma_rows(y, ch);
        for (i, pair) in blended.iter_mut().enumerate() {
            let at = |row: u32, c: usize| {
                sample(chroma_start + row as usize * chroma_row + (2 * i + c) * bytes)
            };
            *pair = [0, 1].map(|c| at(a, c) * wa + at(b, c) * (1.0 - wa));
        }
        let luma = y as usize * luma_row;
        for x in 0..width {
            let i = (x / 2) as usize;
            let [cb, cr] = if x % 2 == 0 {
                blended[i]
            } else {
                let next = blended[(i + 1).min(cw as usize - 1)];
                [0, 1].map(|c| (blended[i][c] + next[c]) * 0.5)
            };
            let rgb = transform.rgb(sample(luma + x as usize * bytes), cb, cr);
            if deep {
                for v in rgb {
                    out.extend_from_slice(&((v * 65535.0).round() as u16).to_ne_bytes());
                }
                out.extend_from_slice(&u16::MAX.to_ne_bytes());
            } else {
                let [r, g, b] = rgb.map(|v| (v * 255.0).round() as u8);
                out.extend_from_slice(&[b, g, r, 255]);
            }
        }
    }
    Some((format, out))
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

    /// RGB → P010 (the encoder's input) → RGB comes back (smooth content;
    /// 4:2:0 keeps chroma at half resolution).
    #[test]
    fn p010_for_encoders_round_trips() {
        let (w, h) = (16, 8);
        let data: Vec<u8> = (0..h)
            .flat_map(|y| (0..w).flat_map(move |x| [20 + x * 4, 60 + y * 5, 200 - x * 3, 255]))
            .map(|v: u32| v as u8)
            .collect();
        let frame = CpuFrame {
            width: w,
            height: h,
            format: PixelFormat::Rgba8,
            data,
            alpha: crate::AlphaMode::Opaque,
            color: ColorInfo::srgb(),
            pixel_aspect: crate::PixelAspect::SQUARE,
        };
        for matrix in [MatrixCoefficients::Bt709, MatrixCoefficients::Bt2020Ncl] {
            let color = limited(matrix);
            let p010 = to_p010(&frame, &color);
            let layout = YuvLayout {
                width: w,
                height: h,
                bits: 10,
            };
            assert_eq!(p010.len(), layout.len());
            let t = YuvTransform::new(&color, 10, w, h);
            let (format, rgb) = to_rgb(&p010, layout, w, h, &t).unwrap();
            assert_eq!(format, PixelFormat::Rgba16);
            for y in 0..h {
                for x in 1..w - 1 {
                    let i = ((y * w + x) * 8) as usize;
                    let got = |c: usize| {
                        f32::from(u16::from_ne_bytes([rgb[i + 2 * c], rgb[i + 2 * c + 1]]))
                            / 65535.0
                    };
                    let want = frame.pixel_f32(x, y);
                    for (c, want) in want.into_iter().take(3).enumerate() {
                        assert!(
                            (got(c) - want).abs() < 0.02,
                            "{matrix:?} ({x}, {y}) channel {c}: {} vs {want}",
                            got(c),
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn chroma_rows_are_centred_between_luma_rows() {
        assert_eq!(chroma_rows(0, 2), (0, 0, 0.25));
        assert_eq!(chroma_rows(1, 2), (0, 1, 0.75));
        assert_eq!(chroma_rows(2, 2), (0, 1, 0.25));
        assert_eq!(chroma_rows(3, 2), (1, 1, 0.75));
    }
}
