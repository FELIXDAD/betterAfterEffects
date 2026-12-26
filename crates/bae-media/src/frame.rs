//! Frame delivery types: what a decoder hands out.
//!
//! * [`GpuFrame`] — the normal result: an `Rgba16Float` texture on the shared
//!   device (the working format, ARCHITECTURE §5), alpha premultiplied unless the
//!   request said otherwise. Color values stay in the source encoding (no
//!   linearization); [`GpuFrame::color`] says what that encoding is.
//! * [`CpuFrame`] — tightly packed RGBA pixels in memory, for thumbnails,
//!   packaging, plugins' CPU nodes and tests. Decoders produce it for still
//!   images; [`MediaGpu::upload`](crate::MediaGpu::upload) turns it into a
//!   [`GpuFrame`].

use bae_gpu::wgpu;

use crate::compact::Part;
use crate::meta::{AlphaMode, ColorInfo, PixelAspect};

/// The GPU working format every [`GpuFrame`] uses, but those of
/// [`FrameRequest::full_floats`].
pub const WORKING_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;

/// Memory layout of a [`CpuFrame`]: four interleaved channels.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PixelFormat {
    /// 8-bit unsigned normalized, R G B A.
    Rgba8,
    /// 8-bit unsigned normalized, B G R A (CoreVideo / Media Foundation readback).
    Bgra8,
    /// 16-bit unsigned normalized (native endian), R G B A.
    Rgba16,
    /// IEEE half float (native endian), R G B A.
    Rgba16Float,
    /// IEEE single float (native endian), R G B A.
    Rgba32Float,
}

impl PixelFormat {
    /// Bytes per pixel.
    pub const fn bytes_per_pixel(self) -> u32 {
        match self {
            Self::Rgba8 | Self::Bgra8 => 4,
            Self::Rgba16 | Self::Rgba16Float => 8,
            Self::Rgba32Float => 16,
        }
    }

    /// The texture format a frame of this layout is uploaded as before it is
    /// converted to [`WORKING_FORMAT`]. 16-bit unorm goes through `Rgba16Uint`
    /// (core WebGPU; `Rgba16Unorm` needs an optional feature).
    pub const fn upload_format(self) -> wgpu::TextureFormat {
        match self {
            Self::Rgba8 => wgpu::TextureFormat::Rgba8Unorm,
            Self::Bgra8 => wgpu::TextureFormat::Bgra8Unorm,
            Self::Rgba16 => wgpu::TextureFormat::Rgba16Uint,
            Self::Rgba16Float => wgpu::TextureFormat::Rgba16Float,
            Self::Rgba32Float => wgpu::TextureFormat::Rgba32Float,
        }
    }
}

/// Decoded pixels in CPU memory, rows tightly packed.
#[derive(Clone, Debug, PartialEq)]
pub struct CpuFrame {
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// Layout of [`Self::data`].
    pub format: PixelFormat,
    /// Pixel bytes, `width * height * bytes_per_pixel` long, top row first.
    pub data: Vec<u8>,
    /// Alpha interpretation of the pixels.
    pub alpha: AlphaMode,
    /// Color encoding of the pixels.
    pub color: ColorInfo,
    /// Pixel aspect ratio.
    pub pixel_aspect: PixelAspect,
}

impl CpuFrame {
    /// Bytes per row.
    pub fn bytes_per_row(&self) -> u32 {
        self.width * self.format.bytes_per_pixel()
    }

    /// Expected length of [`Self::data`].
    pub fn expected_len(&self) -> usize {
        self.bytes_per_row() as usize * self.height as usize
    }

    /// The bytes of pixel (`x`, `y`).
    pub fn pixel(&self, x: u32, y: u32) -> &[u8] {
        let bpp = self.format.bytes_per_pixel() as usize;
        let start = y as usize * self.bytes_per_row() as usize + x as usize * bpp;
        &self.data[start..start + bpp]
    }

