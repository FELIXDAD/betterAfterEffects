//! BAE's working pixels (RGBA, f16 or f32, in GPU readback rows) to and from
//! the ARGB frames AE plug-ins render (8 bits, 16 bits with white at 32768,
//! or 32-bit float), both premultiplied (spec §3.6, §6.4).

use bae_aex_host::ipc::Depth;
use bae_gpu::wgpu::TextureFormat;
use bae_render::ImageAlpha;
use half::f16;

/// Whether BAE can hand a texture of `format` to a plug-in.
pub fn supported(format: TextureFormat) -> bool {
    matches!(
        format,
        TextureFormat::Rgba16Float | TextureFormat::Rgba32Float
    )
}

fn load(format: TextureFormat, bytes: &[u8], i: usize) -> f32 {
    match format {
        TextureFormat::Rgba16Float => {
            f16::from_bits(u16::from_le_bytes([bytes[2 * i], bytes[2 * i + 1]])).to_f32()
        }
        _ => f32::from_le_bytes(bytes[4 * i..4 * i + 4].try_into().unwrap()),
    }
}

/// `w × h` pixels of readback `rows` (`stride` bytes apart) as an AE frame.
pub fn to_frame(
    rows: &[u8],
    stride: usize,
    format: TextureFormat,
    alpha: ImageAlpha,
    [w, h]: [u32; 2],
    depth: Depth,
    out: &mut Vec<u8>,
) {
    out.clear();
    out.reserve(w as usize * h as usize * depth.pixel_bytes());
    for y in 0..h as usize {
        let row = &rows[y * stride..];
        for x in 0..w as usize {
            let c = |k| load(format, row, 4 * x + k);
            let a = match alpha {
                ImageAlpha::Opaque => 1.0,
                _ => c(3).clamp(0.0, 1.0),
            };
            // AE's worlds are premultiplied; straight colour is multiplied in.
            let m = if alpha == ImageAlpha::Straight {
                a
            } else {
                1.0
            };
            let argb = [a, c(0) * m, c(1) * m, c(2) * m];
            match depth {
                Depth::Eight => out.extend(argb.map(|v| (v.clamp(0.0, 1.0) * 255.0).round() as u8)),
                Depth::Sixteen => {
                    for v in argb {
                        let v = (v.clamp(0.0, 1.0) * 32768.0).round() as u16;
                        out.extend(v.to_ne_bytes());
                    }
                }
                Depth::Float => {
                    for v in argb {
                        out.extend(v.to_ne_bytes());
                    }
                }
            }
        }
    }
}

/// An AE frame (`w × h`) as tightly packed rows of `format`.
pub fn from_frame(
    frame: &[u8],
    depth: Depth,
    [w, h]: [u32; 2],
    format: TextureFormat,
    out: &mut Vec<u8>,
) {
    let n = w as usize * h as usize;
    out.clear();
    out.reserve(
        n * 4
            * if format == TextureFormat::Rgba16Float {
                2
            } else {
                4
            },
    );
    for i in 0..n {
        let argb: [f32; 4] = match depth {
            Depth::Eight => std::array::from_fn(|k| f32::from(frame[4 * i + k]) / 255.0),
            Depth::Sixteen => std::array::from_fn(|k| {
                let at = 8 * i + 2 * k;
                f32::from(u16::from_ne_bytes([frame[at], frame[at + 1]]).min(32768)) / 32768.0
            }),
            Depth::Float => std::array::from_fn(|k| {
                let at = 16 * i + 4 * k;
                f32::from_ne_bytes(frame[at..at + 4].try_into().unwrap())
            }),
        };
        for v in [argb[1], argb[2], argb[3], argb[0]] {
            match format {
                TextureFormat::Rgba16Float => out.extend(f16::from_f32(v).to_bits().to_le_bytes()),
                _ => out.extend(v.to_le_bytes()),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
            let mut frame = Vec::new();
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
        let mut frame = Vec::new();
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
        let mut frame = Vec::new();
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
