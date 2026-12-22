//! The decoder always sees the coded rectangle. Apply the track transform
//! once, at the boundary between decoded pixels and the displayed picture.

use crate::{CpuFrame, MediaInfo, PixelAspect};

/// An orthogonal transform from coded to display coordinates. Swap axes
/// first, then reflect in the output axes. The low three bits also go to WGSL.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Orientation(pub(crate) u32);

impl Orientation {
    const SWAP: u32 = 1;
    const FLIP_X: u32 = 2;
    const FLIP_Y: u32 = 4;

    /// QuickTime uses row vectors: x' = ax + cy, y' = bx + dy. Normalize
    /// the bounding box to (0,0), independent of the author's translation.
    pub(crate) fn matrix([a, b, c, d]: [i32; 4]) -> Option<Self> {
        let (swap, x, y) = match (a, b, c, d) {
            (a, 0, 0, d) if a != 0 && d != 0 => (0, a, d),
            (0, b, c, 0) if b != 0 && c != 0 => (Self::SWAP, c, b),
            _ => return None,
        };
        Some(Self(
            swap | (u32::from(x < 0) * Self::FLIP_X) | (u32::from(y < 0) * Self::FLIP_Y),
        ))
    }

    #[cfg(windows)]
    pub(crate) fn clockwise(degrees: u32) -> Self {
        match degrees {
            90 => Self(Self::SWAP | Self::FLIP_X),
            180 => Self(Self::FLIP_X | Self::FLIP_Y),
            270 => Self(Self::SWAP | Self::FLIP_Y),
            _ => Self::default(),
        }
    }

    pub(crate) fn size(self, w: u32, h: u32) -> (u32, u32) {
        if self.0 & Self::SWAP != 0 {
            (h, w)
        } else {
            (w, h)
        }
    }

    pub(crate) fn aspect(self, p: PixelAspect) -> PixelAspect {
        let (num, den) = self.size(p.num, p.den);
        PixelAspect { num, den }
    }

    pub(crate) fn frame(self, mut frame: CpuFrame) -> CpuFrame {
        if self.0 == 0 {
            return frame;
        }
        let (w, h) = self.size(frame.width, frame.height);
        let stride = frame.format.bytes_per_pixel() as usize;
        let mut data = vec![0; frame.data.len()];
        for (i, pixel) in data.chunks_exact_mut(stride).enumerate() {
            let mut x = i as u32 % w;
            let mut y = i as u32 / w;
            if self.0 & Self::FLIP_X != 0 {
                x = w - 1 - x
            }
            if self.0 & Self::FLIP_Y != 0 {
                y = h - 1 - y
            }
            let (sx, sy) = self.size(x, y);
            let at = (sy as usize * frame.width as usize + sx as usize) * stride;
            pixel.copy_from_slice(&frame.data[at..at + stride]);
        }
        frame.data = data;
        frame.width = w;
        frame.height = h;
        frame.pixel_aspect = self.aspect(frame.pixel_aspect);
        frame
    }
}

/// Only transposed tracks need a second description. Do not change the
/// coded dimensions used to configure native decoders or read their planes.
#[derive(Default)]
pub(crate) struct Display {
    pub(crate) orientation: Orientation,
    transposed: Option<Box<MediaInfo>>,
}

impl Display {
    pub(crate) fn new(coded: &MediaInfo, orientation: Orientation) -> Self {
        let transposed = (orientation.0 & Orientation::SWAP != 0).then(|| {
            let mut info = Box::new(coded.clone());
            if let Some(v) = &mut info.video {
                (v.width, v.height) = (v.height, v.width);
                v.pixel_aspect = orientation.aspect(v.pixel_aspect);
            }
            info
        });
        Self {
            orientation,
            transposed,
        }
    }

    pub(crate) fn info<'a>(&'a self, coded: &'a MediaInfo) -> &'a MediaInfo {
        self.transposed.as_deref().unwrap_or(coded)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{AlphaMode, ColorInfo, PixelFormat};

    #[test]
    fn orientation_handles_all_rotations_and_reflections() {
        for (matrix, expected) in [
            ([1, 0, 0, 1], "abcdef"),
            ([0, 1, -1, 0], "daebfc"),
            ([-1, 0, 0, -1], "fedcba"),
            ([0, -1, 1, 0], "cfbead"),
            ([-1, 0, 0, 1], "cbafed"),
            ([1, 0, 0, -1], "defabc"),
            ([0, 1, 1, 0], "adbecf"),
            ([0, -1, -1, 0], "fcebda"),
        ] {
            let o = Orientation::matrix(matrix).unwrap();
            let f = o.frame(CpuFrame {
                width: 3,
                height: 2,
                format: PixelFormat::Rgba16,
                data: b"abcdef".iter().flat_map(|&v| [v; 8]).collect(),
                alpha: AlphaMode::Opaque,
                color: ColorInfo::default(),
                pixel_aspect: PixelAspect::new(4, 3),
            });
            assert_eq!(
                f.data,
                expected.bytes().flat_map(|v| [v; 8]).collect::<Vec<_>>()
            );
            assert_eq!(
                f.pixel_aspect,
                if matrix[0] == 0 {
                    PixelAspect::new(3, 4)
                } else {
                    PixelAspect::new(4, 3)
                }
            );
        }
    }
}
