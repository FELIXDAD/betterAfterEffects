//! Windows movie I/O through Media Foundation. The Source Reader optionally uses DXVA
//! to decode video on D3D11 and otherwise uses the system's software decoder.
//! [`MfTrimmer`] cuts clips out of movies for packaging.
//!
//! The reader asks for the decoder's own 4:2:0 output (NV12, P010 for 10-bit
//! HEVC), not RGB: an RGB request puts Media Foundation's video processor
//! after the decoder, and when that pair cannot agree on a hardware format
//! the reader takes the D3D device away and decodes on the CPU (10-bit HEVC
//! did). YUV → RGB happens in BAE's own GPU pass
//! (`MediaGpu::convert_yuv_submitted`), or on the CPU for
//! [`MediaSource::decode_cpu`]. Hardware-decoded frames reach that pass
//! without leaving the GPU (`share`: a texture shared with wgpu's D3D12
//! device); software-decoded ones are uploaded.

mod color;
mod encode;
mod platform;
mod preroll;
mod share;
pub(crate) mod sound;
#[cfg(test)]
mod tests;
mod trim;

pub use encode::{MfWriterFormat, cached_encoder_availability, encoder_available};
use platform::{Platform, frame_index, timestamp};
pub(crate) use platform::{free_on_the_card, largest_card, on_the_card, use_adapter, video_memory};
pub use trim::MfTrimmer;

use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

use windows::Win32::Graphics::Direct3D11::{D3D11_TEXTURE2D_DESC, ID3D11Texture2D};
use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_NV12, DXGI_FORMAT_P010};
use windows::Win32::Media::MediaFoundation::*;
use windows::core::{GUID, Interface};

use crate::gpu::YuvTextures;
use crate::source::{check_index, sniff_iso_bmff};
use crate::timing::{self, Stage};
use crate::yuv::{self, YuvLayout, YuvTransform};
use crate::{
    AlphaMode, AudioInfo, ColorInfo, ColorRange, CpuFrame, FrameRate, FrameRequest, GpuFrame,
    MatrixCoefficients, MediaError, MediaFormat, MediaGpu, MediaInfo, MediaKind, MediaSource,
    PixelAspect, SampleType, VideoInfo,
};

static HARDWARE_DECODE: AtomicBool = AtomicBool::new(true);

pub(crate) fn hardware_enabled() -> bool {
    HARDWARE_DECODE.load(Ordering::Relaxed)
}

/// The import preference takes effect at the next app launch.
pub fn set_hardware_decoding(enabled: bool) {
    HARDWARE_DECODE.store(enabled, Ordering::Relaxed);
}

/// Creates the H.264 and HEVC decoders once so the first movie opens fast.
pub struct DecoderWarmUp;

impl bae_gpu::WarmUp for DecoderWarmUp {
    fn name(&self) -> &str {
        "Windows movie decoders"
    }

    fn run(&self, ctx: &std::sync::Arc<bae_gpu::GpuContext>) -> Result<(), String> {
        let platform = Platform::new().map_err(|e| e.to_string())?;
        let info = ctx.adapter_info();
        use_adapter(info.vendor, info.device);
        let hardware = platform::decoder_device(HARDWARE_DECODE.load(Ordering::Relaxed))
            .map_err(|e| e.to_string())?
            .is_some();
        for codec in [MFVideoFormat_H264, MFVideoFormat_HEVC] {
            platform
                .warm_decoder(codec, hardware)
                .map_err(|e| e.to_string())?;
        }
        Ok(())
    }
}

const VIDEO: u32 = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;

/// QuickTime / MPEG-4 video through the system's H.264 and HEVC decoders.
#[derive(Debug, Default, Clone, Copy)]
pub struct MediaFoundationFormat;

impl MediaFormat for MediaFoundationFormat {
    fn id(&self) -> &str {
        "mediafoundation"
    }
    fn extensions(&self) -> &[&str] {
        &["mp4", "mov", "m4v"]
    }
    fn sniff(&self, header: &[u8]) -> bool {
        sniff_iso_bmff(header)
    }
    fn is_image(&self) -> bool {
        false
    }
    fn open(&self, path: &Path) -> Result<Box<dyn MediaSource>, MediaError> {
        Ok(Box::new(Source::open(path)?))
    }
    fn open_for_library(&self, path: &Path) -> Result<Box<dyn MediaSource>, MediaError> {
        Ok(Box::new(Source::open_headers(
            path,
            HARDWARE_DECODE.load(Ordering::Relaxed),
        )?))
    }
}

