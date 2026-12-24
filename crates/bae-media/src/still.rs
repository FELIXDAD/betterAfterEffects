//! Still-image formats: PNG (`png`), JPEG (`zune-jpeg`), WebP (`image`'s
//! `image-webp`), TIFF (`tiff`), Radiance HDR, DPX and OpenEXR (`exr`), all pure Rust.
//!
//! Opening reads only the header (size, bit depth, color tags, alpha,
//! timecode); pixels are decoded on each [`MediaSource::decode_cpu`] call into
//! RGBA ([`PixelFormat::Rgba8`] / [`PixelFormat::Rgba16`] for integer samples;
//! [`PixelFormat::Rgba16Float`] for EXR). Callers cache decoded frames with
//! [`FrameCache`](crate::FrameCache).

use std::collections::VecDeque;
use std::fs::File;
use std::io::BufReader;
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use half::f16;
use parking_lot::Mutex;

mod dpx;
pub(crate) mod finite;
mod hdr;
mod openexr;

pub use dpx::DpxFormat;
pub use hdr::HdrFormat;

use crate::compact::Compact;
use crate::frame::{CpuFrame, FrameRequest, PixelFormat};
use crate::meta::{
    AlphaMode, Chromaticities, ColorInfo, ColorPrimaries, MatrixCoefficients, MediaInfo, MediaKind,
    PixelAspect, SampleType, TransferFunction, VideoInfo,
};
use crate::source::{MediaError, MediaFormat, MediaSource};
use crate::time::Timecode;

/// Which decoder a [`StillSource`] uses.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum StillCodec {
    Png,
    Jpeg,
    WebP,
    Tiff,
    Dpx(dpx::Image),
    Exr,
    Hdr,
}

/// A single image file.
struct StillSource {
    info: MediaInfo,
    codec: StillCodec,
}

impl StillSource {
    fn new(path: &Path, format: &str, codec: StillCodec, video: VideoInfo) -> Self {
        StillSource {
            info: MediaInfo {
                path: path.to_owned(),
                kind: MediaKind::Still,
                format: format.to_owned(),
                video: Some(video),
                audio: Vec::new(),
                timecode: None,
                sequence: None,
            },
            codec,
        }
    }

    fn video(&self) -> &VideoInfo {
        self.info
            .video
            .as_ref()
            .expect("stills always have a picture")
    }
}

impl MediaSource for StillSource {
    fn info(&self) -> &MediaInfo {
        &self.info
    }

    fn decode_cpu(&mut self, _: &FrameRequest) -> Result<CpuFrame, MediaError> {
        // Every frame index shows the same picture.
        let path = &self.info.path;
        let video = self.video();
        let (width, height, format, data) = match self.codec {
            StillCodec::Png => decode_png(path)?,
            StillCodec::Jpeg => return decode_jpeg(path),
            StillCodec::WebP => decode_webp(path)?,
            StillCodec::Tiff => decode_tiff(path)?,
            StillCodec::Dpx(image) => image.decode(path, video)?,
            StillCodec::Hdr => hdr::decode(path)?,
            StillCodec::Exr => {
                return decode_exr(path);
            }
        };
        Ok(CpuFrame {
            width,
            height,
            format,
            data,
            alpha: video.alpha,
            color: video.color.clone(),
            pixel_aspect: video.pixel_aspect,
        })
    }

    fn decode_picture(&mut self) -> Option<Result<CpuFrame, MediaError>> {
        let exr = matches!(self.codec, StillCodec::Exr);
        (!exr).then(|| self.decode_cpu(&FrameRequest::new(0)))
    }

    fn decode_gpu(
        &mut self,
        request: &FrameRequest,
        gpu: &crate::MediaGpu,
    ) -> Result<crate::GpuFrame, MediaError> {
        if matches!(self.codec, StillCodec::Exr) {
            decode_exr_gpu(&self.info.path, request, gpu, true)
        } else {
            gpu.upload_compact(&Compact::of(self.decode_cpu(request)?, request), request)
        }
    }

    fn sync_frames(&mut self) -> Option<Vec<i64>> {
        Some(vec![0])
    }
}

pub(crate) type Decoded = (u32, u32, PixelFormat, Vec<u8>);

fn open_file(path: &Path) -> Result<BufReader<File>, MediaError> {
    File::open(path)
        .map(BufReader::new)
        .map_err(|e| MediaError::io(path, e))
}

/// Reject implausible headers before a decoder allocates a full plane.
/// Allow panoramas as well as square images up to 16K on each side.
pub(crate) fn check_dimensions(path: &Path, width: u64, height: u64) -> Result<(), MediaError> {
    if width == 0 || height == 0 || width.max(height) > 65536 || width * height > 16384 * 16384 {
        return Err(MediaError::decode(
            path,
            format!("invalid or oversized image: {width} x {height}"),
        ));
    }
    Ok(())
}

