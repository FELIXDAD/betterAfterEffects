//! Animate Text > Blur on the CPU: a Gaussian approximated by three box
//! blurs per axis, on premultiplied RGBA8 pixels.

use rayon::prelude::*;

/// Box widths of three passes approximating a Gaussian of `sigma` texels
/// (Kovesi: "Fast almost-Gaussian filtering").
fn boxes(sigma: f64) -> [usize; 3] {
    let ideal = (12.0 * sigma * sigma / 3.0 + 1.0).sqrt();
    let mut lower = ideal.floor() as usize;
    if lower.is_multiple_of(2) {
        lower = lower.saturating_sub(1);
    }
    let upper = lower + 2;
    let l = lower as f64;
    let m = ((12.0 * sigma * sigma - 3.0 * l * l - 12.0 * l - 9.0) / (-4.0 * l - 4.0)).round();
    let m = m.clamp(0.0, 3.0) as usize;
    std::array::from_fn(|i| if i < m { lower } else { upper })
}

type Pixel = [f32; 4];

/// A running sum per channel, in the original accumulation order. Adjacent
/// rows are independent. Keep small glyphs together on one thread.
fn rows(src: &[Pixel], dst: &mut [Pixel], width: usize, size: usize) {
    let radius = size / 2;
    let k = 1.0 / size as f32;
    let batch = width * (16384 / width).max(1);
    dst.par_chunks_mut(batch)
        .zip(src.par_chunks(batch))
        .for_each(|(output, input)| {
            for (src, dst) in input
                .chunks_exact(width)
                .zip(output.chunks_exact_mut(width))
            {
                let mut sum = [0.; 4];
                for texel in src.iter().take(radius + 1) {
                    for c in 0..4 {
                        sum[c] += texel[c];
                    }
                }
                for (i, p) in dst.iter_mut().enumerate() {
                    *p = sum.map(|v| v * k);
                    if let Some(next) = src.get(i + radius + 1) {
                        for c in 0..4 {
                            sum[c] += next[c];
                        }
                    }
                    if i >= radius {
                        for c in 0..4 {
                            sum[c] -= src[i - radius][c];
                        }
                    }
                }
            }
        });
}

/// Turn columns into contiguous rows for the three vertical passes.
/// Transpose a band at a time to reuse the source cache lines.
fn transpose(src: &[Pixel], dst: &mut [Pixel], width: usize, height: usize) {
    const BAND: usize = 32;
    dst.par_chunks_mut(height * BAND)
        .with_min_len((16384 / height / BAND).max(1))
        .enumerate()
        .for_each(|(i, band)| {
            for (y, row) in src.chunks_exact(width).enumerate() {
                for (x, p) in row[i * BAND..].iter().take(BAND).enumerate() {
                    band[x * height + y] = *p;
                }
            }
        });
}

/// Blurs premultiplied RGBA8 `pixels` (`width × height`) with σ `sigma`
/// texels per axis.
pub fn gaussian(pixels: &mut [u8], width: usize, height: usize, sigma: [f64; 2]) {
    if width == 0 || height == 0 {
        return;
    }
    let mut a: Vec<Pixel> = pixels
        .as_chunks::<4>()
        .0
        .iter()
        .map(|rgba| rgba.map(f32::from))
        .collect();
    let mut b = vec![[0.; 4]; a.len()];
    if sigma[0] > 0.05 {
        for size in boxes(sigma[0]) {
            rows(&a, &mut b, width, size);
            std::mem::swap(&mut a, &mut b);
        }
    }
    if sigma[1] > 0.05 {
        transpose(&a, &mut b, width, height);
        for size in boxes(sigma[1]) {
            rows(&b, &mut a, height, size);
            std::mem::swap(&mut a, &mut b);
        }
        transpose(&b, &mut a, height, width);
    }
    for (p, v) in pixels.as_chunks_mut::<4>().0.iter_mut().zip(a) {
        *p = v.map(|x| x.round().clamp(0., 255.) as u8);
    }
}