struct Source {
    reader: IMFSourceReader,
    info: MediaInfo,
    display: crate::orientation::Display,
    rate: FrameRate,
    start: i64,
    /// The first picture is shown from before `start` on ([`crate::mp4::Fragments`]).
    waits: bool,
    next: Option<i64>,
    /// Only the current decoder output. Released before asking for another
    /// sample; half/full requests for this index share the native pixels.
    current: Option<(i64, IMFSample)>,
    shared_picture: Option<share::SharedFrame>,
    preroll: Option<preroll::Pictures>,
    /// The decoder's output frames (NV12 / P010 / Y210, coded size); follows the
    /// decoder when it reports a new size.
    layout: YuvLayout,
    packed_422: bool,
    configured: bool,
    /// The decoder setup has been reported (after the first frame).
    reported: bool,
    /// Textures shared with wgpu for hardware-decoded frames.
    shared: Option<share::SharedFrames>,
    /// Sharing failed once: frames are read back instead.
    share_failed: bool,
    /// Opened with hardware decoding allowed.
    hardware: bool,
    /// [`Self::keyframes`], once read.
    keyframes: Option<Vec<i64>>,
    platform: Platform,
}

/// Frames a seek costs beyond decoding from the keyframe (flushing and
/// refilling the decoder): reading on wins unless a seek saves more.
const SEEK_FRAMES: i64 = 4;
/// A short rewind should hit the cache. Bound the copies on the seek's
/// critical path independently of the distance to the preceding keyframe.
const PREROLL_FRAMES: i64 = 64;

// SAFETY: the synchronous MF reader is free-threaded; MediaSource serializes reads.
// The platform holds an MTA usage reference across thread moves.
unsafe impl Send for Source {}

fn pair(packed: u64) -> (u32, u32) {
    ((packed >> 32) as u32, packed as u32)
}

fn decode_error(hevc: bool, error: windows::core::Error) -> MediaError {
    if hevc
        && matches!(
            error.code(),
            MF_E_TOPO_CODEC_NOT_FOUND | MF_E_INVALIDMEDIATYPE
        )
    {
        MediaError::HevcDecoderUnavailable
    } else {
        error.into()
    }
}

/// Media Foundation can negotiate NV12 even for AVC it cannot decode.
/// High 4:2:2 also allows 8-bit samples, so check the SPS before reporting
/// a 10-bit stream. The reader gives us Annex B, including the start codes.
fn h264_422_10(native: &IMFMediaType) -> bool {
    // SAFETY: the native type is live and GetBlob receives its reported size.
    unsafe {
        if native
            .GetUINT32(&MF_MT_MPEG2_PROFILE)
            .is_ok_and(|p| p != eAVEncH264VProfile_422.0 as u32)
        {
            return false;
        }
        let Ok(size) = native.GetBlobSize(&MF_MT_MPEG_SEQUENCE_HEADER) else {
            return false;
        };
        let mut header = vec![0; size as usize];
        native
            .GetBlob(&MF_MT_MPEG_SEQUENCE_HEADER, &mut header, None)
            .is_ok()
            && h264_422_10_sps(&header)
    }
}

fn h264_422_10_sps(header: &[u8]) -> bool {
    header
        .windows(4)
        .position(|w| w[..3] == [0, 0, 1] && w[3] & 0x1f == 7)
        .and_then(|i| crate::mp4::h264_sps(&header[i + 3..]))
        == Some((2, 10))
}

impl Source {
    fn open(path: &Path) -> Result<Self, MediaError> {
        Self::open_with_hardware(path, HARDWARE_DECODE.load(Ordering::Relaxed))
    }

    fn open_with_hardware(path: &Path, hardware: bool) -> Result<Self, MediaError> {
        let mut source = Self::open_headers(path, hardware)?;
        source.configure()?;
        Ok(source)
    }