    /// Where there is anything, as `[left, top, right, bottom]`: all pixels outside have no
    /// alpha and, unless it is `straight`, no colour. Zeros: nowhere. It looks from the
    /// edges on, no further than to the first pixels with something.
    pub fn ink(&self, straight: bool) -> [u32; 4] {
        // What counts of 16 bytes: a whole number of pixels in every format.
        let alpha: Vec<u8> = match self.format {
            PixelFormat::Rgba8 | PixelFormat::Bgra8 => [0, 0, 0, 255].repeat(4),
            PixelFormat::Rgba16 | PixelFormat::Rgba16Float => {
                [0, 0, 0, 0, 0, 0, 255, 255].repeat(2)
            }
            PixelFormat::Rgba32Float => [[0; 12].as_slice(), &[255; 4]].concat(),
        };
        let counts = match straight {
            true => u128::from_ne_bytes(alpha.try_into().expect("16 bytes")),
            false => u128::MAX,
        };
        let any = |bytes: &[u8]| {
            let (blocks, end) = bytes.as_chunks::<16>();
            let seen = blocks
                .iter()
                .fold(0, |seen, block| seen | u128::from_ne_bytes(*block));
            let mut rest = [0; 16];
            rest[..end.len()].copy_from_slice(end);
            (seen | u128::from_ne_bytes(rest)) & counts != 0
        };
        // (A kilobyte at a time: a row with something in it is not read to its end.)
        let some = |bytes: &[u8]| bytes.chunks(1024).any(any);
        let rows = || self.data.chunks_exact(self.bytes_per_row().max(1) as usize);
        let Some(top) = rows().position(some) else {
            return [0; 4];
        };
        let bottom = rows().rposition(some).map_or(top, |y| y + 1);
        // Blocks of pixels from each side, then the pixels of the one with something.
        let pixel = self.format.bytes_per_pixel() as usize;
        let (mut left, mut right) = (self.width as usize, 0);
        for row in rows().take(bottom).skip(top) {
            if let Some(block) = row[..left * pixel].chunks(16).position(any) {
                let found = row[block * 16..].chunks_exact(pixel).position(any);
                left = left.min(block * 16 / pixel + found.unwrap_or(0));
            }
            let from = right * pixel / 16;
            if let Some(block) = row[from * 16..].chunks(16).rposition(any) {
                let block = (from + block) * 16;
                let end = row.len().min(block + 16);
                let found = row[block..end].chunks_exact(pixel).rposition(any);
                right = right.max(block / pixel + found.map_or(0, |x| x + 1));
            }
        }
        [left as u32, top as u32, right as u32, bottom as u32]
    }

    /// Pixel (`x`, `y`) as normalized floats (for tests and thumbnails).
    pub fn pixel_f32(&self, x: u32, y: u32) -> [f32; 4] {
        let p = self.pixel(x, y);
        match self.format {
            PixelFormat::Rgba8 => std::array::from_fn(|i| f32::from(p[i]) / 255.0),
            PixelFormat::Bgra8 => {
                let [b, g, r, a] = std::array::from_fn(|i| f32::from(p[i]) / 255.0);
                [r, g, b, a]
            }
            PixelFormat::Rgba16 => std::array::from_fn(|i| {
                f32::from(u16::from_ne_bytes([p[2 * i], p[2 * i + 1]])) / 65535.0
            }),
            PixelFormat::Rgba16Float => {
                std::array::from_fn(|i| half::f16::from_ne_bytes([p[2 * i], p[2 * i + 1]]).to_f32())
            }
            PixelFormat::Rgba32Float => std::array::from_fn(|i| {
                f32::from_ne_bytes([p[4 * i], p[4 * i + 1], p[4 * i + 2], p[4 * i + 3]])
            }),
        }
    }
}

impl CpuFrame {
    /// Guesses whether the alpha of an image is straight or premultiplied from
    /// its pixels (AE's "Guess" in Interpret Footage, for files that do not say,
    /// like ProRes 4444): a color channel brighter than its alpha is impossible
    /// in premultiplied images. Returns `None` when there is no partial
    /// transparency to decide from.
    pub fn guess_alpha(&self) -> Option<AlphaMode> {
        const EPSILON: f32 = 1.5 / 255.0;
        let mut partial = false;
        // Sample at most ~64k pixels.
        let step = ((self.width as u64 * self.height as u64) / 65_536).max(1) as u32;
        let mut i = 0_u32;
        for y in 0..self.height {
            for x in 0..self.width {
                i += 1;
                if !i.is_multiple_of(step) {
                    continue;
                }
                let [r, g, b, a] = self.pixel_f32(x, y);
                if a <= EPSILON || a >= 1.0 - EPSILON {
                    if a <= EPSILON && r.max(g).max(b) > EPSILON {
                        return Some(AlphaMode::Straight);
                    }
                    continue;
                }
                partial = true;
                if r.max(g).max(b) > a + EPSILON {
                    return Some(AlphaMode::Straight);
                }
            }
        }
        partial.then_some(AlphaMode::Premultiplied)
    }
}