fn still_video(
    width: u32,
    height: u32,
    bit_depth: u8,
    sample_type: SampleType,
    codec: &str,
) -> VideoInfo {
    VideoInfo {
        width,
        height,
        pixel_aspect: PixelAspect::SQUARE,
        frame_rate: None,
        frame_count: None,
        bit_depth,
        sample_type,
        color: ColorInfo::default(),
        alpha: AlphaMode::Opaque,
        alpha_unlabeled: false,
        matte: [0; 3],
        codec: codec.to_owned(),
    }
}

/// No label means the importer decides how to interpret the alpha channel.
/// Until then, expose the stored samples as straight, as AE does.
fn set_still_alpha(video: &mut VideoInfo, label: Option<AlphaMode>) {
    video.alpha_unlabeled = label.is_none();
    video.alpha = label.unwrap_or(AlphaMode::Straight);
}

// ---- PNG -------------------------------------------------------------------

/// PNG (8 and 16 bit, palette, gray, alpha; color tags from `cICP`, `sRGB`,
/// `iCCP`, `gAMA`, `cHRM`). APNG files show their first frame.
#[derive(Debug, Default, Clone, Copy)]
pub struct PngFormat;

impl MediaFormat for PngFormat {
    fn id(&self) -> &str {
        "png"
    }

    fn extensions(&self) -> &[&str] {
        &["png"]
    }

    fn sniff(&self, header: &[u8]) -> bool {
        header.starts_with(b"\x89PNG\r\n\x1a\n")
    }

    fn is_image(&self) -> bool {
        true
    }

    fn open(&self, path: &Path) -> Result<Box<dyn MediaSource>, MediaError> {
        let reader = png::Decoder::new(open_file(path)?)
            .read_info()
            .map_err(|e| MediaError::decode(path, e))?;
        let info = reader.info();
        check_dimensions(path, info.width.into(), info.height.into())?;
        let has_alpha = matches!(
            info.color_type,
            png::ColorType::Rgba | png::ColorType::GrayscaleAlpha
        ) || info.trns.is_some();
        let mut video = still_video(
            info.width,
            info.height,
            info.bit_depth as u8,
            SampleType::UInt,
            "png",
        );
        video.alpha = if has_alpha {
            AlphaMode::Straight
        } else {
            AlphaMode::Opaque
        };
        video.color = png_color(info);
        if let Some(dims) = info.pixel_dims {
            // Pixels per unit: fewer per unit horizontally = wider pixels.
            video.pixel_aspect = PixelAspect::new(dims.yppu, dims.xppu);
        }
        Ok(Box::new(StillSource::new(
            path,
            "png",
            StillCodec::Png,
            video,
        )))
    }
}

fn png_color(info: &png::Info<'_>) -> ColorInfo {
    if let Some(cicp) = info.coding_independent_code_points {
        let mut color = ColorInfo::from_cicp(
            cicp.color_primaries,
            cicp.transfer_function,
            cicp.matrix_coefficients,
            cicp.is_video_full_range_image,
        );
        color.matrix = MatrixCoefficients::Identity;
        return color;
    }
    let mut color = ColorInfo {
        matrix: MatrixCoefficients::Identity,
        ..ColorInfo::default()
    };
    if info.srgb.is_some() {
        color.primaries = ColorPrimaries::Bt709;
        color.transfer = TransferFunction::Srgb;
    } else {
        if let Some(gamma) = info.gama_chunk.or(info.source_gamma) {
            // gAMA stores the encoding exponent (1/2.2 = 0.45455).
            let encode = gamma.into_value();
            if encode > 0.0 {
                let decode = 1.0 / encode;
                color.transfer = if (decode - 1.0).abs() < 0.01 {
                    TransferFunction::Linear
                } else {
                    TransferFunction::Gamma((decode * 1000.0).round() / 1000.0)
                };
            }
        }
        if let Some(c) = info.chrm_chunk.or(info.source_chromaticities) {
            let xy = |p: (png::ScaledFloat, png::ScaledFloat)| [p.0.into_value(), p.1.into_value()];
            color.primaries = ColorPrimaries::from_chromaticities(Chromaticities {
                red: xy(c.red),
                green: xy(c.green),
                blue: xy(c.blue),
                white: xy(c.white),
            });
        }
    }
    if let Some(icc) = &info.icc_profile {
        color.icc_profile = Some(Arc::from(&icc[..]));
    }
    color
}

fn decode_png(path: &Path) -> Result<Decoded, MediaError> {
    if let Some(written) = written(path) {
        return Ok(written);
    }
    decode_png_from(open_file(path)?, path)
}