    fn open_headers(path: &Path, hardware: bool) -> Result<Self, MediaError> {
        // Before Media Foundation opens anything: for a stream it cannot
        // decode that is lost time, for each decoder of the movie again.
        // The Windows decoder advertises NV12 even for High 10, High 4:2:2
        // and High 4:4:4, then fails at the first sample.
        let moov = crate::mp4::read_moov(path);
        let layout = moov.as_deref().and_then(crate::mp4::avc_layout);
        match layout {
            Some((2, 10)) => return Err(MediaError::UnsupportedH264422TenBit),
            Some((_, 9..)) => return Err(MediaError::DecoderComponentRequired),
            _ => {}
        }
        let platform = Platform::new()?;
        let attrs = platform.attributes()?;
        let device = platform::decoder_device(hardware)?;
        let hardware = device.is_some();
        tracing::debug!(
            hardware_decoding = hardware,
            "opening Media Foundation video reader"
        );
        // SAFETY: the reader retains its D3D manager and all supplied COM objects.
        unsafe {
            if let Some(device) = device {
                attrs.SetUnknown(
                    &MF_SOURCE_READER_D3D_MANAGER,
                    &platform.device_manager(&device)?,
                )?;
            }
            attrs.SetUINT32(&MF_SOURCE_READER_DISABLE_DXVA, u32::from(!hardware))?;
            attrs.SetUINT32(
                &MF_READWRITE_ENABLE_HARDWARE_TRANSFORMS,
                u32::from(hardware),
            )?;
            attrs.SetUINT32(&MF_SOURCE_READER_ENABLE_ADVANCED_VIDEO_PROCESSING, 1)?;
            let reader = platform.open_reader(path, &attrs)?;
            reader.SetStreamSelection(MF_SOURCE_READER_ALL_STREAMS.0 as u32, false)?;
            reader.SetStreamSelection(VIDEO, true)?;
            let native = reader.GetNativeMediaType(VIDEO, 0)?;
            let subtype = native.GetGUID(&MF_MT_SUBTYPE)?;
            let codec = if subtype == MFVideoFormat_H264 {
                if layout.is_none() && h264_422_10(&native) {
                    return Err(MediaError::UnsupportedH264422TenBit);
                }
                if matches!(native.GetUINT32(&MF_MT_MPEG2_PROFILE), Ok(110 | 122 | 244)) {
                    return Err(MediaError::DecoderComponentRequired);
                }
                "h264"
            } else if subtype == MFVideoFormat_HEVC {
                "hevc"
            } else {
                return Err(MediaError::Unsupported(format!(
                    "Media Foundation video subtype {subtype:?}"
                )));
            };
            // MF exposes coded dimensions (e.g. 320x256 for a 320x240 HEVC
            // frame). Ask the video processor to output the display aperture.
            let mut area = [0; size_of::<MFVideoArea>()];
            let (width, height) = if native
                .GetBlob(&MF_MT_MINIMUM_DISPLAY_APERTURE, &mut area, None)
                .is_ok()
            {
                let area = area.as_ptr().cast::<MFVideoArea>().read_unaligned();
                (area.Area.cx as u32, area.Area.cy as u32)
            } else {
                pair(native.GetUINT64(&MF_MT_FRAME_SIZE)?)
            };
            let fragments = moov
                .as_deref()
                .and_then(|moov| crate::mp4::fragments(path, moov));
            let rate = match fragments {
                Some(fragments) => crate::time::frame_rate_from_f64(fragments.rate()),
                None => {
                    let (num, den) = pair(native.GetUINT64(&MF_MT_FRAME_RATE)?);
                    Some(FrameRate::new(num, den))
                }
            };
            let Some(rate) = rate.filter(|&rate| crate::time::is_valid_rate(rate)) else {
                return Err(MediaError::decode(path, "missing video frame rate"));
            };
            // Measured in 100 ns: some rates come out a little off.
            let rate = crate::time::common_rate(rate.as_f64()).unwrap_or(rate);
            let orientation = moov
                .as_deref()
                .and_then(crate::mp4::orientation)
                .unwrap_or_else(|| {
                    crate::Orientation::clockwise(
                        native.GetUINT32(&MF_MT_VIDEO_ROTATION).unwrap_or(0),
                    )
                });
            let range = moov.as_deref().and_then(crate::mp4::video_range);
            let (start, duration) = match range {
                Some(range) => range,
                None if fragments.is_some() => (0, 0),
                None => (
                    0,
                    i64::try_from(&reader.GetPresentationAttribute(
                        MF_SOURCE_READER_MEDIASOURCE.0 as u32,
                        &MF_PD_DURATION,
                    )?)?,
                ),
            };
            let count = match fragments {
                Some(fragments) => fragments.samples as i64,
                None => frame_index(duration, rate),
            };
            // The first picture of such a movie waits for the sound's encoder: the others are
            // counted from there.
            let wait = fragments.map_or(0, |fragments| fragments.wait(10_000_000));
            let start = start + wait;
            let (x, y) = pair(native.GetUINT64(&MF_MT_PIXEL_ASPECT_RATIO).unwrap_or(0));
            let hevc = moov.as_deref().and_then(crate::mp4::hevc_layout);
            // Avoid interpreting YUY2, AYUV or Y410 buffers as NV12.
            if subtype == MFVideoFormat_HEVC && matches!(hevc, Some((3, 10) | (2, 8))) {
                return Err(MediaError::DecoderComponentRequired);
            }
            let ten_bit = subtype == MFVideoFormat_HEVC
                && (native.GetUINT32(&MF_MT_MPEG2_PROFILE).ok()
                    == Some(eAVEncH265VProfile_Main_420_10.0 as u32)
                    || matches!(hevc, Some((_, 10))));
            let video = VideoInfo {
                width,
                height,
                frame_rate: Some(rate),
                frame_count: Some(count as u64),
                pixel_aspect: PixelAspect::new(x, y),
                bit_depth: if ten_bit { 10 } else { 8 },
                sample_type: SampleType::UInt,
                color: color::read(&native),
                alpha: AlphaMode::Opaque,
                alpha_unlabeled: false,
                matte: [0; 3],
                codec: codec.into(),
            };
            let info = MediaInfo {
                path: path.into(),
                kind: MediaKind::Movie,
                format: "mediafoundation".into(),
                video: Some(video),
                audio: audio_streams(&reader, path)?,
                timecode: None,
                sequence: None,
            };
            Ok(Self {
                reader,
                display: crate::orientation::Display::new(&info, orientation),
                info,
                rate,
                start,
                waits: wait > 0,
                next: Some(0),
                current: None,
                shared_picture: None,
                preroll: Some(preroll::Pictures::default()),
                layout: YuvLayout {
                    width,
                    height,
                    bits: if ten_bit { 10 } else { 8 },
                    sub: crate::yuv::HALF,
                },
                packed_422: false,
                configured: false,
                reported: false,
                shared: None,
                share_failed: false,
                hardware,
                keyframes: None,
                platform,
            })
        }
    }