/// A decoded frame on the GPU, in [`WORKING_FORMAT`] unless asked for as small as it
/// can be kept ([`FrameRequest::compact`]).
///
/// Cheap to clone (the texture is reference counted); the
/// [`FrameCache`](crate::FrameCache) hands out clones.
#[derive(Clone, Debug)]
pub struct GpuFrame {
    /// Original auxiliary footage channels, before color or alpha conversion.
    pub channels: Option<std::sync::Arc<bae_gpu::channels::FootageChannels>>,
    /// `Rgba16Float`, usage `TEXTURE_BINDING | COPY_SRC | COPY_DST`. With
    /// [`FrameRequest::compact`] it can be `Rgba8Unorm` or `Bgra8Unorm`, with
    /// [`FrameRequest::full_floats`] `Rgba32Float`.
    pub texture: wgpu::Texture,
    /// What of the picture the texture has ([`FrameRequest::compact`]); `None`:
    /// all of it, in the working format.
    pub part: Option<Part>,
    /// Alpha of the texture: [`AlphaMode::Premultiplied`] (default),
    /// [`AlphaMode::Straight`] (if requested, or stored with 8 bits:
    /// [`FrameRequest::compact`]) or [`AlphaMode::Opaque`].
    pub alpha: AlphaMode,
    /// Color encoding of the texels (the source's; not linearized).
    pub color: ColorInfo,
    /// Pixel aspect ratio of the source.
    pub pixel_aspect: PixelAspect,
    /// Where the picture has anything, if that is known ([`CpuFrame::ink`]).
    pub ink: Option<[u32; 4]>,
}

impl GpuFrame {
    /// Width in pixels (of the texture: [`Self::part`]).
    pub fn width(&self) -> u32 {
        self.texture.width()
    }

    /// Height in pixels (of the texture).
    pub fn height(&self) -> u32 {
        self.texture.height()
    }

    /// A default view of the texture.
    pub fn view(&self) -> wgpu::TextureView {
        self.texture
            .create_view(&wgpu::TextureViewDescriptor::default())
    }

    /// GPU memory used by the texture, in bytes (for cache budgeting).
    pub fn byte_size(&self) -> u64 {
        let texel = self.texture.format().block_copy_size(None).unwrap_or(8);
        u64::from(self.width()) * u64::from(self.height()) * u64::from(texel)
            + self.channels.as_ref().map_or(0, |c| c.byte_size())
    }
}

/// What alpha the caller wants in the delivered frame.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum AlphaOutput {
    /// Premultiplied (associated) alpha — what the compositor works in.
    #[default]
    Premultiplied,
    /// Straight alpha, as AE effects that ask for unpremultiplied input expect.
    Straight,
}

/// Which frame to decode and how to deliver it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct FrameRequest {
    /// Frame index, 0-based from the source's first frame (see [`crate::time`]).
    pub index: i64,
    /// Alpha of the delivered frame.
    pub alpha_output: AlphaOutput,
    /// Overrides the source's alpha tag (AE "Interpret Footage → Alpha").
    pub alpha_override: Option<AlphaMode>,
    /// AE "Interpret Footage → Invert Alpha": alpha becomes 1 − alpha (of
    /// the straight colours) in GPU frames.
    pub invert_alpha: bool,
    /// AE "Interpret Footage → Premultiplied – Matted With Color": the colour
    /// a premultiplied source was matted over (16-bit straight RGB), taken
    /// out in GPU frames; `None`: black.
    pub matte: Option<[u16; 3]>,
    /// Reduced-resolution preview: 1 = full size (0 counts as 1), 2 = half,
    /// 4 = quarter. GPU frames come out `ceil(size / downscale)`, each texel
    /// the mean of the pixels it covers; CPU frames stay full size. Check the
    /// delivered frame size.
    pub downscale: u8,
    /// GPU frames as small as they can be kept, for pictures that stay: 8 bits per
    /// channel as the file has them, without what is transparent around them
    /// ([`GpuFrame::part`]). The reader premultiplies [`AlphaMode::Straight`]
    /// texels. A frame that is scaled or whose alpha is changed comes as ever.
    pub compact: bool,
    /// A picture whose file has 32-bit floats comes as those, on the GPU as
    /// `Rgba32Float`: twice the memory, for projects of 32 bits per channel.
    /// Half floats end at 65504 and have 11 bits, which a depth in millimetres
    /// passes. Other files come as ever.
    pub full_floats: bool,
}