/// A PNG that BAE wrote a moment ago, and its pixels.
#[expect(
    clippy::rc_buffer,
    reason = "a frame has its pixels in a Vec, and this is one"
)]
struct Written {
    source: u64,
    size: [u32; 2],
    pixels: Arc<Vec<u8>>,
    until: Instant,
}

/// The oldest first.
struct AllWritten {
    pictures: VecDeque<Written>,
    /// The thread is there that forgets them.
    forgetting: bool,
}

static WRITTEN: Mutex<AllWritten> = Mutex::new(AllWritten {
    pictures: VecDeque::new(),
    forgetting: false,
});

/// How long they are kept: a picture is on the screen long before.
const KEPT: Duration = Duration::from_secs(10);

/// How many bytes of them, at most: the older ones are decoded from their files then.
const MOST: usize = 512 << 20;

/// BAE just wrote the PNG at `path`, and `pixels` (straight RGBA) are what is in it: for some
/// seconds, whoever shows it gets them from here and does not decode the file.
pub fn just_written(path: &Path, size: [u32; 2], pixels: Arc<Vec<u8>>) {
    keep(Written {
        source: crate::cache::source_id_for(path),
        size,
        pixels,
        until: Instant::now() + KEPT,
    });
}

fn keep(written: Written) {
    let mut old = Vec::new();
    let mut all = WRITTEN.lock();
    all.pictures.push_back(written);
    let mut bytes: usize = all.pictures.iter().map(|w| w.pixels.len()).sum();
    while bytes > MOST
        && let Some(first) = all.pictures.pop_front()
    {
        bytes -= first.pixels.len();
        old.push(first);
    }
    if !std::mem::replace(&mut all.forgetting, true) {
        let thread = std::thread::Builder::new().name("forget pictures".into());
        if thread.spawn(forget).is_err() {
            old.extend(all.pictures.drain(..));
            all.forgetting = false;
        }
    }
    // (Giving memory back takes Windows a while.)
    drop(all);
    drop(old);
}

/// Forgets each when its time is over; ends with the last.
fn forget() {
    loop {
        let mut all = WRITTEN.lock();
        let now = Instant::now();
        let over = all.pictures.iter().take_while(|w| w.until <= now).count();
        let old: Vec<_> = all.pictures.drain(..over).collect();
        let next = all.pictures.front().map(|w| w.until);
        all.forgetting = next.is_some();
        drop(all);
        drop(old);
        let Some(next) = next else { return };
        std::thread::sleep(next.saturating_duration_since(Instant::now()));
    }
}

/// The pixels of the PNG at `path`, if it is as [`just_written`].
fn written(path: &Path) -> Option<Decoded> {
    // (Nearly always there are none, and the file is not looked at.)
    if WRITTEN.lock().pictures.is_empty() {
        return None;
    }
    let source = crate::cache::source_id_for(path);
    let (size, pixels) = {
        let all = WRITTEN.lock();
        let found = all.pictures.iter().find(|w| w.source == source)?;
        (found.size, found.pixels.clone())
    };
    let pixels = Arc::unwrap_or_clone(pixels);
    Some((size[0], size[1], PixelFormat::Rgba8, pixels))
}

/// Decodes one PNG (a file, or a QuickTime `png ` sample of `path`) to RGBA,
/// 8 or 16 bit.
pub(crate) fn decode_png_from(
    read: impl std::io::BufRead + std::io::Seek,
    path: &Path,
) -> Result<Decoded, MediaError> {
    let mut decoder = png::Decoder::new(read);
    // Palette → RGB, tRNS → alpha, 1/2/4-bit → 8-bit; 16-bit stays 16-bit.
    decoder.set_transformations(png::Transformations::EXPAND);
    let mut reader = decoder
        .read_info()
        .map_err(|e| MediaError::decode(path, e))?;
    check_dimensions(
        path,
        reader.info().width.into(),
        reader.info().height.into(),
    )?;
    let size = reader
        .output_buffer_size()
        .ok_or_else(|| MediaError::decode(path, "image too large"))?;
    let mut buf = vec![0; size];
    let out = reader
        .next_frame(&mut buf)
        .map_err(|e| MediaError::decode(path, e))?;
    buf.truncate(out.buffer_size());
    let channels = out.color_type.samples();
    let pixels = out.width as usize * out.height as usize;
    let (format, data) = match out.bit_depth {
        png::BitDepth::Sixteen => {
            // Big-endian samples → native-endian RGBA16.
            let mut data = Vec::with_capacity(pixels * 8);
            for px in buf.chunks_exact(channels * 2) {
                let s = |i: usize| u16::from_be_bytes([px[2 * i], px[2 * i + 1]]);
                let rgba = expand_to_rgba(channels, s, u16::MAX);
                for v in rgba {
                    data.extend_from_slice(&v.to_ne_bytes());
                }
            }
            (PixelFormat::Rgba16, data)
        }
        _ => {
            let data = if channels == 4 {
                buf
            } else {
                let mut data = Vec::with_capacity(pixels * 4);
                for px in buf.chunks_exact(channels) {
                    data.extend_from_slice(&expand_to_rgba(channels, |i| px[i], u8::MAX));
                }
                data
            };
            (PixelFormat::Rgba8, data)
        }
    };
    Ok((out.width, out.height, format, data))
}

