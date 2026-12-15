//! BAE's working pixels (RGBA, f16 or f32, in GPU readback rows) to and from
//! the ARGB frames AE plug-ins render (8 bits, 16 bits with white at 32768,
//! or 32-bit float), both premultiplied (spec §3.6, §6.4).

use bae_aex_host::ipc::Depth;
use bae_gpu::wgpu::TextureFormat;
use bae_render::ImageAlpha;
use half::f16;
use rayon::prelude::*;

/// Whether BAE can hand a texture of `format` to a plug-in: its working
/// formats, and the 8-bit RGBA / BGRA its sources (text, 8-bit footage)
/// come in.
pub fn supported(format: TextureFormat) -> bool {
    matches!(
        format,
        TextureFormat::Rgba16Float
            | TextureFormat::Rgba32Float
            | TextureFormat::Rgba8Unorm
            | TextureFormat::Bgra8Unorm
    )
}

/// One texel of a readback row as RGBA.
fn texel(format: TextureFormat, px: &[u8]) -> [f32; 4] {
    match format {
        TextureFormat::Rgba16Float => std::array::from_fn(|k| {
            f16::from_bits(u16::from_le_bytes([px[2 * k], px[2 * k + 1]])).to_f32()
        }),
        TextureFormat::Rgba8Unorm => std::array::from_fn(|k| f32::from(px[k]) / 255.0),
        TextureFormat::Bgra8Unorm => [2, 1, 0, 3].map(|k| f32::from(px[k]) / 255.0),
        _ => std::array::from_fn(|k| f32::from_le_bytes(px[4 * k..4 * k + 4].try_into().unwrap())),
    }
}

/// Bytes of one texel of `format`.
fn texel_bytes(format: TextureFormat) -> usize {
    match format {
        TextureFormat::Rgba8Unorm | TextureFormat::Bgra8Unorm => 4,
        TextureFormat::Rgba16Float => 8,
        _ => 16,
    }
}

/// `w × h` pixels of readback `rows` (`stride` bytes apart) as the AE
/// frame `out`.
pub fn to_frame(
    rows: &[u8],
    stride: usize,
    format: TextureFormat,
    alpha: ImageAlpha,
    [w, h]: [u32; 2],
    depth: Depth,
    out: &mut [u8],
) {
    let row_bytes = w as usize * depth.pixel_bytes();
    assert_eq!(
        out.len(),
        row_bytes * h as usize,
        "an AE frame of {w} × {h}"
    );
    let src_bytes = w as usize * texel_bytes(format);
    out.par_chunks_mut(row_bytes.max(1))
        .enumerate()
        .for_each(|(y, dst)| {
            let src = &rows[y * stride..][..src_bytes];
            let argb = src.chunks_exact(texel_bytes(format)).map(|px| {
                let c = texel(format, px);
                let a = match alpha {
                    ImageAlpha::Opaque => 1.0,
                    _ => c[3].clamp(0.0, 1.0),
                };
                // AE's worlds are premultiplied; straight colour is multiplied in.
                let m = if alpha == ImageAlpha::Straight {
                    a
                } else {
                    1.0
                };
                [a, c[0] * m, c[1] * m, c[2] * m]
            });
            match depth {
                Depth::Eight => {
                    for (d, v) in dst.as_chunks_mut::<4>().0.iter_mut().zip(argb) {
                        *d = v.map(|c| (c.clamp(0.0, 1.0) * 255.0).round() as u8);
                    }
                }
                Depth::Sixteen => {
                    for (d, v) in dst.as_chunks_mut::<8>().0.iter_mut().zip(argb) {
                        let v = v.map(|c| (c.clamp(0.0, 1.0) * 32768.0).round() as u16);
                        *d = std::array::from_fn(|i| v[i / 2].to_ne_bytes()[i % 2]);
                    }
                }
                Depth::Float => {
                    for (d, v) in dst.as_chunks_mut::<16>().0.iter_mut().zip(argb) {
                        *d = std::array::from_fn(|i| v[i / 4].to_ne_bytes()[i % 4]);
                    }
                }
            }
        });
}