/// `src` (premultiplied RGBA8, `size`) composited over `dst` (`dst_size`)
/// with its top-left at `at` in `dst`; what falls outside is dropped.
pub fn over(dst: &mut [u8], dst_size: [usize; 2], src: &[u8], size: [usize; 2], at: [i64; 2]) {
    let [w, h] = size;
    for row in 0..h {
        let y = at[1] + row as i64;
        if y < 0 || y >= dst_size[1] as i64 {
            continue;
        }
        for col in 0..w {
            let x = at[0] + col as i64;
            if x < 0 || x >= dst_size[0] as i64 {
                continue;
            }
            let s = (row * w + col) * 4;
            let d = (y as usize * dst_size[0] + x as usize) * 4;
            let d = &mut dst[d..d + 4];
            let keep = 255 - u16::from(src[s + 3]);
            for c in 0..4 {
                let v = u16::from(src[s + c]) + (u16::from(d[c]) * keep + 127) / 255;
                d[c] = v.min(255) as u8;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A white texel spreads into a symmetric bell that keeps its total.
    #[test]
    fn a_dot_blurs_into_a_symmetric_bell() {
        let (w, h) = (41, 1);
        let mut px = vec![0u8; w * h * 4];
        for c in 0..4 {
            px[20 * 4 + c] = 255;
        }
        // In floats (scaled up so the tails do not round away).
        let mut f: Vec<Pixel> = px
            .as_chunks::<4>()
            .0
            .iter()
            .map(|p| p.map(|v| f32::from(v) * 40.))
            .collect();
        let mut g = vec![[0.; 4]; f.len()];
        for size in boxes(3.0) {
            rows(&f, &mut g, w, size);
            std::mem::swap(&mut f, &mut g);
        }
        let alpha: Vec<f32> = (0..w).map(|i| f[i][3]).collect();
        let total: f32 = alpha.iter().sum();
        assert!((total - 255.0 * 40.0).abs() < 1.0, "{total}");
        assert!(alpha[20] > alpha[17] && alpha[17] > alpha[14], "{alpha:?}");
        assert!((alpha[17] - alpha[23]).abs() < 1e-3, "symmetric");
        // σ 3: about 68 % within ±3 texels.
        let near: f32 = alpha[17..=23].iter().sum::<f32>() / total;
        assert!((0.6..0.8).contains(&near), "{near}");
        gaussian(&mut px, w, h, [3.0, 0.0]);
        assert!(px[20 * 4 + 3] < 255 && px[17 * 4 + 3] > 0);
    }

    #[test]
    fn tiled_blurs_match_scalar_pixels_on_both_axes() {
        for (w, h) in [(1, 45), (37, 1), (79, 61), (281, 137)] {
            for sigma in [[0., 5.3], [2.4, 0.], [2.4, 5.3], [37.4, 14.1]] {
                let mut actual: Vec<u8> = (0..w * h * 4)
                    .map(|i| ((i * 119 + 31 * i / 7) % 256) as u8)
                    .collect();
                let mut expected = actual.clone();
                gaussian(&mut actual, w, h, sigma);
                reference(&mut expected, w, h, sigma);
                assert!(actual == expected, "{w}x{h} {sigma:?}");
            }
        }
    }

    fn reference(pixels: &mut [u8], width: usize, height: usize, sigma: [f64; 2]) {
        let mut a: Vec<f32> = pixels.iter().map(|&v| f32::from(v)).collect();
        let mut b = vec![0.0; a.len()];
        if sigma[0] > 0.05 {
            for size in boxes(sigma[0]) {
                reference_pass(&a, &mut b, width, height, 1, width, size);
                std::mem::swap(&mut a, &mut b);
            }
        }
        if sigma[1] > 0.05 {
            for size in boxes(sigma[1]) {
                reference_pass(&a, &mut b, height, width, width, 1, size);
                std::mem::swap(&mut a, &mut b);
            }
        }
        for (p, v) in pixels.iter_mut().zip(a) {
            *p = v.round().clamp(0.0, 255.0) as u8;
        }
    }

    /// One box pass of width `size` (odd) along rows of `len` texels, `stride`
    /// apart, `count` of them `step` apart; texels outside are transparent.
    fn reference_pass(
        src: &[f32],
        dst: &mut [f32],
        len: usize,
        count: usize,
        stride: usize,
        step: usize,
        size: usize,
    ) {
        let r = size / 2;
        let k = 1.0 / size as f32;
        for line in 0..count {
            let base = line * step;
            let at = |i: usize| base + i * stride;
            for c in 0..4 {
                let mut sum = 0.0;
                for i in 0..=r.min(len.saturating_sub(1)) {
                    sum += src[at(i) * 4 + c];
                }
                for i in 0..len {
                    dst[at(i) * 4 + c] = sum * k;
                    if i + r + 1 < len {
                        sum += src[at(i + r + 1) * 4 + c];
                    }
                    if i >= r {
                        sum -= src[at(i - r) * 4 + c];
                    }
                }
            }
        }
    }
}