/// Expands gray / gray+alpha / RGB / RGBA samples to RGBA.
fn expand_to_rgba<T: Copy>(channels: usize, sample: impl Fn(usize) -> T, opaque: T) -> [T; 4] {
    match channels {
        1 => {
            let v = sample(0);
            [v, v, v, opaque]
        }
        2 => {
            let v = sample(0);
            [v, v, v, sample(1)]
        }
        3 => [sample(0), sample(1), sample(2), opaque],
        _ => [sample(0), sample(1), sample(2), sample(3)],
    }
}

// ---- JPEG ------------------------------------------------------------------

/// Baseline and progressive JPEG (gray, YCbCr, CMYK), ICC profile.
#[derive(Debug, Default, Clone, Copy)]
pub struct JpegFormat;

impl MediaFormat for JpegFormat {
    fn id(&self) -> &str {
        "jpeg"
    }

    fn extensions(&self) -> &[&str] {
        &["jpg", "jpeg", "jpe", "jfif"]
    }

    fn sniff(&self, header: &[u8]) -> bool {
        header.starts_with(&[0xFF, 0xD8, 0xFF])
    }

    fn is_image(&self) -> bool {
        true
    }

    fn open(&self, path: &Path) -> Result<Box<dyn MediaSource>, MediaError> {
        let mut decoder = zune_jpeg::JpegDecoder::new(open_file(path)?);
        decoder
            .decode_headers()
            .map_err(|e| MediaError::decode(path, format!("{e:?}")))?;
        let info = decoder
            .info()
            .ok_or_else(|| MediaError::decode(path, "no JPEG header"))?;
        check_dimensions(path, info.width.into(), info.height.into())?;
        let video = jpeg_video(info, decoder.icc_profile());
        Ok(Box::new(StillSource::new(
            path,
            "jpeg",
            StillCodec::Jpeg,
            video,
        )))
    }
}

fn jpeg_video(info: zune_jpeg::ImageInfo, icc: Option<Vec<u8>>) -> VideoInfo {
    let mut video = still_video(
        u32::from(info.width),
        u32::from(info.height),
        8,
        SampleType::UInt,
        "jpeg",
    );
    video.color.matrix = MatrixCoefficients::Identity;
    video.color.icc_profile = icc.map(Arc::from);
    // JFIF density unit 0 means the densities are only an aspect ratio.
    if info.pixel_density == 0 && info.x_density > 0 && info.y_density > 0 {
        video.pixel_aspect = PixelAspect::new(u32::from(info.y_density), u32::from(info.x_density));
    }
    video
}

/// Read the frame and its own colour tags through a single handle.
pub(crate) fn decode_jpeg(path: &Path) -> Result<CpuFrame, MediaError> {
    decode_jpeg_from(path, open_file(path)?)
}

pub(crate) fn decode_jpeg_from(
    path: &Path,
    mut input: impl std::io::BufRead + std::io::Seek,
) -> Result<CpuFrame, MediaError> {
    use zune_jpeg::zune_core::colorspace::ColorSpace;
    use zune_jpeg::zune_core::options::DecoderOptions;

    let options = DecoderOptions::default()
        .jpeg_set_out_colorspace(ColorSpace::RGBA)
        .set_strict_mode(true)
        .set_max_width(1 << 16)
        .set_max_height(1 << 16);
    let mut decoder = zune_jpeg::JpegDecoder::new_with_options(&mut input, options);
    decoder
        .decode_headers()
        .map_err(|e| MediaError::decode(path, format!("{e:?}")))?;
    let info = decoder
        .info()
        .ok_or_else(|| MediaError::decode(path, "no JPEG header"))?;
    let (width, height) = (u32::from(info.width), u32::from(info.height));
    check_dimensions(path, width.into(), height.into())?;
    // zune can synthesize pixels from an empty scan even in strict mode.
    // Within the entropy stream a literal FF must be stuffed as FF 00.
    let video = jpeg_video(info, decoder.icc_profile());
    drop(decoder);
    let mut first = [0; 2];
    input
        .read_exact(&mut first)
        .map_err(|e| MediaError::io(path, e))?;
    if first[0] == 0xff && first[1] != 0 {
        return Err(MediaError::decode(path, "missing JPEG scan data"));
    }
    let pos = input
        .stream_position()
        .map_err(|e| MediaError::io(path, e))?;
    input
        .seek_relative(-(pos as i64))
        .map_err(|e| MediaError::io(path, e))?;
    let mut decoder = zune_jpeg::JpegDecoder::new_with_options(input, options);
    let data = decoder
        .decode()
        .map_err(|e| MediaError::decode(path, format!("{e:?}")))?;
    if data.len() != width as usize * height as usize * 4 {
        return Err(MediaError::decode(path, "unexpected JPEG output size"));
    }
    Ok(CpuFrame {
        width,
        height,
        format: PixelFormat::Rgba8,
        data,
        alpha: video.alpha,
        color: video.color,
        pixel_aspect: video.pixel_aspect,
    })
}

