//! Pictures as small as they can be kept ([`FrameRequest::compact`]).
//!
//! A still stays on the GPU for as long as its layer shows. In the working format
//! a 4K picture takes 63 MiB, although most have 8 bits per channel and many are
//! empty but for a small part. Kept are the pixels as the file has them, four
//! bytes each, and only those around which everything is transparent.

use crate::frame::{AlphaOutput, CpuFrame, FrameRequest, PixelFormat};
use crate::meta::{AlphaMode, SampleType, VideoInfo};

/// Transparent pixels that stay around what shows: a texture ends in its outermost ones.
const MARGIN: u32 = 1;

/// Where the texture of a [`GpuFrame`](crate::GpuFrame) is in its picture, all of
/// which besides is transparent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Part {
    /// The pixel of the picture its first texel is.
    pub origin: [u32; 2],
    /// Size of the picture.
    pub picture: [u32; 2],
}

/// A decoded frame ready for the GPU: a picture cut to what shows of it, or as it was.
#[derive(Clone, Debug)]
pub(crate) struct Compact {
    /// The pixels that are left.
    pub frame: CpuFrame,
    /// `None`: all of them, uploaded as ever ([`crate::MediaGpu::upload`]).
    pub part: Option<Part>,
    /// Where the picture has anything ([`crate::GpuFrame::ink`]).
    pub ink: Option<[u32; 4]>,
    /// They are uploaded as they are. [`CpuFrame::alpha`] is that of the texture:
    /// straight where some are neither opaque nor transparent, as 8 bits have no
    /// room for the product.
    pub as_stored: bool,
}

/// Whether a picture with this `alpha` is as `request` wants it, but for the product
/// with alpha.
fn as_asked(request: &FrameRequest, alpha: AlphaMode) -> bool {
    let opaque = matches!(alpha, AlphaMode::Opaque | AlphaMode::Ignore);
    let recolored = request.invert_alpha
        || request.matte.is_some() && alpha == AlphaMode::Premultiplied
        || request.alpha_output != AlphaOutput::Premultiplied;
    request.compact && request.downscale <= 1 && (opaque || !recolored)
}

/// Bytes a pixel of a decoded frame takes on the GPU. How much of a compact one is
/// left is known once it is decoded.
pub(crate) fn pixel_bytes(video: &VideoInfo, request: &FrameRequest) -> u64 {
    let alpha = request.alpha_override.unwrap_or(video.alpha);
    let small = video.sample_type == SampleType::UInt && video.bit_depth <= 8;
    match small && as_asked(request, alpha) {
        true => 4,
        false if full_floats(video, request) => 16,
        false => 8,
    }
}

/// Whether `video` is delivered as 32-bit floats ([`FrameRequest::full_floats`]).
pub(crate) fn full_floats(video: &VideoInfo, request: &FrameRequest) -> bool {
    request.full_floats && video.sample_type == SampleType::Float && video.bit_depth == 32
}

impl Compact {
    /// `frame` for `request`, or as it was where that has nothing to save: more than
    /// 8 bits per channel as far as the edges, or changed by the request to more than
    /// 8 bits can hold.
    pub fn of(frame: CpuFrame, request: &FrameRequest) -> Self {
        Self::made(frame, request, true)
    }

    /// `stays`: one of 8 bits per channel is uploaded as it is.
    fn made(mut frame: CpuFrame, request: &FrameRequest, stays: bool) -> Self {
        let alpha = request.alpha_override.unwrap_or(frame.alpha);
        let opaque = matches!(alpha, AlphaMode::Opaque | AlphaMode::Ignore);
        let ink = crate::gpu::ink_of(&frame, request);
        let as_it_was = |frame| Self {
            frame,
            part: None,
            ink,
            as_stored: false,
        };
        if !as_asked(request, alpha) || frame.data.len() != frame.expected_len() {
            return as_it_was(frame);
        }
        let picture = [frame.width, frame.height];
        let eight = matches!(frame.format, PixelFormat::Rgba8 | PixelFormat::Bgra8);
        let as_stored = stays && eight;
        if opaque {
            if !as_stored {
                return as_it_was(frame);
            }
            for pixel in frame.data.as_chunks_mut::<4>().0 {
                pixel[3] = u8::MAX;
            }
            frame.alpha = AlphaMode::Opaque;
            let origin = [0, 0];
            return Self {
                frame,
                part: Some(Part { origin, picture }),
                ink,
                as_stored,
            };
        }
        let straight = alpha == AlphaMode::Straight;
        let origin = ink.map_or([0, 0], |ink| cut(&mut frame, ink));
        if as_stored {
            frame.alpha = match straight && !premultiply_hard(&mut frame.data) {
                true => AlphaMode::Straight,
                false => AlphaMode::Premultiplied,
            };
        } else if [frame.width, frame.height] == picture {
            return as_it_was(frame);
        }
        Self {
            frame,
            part: Some(Part { origin, picture }),
            ink,
            as_stored,
        }
    }