    /// Negotiate decoded output only when the library admits this reader.
    fn configure(&mut self) -> Result<(), MediaError> {
        if self.configured {
            return Ok(());
        }
        let video = self.info.video.as_ref().unwrap();
        let (width, height) = (video.width, video.height);
        let ten_bit = video.bit_depth > 8;
        // SAFETY: the reader and its media type are live on this thread.
        unsafe {
            // The decoder's native 4:2:0 output at its coded size: no video
            // processor, so DXVA stays on (see the module notes).
            let output = self.platform.video_type(if ten_bit {
                &MFVideoFormat_P010
            } else {
                &MFVideoFormat_NV12
            })?;
            self.reader
                .SetCurrentMediaType(VIDEO, None, &output)
                .map_err(|e| decode_error(video.codec == "hevc", e))?;
            let (layout, packed_422) = output_layout(&self.reader)?;
            if layout.width < width || layout.height < height {
                return Err(MediaError::decode(
                    &self.info.path,
                    format!(
                        "decoder output {}×{} is smaller than the {width}×{height} picture",
                        layout.width, layout.height
                    ),
                ));
            }
            self.layout = layout;
            self.packed_422 = packed_422;
        }
        self.configured = true;
        Ok(())
    }

    /// The frame's YUV pixels, tightly packed as [`Self::layout`] (copied
    /// from the decoder's D3D11 texture when it decoded on the GPU).
    fn pixels(&self, sample: &IMFSample) -> Result<Vec<u8>, MediaError> {
        let _readback = timing::Timed::new(Stage::Readback);
        // SAFETY: a decoded video sample holds one 2D buffer (DXGI buffers
        // implement IMF2DBuffer); ContiguousCopyTo removes row padding and
        // checks the destination length.
        unsafe {
            let buffer: IMF2DBuffer = sample.GetBufferByIndex(0)?.cast()?;
            let len = buffer.GetContiguousLength()? as usize;
            let expected = if self.packed_422 {
                yuv::y210_len(self.layout)
            } else {
                self.layout.len()
            };
            if len != expected {
                return Err(MediaError::decode(
                    &self.info.path,
                    format!(
                        "{len}-byte frame from the decoder, expected {} ({}×{} {}-bit)",
                        expected, self.layout.width, self.layout.height, self.layout.bits
                    ),
                ));
            }
            let mut data = vec![0; len];
            buffer.ContiguousCopyTo(&mut data)?;
            Ok(data)
        }
    }

    /// Converts a hardware-decoded frame without leaving the GPU (`share`).
    /// `None` when the frame is in system memory (software decoding) or
    /// wgpu cannot take shared frames; those are read back.
    fn copy_shared(
        &mut self,
        sample: &IMFSample,
        gpu: &MediaGpu,
    ) -> Result<Option<share::SharedFrame>, MediaError> {
        if !share::SharedFrames::supported(gpu, self.layout.bits) {
            self.share_failed = true;
            return Ok(None);
        }
        let _upload = timing::Timed::new(Stage::Upload);
        let Some((texture, index)) = texture(sample, self.layout)? else {
            return Ok(None);
        };
        self.share_texture(gpu, &texture, index).map(Some)
    }

    fn share_texture(
        &mut self,
        gpu: &MediaGpu,
        texture: &ID3D11Texture2D,
        index: u32,
    ) -> Result<share::SharedFrame, MediaError> {
        if self
            .shared
            .as_ref()
            .is_none_or(|s| s.layout() != self.layout)
        {
            // SAFETY: the texture's own device (the reader's).
            let device = unsafe { texture.GetDevice()? };
            self.shared = Some(share::SharedFrames::new(gpu, &device, self.layout)?);
        }
        let shared = self.shared.as_mut().unwrap();
        shared.copy(gpu, texture, index)
    }