// ---- WebP ------------------------------------------------------------------

/// Lossy and lossless WebP with alpha (animated files show their first frame).
#[derive(Debug, Default, Clone, Copy)]
pub struct WebpFormat;

impl MediaFormat for WebpFormat {
    fn id(&self) -> &str {
        "webp"
    }

    fn extensions(&self) -> &[&str] {
        &["webp"]
    }

    fn sniff(&self, header: &[u8]) -> bool {
        header.len() >= 12 && &header[..4] == b"RIFF" && &header[8..12] == b"WEBP"
    }

    fn is_image(&self) -> bool {
        true
    }

    fn open(&self, path: &Path) -> Result<Box<dyn MediaSource>, MediaError> {
        use image::ImageDecoder as _;

        let mut decoder = image::codecs::webp::WebPDecoder::new(open_file(path)?)
            .map_err(|e| MediaError::decode(path, e))?;
        let (width, height) = decoder.dimensions();
        check_dimensions(path, width.into(), height.into())?;
        let mut video = still_video(width, height, 8, SampleType::UInt, "webp");
        video.alpha = if decoder.color_type().has_alpha() {
            AlphaMode::Straight
        } else {
            AlphaMode::Opaque
        };
        video.color.matrix = MatrixCoefficients::Identity;
        video.color.icc_profile = decoder.icc_profile().ok().flatten().map(Arc::from);
        Ok(Box::new(StillSource::new(
            path,
            "webp",
            StillCodec::WebP,
            video,
        )))
    }
}

fn decode_webp(path: &Path) -> Result<Decoded, MediaError> {
    use image::ImageDecoder as _;

    let decoder = image::codecs::webp::WebPDecoder::new(open_file(path)?)
        .map_err(|e| MediaError::decode(path, e))?;
    let (width, height) = decoder.dimensions();
    check_dimensions(path, width.into(), height.into())?;
    let channels = usize::from(decoder.color_type().channel_count());
    let mut buf = vec![0; decoder.total_bytes() as usize];
    decoder
        .read_image(&mut buf)
        .map_err(|e| MediaError::decode(path, e))?;
    let data = if channels == 4 {
        buf
    } else {
        let mut data = Vec::with_capacity(width as usize * height as usize * 4);
        for px in buf.chunks_exact(channels) {
            data.extend_from_slice(&expand_to_rgba(channels, |i| px[i], u8::MAX));
        }
        data
    };
    Ok((width, height, PixelFormat::Rgba8, data))
}

// ---- TIFF ------------------------------------------------------------------

/// Baseline TIFF (8 / 16-bit integer and 32-bit float, gray / RGB, with or
/// without alpha; uncompressed, LZW, Deflate, PackBits, JPEG); the first image
/// of multi-page files.
///
/// Alpha: an extra sample after gray or RGB is alpha. `ExtraSamples` says how:
/// associated (1) = premultiplied, unassociated (2) = straight. Tagged
/// unspecified (0, what AE's "TIFF Sequence with Alpha" writes over
/// premultiplied pixels) or not tagged, the alpha is unlabeled: straight, as
/// AE 26 reads it unless File ▸ Import asks (measured 2026-12-15: 0 and a
/// missing tag open AE's unlabeled-alpha dialog, 1 and 2 do not).
#[derive(Debug, Default, Clone, Copy)]
pub struct TiffFormat;

/// What the header of a TIFF says about its pixels.
struct TiffLayout {
    width: u32,
    height: u32,
    /// Samples per pixel (1 gray, 2 gray + alpha, 3 RGB, 4 RGBA).
    samples: usize,
    bits: u8,
    float: bool,
    /// None for an alpha channel without an association label.
    alpha: Option<AlphaMode>,
    /// The alpha sample is tagged "unspecified", which the `tiff` decoder
    /// drops; decoding works on a copy tagged "associated".
    unspecified_alpha: bool,
    icc: Option<Vec<u8>>,
}