    /// A picture of which only a part was decoded
    /// ([`MediaSource::decode_part`](crate::MediaSource::decode_part)), cut like [`Self::of`]
    /// does. It becomes half floats whatever its bits are.
    pub fn of_part(frame: CpuFrame, part: Part, request: &FrameRequest) -> Self {
        let alpha = request.alpha_override.unwrap_or(frame.alpha);
        let opaque = matches!(alpha, AlphaMode::Opaque | AlphaMode::Ignore);
        if opaque || !as_asked(request, alpha) {
            // Then there is something everywhere.
            return Self::made(part.filled(frame), request, false);
        }
        let mut own = Self::made(frame, request, false);
        let [x, y] = part.origin;
        own.ink = own.ink.map(|ink| match ink {
            [0, 0, 0, 0] => ink,
            [left, top, right, bottom] => [left + x, top + y, right + x, bottom + y],
        });
        let [left, top] = own.part.map_or([0, 0], |own| own.origin);
        let origin = [left + x, top + y];
        let picture = part.picture;
        if own.part.is_some() || [own.frame.width, own.frame.height] != picture {
            own.part = Some(Part { origin, picture });
        }
        own
    }
}

impl Part {
    /// The whole picture, of which `frame` is this part.
    fn filled(self, frame: CpuFrame) -> CpuFrame {
        if [frame.width, frame.height] == self.picture {
            return frame;
        }
        let mut whole = CpuFrame {
            width: self.picture[0],
            height: self.picture[1],
            data: Vec::new(),
            color: frame.color.clone(),
            ..frame
        };
        whole.data = vec![0; whole.expected_len()];
        let pixel = frame.format.bytes_per_pixel() as usize;
        let [x, y] = self.origin.map(|v| v as usize);
        let rows = whole.data.chunks_exact_mut(whole.width as usize * pixel);
        let own = frame.data.chunks_exact(frame.width as usize * pixel);
        for (row, own) in rows.skip(y).zip(own) {
            row[x * pixel..][..own.len()].copy_from_slice(own);
        }
        whole
    }
}

/// Premultiplies 8-bit pixels that are all either opaque or transparent. `false`:
/// some are neither, and all are as they were.
fn premultiply_hard(data: &mut [u8]) -> bool {
    let pixels = data.as_chunks_mut::<4>().0;
    // (0 and 255 are the two that this makes 0 and 1.)
    let soft = |run: &[[u8; 4]]| {
        run.iter()
            .fold(false, |any, p| any | (p[3].wrapping_add(1) > 1))
    };
    if pixels.chunks(4096).any(soft) {
        return false;
    }
    for pixel in pixels {
        let shows = u32::from(pixel[3] / u8::MAX) * u32::MAX;
        *pixel = (u32::from_ne_bytes(*pixel) & shows).to_ne_bytes();
    }
    true
}