    fn convert_shared(
        &mut self,
        sample: &IMFSample,
        request: &FrameRequest,
        gpu: &MediaGpu,
    ) -> Result<Option<GpuFrame>, MediaError> {
        if self.shared_picture.is_none() {
            self.shared_picture = self.copy_shared(sample, gpu)?;
        }
        self.shared_picture
            .as_ref()
            .map(|frame| self.convert_picture(frame, request, gpu))
            .transpose()
    }

    fn convert_picture(
        &self,
        frame: &share::SharedFrame,
        request: &FrameRequest,
        gpu: &MediaGpu,
    ) -> Result<GpuFrame, MediaError> {
        let video = self.info.video.as_ref().unwrap();
        let (converted, index) = gpu.convert_yuv_submitted(
            &YuvTextures {
                orientation: self.display.orientation,
                luma: &frame.luma,
                chroma: &frame.chroma,
                format: frame.format,
                bits: self.layout.bits,
                width: video.width,
                height: video.height,
                color: video.color.clone(),
                pixel_aspect: video.pixel_aspect,
            },
            request,
        )?;
        frame.converted(gpu, index);
        Ok(converted)
    }

    /// Logs (once) how the reader decodes: its transforms and whether the
    /// frames are D3D11 textures (DXVA) or in system memory (CPU decoding).
    fn report(&mut self, sample: &IMFSample) {
        if std::mem::replace(&mut self.reported, true) {
            return;
        }
        let video = self.info.video.as_ref().unwrap();
        let subtype = if video.codec == "hevc" {
            MFVideoFormat_HEVC
        } else {
            MFVideoFormat_H264
        };
        let registered = self.platform.decoder_names(subtype, self.hardware);
        // SAFETY: queries on live COM objects; strings are freed by `string`.
        let (chain, on_gpu) = unsafe {
            let on_gpu = sample
                .GetBufferByIndex(0)
                .is_ok_and(|b| b.cast::<IMFDXGIBuffer>().is_ok());
            let mut chain = Vec::new();
            if let Ok(reader) = self.reader.cast::<IMFSourceReaderEx>() {
                for index in 0..8 {
                    let mut category = GUID::zeroed();
                    let mut transform = None;
                    if reader
                        .GetTransformForStream(VIDEO, index, Some(&mut category), &mut transform)
                        .is_err()
                    {
                        break;
                    }
                    chain.push(describe_transform(
                        category,
                        transform.as_ref(),
                        &registered,
                    ));
                }
            }
            (chain, on_gpu)
        };
        let description = format!(
            "{} {}-bit {}×{}: {} → {}, frames in {}",
            video.codec,
            video.bit_depth,
            video.width,
            video.height,
            if chain.is_empty() {
                "no transforms".to_owned()
            } else {
                chain.join(" → ")
            },
            if self.packed_422 {
                "Y210"
            } else if self.layout.bits > 8 {
                "P010"
            } else {
                "NV12"
            },
            if on_gpu {
                "D3D11 textures (hardware decoding)"
            } else {
                "system memory (software decoding)"
            }
        );
        tracing::info!(path = %self.info.path.display(), "Media Foundation: {description}");
        timing::note_decoder(description);
    }

    /// The movie's keyframes (sorted frame indices; empty when unknown),
    /// read from its sample table the first time they are needed.
    fn keyframes(&mut self) -> &[i64] {
        if self.keyframes.is_none() {
            self.keyframes = Some(self.sync_frames().unwrap_or_default());
        }
        self.keyframes.as_deref().unwrap_or_default()
    }

    /// Read on for short forward steps. When seeking, start at the preceding
    /// sync sample in presentation order: MF can otherwise land on the next
    /// HEVC random access point and discard the pictures displayed before it.
    fn seek_target(&mut self, next: Option<i64>, index: i64) -> Option<i64> {
        let limit = (2.0 * self.rate.as_f64()).ceil().max(8.0) as i64;
        let forward = next.filter(|&n| (0..=limit).contains(&(index - n)));
        if forward.is_some_and(|n| index - n <= SEEK_FRAMES) {
            return None;
        }
        // The software HEVC decoder needs the preceding GOP for reference
        // pictures after a discontinuity at a CRA. Starting at the CRA can
        // produce no samples at all until the following random access point.
        let preroll = !self.hardware
            && self
                .info
                .video
                .as_ref()
                .is_some_and(|video| video.codec == "hevc");
        let keys = self.keyframes();
        let end = keys.partition_point(|&k| k <= index);
        let start = end.saturating_sub(if preroll { 2 } else { 1 });
        let key = keys[..end].get(start).copied();
        match forward {
            Some(n) => key.filter(|&k| k - n > SEEK_FRAMES),
            // Without a sample table only the reader can locate the GOP.
            None => Some(key.unwrap_or(index)),
        }
    }

    // A failed cache must not prevent access to the reader's current
    // sample, including its normal CPU readback path. Stop trying for this reader.
    fn disable_preroll(&mut self, error: MediaError) {
        self.preroll = None;
        tracing::warn!("disabling the DXVA preroll cache for this decoder: {error}");
    }