fn tiff_layout<R: std::io::Read + std::io::Seek>(
    decoder: &mut tiff::decoder::Decoder<R>,
    path: &Path,
) -> Result<TiffLayout, MediaError> {
    use tiff::tags::Tag;

    let err = |e: tiff::TiffError| MediaError::decode(path, e);
    let (width, height) = decoder.dimensions().map_err(err)?;
    check_dimensions(path, width.into(), height.into())?;
    let photometric: u16 = decoder
        .find_tag_unsigned(Tag::PhotometricInterpretation)
        .map_err(err)?
        .unwrap_or(2);
    let samples: usize = decoder
        .find_tag_unsigned(Tag::SamplesPerPixel)
        .map_err(err)?
        .unwrap_or(1);
    let bits: u16 = decoder
        .find_tag_unsigned_vec::<u16>(Tag::BitsPerSample)
        .map_err(err)?
        .and_then(|v| v.first().copied())
        .unwrap_or(1);
    let float = decoder
        .find_tag_unsigned_vec::<u16>(Tag::SampleFormat)
        .map_err(err)?
        .is_some_and(|v| v.first() == Some(&3));
    let color_samples = match photometric {
        0 | 1 => 1, // WhiteIsZero, BlackIsZero
        2 => 3,     // RGB
        other => {
            return Err(MediaError::Unsupported(format!(
                "TIFF photometric interpretation {other} (CMYK, YCbCr, palette …)"
            )));
        }
    };
    if !(color_samples..=color_samples + 1).contains(&samples) {
        return Err(MediaError::Unsupported(format!(
            "TIFF with {samples} samples per pixel"
        )));
    }
    let extra = decoder
        .find_tag_unsigned_vec::<u16>(Tag::ExtraSamples)
        .map_err(err)?
        .and_then(|v| v.first().copied());
    let alpha = match extra {
        _ if samples == color_samples => Some(AlphaMode::Opaque),
        Some(1) => Some(AlphaMode::Premultiplied),
        Some(2) => Some(AlphaMode::Straight),
        _ => None,
    };
    let icc = decoder.get_tag_u8_vec(Tag::IccProfile).ok();
    Ok(TiffLayout {
        width,
        height,
        samples,
        bits: bits.min(32) as u8,
        float,
        alpha,
        unspecified_alpha: samples > color_samples && extra == Some(0),
        icc,
    })
}

/// Rewrites a single, inline `ExtraSamples` value of 0 (unspecified) to 1
/// (associated) in the first IFD of a classic TIFF held in memory. Returns
/// whether it did.
fn tag_unspecified_alpha_as_associated(bytes: &mut [u8]) -> bool {
    let big_endian = match bytes.get(..2) {
        Some(b"II") => false,
        Some(b"MM") => true,
        _ => return false,
    };
    let u16_at = |b: &[u8], at: usize| -> Option<u16> {
        let v: [u8; 2] = b.get(at..at + 2)?.try_into().ok()?;
        Some(if big_endian {
            u16::from_be_bytes(v)
        } else {
            u16::from_le_bytes(v)
        })
    };
    let u32_at = |b: &[u8], at: usize| -> Option<u32> {
        let v: [u8; 4] = b.get(at..at + 4)?.try_into().ok()?;
        Some(if big_endian {
            u32::from_be_bytes(v)
        } else {
            u32::from_le_bytes(v)
        })
    };
    let Some(ifd) = (u16_at(bytes, 2) == Some(42))
        .then(|| u32_at(bytes, 4))
        .flatten()
        .map(|o| o as usize)
    else {
        return false;
    };
    let Some(count) = u16_at(bytes, ifd) else {
        return false;
    };
    for i in 0..usize::from(count) {
        let entry = ifd + 2 + i * 12;
        // Tag 338, type SHORT (3), one value, inline value 0.
        if u16_at(bytes, entry) == Some(338)
            && u16_at(bytes, entry + 2) == Some(3)
            && u32_at(bytes, entry + 4) == Some(1)
            && u16_at(bytes, entry + 8) == Some(0)
        {
            let one = if big_endian {
                1_u16.to_be_bytes()
            } else {
                1_u16.to_le_bytes()
            };
            bytes[entry + 8..entry + 10].copy_from_slice(&one);
            return true;
        }
    }
    false
}

fn tiff_decoder(path: &Path) -> Result<tiff::decoder::Decoder<BufReader<File>>, MediaError> {
    tiff::decoder::Decoder::new(open_file(path)?).map_err(|e| MediaError::decode(path, e))
}

impl MediaFormat for TiffFormat {
    fn id(&self) -> &str {
        "tiff"
    }

    fn extensions(&self) -> &[&str] {
        &["tif", "tiff"]
    }

    fn sniff(&self, header: &[u8]) -> bool {
        header.starts_with(b"II*\0") || header.starts_with(b"MM\0*")
    }

    fn is_image(&self) -> bool {
        true
    }