/// An AE frame (`w × h`) as tightly packed rows of `format`.
pub fn from_frame(
    frame: &[u8],
    depth: Depth,
    [w, h]: [u32; 2],
    format: TextureFormat,
    out: &mut Vec<u8>,
) {
    let row_bytes = w as usize * texel_bytes(format);
    out.clear();
    out.resize(row_bytes * h as usize, 0);
    let src_bytes = w as usize * depth.pixel_bytes();
    out.par_chunks_mut(row_bytes.max(1))
        .enumerate()
        .for_each(|(y, dst)| {
            let src = &frame[y * src_bytes..][..src_bytes];
            let argb = src.chunks_exact(depth.pixel_bytes()).map(|px| -> [f32; 4] {
                match depth {
                    Depth::Eight => std::array::from_fn(|k| f32::from(px[k]) / 255.0),
                    Depth::Sixteen => std::array::from_fn(|k| {
                        f32::from(u16::from_ne_bytes([px[2 * k], px[2 * k + 1]]).min(32768))
                            / 32768.0
                    }),
                    Depth::Float => std::array::from_fn(|k| {
                        f32::from_ne_bytes(px[4 * k..4 * k + 4].try_into().unwrap())
                    }),
                }
            });
            let rgba = argb.map(|v| [v[1], v[2], v[3], v[0]]);
            if format == TextureFormat::Rgba16Float {
                for (d, v) in dst.as_chunks_mut::<8>().0.iter_mut().zip(rgba) {
                    let v = v.map(|c| f16::from_f32(c).to_bits().to_le_bytes());
                    *d = std::array::from_fn(|i| v[i / 2][i % 2]);
                }
            } else {
                for (d, v) in dst.as_chunks_mut::<16>().0.iter_mut().zip(rgba) {
                    let v = v.map(f32::to_le_bytes);
                    *d = std::array::from_fn(|i| v[i / 4][i % 4]);
                }
            }
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 8-bit RGBA and BGRA sources reach the plug-in as the same ARGB.
    #[test]
    fn eight_bit_sources_convert() {
        for (format, texel) in [
            (TextureFormat::Rgba8Unorm, [255u8, 128, 0, 255]),
            (TextureFormat::Bgra8Unorm, [0u8, 128, 255, 255]),
        ] {
            let mut frame = [0u8; 4];
            to_frame(
                &texel,
                4,
                format,
                ImageAlpha::Premultiplied,
                [1, 1],
                Depth::Eight,
                &mut frame,
            );
            assert_eq!(frame, [255, 255, 128, 0], "{format:?}");
        }
    }

    fn rgba16f(px: [[f32; 4]; 2], pad: usize) -> Vec<u8> {
        let mut row: Vec<u8> = px
            .iter()
            .flatten()
            .flat_map(|v| f16::from_f32(*v).to_bits().to_le_bytes())
            .collect();
        row.resize(row.len() + pad, 0xff);
        row
    }

    #[test]
    fn working_pixels_round_trip_through_8_and_16_bit_frames() {
        let px = [[0.5, 0.25, 0.0, 0.5], [1.0, 1.0, 1.0, 1.0]];
        let rows = rgba16f(px, 8);
        for depth in [Depth::Eight, Depth::Sixteen, Depth::Float] {
            let mut frame = vec![0; 2 * depth.pixel_bytes()];
            to_frame(
                &rows,
                rows.len(),
                TextureFormat::Rgba16Float,
                ImageAlpha::Premultiplied,
                [2, 1],
                depth,
                &mut frame,
            );
            let mut back = Vec::new();
            from_frame(&frame, depth, [2, 1], TextureFormat::Rgba32Float, &mut back);
            let got: Vec<f32> = back
                .chunks(4)
                .map(|b| f32::from_le_bytes(b.try_into().unwrap()))
                .collect();
            let tolerance = if depth == Depth::Eight {
                1.0 / 255.0
            } else {
                1e-4
            };
            for (g, w) in got.iter().zip(px.iter().flatten()) {
                assert!((g - w).abs() <= tolerance, "{depth:?}: {got:?}");
            }
        }
    }

    #[test]
    fn float_frames_keep_brighter_than_white() {
        let rows = rgba16f([[2.0, 0.5, 0.0, 1.0], [0.0; 4]], 0);
        let mut frame = vec![0; 32];
        to_frame(
            &rows,
            rows.len(),
            TextureFormat::Rgba16Float,
            ImageAlpha::Premultiplied,
            [2, 1],
            Depth::Float,
            &mut frame,
        );
        assert_eq!(f32::from_ne_bytes(frame[4..8].try_into().unwrap()), 2.0);
    }

    #[test]
    fn straight_input_is_premultiplied_for_ae() {
        let rows = rgba16f([[1.0, 0.5, 0.0, 0.5], [0.0; 4]], 0);
        let mut frame = vec![0; 8];
        to_frame(
            &rows,
            rows.len(),
            TextureFormat::Rgba16Float,
            ImageAlpha::Straight,
            [2, 1],
            Depth::Eight,
            &mut frame,
        );
        assert_eq!(&frame[..4], &[128, 128, 64, 0]);
    }
}
