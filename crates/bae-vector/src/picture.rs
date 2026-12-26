//! Pictures in a drawing: the placed images of an Illustrator or PDF file, a
//! mesh gradient drawn once.

use std::hash::{Hash as _, Hasher as _};
use std::sync::Arc;

use rustc_hash::FxHasher;

/// A picture and smaller ones of it: where it is drawn small, one of about
/// that size is taken, or its finest lines would come and go.
#[derive(Clone)]
pub struct Picture {
    levels: Vec<Level>,
    /// Drawn large its pixels run into each other, or stay squares.
    pub smooth: bool,
    hash: u64,
}

/// [`Picture`] at one of its sizes.
#[derive(Clone)]
pub struct Level {
    pub size: [u32; 2],
    /// Straight RGBA, 8 bits a channel, from the top left.
    pub pixels: Arc<Vec<u8>>,
    #[cfg(feature = "render")]
    pub(crate) data: vello::peniko::ImageData,
}

impl Level {
    fn new(size: [u32; 2], pixels: Vec<u8>) -> Self {
        let pixels = Arc::new(pixels);
        Self {
            size,
            #[cfg(feature = "render")]
            data: vello::peniko::ImageData {
                data: vello::peniko::Blob::new(pixels.clone()),
                format: vello::peniko::ImageFormat::Rgba8,
                alpha_type: vello::peniko::ImageAlphaType::Alpha,
                width: size[0],
                height: size[1],
            },
            pixels,
        }
    }

    /// Half as large, each pixel the mean of what it stands for.
    fn half(&self) -> Self {
        let [w, h] = self.size.map(|v| v as usize);
        let size = [w.div_ceil(2), h.div_ceil(2)];
        let mut out = Vec::with_capacity(size[0] * size[1] * 4);
        for y in 0..size[1] {
            for x in 0..size[0] {
                let mut sum = [0u32; 4];
                for (i, j) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                    let (x, y) = ((2 * x + i).min(w - 1), (2 * y + j).min(h - 1));
                    let at = (y * w + x) * 4;
                    let p = &self.pixels[at..at + 4];
                    let a = u32::from(p[3]);
                    (0..3).for_each(|k| sum[k] += u32::from(p[k]) * a);
                    sum[3] += a;
                }
                let a = sum[3].max(1);
                out.extend((0..3).map(|k| ((sum[k] + a / 2) / a) as u8));
                out.push(((sum[3] + 2) / 4) as u8);
            }
        }
        Self::new(size.map(|v| v as u32), out)
    }
}

/// The largest side of a picture the GPU is given.
const LARGEST: u32 = 4096;

impl Picture {
    /// `pixels`: straight RGBA, 8 bits a channel, from the top left. `None` when
    /// they are not as many as `size` says.
    pub fn new(size: [u32; 2], pixels: Vec<u8>, smooth: bool) -> Option<Self> {
        let count = (size[0] as usize).checked_mul(size[1] as usize)?;
        if count == 0 || pixels.len() != count.checked_mul(4)? {
            return None;
        }
        let mut h = FxHasher::default();
        (size, smooth).hash(&mut h);
        h.write(&pixels);
        let mut levels = vec![Level::new(size, pixels)];
        while let Some(last) = levels.last()
            && last.size.iter().any(|v| *v > 1)
        {
            let half = last.half();
            levels.push(half);
        }
        Some(Self {
            levels,
            smooth,
            hash: h.finish(),
        })
    }

    pub fn size(&self) -> [u32; 2] {
        self.levels[0].size
    }

    pub fn pixels(&self) -> &[u8] {
        &self.levels[0].pixels
    }

    /// What says whether two are the same.
    pub fn hash(&self) -> u64 {
        self.hash
    }

    pub fn bytes(&self) -> usize {
        self.levels.iter().map(|l| l.pixels.len()).sum()
    }

    /// The one to draw where a pixel of the picture is `scale` pixels long.
    pub fn level(&self, scale: f64) -> &Level {
        let fits = |l: &&Level| l.size.iter().all(|v| *v <= LARGEST);
        let first = self.levels.iter().position(|l| fits(&l)).unwrap_or(0);
        let halves = if scale > 0.0 { -scale.log2() } else { f64::MAX };
        let at = halves.round().clamp(0.0, 64.0) as usize;
        &self.levels[at.max(first).min(self.levels.len() - 1)]
    }

    /// The same picture with every color (straight red, green and blue) as `to`
    /// has it.
    pub fn in_colors(&self, to: &dyn Fn([f32; 3]) -> [f32; 3]) -> Self {
        let mut known = rustc_hash::FxHashMap::default();
        let mut pixels = self.pixels().to_vec();
        for p in pixels.as_chunks_mut::<4>().0 {
            let [r, g, b, _] = *p;
            let new = known.entry([r, g, b]).or_insert_with(|| {
                to([r, g, b].map(|v| f32::from(v) / 255.0))
                    .map(|v| (v.clamp(0.0, 1.0) * 255.0).round() as u8)
            });
            p[..3].copy_from_slice(new);
        }
        Self::new(self.size(), pixels, self.smooth).unwrap_or_else(|| self.clone())
    }
}

impl PartialEq for Picture {
    fn eq(&self, other: &Self) -> bool {
        self.hash == other.hash && self.size() == other.size()
    }
}

impl std::fmt::Debug for Picture {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let [w, h] = self.size();
        write!(f, "Picture({w} × {h})")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_small_one_is_the_mean_of_what_it_stands_for() {
        // What is clear has no part in the color.
        let row = [[255, 0, 0, 255], [0, 0, 255, 0], [10, 20, 30, 255]];
        let p = Picture::new([3, 1], row.concat(), false).unwrap();
        assert_eq!(p.level(1.0).size, [3, 1]);
        assert_eq!(p.level(4.0).size, [3, 1]);
        let half = p.level(0.5);
        assert_eq!(half.size, [2, 1]);
        assert_eq!(half.pixels[..4], [255, 0, 0, 128]);
        assert_eq!(half.pixels[4..], [10, 20, 30, 255]);
        assert_eq!(p.level(0.0).size, [1, 1]);
        assert!(Picture::new([2, 2], vec![0; 15], true).is_none());
        let red = p.in_colors(&|_| [1.0, 0.0, 0.0]);
        assert!(red != p && red.pixels()[8..] == [255, 0, 0, 255]);
    }
}
