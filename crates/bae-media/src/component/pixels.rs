//! Read the decoder's native depth, plane order, packing and stride.
//! Borrow tightly packed planes. For padding or inverted strides, copy
//! only the active row (padding bytes may be uninitialized).
use super::ffi::{Api, Frame, Pixel, Plane};
use crate::{
    CpuFrame, FrameRequest, GpuFrame, MediaError, MediaGpu, Orientation, PixelFormat, VideoInfo,
    yuv::{YuvTransform, chroma_rows},
};
use std::borrow::Cow;
const BE: u64 = 1;
const RGB: u64 = 32;
const ALPHA: u64 = 128;
fn invalid() -> MediaError {
    MediaError::Unsupported("unsupported decoder pixel layout".into())
}

pub fn descriptor(api: &'static Api, format: i32) -> Result<&'static Pixel, MediaError> {
    // SAFETY: FFmpeg owns the immutable descriptor for the life of the library.
    let d = unsafe { (api.av_pix_fmt_desc_get)(format).as_ref() }.ok_or_else(invalid)?;
    if !(1..=4).contains(&d.count)
        || d.flags & (2 | 4 | 8 | 512) != 0
        || d.horizontal > 2
        || d.vertical > 1
    {
        return Err(invalid());
    }
    for c in &d.planes[..d.count as usize] {
        if !(0..4).contains(&c.index)
            || !(1..=16).contains(&c.step)
            || !(8..=16).contains(&c.bits)
            || c.shift < 0
            || c.shift > 16 - c.bits
            || c.offset < 0
            || c.offset + (c.bits + c.shift + 7) / 8 > c.step
        {
            return Err(invalid());
        }
    }
    Ok(d)
}

struct Data<'a> {
    bytes: Cow<'a, [u8]>,
    stride: usize,
}
impl<'a> Data<'a> {
    fn from_frame(
        api: &Api,
        f: &'a Frame,
        index: usize,
        width_bytes: usize,
        h: usize,
    ) -> Result<Self, MediaError> {
        let pitch = f.stride[index] as isize;
        let base = f.data[index];
        if base.is_null() || pitch.unsigned_abs() < width_bytes || h == 0 || width_bytes == 0 {
            return Err(invalid());
        }
        // SAFETY: both the plane and its AVBufferRef are retained by this
        // frame. Check the complete span, including a possible negative pitch,
        // before deriving any slices. The owner cannot advance the decoder.
        unsafe {
            let buf = (api.av_frame_get_plane_buffer)(f, index as i32)
                .as_ref()
                .ok_or_else(invalid)?;
            let last = base
                .addr()
                .checked_add_signed(pitch * (h - 1) as isize)
                .ok_or_else(invalid)?;
            let end = buf.data.addr().checked_add(buf.size).ok_or_else(invalid)?;
            if base.addr().min(last) < buf.data.addr()
                || base
                    .addr()
                    .max(last)
                    .checked_add(width_bytes)
                    .is_none_or(|v| v > end)
            {
                return Err(invalid());
            }
            let bytes = if pitch == width_bytes as isize {
                Cow::Borrowed(std::slice::from_raw_parts(base, width_bytes * h))
            } else {
                let mut data = Vec::new();
                data.try_reserve_exact(width_bytes * h)
                    .map_err(|_| invalid())?;
                for y in 0..h {
                    data.extend_from_slice(std::slice::from_raw_parts(
                        base.offset(pitch * y as isize),
                        width_bytes,
                    ))
                }
                Cow::Owned(data)
            };
            Ok(Self {
                bytes,
                stride: width_bytes,
            })
        }
    }
    fn sample(&self, c: Plane, x: usize, y: usize, be: bool) -> f32 {
        let i = y * self.stride + x * c.step as usize + c.offset as usize;
        let v = if c.bits + c.shift <= 8 {
            self.bytes[i] as u16
        } else {
            let pair = [self.bytes[i], self.bytes[i + 1]];
            if be {
                u16::from_be_bytes(pair)
            } else {
                u16::from_le_bytes(pair)
            }
        };
        ((u32::from(v) >> c.shift) & ((1u32 << c.bits) - 1)) as f32
    }
}