impl FrameRequest {
    /// Full-resolution, premultiplied frame `index`.
    pub fn new(index: i64) -> Self {
        FrameRequest {
            index,
            alpha_output: AlphaOutput::Premultiplied,
            alpha_override: None,
            invert_alpha: false,
            matte: None,
            downscale: 1,
            compact: false,
            full_floats: false,
        }
    }

    /// Same request delivering straight alpha.
    pub fn straight(mut self) -> Self {
        self.alpha_output = AlphaOutput::Straight;
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rgba8(pixels: &[[u8; 4]]) -> CpuFrame {
        CpuFrame {
            width: pixels.len() as u32,
            height: 1,
            format: PixelFormat::Rgba8,
            data: pixels.concat(),
            alpha: AlphaMode::Straight,
            color: ColorInfo::default(),
            pixel_aspect: PixelAspect::SQUARE,
        }
    }

    /// Every format, a picture as small as a pixel, one across it all, and none; colour
    /// under transparent pixels counts unless the alpha is straight.
    #[test]
    fn where_a_picture_has_anything() {
        let formats = [
            (PixelFormat::Rgba8, 3..4),
            (PixelFormat::Bgra8, 3..4),
            (PixelFormat::Rgba16, 6..8),
            (PixelFormat::Rgba16Float, 6..8),
            (PixelFormat::Rgba32Float, 12..16),
        ];
        for (format, alpha) in formats {
            let bytes = format.bytes_per_pixel() as usize;
            for [width, height] in [[37, 11], [300, 5], [1, 1], [16, 2]] {
                let none = CpuFrame {
                    width,
                    height,
                    format,
                    data: vec![0; (width * height) as usize * bytes],
                    ..rgba8(&[])
                };
                assert_eq!(none.ink(true), [0; 4]);
                assert_eq!(none.ink(false), [0; 4]);
                let (w, h) = (width - 1, height - 1);
                for spots in [
                    vec![[0, 0]],
                    vec![[w, h]],
                    vec![[w / 2, h / 2]],
                    vec![[w / 3, h], [w / 2, h / 2], [w - w / 4, h / 3]],
                    vec![[0, h], [w, 0]],
                ] {
                    let mut frame = none.clone();
                    let mut colored = none.clone();
                    for &[x, y] in &spots {
                        let at = (y * width + x) as usize * bytes;
                        frame.data[at + alpha.start] = 1;
                        colored.data[at] = 1;
                    }
                    let of = |i: usize| spots.iter().map(move |s| s[i]);
                    let want = [
                        of(0).min().unwrap(),
                        of(1).min().unwrap(),
                        of(0).max().unwrap() + 1,
                        of(1).max().unwrap() + 1,
                    ];
                    assert_eq!(frame.ink(true), want, "{format:?} {width}x{height}");
                    assert_eq!(frame.ink(false), want, "{format:?} {width}x{height}");
                    assert_eq!(colored.ink(false), want, "{format:?} {width}x{height}");
                    assert_eq!(colored.ink(true), [0; 4], "{format:?} {width}x{height}");
                }
            }
        }
    }

    #[test]
    fn alpha_guess() {
        // Color never exceeds alpha: premultiplied.
        assert_eq!(
            rgba8(&[[100, 50, 0, 128], [255, 255, 255, 255], [0, 0, 0, 0]]).guess_alpha(),
            Some(AlphaMode::Premultiplied)
        );
        // Color brighter than alpha: straight.
        assert_eq!(
            rgba8(&[[100, 50, 0, 128], [200, 10, 10, 128]]).guess_alpha(),
            Some(AlphaMode::Straight)
        );
        // Color under zero alpha: straight.
        assert_eq!(
            rgba8(&[[9, 0, 0, 0]]).guess_alpha(),
            Some(AlphaMode::Straight)
        );
        // Only fully opaque / transparent pixels: undecidable.
        assert_eq!(rgba8(&[[255, 0, 0, 255], [0, 0, 0, 0]]).guess_alpha(), None);
    }
}