    fn can_retain_preroll(&self, gpu: &MediaGpu) -> bool {
        !self.packed_422
            && self.preroll.is_some()
            && !self.share_failed
            && self.hardware
            && share::SharedFrames::supported(gpu, self.layout.bits)
    }

    fn sample(&mut self, index: i64) -> Result<IMFSample, MediaError> {
        self.read_picture(index, false)
    }

    fn read_picture(&mut self, index: i64, retain_preroll: bool) -> Result<IMFSample, MediaError> {
        check_index(&self.info, index)?;
        if let Some((frame, sample)) = &self.current
            && *frame == index
        {
            return Ok(sample.clone());
        }
        self.current = None;
        self.shared_picture = None;
        let _timed = timing::Timed::new(Stage::Decode);
        let first_to_keep = (index - PREROLL_FRAMES).max(0);
        let mut saving = None;
        self.configure()?;
        let next = self.next.take();
        let seek = self.seek_target(next, index);
        // SAFETY: synchronous reads; MF seeks to the preceding keyframe. Discard
        // or retain earlier samples by presentation time, keeping this reader for the next call.
        unsafe {
            if let Some(target) = seek {
                timing::note(timing::Event::Seek);
                self.reader.SetCurrentPosition(
                    &GUID::zeroed(),
                    &(self.start + timestamp(target, self.rate)).into(),
                )?;
            }
            loop {
                let mut sample = None;
                let mut pts = 0;
                let mut flags = 0;
                self.reader
                    .ReadSample(
                        VIDEO,
                        0,
                        None,
                        Some(&mut flags),
                        Some(&mut pts),
                        Some(&mut sample),
                    )
                    .map_err(|e| {
                        decode_error(self.info.video.as_ref().unwrap().codec == "hevc", e)
                    })?;
                if flags & MF_SOURCE_READERF_ERROR.0 as u32 != 0 {
                    return Err(MediaError::decode(&self.info.path, "video reader failed"));
                }
                if flags & MF_SOURCE_READERF_CURRENTMEDIATYPECHANGED.0 as u32 != 0 {
                    // The decoder found the stream's real coded size.
                    (self.layout, self.packed_422) = output_layout(&self.reader)?;
                    saving = None;
                }
                if let Some(sample) = sample {
                    let mut n = frame_index(pts - self.start, self.rate);
                    if self.waits {
                        n = n.max(0);
                    }
                    // Skip the rest of the GOP before touching the GPU cache.
                    // Include the target only if we passed pictures on the way:
                    // ordinary sequential reads never start a run.
                    if retain_preroll
                        && !self.packed_422
                        && (first_to_keep..=index).contains(&n)
                        && let Some(cache) = &mut self.preroll
                    {
                        if n < index && saving.is_none() {
                            saving = Some(cache.begin(self.layout));
                        }
                        if saving == Some(true)
                            && let Err(error) = cache.save(n, index, &sample, self.layout)
                        {
                            self.disable_preroll(error);
                        }
                    }
                    if n >= index {
                        self.next = Some(index + 1);
                        self.current = Some((index, sample.clone()));
                        return Ok(sample);
                    }
                    timing::note(timing::Event::Passed);
                }
                if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
                    return Err(MediaError::decode(
                        &self.info.path,
                        format!("end of video before frame {index}"),
                    ));
                }
            }
        }
    }
}

/// The layout and packed 4:2:2 flag of the reader's current video output type.
fn output_layout(reader: &IMFSourceReader) -> windows::core::Result<(YuvLayout, bool)> {
    // SAFETY: the video stream has a current type after SetCurrentMediaType.
    unsafe {
        let current = reader.GetCurrentMediaType(VIDEO)?;
        let (width, height) = pair(current.GetUINT64(&MF_MT_FRAME_SIZE)?);
        let subtype = current.GetGUID(&MF_MT_SUBTYPE)?;
        let bits = match subtype {
            s if s == MFVideoFormat_P010 || s == MFVideoFormat_Y210 => 10,
            s if s == MFVideoFormat_P016 => 16,
            _ => 8,
        };
        Ok((
            YuvLayout {
                width,
                height,
                bits,
                sub: crate::yuv::HALF,
            },
            subtype == MFVideoFormat_Y210,
        ))
    }
}