    fn open(&self, path: &Path) -> Result<Box<dyn MediaSource>, MediaError> {
        let mut decoder = tiff_decoder(path)?;
        let layout = tiff_layout(&mut decoder, path)?;
        let sample_type = if layout.float {
            SampleType::Float
        } else {
            SampleType::UInt
        };
        let mut video = still_video(
            layout.width,
            layout.height,
            layout.bits,
            sample_type,
            "tiff",
        );
        set_still_alpha(&mut video, layout.alpha);
        video.color.matrix = MatrixCoefficients::Identity;
        if layout.float {
            video.color.transfer = TransferFunction::Linear;
        }
        video.color.icc_profile = layout.icc.map(Arc::from);
        Ok(Box::new(StillSource::new(
            path,
            "tiff",
            StillCodec::Tiff,
            video,
        )))
    }
}

fn decode_tiff(path: &Path) -> Result<Decoded, MediaError> {
    use tiff::decoder::DecodingResult;

    let mut decoder = tiff_decoder(path)?;
    let layout = tiff_layout(&mut decoder, path)?;
    let image = if layout.unspecified_alpha {
        let mut bytes = std::fs::read(path).map_err(|e| MediaError::io(path, e))?;
        if !tag_unspecified_alpha_as_associated(&mut bytes) {
            return Err(MediaError::Unsupported(
                "TIFF alpha tagged unspecified in an unusual layout".into(),
            ));
        }
        tiff::decoder::Decoder::new(std::io::Cursor::new(bytes)).and_then(|mut d| d.read_image())
    } else {
        decoder.read_image()
    }
    .map_err(|e| MediaError::decode(path, e))?;
    let (width, height, channels) = (layout.width, layout.height, layout.samples);
    let pixels = width as usize * height as usize;
    let check = |len: usize| {
        if len < pixels * channels {
            Err(MediaError::decode(path, "TIFF image data is short"))
        } else {
            Ok(())
        }
    };
    let (format, data) = match image {
        DecodingResult::U8(buf) => {
            check(buf.len())?;
            let mut data = Vec::with_capacity(pixels * 4);
            for px in buf.chunks_exact(channels).take(pixels) {
                data.extend_from_slice(&expand_to_rgba(channels, |i| px[i], u8::MAX));
            }
            (PixelFormat::Rgba8, data)
        }
        DecodingResult::U16(buf) => {
            check(buf.len())?;
            let mut data = Vec::with_capacity(pixels * 8);
            for px in buf.chunks_exact(channels).take(pixels) {
                for v in expand_to_rgba(channels, |i| px[i], u16::MAX) {
                    data.extend_from_slice(&v.to_ne_bytes());
                }
            }
            (PixelFormat::Rgba16, data)
        }
        DecodingResult::F32(buf) => {
            check(buf.len())?;
            let mut data = Vec::with_capacity(pixels * 16);
            for px in buf.chunks_exact(channels).take(pixels) {
                for v in finite::floats(expand_to_rgba(channels, |i| px[i], 1.0)) {
                    data.extend_from_slice(&v.to_ne_bytes());
                }
            }
            (PixelFormat::Rgba32Float, data)
        }
        DecodingResult::F16(buf) => {
            check(buf.len())?;
            let mut data = Vec::with_capacity(pixels * 8);
            for px in buf.chunks_exact(channels).take(pixels) {
                for v in expand_to_rgba(channels, |i| px[i], f16::ONE) {
                    data.extend_from_slice(&finite::tiff_half(v).to_ne_bytes());
                }
            }
            (PixelFormat::Rgba16Float, data)
        }
        _ => {
            return Err(MediaError::Unsupported(format!(
                "{}-bit TIFF samples",
                layout.bits
            )));
        }
    };
    Ok((width, height, format, data))
}

// ---- OpenEXR ---------------------------------------------------------------

/// OpenEXR scanline / tiled, all compressions, half and float RGB(A) in the
/// first layer. Decoded to half floats (the GPU working format); the data window
/// is placed inside the display window. Alpha is premultiplied (EXR
/// convention), color is scene-linear.
#[derive(Debug, Default, Clone, Copy)]
pub struct ExrFormat;

impl MediaFormat for ExrFormat {
    fn id(&self) -> &str {
        "exr"
    }

    fn extensions(&self) -> &[&str] {
        &["exr"]
    }

    fn sniff(&self, header: &[u8]) -> bool {
        header.starts_with(&[0x76, 0x2f, 0x31, 0x01])
    }

    fn is_image(&self) -> bool {
        true
    }

    fn open(&self, path: &Path) -> Result<Box<dyn MediaSource>, MediaError> {
        let meta = exr::meta::MetaData::read_from_file(path, false)
            .map_err(|e| MediaError::decode(path, e))?;
        let (video, attrs) = exr_video(path, &meta.headers)?;
        let mut source = StillSource::new(path, "exr", StillCodec::Exr, video);
        source.info.timecode = attrs.time_code.map(|tc| Timecode {
            hours: tc.hours,
            minutes: tc.minutes,
            seconds: tc.seconds,
            frames: tc.frame,
            drop_frame: tc.drop_frame,
        });
        Ok(Box::new(source))
    }
}