/// Cuts off what is transparent around `frame`, outside of `ink`; the pixel that is its
/// first now.
fn cut(frame: &mut CpuFrame, ink: [u32; 4]) -> [u32; 2] {
    let [left, top, right, bottom] = match ink {
        // Nowhere: one pixel.
        [0, 0, 0, 0] => [0, 0, 1, 1],
        [left, top, right, bottom] => [
            left.saturating_sub(MARGIN),
            top.saturating_sub(MARGIN),
            (right + MARGIN).min(frame.width),
            (bottom + MARGIN).min(frame.height),
        ],
    };
    let [w, h] = [right - left, bottom - top];
    // A strip is not worth it.
    let area = |w: u32, h: u32| u64::from(w) * u64::from(h);
    if area(w, h) * 16 > area(frame.width, frame.height) * 15 {
        return [0, 0];
    }
    let pixel = frame.format.bytes_per_pixel() as usize;
    let [from, to] = [left, right].map(|x| x as usize * pixel);
    let rows = frame.data.chunks_exact(frame.width as usize * pixel);
    let mut data = Vec::with_capacity((to - from) * h as usize);
    for row in rows.skip(top as usize).take(h as usize) {
        data.extend_from_slice(&row[from..to]);
    }
    frame.data = data;
    [frame.width, frame.height] = [w, h];
    [left, top]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ColorInfo, PixelAspect};

    fn picture(size: [u32; 2], format: PixelFormat, alpha: AlphaMode) -> CpuFrame {
        let mut frame = CpuFrame {
            width: size[0],
            height: size[1],
            format,
            data: Vec::new(),
            alpha,
            color: ColorInfo::srgb(),
            pixel_aspect: PixelAspect::SQUARE,
        };
        frame.data = vec![0; frame.expected_len()];
        frame
    }

    fn set(frame: &mut CpuFrame, [x, y]: [usize; 2], pixel: &[u8]) {
        let at = (y * frame.width as usize + x) * pixel.len();
        frame.data[at..at + pixel.len()].copy_from_slice(pixel);
    }

    fn request() -> FrameRequest {
        FrameRequest {
            compact: true,
            ..FrameRequest::new(0)
        }
    }

    /// A picture of which only a part was decoded is what the whole picture is.
    #[test]
    fn a_part_is_as_good_as_the_picture() {
        let formats = [
            PixelFormat::Rgba8,
            PixelFormat::Rgba16,
            PixelFormat::Rgba32Float,
        ];
        for format in formats {
            let pixel = format.bytes_per_pixel() as usize;
            for places in [&[[40, 30], [60, 41]][..], &[[0, 0], [9, 5]], &[]] {
                let mut whole = picture([200, 100], format, AlphaMode::Straight);
                places
                    .iter()
                    .for_each(|at| set(&mut whole, *at, &vec![63; pixel]));
                // As far as it goes, but for a pixel more to each side.
                let part = Part {
                    origin: if places.is_empty() || places[0] == [0, 0] {
                        [0, 0]
                    } else {
                        [35, 20]
                    },
                    picture: [200, 100],
                };
                let mut frame = picture([70, 60], format, AlphaMode::Straight);
                let [x, y] = part.origin.map(|v| v as usize);
                places
                    .iter()
                    .for_each(|at| set(&mut frame, [at[0] - x, at[1] - y], &vec![63; pixel]));
                assert_eq!(part.filled(frame.clone()), whole);
                let ignored = FrameRequest {
                    alpha_override: Some(AlphaMode::Ignore),
                    ..request()
                };
                for request in [request(), FrameRequest::new(0), ignored] {
                    let of_part = Compact::of_part(frame.clone(), part, &request);
                    let of_whole = Compact::made(whole.clone(), &request, false);
                    let all = |c: &Compact| match c.part {
                        Some(part) => part.filled(c.frame.clone()),
                        None => c.frame.clone(),
                    };
                    assert_eq!(all(&of_part), all(&of_whole), "{format:?} {places:?}");
                    assert_eq!(of_part.ink, of_whole.ink);
                    assert!(!of_part.as_stored && !of_whole.as_stored);
                }
            }
        }
    }

    #[test]
    fn what_is_empty_around_a_picture_is_cut_off() {
        let formats: [(PixelFormat, &[u8], &[u8]); 4] = [
            (PixelFormat::Rgba8, &[0, 0, 0, 1], &[0, 9, 0, 0]),
            (
                PixelFormat::Rgba16,
                &[0, 0, 0, 0, 0, 0, 1, 1],
                &[0, 0, 0, 0, 9, 9, 0, 0],
            ),
            (
                PixelFormat::Rgba16Float,
                &[0, 0, 0, 0, 0, 0, 1, 1],
                &[0, 0, 0, 0, 9, 9, 0, 0],
            ),
            (
                PixelFormat::Rgba32Float,
                &[0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1],
                &[0, 0, 0, 0, 1, 1, 1, 1, 0, 0, 0, 0, 0, 0, 0, 0],
            ),
        ];
        // Far apart, at the ends of runs, in the corners.
        let places: [&[[usize; 2]]; 4] = [
            &[[300, 40], [700, 60]],
            &[[256, 9], [255, 80], [511, 30], [512, 31]],
            &[[0, 0], [90, 20]],
            &[[999, 99], [600, 50]],
        ];
        for (format, seen, colour) in formats {
            let pixel = seen.len();
            for places in places {
                for alpha in [AlphaMode::Straight, AlphaMode::Premultiplied] {
                    let mut frame = picture([1000, 100], format, alpha);
                    places.iter().for_each(|at| set(&mut frame, *at, seen));
                    // Colour without alpha: light that is added, or nothing.
                    set(&mut frame, [950, 1], colour);
                    let added = [[950, 1]];
                    let shows = match alpha {
                        AlphaMode::Premultiplied => [places, &added].concat(),
                        _ => places.to_vec(),
                    };
                    let least = |i: usize| shows.iter().map(|p| p[i]).min().unwrap();
                    let most = |i: usize| shows.iter().map(|p| p[i]).max().unwrap() + 1;
                    let from = [least(0), least(1)].map(|v| v.saturating_sub(1));
                    let to = [(most(0) + 1).min(1000), (most(1) + 1).min(100)];
                    let whole = frame.clone();
                    let cut = Compact::of(frame, &request());
                    let Some(part) = cut.part else {
                        assert!(pixel > 4);
                        assert!((to[0] - from[0]) * (to[1] - from[1]) * 16 > 100_000 * 15);
                        continue;
                    };
                    let frame = cut.frame;
                    let size = [frame.width, frame.height].map(|v| v as usize);
                    assert_eq!(part.picture, [1000, 100]);
                    if size == [1000, 100] {
                        // A strip less.
                        assert!((to[0] - from[0]) * (to[1] - from[1]) * 16 > 100_000 * 15);
                        continue;
                    }
                    assert_eq!(part.origin, from.map(|v| v as u32), "{format:?} {alpha:?}");
                    assert_eq!(size, [to[0] - from[0], to[1] - from[1]]);
                    for [x, y] in &shows {
                        let (cx, cy) = ((x - from[0]) as u32, (y - from[1]) as u32);
                        if frame.alpha != AlphaMode::Premultiplied || alpha == frame.alpha {
                            assert_eq!(frame.pixel(cx, cy), whole.pixel(*x as u32, *y as u32));
                        }
                    }
                }
            }
        }
        let nothing = picture([50, 40], PixelFormat::Rgba8, AlphaMode::Straight);
        let cut = Compact::of(nothing, &request());
        assert_eq!((cut.frame.width, cut.frame.height), (1, 1));
    }

    #[test]
    fn eight_bits_stay_eight_bits() {
        let of = |alpha, pixels: [[u8; 4]; 2], request: FrameRequest| {
            let mut frame = picture([2, 1], PixelFormat::Rgba8, alpha);
            frame.data = pixels.concat();
            let c = Compact::of(frame, &request);
            assert_eq!(c.as_stored, c.part.is_some());
            c.as_stored.then_some((c.frame.alpha, c.frame.data))
        };
        let hard = [[9, 8, 7, 0], [6, 5, 4, 255]];
        let soft = [[9, 8, 7, 254], [6, 5, 4, 1]];
        // Of opaque and transparent pixels the product is known.
        assert_eq!(
            of(AlphaMode::Straight, hard, request()).unwrap(),
            (AlphaMode::Premultiplied, vec![0, 0, 0, 0, 6, 5, 4, 255])
        );
        // Colour without alpha is light that is added.
        assert_eq!(
            of(AlphaMode::Premultiplied, hard, request()).unwrap(),
            (AlphaMode::Premultiplied, hard.concat())
        );
        assert_eq!(
            of(AlphaMode::Straight, soft, request()).unwrap(),
            (AlphaMode::Straight, soft.concat())
        );
        assert_eq!(
            of(AlphaMode::Premultiplied, soft, request()).unwrap(),
            (AlphaMode::Premultiplied, soft.concat())
        );
        let ignored = FrameRequest {
            alpha_override: Some(AlphaMode::Ignore),
            ..request()
        };
        assert_eq!(
            of(AlphaMode::Straight, soft, ignored).unwrap(),
            (AlphaMode::Opaque, vec![9, 8, 7, 255, 6, 5, 4, 255])
        );
        // These have no room in 8 bits.
        let inverted = FrameRequest {
            invert_alpha: true,
            ..request()
        };
        let matte = FrameRequest {
            matte: Some([65535; 3]),
            ..request()
        };
        let half = FrameRequest {
            downscale: 2,
            ..request()
        };
        assert!(of(AlphaMode::Straight, soft, inverted).is_none());
        assert!(of(AlphaMode::Premultiplied, soft, matte).is_none());
        assert!(of(AlphaMode::Straight, soft, half).is_none());
        assert!(of(AlphaMode::Straight, soft, FrameRequest::new(0)).is_none());
    }
}