/// "name (decoder, hardware MFT, D3D11-aware)" for a transform of the reader.
/// Decoders that do not carry their name are looked up among the
/// `registered` decoders by class; failing that, the best registered one is
/// named (the one the reader tries first), marked as such.
///
/// # Safety
/// `transform` must be a live MFT.
unsafe fn describe_transform(
    category: GUID,
    transform: Option<&IMFTransform>,
    registered: &[(String, Option<GUID>)],
) -> String {
    let kind = if category == MFT_CATEGORY_VIDEO_DECODER {
        "decoder"
    } else if category == MFT_CATEGORY_VIDEO_PROCESSOR {
        "video processor"
    } else {
        "transform"
    };
    // SAFETY: attribute reads on the transform's own store.
    let attrs = transform.and_then(|t| unsafe { t.GetAttributes() }.ok());
    let Some(attrs) = attrs else {
        return kind.to_owned();
    };
    let mut notes = vec![kind.to_owned()];
    // SAFETY: as above.
    unsafe {
        if string(&attrs, &MFT_ENUM_HARDWARE_URL_Attribute).is_some() {
            notes.push("hardware MFT".into());
        }
        if attrs.GetUINT32(&MF_SA_D3D11_AWARE).unwrap_or(0) != 0 {
            notes.push("D3D11-aware".into());
        }
        let class = attrs
            .GetGUID(&MFT_TRANSFORM_CLSID_Attribute)
            .ok()
            .or_else(|| {
                transform
                    .and_then(|t| t.cast::<windows::Win32::System::Com::IPersist>().ok())
                    .and_then(|p| p.GetClassID().ok())
            });
        let decoder = category == MFT_CATEGORY_VIDEO_DECODER;
        let known = string(&attrs, &MFT_FRIENDLY_NAME_Attribute).or_else(|| {
            let class = class?;
            registered
                .iter()
                .find(|(_, c)| *c == Some(class))
                .map(|(name, _)| name.clone())
        });
        let name = match known {
            Some(name) => name,
            None => match registered.first().filter(|_| decoder) {
                Some((name, _)) => {
                    notes.push("best registered match".into());
                    name.clone()
                }
                None => class.map_or_else(|| "unnamed".into(), |g| format!("{g:?}")),
            },
        };
        format!("{name} ({})", notes.join(", "))
    }
}

/// A string attribute.
///
/// # Safety
/// `attrs` must be live.
unsafe fn string(attrs: &IMFAttributes, key: &GUID) -> Option<String> {
    let mut value = windows::core::PWSTR::null();
    let mut len = 0;
    // SAFETY: MF allocates the string with CoTaskMemAlloc; it is freed here.
    unsafe {
        attrs.GetAllocatedString(key, &mut value, &mut len).ok()?;
        let text = value.to_string().ok();
        windows::Win32::System::Com::CoTaskMemFree(Some(value.0.cast()));
        text
    }
}

/// Read audio headers from the same demuxer without opening an audio decoder.
#[allow(non_upper_case_globals)] // Windows SDK format GUIDs.
fn audio_streams(reader: &IMFSourceReader, path: &Path) -> windows::core::Result<Vec<AudioInfo>> {
    let mut streams = Vec::new();
    // SAFETY: query native types by stream index until MF reports the last stream.
    unsafe {
        for index in 0.. {
            let ty = match reader.GetNativeMediaType(index, 0) {
                Ok(ty) => ty,
                Err(e) if e.code() == MF_E_INVALIDSTREAMNUMBER => break,
                Err(e) => return Err(e),
            };
            if ty.GetMajorType()? != MFMediaType_Audio {
                continue;
            }
            let codec = match ty.GetGUID(&MF_MT_SUBTYPE)? {
                MFAudioFormat_AAC => "aac",
                MFAudioFormat_MP3 => "mp3",
                MFAudioFormat_PCM => "pcm",
                MFAudioFormat_Float => "pcm_f32",
                MFAudioFormat_FLAC => "flac",
                MFAudioFormat_ALAC => "alac",
                _ => "unknown",
            };
            let sample_rate = ty.GetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND).unwrap_or(0);
            let frame_count = if streams.is_empty() {
                crate::mp4::audio_trim(path, sample_rate).and_then(|trim| trim.frames(None))
            } else {
                None
            };
            streams.push(AudioInfo {
                sample_rate,
                channels: ty.GetUINT32(&MF_MT_AUDIO_NUM_CHANNELS).unwrap_or(0) as u16,
                frame_count,
                codec: codec.into(),
            });
        }
    }
    Ok(streams)
}

impl MediaSource for Source {
    fn info(&self) -> &MediaInfo {
        self.display.info(&self.info)
    }

    /// From the video track's sample table, mapped to frames like the
    /// reader's timestamps.
    fn sync_frames(&mut self) -> Option<Vec<i64>> {
        let count = self.info.video.as_ref()?.frame_count? as i64;
        let moov = crate::mp4::read_moov(&self.info.path)?;
        let mut sync: Vec<i64> = crate::mp4::video_samples(&moov)?
            .filter(|s| s.sync)
            .map(|s| frame_index(s.presentation, self.rate))
            .filter(|index| (0..count).contains(index))
            .collect();
        sync.sort_unstable();
        sync.dedup();
        Some(sync)
    }