fn exr_video<'a>(
    path: &Path,
    headers: &'a [exr::meta::header::Header],
) -> Result<(VideoInfo, &'a exr::meta::header::ImageAttributes), MediaError> {
    let (part, ids) = openexr::root_rgba(headers)
        .ok_or_else(|| MediaError::decode(path, "no flat image layer"))?;
    let header = &headers[part];
    let alpha = ids[3].is_some();
    let attrs = &header.shared_attributes;
    let display = attrs.display_window;
    check_dimensions(path, display.size.0 as u64, display.size.1 as u64)?;
    for part in headers {
        check_dimensions(path, part.layer_size.0 as u64, part.layer_size.1 as u64)?;
    }
    let float = header
        .channels
        .list
        .iter()
        .any(|c| c.sample_type != exr::meta::attribute::SampleType::F16);
    let mut video = still_video(
        display.size.0 as u32,
        display.size.1 as u32,
        if float { 32 } else { 16 },
        if float {
            SampleType::Float
        } else {
            SampleType::Half
        },
        &format!("exr/{}", format!("{:?}", header.compression).to_lowercase()),
    );
    video.alpha = if alpha
        || header.own_attributes.layer_position != display.position
        || header.layer_size != display.size
    {
        AlphaMode::Premultiplied
    } else {
        AlphaMode::Opaque
    };
    video.color = ColorInfo::linear_bt709();
    if let Some(c) = attrs.chromaticities {
        let xy = |v: exr::math::Vec2<f32>| [v.0, v.1];
        video.color.primaries = ColorPrimaries::from_chromaticities(Chromaticities {
            red: xy(c.red),
            green: xy(c.green),
            blue: xy(c.blue),
            white: xy(c.white),
        });
    }
    video.pixel_aspect = PixelAspect::from_f32(attrs.pixel_aspect);
    Ok((video, attrs))
}

pub(crate) fn decode_exr(path: &Path) -> Result<CpuFrame, MediaError> {
    openexr::decode(path, open_file(path)?, None, Vec::new()).map(|(frame, _)| frame)
}

/// `still`: not one of a sequence ([`crate::MediaGpu::upload_still`]).
pub(crate) fn decode_exr_gpu(
    path: &Path,
    request: &FrameRequest,
    gpu: &crate::MediaGpu,
    still: bool,
) -> Result<crate::GpuFrame, MediaError> {
    let file = open_file(path)?;
    decode_exr_gpu_from(path, file, request, gpu, &mut Vec::new(), still)
}

pub(crate) fn decode_exr_gpu_from(
    path: &Path,
    reader: impl std::io::Read + std::io::Seek + Send,
    request: &FrameRequest,
    gpu: &crate::MediaGpu,
    spare: &mut Vec<u8>,
    still: bool,
) -> Result<crate::GpuFrame, MediaError> {
    let (pixels, channels) = openexr::decode(path, reader, Some(gpu), std::mem::take(spare))?;
    let mut frame = match still {
        true => gpu.upload_still(&pixels, request)?,
        false => gpu.upload(&pixels, request)?,
    };
    *spare = pixels.data;
    frame.channels = channels;
    Ok(frame)
}

/// The still-image formats of this module.
pub(crate) fn formats() -> Vec<Arc<dyn MediaFormat>> {
    vec![
        Arc::new(PngFormat),
        Arc::new(JpegFormat),
        Arc::new(WebpFormat),
        Arc::new(TiffFormat),
        Arc::new(DpxFormat),
        Arc::new(ExrFormat),
        Arc::new(HdrFormat),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One thread forgets all pictures, each at its time, and ends; more than fit are not kept.
    #[test]
    fn pictures_just_written_are_forgotten() {
        let one = |source, ms, bytes| Written {
            source,
            size: [1, 1],
            pixels: Arc::new(vec![0; bytes]),
            until: Instant::now() + Duration::from_millis(ms),
        };
        let kept = || {
            let all = WRITTEN.lock();
            let sources = all.pictures.iter().map(|w| w.source).collect::<Vec<_>>();
            (sources, all.forgetting)
        };
        (1..=300).for_each(|source| keep(one(source, 200, 4)));
        keep(one(301, 1500, 4));
        assert_eq!(kept().0.len(), 301);
        std::thread::sleep(Duration::from_millis(700));
        assert_eq!(kept(), (vec![301], true));
        std::thread::sleep(Duration::from_millis(1500));
        assert_eq!(kept(), (vec![], false));
        keep(one(1, 60_000, MOST / 2));
        keep(one(2, 60_000, MOST / 2));
        keep(one(3, 0, 1));
        assert_eq!(kept().0[0], 2);
        WRITTEN.lock().pictures.clear();
    }
}