pub(super) struct Picture<'a> {
    video: &'a VideoInfo,
    orientation: Orientation,
    desc: &'static Pixel,
    planes: Vec<Data<'a>>,
    sub: [u32; 2],
}
impl<'a> Picture<'a> {
    pub fn new(
        api: &'static Api,
        f: &'a Frame,
        video: &'a VideoInfo,
        orientation: Orientation,
    ) -> Result<Self, MediaError> {
        if (f.width, f.height) != (video.width as i32, video.height as i32) {
            return Err(invalid());
        }
        let d = descriptor(api, f.format)?;
        let sub = [1 << d.horizontal, 1 << d.vertical];
        let mut sizes = [(0, 0); 4];
        for (i, c) in d.planes[..d.count as usize].iter().enumerate() {
            let (w, h) = if matches!(i, 1 | 2) && d.flags & RGB == 0 {
                (video.width.div_ceil(sub[0]), video.height.div_ceil(sub[1]))
            } else {
                (video.width, video.height)
            };
            let size = &mut sizes[c.index as usize];
            size.0 = size.0.max(w as usize * c.step as usize);
            size.1 = size.1.max(h as usize);
        }
        let mut planes = Vec::new();
        for (index, (width, h)) in sizes
            .into_iter()
            .enumerate()
            .take_while(|(_, (_, h))| *h != 0)
        {
            planes.push(Data::from_frame(api, f, index, width, h)?);
        }
        if d.planes[..d.count as usize]
            .iter()
            .any(|p| p.index as usize >= planes.len())
        {
            return Err(invalid());
        }
        Ok(Self {
            video,
            orientation,
            desc: d,
            sub,
            planes,
        })
    }
    pub fn gpu(&self, request: &FrameRequest, gpu: &MediaGpu) -> Result<GpuFrame, MediaError> {
        let d = self.desc;
        let [y, u, v, _] = d.planes;
        let bytes = if y.bits > 8 { 2 } else { 1 };
        if d.count == 3
            && d.flags & (BE | RGB | ALPHA) == 0
            && y.index == 0
            && y.step == bytes
            && u.index == 1
            && u.bits == y.bits
            && v.bits == y.bits
            && u.shift == y.shift
            && v.shift == y.shift
            && u.offset == 0
            && ((v.index == 2 && u.step == bytes && v.step == bytes && v.offset == 0)
                || (v.index == 1 && u.step == bytes * 2 && v.step == u.step && v.offset == bytes))
        {
            let views = self
                .planes
                .iter()
                .map(|p| (p.bytes.as_ref(), p.stride as u32))
                .collect::<Vec<_>>();
            return gpu.upload_planes(
                &views,
                self.video,
                y.bits as u8,
                y.shift as u8,
                self.sub,
                self.orientation,
                request,
            );
        }
        gpu.upload(&self.cpu()?, request)
    }
    pub fn cpu(&self) -> Result<CpuFrame, MediaError> {
        let d = self.desc;
        let v = self.video;
        let bits = d.planes[0].bits as u8;
        let deep = bits > 8;
        let format = if deep {
            PixelFormat::Rgba16
        } else {
            PixelFormat::Rgba8
        };
        let step = format.bytes_per_pixel() as usize;
        let width = v.width as usize;
        let height = v.height as usize;
        let mut data = vec![0; width * height * step];
        let transform = YuvTransform::new(&v.color, bits, v.width, v.height);
        let read = |i: usize, x: usize, y: usize| {
            let c = d.planes[i];
            self.planes[c.index as usize].sample(c, x, y, d.flags & BE != 0)
        };
        let unit =
            |i: usize, x: usize, y: usize| read(i, x, y) / ((1u32 << d.planes[i].bits) - 1) as f32;
        let cw = width.div_ceil(self.sub[0] as usize);
        let ch = v.height.div_ceil(self.sub[1]);
        for y in 0..height {
            let (a, b, wa) = if self.sub[1] == 2 {
                chroma_rows(y as u32, ch)
            } else {
                (y as u32, y as u32, 1.)
            };
            for x in 0..width {
                let color = if d.flags & RGB != 0 {
                    [0, 1, 2].map(|i| unit(i, x, y))
                } else if d.count < 3 {
                    [unit(0, x, y); 3]
                } else {
                    let chroma = |i| {
                        let cell = x / self.sub[0] as usize;
                        let at = |col| {
                            read(i, col, a as usize) * wa + read(i, col, b as usize) * (1. - wa)
                        };
                        let offset = x % self.sub[0] as usize;
                        if offset != 0 {
                            let f = offset as f32 / self.sub[0] as f32;
                            at(cell) * (1. - f) + at((cell + 1).min(cw - 1)) * f
                        } else {
                            at(cell)
                        }
                    };
                    transform.rgb(read(0, x, y), chroma(1), chroma(2))
                };
                let alpha = if d.flags & ALPHA != 0 {
                    unit(d.count as usize - 1, x, y)
                } else {
                    1.
                };
                let offset = (y * width + x) * step;
                for (i, c) in [color[0], color[1], color[2], alpha].iter().enumerate() {
                    if deep {
                        data[offset + i * 2..offset + i * 2 + 2]
                            .copy_from_slice(&((c * 65535.).round() as u16).to_ne_bytes())
                    } else {
                        data[offset + i] = (c * 255.).round() as u8
                    }
                }
            }
        }
        let mut color = v.color.clone();
        color.matrix = crate::MatrixCoefficients::Identity;
        color.range = crate::ColorRange::Full;
        Ok(self.orientation.frame(CpuFrame {
            width: v.width,
            height: v.height,
            format,
            data,
            alpha: v.alpha,
            color,
            pixel_aspect: v.pixel_aspect,
        }))
    }
}