    fn decode_cpu(&mut self, request: &FrameRequest) -> Result<CpuFrame, MediaError> {
        let sample = self.sample(request.index)?;
        self.report(&sample);
        let data = self.pixels(&sample)?;
        let video = self.info.video.as_ref().unwrap();
        let transform =
            YuvTransform::new(&video.color, self.layout.bits, video.width, video.height);
        let decode = if self.packed_422 {
            yuv::y210_to_rgb
        } else {
            yuv::to_rgb
        };
        let (format, data) = decode(&data, self.layout, video.width, video.height, &transform)
            .ok_or_else(|| {
                MediaError::decode(&self.info.path, "decoder frame smaller than the picture")
            })?;
        Ok(self.display.orientation.frame(CpuFrame {
            width: video.width,
            height: video.height,
            format,
            data,
            alpha: AlphaMode::Opaque,
            color: ColorInfo {
                matrix: MatrixCoefficients::Identity,
                range: ColorRange::Full,
                ..video.color.clone()
            },
            pixel_aspect: video.pixel_aspect,
        }))
    }

    fn preroll_frame(&mut self, request: &FrameRequest, gpu: &MediaGpu) -> Option<GpuFrame> {
        if !self.can_retain_preroll(gpu) {
            return None;
        }
        let (texture, slice) = self.preroll.as_mut()?.get(request.index, self.layout)?;
        // The ring can reuse the slot of the current sample. Leave the reader
        // and its physical cursor alone; re-share that sample if requested.
        self.shared_picture = None;
        let shared = {
            let _upload = timing::Timed::new(Stage::Upload);
            self.share_texture(gpu, &texture, slice)
        };
        match shared.and_then(|frame| self.convert_picture(&frame, request, gpu)) {
            Ok(frame) => Some(frame),
            Err(error) => {
                self.disable_preroll(error);
                None
            }
        }
    }

    /// Converts the decoder's NV12 / P010 frame on the GPU: straight from
    /// its D3D11 texture when it decoded on the GPU, else read back and
    /// uploaded (half or less of the RGB bytes, no CPU pixel loop).
    fn decode_gpu(
        &mut self,
        request: &FrameRequest,
        gpu: &MediaGpu,
    ) -> Result<GpuFrame, MediaError> {
        if let Some(frame) = self.preroll_frame(request, gpu) {
            return Ok(frame);
        }
        let sample = self.read_picture(request.index, self.can_retain_preroll(gpu))?;
        self.report(&sample);
        if self.packed_422 {
            let bytes = self.pixels(&sample)?;
            return gpu.upload_planes(
                &[(&bytes, self.layout.width.div_ceil(2) * 8)],
                self.info.video.as_ref().unwrap(),
                10,
                6,
                [2, 1],
                self.display.orientation,
                request,
            );
        }
        if !self.share_failed {
            match self.convert_shared(&sample, request, gpu) {
                Ok(Some(frame)) => return Ok(frame),
                Ok(None) => {}
                Err(error) => {
                    tracing::warn!(
                        path = %self.info.path.display(),
                        "decoded frames cannot be shared with the renderer ({error}); reading them back"
                    );
                    self.share_failed = true;
                    self.preroll = None;
                    self.shared_picture = None;
                    self.shared = None;
                }
            }
        }
        let data = self.pixels(&sample)?;
        let video = self.info.video.as_ref().unwrap();
        gpu.upload_yuv(
            &data,
            self.layout,
            video.width,
            video.height,
            &video.color,
            video.pixel_aspect,
            self.display.orientation,
            request,
        )
    }
}

fn texture(
    sample: &IMFSample,
    layout: YuvLayout,
) -> Result<Option<(ID3D11Texture2D, u32)>, MediaError> {
    // SAFETY: a DXGI buffer hands out its texture (AddRef'd, owned by
    // `from_raw`) and the slice the frame is in.
    let (texture, index, desc) = unsafe {
        let Ok(dxgi) = sample.GetBufferByIndex(0)?.cast::<IMFDXGIBuffer>() else {
            return Ok(None);
        };
        let mut raw = std::ptr::null_mut();
        dxgi.GetResource(&ID3D11Texture2D::IID, &mut raw)?;
        let texture = ID3D11Texture2D::from_raw(raw);
        let mut desc = D3D11_TEXTURE2D_DESC::default();
        texture.GetDesc(&mut desc);
        (texture, dxgi.GetSubresourceIndex()?, desc)
    };
    let format = if layout.bits > 8 {
        DXGI_FORMAT_P010
    } else {
        DXGI_FORMAT_NV12
    };
    if desc.Format != format || desc.Width < layout.width || desc.Height < layout.height {
        return Err(MediaError::Unsupported(format!(
            "decoder texture {:?} {}×{}, expected {format:?} of at least {}×{}",
            desc.Format, desc.Width, desc.Height, layout.width, layout.height
        )));
    }
    Ok(Some((texture, index)))
}
