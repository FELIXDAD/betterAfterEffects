//! macOS video decoding: AVFoundation (`AVAssetReader`) demuxes and drives
//! VideoToolbox, which decodes H.264, HEVC and ProRes in hardware into
//! IOSurface-backed `CVPixelBuffer`s.
//!
//! **Zero copy:** each pixel buffer is wrapped as a Metal texture
//! (`CVMetalTextureCache`), then as a `wgpu::Texture` on the shared device
//! (wgpu-hal), and the conversion pass of [`MediaGpu`] writes the
//! `Rgba16Float` working frame from it. Pixels never touch the CPU; the pixel
//! buffer is released when wgpu has finished with the texture.
//!
//! **Pixel formats:** 8-bit sources are decoded to `32BGRA`; deeper sources
//! (10-bit HEVC, ProRes) and sources with alpha (ProRes 4444) to `64RGBAHalf`,
//! which keeps precision and alpha. VideoToolbox applies the Y'CbCr matrix and
//! range of the file, so frames are full-range RGB in the file's transfer
//! function and primaries ([`ColorInfo`]).
//!
//! **Frame-accurate random access:** frame `i` is the sample presented at
//! `start + i / rate`. A seek decodes the sample on screen an eighth of a
//! frame into frame `i` without a reader ([`direct`]: the compressed samples
//! from the preceding sync sample, through a `VTDecompressionSession` that
//! lives as long as the source). Movies it cannot read, and frames outside
//! their edit, read a single-frame time range with a new reader instead
//! (AVFoundation decodes from the preceding keyframe and outputs from the range
//! start); repositioning a running reader crashes AVFoundation
//! ([`REPOSITION_ON_SEEK`]). A request shortly after the current frame plays
//! on: without a reader too where the seek was decoded without one, else
//! reading forward on an open-ended range.

mod audio_input;
mod direct;
mod encode;
pub(crate) mod sound;
mod timecode;
mod trim;

pub use encode::{AvWriterEncoder, AvWriterFormat, EncoderWarmUp, default_movie_path};
pub use objc2::rc::autoreleasepool;
pub use trim::AvTrimmer;

use std::path::Path;
use std::ptr::NonNull;
use std::sync::atomic::{AtomicU64, Ordering};

use bae_gpu::wgpu;
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, ProtocolObject};
use objc2_av_foundation::NSValueAVFoundationExtensions as _;
use objc2_av_foundation::{
    AVAssetReader, AVAssetReaderStatus, AVAssetReaderTrackOutput, AVAssetTrack, AVMediaTypeVideo,
    AVURLAsset, AVURLAssetPreferPreciseDurationAndTimingKey,
};
use objc2_core_foundation::{CFBoolean, CFDictionary, CFNumber, CFRetained, CFString, CFType};
use objc2_core_media::{
    CMFormatDescription, CMSampleBuffer, CMTime, CMTimeFlags, CMTimeRange,
    CMVideoFormatDescriptionGetDimensions, kCMFormatDescriptionAlphaChannelMode_PremultipliedAlpha,
    kCMFormatDescriptionExtension_AlphaChannelMode, kCMFormatDescriptionExtension_BitsPerComponent,
    kCMFormatDescriptionExtension_ColorPrimaries,
    kCMFormatDescriptionExtension_ContainsAlphaChannel, kCMFormatDescriptionExtension_Depth,
    kCMFormatDescriptionExtension_FullRangeVideo, kCMFormatDescriptionExtension_PixelAspectRatio,
    kCMFormatDescriptionExtension_TransferFunction, kCMFormatDescriptionExtension_YCbCrMatrix,
    kCMFormatDescriptionKey_PixelAspectRatioHorizontalSpacing,
    kCMFormatDescriptionKey_PixelAspectRatioVerticalSpacing, kCMTimePositiveInfinity,
};
use objc2_core_video::{
    CVColorPrimariesGetIntegerCodePointForString, CVMetalTexture, CVMetalTextureCache,
    CVMetalTextureGetTexture, CVPixelBuffer, CVPixelBufferGetBaseAddress,
    CVPixelBufferGetBaseAddressOfPlane, CVPixelBufferGetBytesPerRow,
    CVPixelBufferGetBytesPerRowOfPlane, CVPixelBufferGetDataSize, CVPixelBufferGetHeight,
    CVPixelBufferGetHeightOfPlane, CVPixelBufferGetPixelFormatType, CVPixelBufferGetWidth,
    CVPixelBufferGetWidthOfPlane, CVPixelBufferLockBaseAddress, CVPixelBufferLockFlags,
    CVPixelBufferUnlockBaseAddress, CVTransferFunctionGetIntegerCodePointForString,
    kCVPixelBufferIOSurfacePropertiesKey, kCVPixelBufferMetalCompatibilityKey,
    kCVPixelBufferPixelFormatTypeKey, kCVPixelFormatType_32BGRA, kCVPixelFormatType_64RGBAHalf,
    kCVPixelFormatType_420YpCbCr8BiPlanarFullRange,
    kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange,
    kCVPixelFormatType_420YpCbCr10BiPlanarFullRange,
    kCVPixelFormatType_420YpCbCr10BiPlanarVideoRange,
    kCVPixelFormatType_422YpCbCr8BiPlanarFullRange,
    kCVPixelFormatType_422YpCbCr8BiPlanarVideoRange,
    kCVPixelFormatType_422YpCbCr10BiPlanarFullRange,
    kCVPixelFormatType_422YpCbCr10BiPlanarVideoRange,
    kCVPixelFormatType_444YpCbCr8BiPlanarFullRange,
    kCVPixelFormatType_444YpCbCr8BiPlanarVideoRange,
    kCVPixelFormatType_444YpCbCr10BiPlanarFullRange,
    kCVPixelFormatType_444YpCbCr10BiPlanarVideoRange, kCVReturnSuccess,
};
use objc2_foundation::{NSArray, NSDictionary, NSNumber, NSString, NSURL, NSValue};
use objc2_metal::{MTLDevice, MTLPixelFormat, MTLTexture, MTLTextureType};

use crate::frame::{CpuFrame, FrameRequest, GpuFrame, PixelFormat};
use crate::gpu::{MediaGpu, SourceTexture, YuvTextures};
use crate::meta::{
    AlphaMode, ColorInfo, ColorPrimaries, ColorRange, MatrixCoefficients, MediaInfo, MediaKind,
    PixelAspect, SampleType, TransferFunction, VideoInfo,
};
use crate::source::{MediaError, MediaFormat, MediaSource, check_index, sniff_iso_bmff};
use crate::time::{FrameRate, Time, frame_rate_from_f64};
use crate::timing::{self, Stage};

const FRAMEWORK: &str = "AVFoundation";
/// Timescale used for seek times: one flick.
const FLICKS_TIMESCALE: i32 = Time::FLICKS_PER_SECOND as i32;

/// Whether a seek repositions the running `AVAssetReader`
/// (`resetForReadingTimeRanges`) instead of starting a new one. Off since
/// issue #249: resetting a random-access output corrupts AVFoundation's own
/// heap.
///
/// * What happens: `resetForReadingTimeRanges`, called as its header
///   documents (`supportsRandomAccess` set before reading, only after
///   `copyNextSampleBuffer` returned NULL and the reader has not failed),
///   edits CFArrays inside MediaToolbox while deferred notifications on the
///   reader's own queues (`com.apple.coremedia.assetreader`, `…editmentor`)
///   edit them too. The process dies with "pointer being freed was not
///   allocated" (SIGABRT), a malloc free-list trap (SIGTRAP) or a SIGSEGV,
///   inside `resetForReadingTimeRanges` or on those queues.
/// * Reproduced (macOS 27.0, Apple silicon, debug build): one source on one
///   thread, every request a seek in a 64×16 H.264 movie, nothing else
///   decoding: the process died after 0.3 to 11 s in 3 runs out of 3, so a
///   process-wide lock or a cap on decoders cannot help. A 57-line Swift
///   program doing only that crashes the same way within seconds. Without
///   resets: no crash in 3 × 30 s, nor in 10 multi-threaded stress runs.
///   Sleeping 5 ms before each reset avoided it over 7500 resets, but timing
///   only lowers the odds. `tests/video.rs` `rapid_scrubbing_of_one_source`
///   repeats the single-thread case.
/// * Cost (debug build, 4K, median of 3 runs on a loaded machine, before →
///   after): scrubbing ProRes 422 5.8 → 36.6 ms a frame, ProRes 4444 6.5 →
///   39.0 ms, H.264 with a 30-frame GOP 25.7 → 47.7 ms. Seeking away from
///   playback is unchanged. Starting playback right after a seek also starts
///   a new reader (about 25 ms once, from the benchmark's sequential figure);
///   reading on is the same open-ended reader as before. Of a new reader,
///   about 13 ms is creating and starting it, most of the rest its first
///   frame (a new decoder session); the asset and track are already shared.
///
/// Outputs keep `supportsRandomAccess` on regardless: with it off (its header
/// says the reader may then read more efficiently), a seek away from 4K
/// ProRes playback took about 10 ms longer (34–37 → 46–49 ms).
const REPOSITION_ON_SEEK: bool = false;

fn platform_error(message: impl Into<String>) -> MediaError {
    MediaError::Platform {
        framework: FRAMEWORK,
        message: message.into(),
    }
}

/// The Metal device the renderer draws on, for [`metal_memory`].
struct MetalDevice(Retained<ProtocolObject<dyn MTLDevice>>);

// SAFETY: Metal devices are thread safe; only their memory figures are read.
unsafe impl Send for MetalDevice {}
// SAFETY: as above.
unsafe impl Sync for MetalDevice {}

static METAL: std::sync::Mutex<Option<MetalDevice>> = std::sync::Mutex::new(None);

/// Remembers `ctx`'s Metal device for [`metal_memory`].
pub(crate) fn use_gpu(ctx: &bae_gpu::GpuContext) {
    // SAFETY: only the device handle is cloned out of the closure.
    let device =
        unsafe { ctx.with_hal_device::<wgpu::hal::api::Metal, _>(|d| d.raw_device().clone()) };
    if let Some(device) = device {
        *METAL.lock().unwrap() = Some(MetalDevice(device));
    }
}

/// This process's GPU memory against the device's recommended working set
/// (memory is shared with the CPU: the working set is also the total).
///
/// Metal's own count (`currentAllocatedSize`) is no measure of it: a texture
/// over a decoded frame counts as the whole frame, so a frame counts once for
/// each of its planes, and again while a texture cache holds on to it. Playing
/// 4K movies it said 12 GB with under 4 in use, and the caches shrank and
/// reading ahead stopped for nothing. The kernel knows what the process has;
/// decoded frames belong to the decoder service, so those are added.
pub(crate) fn metal_memory() -> Option<crate::GpuMemory> {
    let metal = METAL.lock().unwrap();
    let device = &metal.as_ref()?.0;
    let budget = device.recommendedMaxWorkingSetSize();
    let counted = device.currentAllocatedSize() as u64;
    let process = process_memory();
    let used = process.map_or(counted, |p| {
        counted.min(p.graphics + FRAMES.load(Ordering::Relaxed))
    });
    (budget > 0).then_some(crate::GpuMemory {
        used,
        budget,
        total: budget,
        beside: Some(process.map_or(0, |p| p.other)),
    })
}

/// What the kernel counts for this process, in bytes.
#[derive(Clone, Copy)]
struct ProcessMemory {
    /// Graphics and media memory.
    graphics: u64,
    /// All the rest of what Activity Monitor calls its memory.
    other: u64,
}

fn process_memory() -> Option<ProcessMemory> {
    /// `TASK_VM_INFO` (mach/task_info.h), revision 3: `task_vm_info` as far as
    /// `ledger_tag_neural_nofootprint_compressed`, in 64-bit fields.
    const TASK_VM_INFO: u32 = 22;
    const FIELDS: usize = 42;
    /// `ledger_tag_media_footprint`, `…_media_nofootprint`,
    /// `…_graphics_footprint`, `…_graphics_nofootprint`; each is followed by
    /// its compressed part.
    const OURS: [usize; 4] = [30, 32, 34, 36];
    /// `phys_footprint`, with the two of those that are in it and their
    /// compressed parts.
    const ALL: usize = 18;
    const IN_IT: [usize; 4] = [30, 31, 34, 35];
    unsafe extern "C" {
        static mach_task_self_: u32;
        fn task_info(task: u32, flavor: u32, info: *mut i32, count: *mut u32) -> i32;
    }
    let mut info = [0i64; FIELDS];
    let mut count = 2 * FIELDS as u32;
    // SAFETY: the process's own task port; `count` 32-bit words of room.
    let result = unsafe {
        task_info(
            mach_task_self_,
            TASK_VM_INFO,
            info.as_mut_ptr().cast(),
            &mut count,
        )
    };
    // An older kernel fills fewer fields.
    (result == 0 && count as usize >= 2 * FIELDS).then(|| {
        let sum = |of: [usize; 4]| of.iter().map(|&i| info[i].max(0) as u64).sum::<u64>();
        ProcessMemory {
            graphics: sum(OURS),
            other: (info[ALL].max(0) as u64).saturating_sub(sum(IN_IT)),
        }
    })
}

/// QuickTime / MPEG-4 movies through AVFoundation (H.264, HEVC, ProRes …).
#[derive(Debug, Default, Clone, Copy)]
pub struct AvFoundationFormat;

impl MediaFormat for AvFoundationFormat {
    fn id(&self) -> &str {
        "avfoundation"
    }

    fn extensions(&self) -> &[&str] {
        &["mov", "mp4", "m4v", "qt"]
    }

    fn sniff(&self, header: &[u8]) -> bool {
        sniff_iso_bmff(header)
    }

    fn is_image(&self) -> bool {
        false
    }

    fn open(&self, path: &Path) -> Result<Box<dyn MediaSource>, MediaError> {
        Ok(Box::new(AvSource::open_checked(path)?))
    }

    fn open_for_library(&self, path: &Path) -> Result<Box<dyn MediaSource>, MediaError> {
        let mut source = AvSource::open_checked(path)?;
        // A source kept just for metadata must not retain the probe's
        // VideoToolbox session or output surfaces outside the decoder budget.
        source.cancel_reader();
        source.seeked = None;
        source.direct = Direct::Untried;
        Ok(Box::new(source))
    }
}

/// Keeps a decoded pixel buffer, its Metal texture and the texture cache that
/// made it alive until wgpu drops the texture made from them.
///
/// wgpu drops it once the GPU has finished with the texture, on whichever
/// thread polls or submits next, possibly after the source dropped its own
/// reference to the cache. Releasing a `CVMetalTexture` hands its backing
/// back to the cache, and CoreVideo does not order that against the cache's
/// finalization: a cache finalized on one thread while another released one
/// of its textures crashed (`CVMetalTextureCache::bufferBackingNotInUse`,
/// issue #249). Holding the cache here makes its last release come after
/// every texture it made, on the same thread. Fields drop in order: texture,
/// buffer, cache.
struct KeepAlive {
    _texture: CFRetained<CVMetalTexture>,
    _buffer: CFRetained<CVPixelBuffer>,
    _cache: CFRetained<CVMetalTextureCache>,
    /// The first plane's texture stands for the frame's memory.
    _bytes: Option<FrameBytes>,
}

/// Bytes of the decoded frames that are textures now ([`metal_memory`]).
static FRAMES: AtomicU64 = AtomicU64::new(0);

/// A frame's share of [`FRAMES`].
struct FrameBytes(u64);

impl FrameBytes {
    fn of(buffer: &CVPixelBuffer) -> Self {
        let bytes = CVPixelBufferGetDataSize(buffer) as u64;
        FRAMES.fetch_add(bytes, Ordering::Relaxed);
        Self(bytes)
    }
}

impl Drop for FrameBytes {
    fn drop(&mut self) {
        FRAMES.fetch_sub(self.0, Ordering::Relaxed);
    }
}

// SAFETY: CoreFoundation objects may be retained and released from any thread;
// nothing else is done with them. A texture may be released while its cache
// makes new textures on another thread (as when Metal completion handlers
// release them); the cache itself outlives it (see above).
unsafe impl Send for KeepAlive {}
// SAFETY: as above.
unsafe impl Sync for KeepAlive {}

/// A frame a reader delivered: its index, its picture, and the track time
/// (flicks) at which its sample stops being shown.
type Delivered = (i64, CFRetained<CVPixelBuffer>, i64);

struct Reader {
    reader: Retained<AVAssetReader>,
    output: Retained<AVAssetReaderTrackOutput>,
    /// The last frame read; requests at or after it read forward.
    current: Option<Delivered>,
    /// A frame read past a gap, returned by the next forward read.
    ahead: Option<Delivered>,
    /// Reading a single-frame window (scrubbing) rather than open-ended.
    single: bool,
    /// `copyNextSampleBuffer` returned NULL for the current range, so the
    /// output may be repositioned (`resetForReadingTimeRanges` throws — and
    /// aborts the process — otherwise).
    exhausted: bool,
}

/// An opened movie.
pub struct AvSource {
    info: MediaInfo,
    display: crate::orientation::Display,
    asset: Retained<AVURLAsset>,
    track: Retained<AVAssetTrack>,
    rate: FrameRate,
    /// Presentation time of the first frame, in flicks.
    start_flicks: i64,
    pixel_format: u32,
    reader: Option<Reader>,
    /// Seeks decoded without a reader ([`direct`]).
    direct: Direct,
    /// The frame the last direct seek delivered (no reader runs then).
    seeked: Option<(i64, CFRetained<CVPixelBuffer>)>,
    /// Texture cache for one Metal device (keyed by the device pointer).
    texture_cache: Option<(usize, CFRetained<CVMetalTextureCache>)>,
    /// Tests: frames readers skip (frame, how many more times), as readers
    /// were seen to under heavy load.
    #[cfg(test)]
    skip_frames: Vec<(i64, u32)>,
    /// Tests: play on with readers, seeks still direct.
    #[cfg(test)]
    play_with_readers: bool,
}

/// The direct seek path of a source.
enum Direct {
    /// Set up on the first seek.
    Untried,
    Ready(Box<direct::DirectDecoder>),
    /// The movie needs a reader for every seek (or a test asked for that).
    Off,
}

// SAFETY: the AVFoundation and VideoToolbox objects are only used through
// `&mut self`, i.e. by one thread at a time; AVAsset / AVAssetReader /
// AVSampleCursor and VTDecompressionSession may be used from any thread as long
// as calls are not concurrent (the session's callbacks run on its own thread,
// see `direct`).
unsafe impl Send for AvSource {}

fn cmtime_to_flicks(time: CMTime) -> Option<i64> {
    if !time.flags.contains(CMTimeFlags::Valid) || time.timescale <= 0 {
        return None;
    }
    let flicks =
        i128::from(time.value) * i128::from(Time::FLICKS_PER_SECOND) / i128::from(time.timescale);
    i64::try_from(flicks).ok()
}

fn fourcc(code: u32) -> String {
    code.to_be_bytes()
        .iter()
        .map(|&b| if b.is_ascii_graphic() { b as char } else { '?' })
        .collect()
}

fn codec_name(code: u32) -> String {
    match &code.to_be_bytes() {
        b"avc1" | b"avc3" => "h264".into(),
        b"hvc1" | b"hev1" => "hevc".into(),
        b"apco" => "prores422proxy".into(),
        b"apcs" => "prores422lt".into(),
        b"apcn" => "prores422".into(),
        b"apch" => "prores422hq".into(),
        b"ap4h" => "prores4444".into(),
        b"ap4x" => "prores4444xq".into(),
        _ => fourcc(code),
    }
}

fn number(value: &CFType) -> Option<i64> {
    value.downcast_ref::<CFNumber>()?.as_i64()
}

/// Reads the color, alpha, depth and aspect extensions of a format description.
fn describe(desc: &CMFormatDescription, video: &mut VideoInfo) {
    // SAFETY: the keys are valid CFStrings; extension values are property lists.
    let ext = |key: &CFString| unsafe { desc.extension(key) };
    // SAFETY: extern statics provided by CoreMedia.
    let (depth_key, bits_key, full_key, prim_key, tf_key, mat_key, par_key) = unsafe {
        (
            kCMFormatDescriptionExtension_Depth,
            kCMFormatDescriptionExtension_BitsPerComponent,
            kCMFormatDescriptionExtension_FullRangeVideo,
            kCMFormatDescriptionExtension_ColorPrimaries,
            kCMFormatDescriptionExtension_TransferFunction,
            kCMFormatDescriptionExtension_YCbCrMatrix,
            kCMFormatDescriptionExtension_PixelAspectRatio,
        )
    };
    let prores = video.codec.starts_with("prores");
    // ProRes 4444 signals alpha with a depth of 32; HEVC with alpha with
    // ContainsAlphaChannel and says whether it is premultiplied.
    // SAFETY: extern statics provided by CoreMedia.
    let (contains_key, mode_key, premultiplied) = unsafe {
        (
            kCMFormatDescriptionExtension_ContainsAlphaChannel,
            kCMFormatDescriptionExtension_AlphaChannelMode,
            kCMFormatDescriptionAlphaChannelMode_PremultipliedAlpha,
        )
    };
    let contains_alpha = ext(contains_key)
        .and_then(|v| v.downcast_ref::<CFBoolean>().map(CFBoolean::as_bool))
        .unwrap_or(false);
    let alpha = contains_alpha || ext(depth_key).and_then(|v| number(&v)) == Some(32);
    let is_premultiplied = ext(mode_key)
        .and_then(|v| v.downcast_ref::<CFString>().map(|s| s == premultiplied))
        .unwrap_or(false);
    video.alpha = match (alpha, is_premultiplied) {
        (false, _) => AlphaMode::Opaque,
        (true, false) => AlphaMode::Straight,
        (true, true) => AlphaMode::Premultiplied,
    };
    let bits = ext(bits_key).and_then(|v| number(&v));
    video.bit_depth = match bits {
        Some(bits) => bits.clamp(8, 16) as u8,
        None if video.codec.starts_with("prores4444") => 12,
        None if prores => 10,
        None => 8,
    };
    let full_range = ext(full_key)
        .and_then(|v| v.downcast_ref::<CFBoolean>().map(CFBoolean::as_bool))
        .unwrap_or(false);
    let code = |key: &CFString, to_code: extern "C-unwind" fn(Option<&CFString>) -> i32| {
        ext(key)
            .and_then(|v| v.downcast_ref::<CFString>().map(|s| to_code(Some(s))))
            .unwrap_or(2)
            .clamp(0, 255) as u8
    };
    let primaries = code(prim_key, CVColorPrimariesGetIntegerCodePointForString);
    let transfer = code(tf_key, CVTransferFunctionGetIntegerCodePointForString);
    let matrix = code(
        mat_key,
        objc2_core_video::CVYCbCrMatrixGetIntegerCodePointForString,
    );
    let mut color = ColorInfo::from_cicp(primaries, transfer, matrix, full_range);
    // Untagged HD video is BT.709 by convention; leave the decision to
    // bae-color but keep what the file says.
    if color.primaries == ColorPrimaries::Unspecified
        && color.transfer == TransferFunction::Unspecified
    {
        color.matrix = MatrixCoefficients::Unspecified;
    }
    video.color = color;
    if let Some(par) = ext(par_key).and_then(|v| v.downcast::<CFDictionary>().ok()) {
        // SAFETY: the keys are extern CFStrings; values are CFNumbers.
        let (h, v) = unsafe {
            (
                kCMFormatDescriptionKey_PixelAspectRatioHorizontalSpacing,
                kCMFormatDescriptionKey_PixelAspectRatioVerticalSpacing,
            )
        };
        // SAFETY: the dictionary maps CFString keys to CFNumber values.
        let par: &CFDictionary<CFString, CFType> = unsafe { par.cast_unchecked() };
        if let (Some(h), Some(v)) = (
            par.get(h).and_then(|n| number(&n)),
            par.get(v).and_then(|n| number(&n)),
        ) {
            video.pixel_aspect = PixelAspect::new(h.max(0) as u32, v.max(0) as u32);
        }
    }
}

impl AvSource {
    fn open_checked(path: &Path) -> Result<Self, MediaError> {
        let mut source = AvSource::open(path)?;
        // A track and its sample descriptions can be readable even when
        // AVFoundation cannot produce pixels (e.g. DNxHR or CineForm).
        // Probe the real output format. The source retains frame zero.
        // SAFETY: the track is retained by the source.
        if !unsafe { source.track.isDecodable() } {
            return Err(MediaError::DecoderComponentRequired);
        }
        let mut first = source.pixel_buffer(0);
        if first.is_err() && source.halve_chroma() {
            first = source.pixel_buffer(0);
        }
        let first = first.map_err(|error| {
            tracing::debug!("AVFoundation could not decode the first frame: {error}");
            MediaError::DecoderComponentRequired
        })?;
        let video = source.info.video.as_ref().expect("movies have a picture");
        if video.codec == "h264"
            && video.bit_depth > 8
            && native_yuv(&first).is_none_or(|(bits, _)| bits != 10)
        {
            return Err(MediaError::DecoderComponentRequired);
        }
        Ok(source)
    }

    /// Opens the first video track of `path`.
    pub fn open(path: &Path) -> Result<Self, MediaError> {
        let path_str = path
            .to_str()
            .ok_or_else(|| MediaError::decode(path, "path is not valid UTF-8"))?;
        if !path.is_file() {
            return Err(MediaError::io(
                path,
                std::io::Error::new(std::io::ErrorKind::NotFound, "no such file"),
            ));
        }
        // SAFETY: plain AVFoundation calls with valid arguments.
        let (asset, track) = unsafe {
            let url = NSURL::fileURLWithPath(&NSString::from_str(path_str));
            // Exact durations and time stamps from the sample tables (frame
            // accuracy matters more than the slightly slower open).
            let precise = NSNumber::new_bool(true);
            let options = NSDictionary::<NSString, AnyObject>::from_slices(
                &[AVURLAssetPreferPreciseDurationAndTimingKey],
                &[AsRef::<AnyObject>::as_ref(&*precise)],
            );
            let asset = AVURLAsset::URLAssetWithURL_options(&url, Some(&options));
            let video_type =
                AVMediaTypeVideo.ok_or_else(|| platform_error("no AVMediaTypeVideo"))?;
            #[allow(deprecated)]
            let tracks = asset.tracksWithMediaType(video_type);
            let track = tracks
                .firstObject()
                .ok_or_else(|| MediaError::decode(path, "no video track"))?;
            (asset, track)
        };
        // SAFETY: AVAssetTrack properties.
        let (descriptions, time_range, nominal, min_duration) = unsafe {
            (
                track.formatDescriptions(),
                track.timeRange(),
                track.nominalFrameRate(),
                track.minFrameDuration(),
            )
        };
        let description: Retained<AnyObject> = descriptions
            .firstObject()
            .ok_or_else(|| MediaError::decode(path, "video track without a format description"))?;
        // SAFETY: AVAssetTrack.formatDescriptions holds CMFormatDescriptionRefs
        // (toll-free CF objects), kept alive by `descriptions`.
        let desc: &CMFormatDescription =
            unsafe { &*Retained::as_ptr(&description).cast::<CMFormatDescription>() };
        // SAFETY: valid video format description.
        let (code, dims) = unsafe {
            (
                desc.media_sub_type(),
                CMVideoFormatDescriptionGetDimensions(desc),
            )
        };

        // SAFETY: AVURLAsset property.
        let fragments = unsafe { asset.canContainFragments() }
            .then(|| crate::mp4::fragments(path, &crate::mp4::read_moov(path)?))
            .flatten();
        let rate = match fragments {
            Some(fragments) => frame_rate_from_f64(fragments.rate()),
            None => rate_from(min_duration, nominal),
        };
        let rate =
            rate.ok_or_else(|| MediaError::decode(path, "video track without a frame rate"))?;
        let start_flicks = cmtime_to_flicks(time_range.start).unwrap_or(0);
        let duration_flicks = cmtime_to_flicks(time_range.duration).unwrap_or(0);
        // The movie begins with its first picture, not with the wait for it (an empty edit),
        // as in After Effects.
        let first = first_shown(&track).unwrap_or(start_flicks);
        let duration_flicks = duration_flicks - (first - start_flicks).clamp(0, duration_flicks);
        // In fragments the first picture waits for the sound's encoder: the others are
        // counted from there.
        let wait = fragments.map_or(0, |f| f.wait(Time::FLICKS_PER_SECOND));
        let (start_flicks, duration_flicks) = (first + wait, duration_flicks - wait);
        // Round to whole frames: the last sample's duration may be a hair short.
        let frame_count = rate
            .time_to_frame(Time::from_flicks(
                duration_flicks + rate.frame_duration().flicks() / 2,
            ))
            .max(0) as u64;
        let frame_count = fragments.map_or(frame_count, |f| f.samples);

        let mut video = VideoInfo {
            width: dims.width.max(0) as u32,
            height: dims.height.max(0) as u32,
            pixel_aspect: PixelAspect::SQUARE,
            frame_rate: Some(rate),
            frame_count: Some(frame_count),
            bit_depth: 8,
            sample_type: SampleType::UInt,
            color: ColorInfo::default(),
            alpha: AlphaMode::Opaque,
            alpha_unlabeled: false,
            matte: [0; 3],
            codec: codec_name(code),
        };
        describe(desc, &mut video);
        let moov = crate::mp4::read_moov(path);
        let orientation = moov
            .as_deref()
            .and_then(crate::mp4::orientation)
            .unwrap_or_default();
        // BitsPerComponent can be absent or report 8 for High 10 AVC.
        // Verify the actual first buffer in open_checked.
        let coded = match video.codec.as_str() {
            "h264" => moov.as_deref().and_then(crate::mp4::avc_layout),
            "hevc" => moov.as_deref().and_then(crate::mp4::hevc_layout),
            _ => None,
        };
        // The chroma of 4:2:2 and 4:4:4 as it is in the file (keying needs
        // it); 4:0:0 comes as 4:2:0.
        let sub = match coded {
            Some((2, _)) => [2, 1],
            Some((3, _)) => [1, 1],
            _ => crate::yuv::HALF,
        };
        if video.codec == "h264" {
            if let Some((_, depth)) = coded {
                video.bit_depth = depth;
            }
            if video.bit_depth > 10 {
                return Err(MediaError::DecoderComponentRequired);
            }
        }
        if video.alpha.has_alpha()
            && let Some((alpha, matte)) = moov.as_deref().and_then(crate::mp4::adobe_alpha)
        {
            video.alpha = alpha;
            video.matte = matte;
        }
        // Request the decoder's planes for H.264 and HEVC and convert them in
        // BAE's shader, as After Effects converts them (chroma position,
        // precision: #1138): VideoToolbox's conversion of 10-bit HEVC to half
        // floats also gave one of two results under load (#1082), its 8-bit
        // BGRA differed from AE by up to 0.11 at colour edges. Constant-
        // luminance BT.2020 and alpha keep VideoToolbox's conversion.
        let native_yuv = matches!(video.codec.as_str(), "hevc" | "h264")
            && !video.alpha.has_alpha()
            && matches!(
                video.color.matrix,
                MatrixCoefficients::Bt709
                    | MatrixCoefficients::Bt601
                    | MatrixCoefficients::Bt2020Ncl
                    | MatrixCoefficients::Unspecified
            );
        let full = video.color.range == ColorRange::Full;
        let pixel_format = if native_yuv {
            plane_format(if video.bit_depth > 8 { 10 } else { 8 }, sub, full)
        } else if video.bit_depth > 8 || video.alpha.has_alpha() {
            kCVPixelFormatType_64RGBAHalf
        } else {
            kCVPixelFormatType_32BGRA
        };
        let info = MediaInfo {
            path: path.to_owned(),
            kind: MediaKind::Movie,
            format: "avfoundation".into(),
            video: Some(video),
            audio: crate::audio::probe(path),
            timecode: None,
            sequence: None,
        };
        Ok(AvSource {
            display: crate::orientation::Display::new(&info, orientation),
            info,
            asset,
            track,
            rate,
            start_flicks,
            pixel_format,
            reader: None,
            direct: Direct::Untried,
            seeked: None,
            texture_cache: None,
            #[cfg(test)]
            skip_frames: Vec::new(),
            #[cfg(test)]
            play_with_readers: false,
        })
    }

    fn frame_duration_flicks(&self) -> i64 {
        self.rate.frame_duration().flicks()
    }

    /// The track time (flicks) frame `index` shows: an eighth of a frame into
    /// it, where a seek's single-frame range starts.
    fn probe_time(&self, index: i64) -> i64 {
        self.start_flicks
            + self.rate.frame_to_time(index).flicks()
            + self.frame_duration_flicks() / 8
    }

    /// Track time (flicks) at which a sample presented at `pts` for
    /// `duration` stops being shown (at `pts` when the duration is unknown).
    fn sample_end(pts: CMTime, duration: CMTime) -> i64 {
        let pts = cmtime_to_flicks(pts).unwrap_or(i64::MIN);
        cmtime_to_flicks(duration)
            .filter(|d| *d > 0)
            .map_or(pts, |d| pts.saturating_add(d))
    }

    /// Frame index of a presentation time stamp (nearest frame).
    fn index_of(&self, pts: CMTime) -> Option<i64> {
        let flicks = cmtime_to_flicks(pts)? - self.start_flicks;
        Some(
            self.rate
                .time_to_frame(Time::from_flicks(flicks + self.frame_duration_flicks() / 2)),
        )
    }

    fn output_settings(&self) -> Retained<NSDictionary<NSString, AnyObject>> {
        // SAFETY: CoreVideo's keys are CFStrings, toll-free bridged to NSString.
        let key = |k: &'static CFString| unsafe { &*std::ptr::from_ref(k).cast::<NSString>() };
        // SAFETY: extern statics provided by CoreVideo.
        let (format_key, metal_key, iosurface_key) = unsafe {
            (
                key(kCVPixelBufferPixelFormatTypeKey),
                key(kCVPixelBufferMetalCompatibilityKey),
                key(kCVPixelBufferIOSurfacePropertiesKey),
            )
        };
        let format = NSNumber::new_u32(self.pixel_format);
        let metal = NSNumber::new_bool(true);
        let iosurface = NSDictionary::<NSString, AnyObject>::new();
        NSDictionary::from_slices(
            &[format_key, metal_key, iosurface_key],
            &[
                AsRef::<AnyObject>::as_ref(&*format),
                AsRef::<AnyObject>::as_ref(&*metal),
                AsRef::<AnyObject>::as_ref(&*iosurface),
            ],
        )
    }

    /// Track time range of frame `index` as read: AVAssetReader first outputs
    /// the sample on screen at the range start, with its time stamp clamped to
    /// that start. Starting an eighth of a frame into the target makes that
    /// sample the target itself (never its predecessor) and keeps the clamped
    /// stamp rounding to the target. A single-frame range ends an eighth before
    /// the next frame.
    fn frame_range(&self, index: i64, single: bool) -> CMTimeRange {
        let fd = self.frame_duration_flicks();
        let start = self.start_flicks + self.rate.frame_to_time(index).flicks() + fd / 8;
        // SAFETY: CMTime construction.
        unsafe {
            CMTimeRange {
                start: CMTime::new(start, FLICKS_TIMESCALE),
                duration: if single {
                    CMTime::new(fd * 3 / 4, FLICKS_TIMESCALE)
                } else {
                    kCMTimePositiveInfinity
                },
            }
        }
    }

    /// Starts a new reader on frame `index` (single-frame range when
    /// scrubbing, open-ended for playback).
    fn start_reader(&mut self, index: i64, single: bool) -> Result<(), MediaError> {
        self.cancel_reader();
        let settings = self.output_settings();
        let range = self.frame_range(index, single);
        // SAFETY: plain AVFoundation calls with valid arguments.
        unsafe {
            let reader = AVAssetReader::assetReaderWithAsset_error(&self.asset)
                .map_err(|e| platform_error(e.localizedDescription().to_string()))?;
            let output = AVAssetReaderTrackOutput::assetReaderTrackOutputWithTrack_outputSettings(
                &self.track,
                Some(&settings),
            );
            output.setAlwaysCopiesSampleData(false);
            // Lets a seek reposition this reader (off: REPOSITION_ON_SEEK);
            // also keeps a seek away from playback ~10 ms faster.
            output.setSupportsRandomAccess(true);
            if !reader.canAddOutput(&output) {
                return Err(platform_error("cannot add a video output to the reader"));
            }
            reader.addOutput(&output);
            reader.setTimeRange(range);
            if !reader.startReading() {
                return Err(reader_error(&reader));
            }
            self.reader = Some(Reader {
                reader,
                output,
                current: None,
                ahead: None,
                single,
                exhausted: false,
            });
        }
        Ok(())
    }

    /// Positions reading on frame `index`: repositions the running reader
    /// when its range is used up, otherwise starts a new one.
    fn seek_to(&mut self, index: i64, single: bool) -> Result<(), MediaError> {
        crate::timing::note(crate::timing::Event::Seek);
        let range = self.frame_range(index, single);
        match self.reader.as_mut() {
            Some(reader) if REPOSITION_ON_SEEK && reader.exhausted => {
                // SAFETY: the output supports random access, its range returned
                // NULL and the reader has not failed (`exhausted` is only set then).
                unsafe {
                    let value = NSValue::valueWithCMTimeRange(range);
                    reader
                        .output
                        .resetForReadingTimeRanges(&NSArray::from_retained_slice(&[value]));
                }
                reader.current = None;
                reader.ahead = None;
                reader.single = single;
                reader.exhausted = false;
                Ok(())
            }
            _ => self.start_reader(index, single),
        }
    }

    /// After a single-frame read, observes the end of the range so the next
    /// seek can reposition the reader.
    fn finish_single(&mut self) -> Result<(), MediaError> {
        let Some(reader) = self.reader.as_mut() else {
            return Ok(());
        };
        if !reader.single || reader.exhausted || reader.ahead.is_some() {
            return Ok(());
        }
        // SAFETY: the reader was started; copyNextSampleBuffer is synchronous.
        while let Some(sample) = unsafe { reader.output.copyNextSampleBuffer() } {
            // A second sample in a single-frame range: keep it for a forward read.
            // SAFETY: valid sample buffer.
            let (pts, duration, image) = unsafe {
                (
                    sample.presentation_time_stamp(),
                    sample.duration(),
                    sample.image_buffer(),
                )
            };
            if let Some(image) = image {
                let index = self.index_of(pts);
                let reader = self.reader.as_mut().expect("reader is running");
                if let Some(index) = index {
                    reader.ahead = Some((index, image, Self::sample_end(pts, duration)));
                }
                return Ok(());
            }
        }
        let reader = self.reader.as_mut().expect("reader is running");
        // SAFETY: status query.
        if unsafe { reader.reader.status() } == AVAssetReaderStatus::Failed {
            let error = reader_error(&reader.reader);
            self.reader = None;
            return Err(error);
        }
        reader.exhausted = true;
        Ok(())
    }

    /// Reads the next decoded frame, or `None` at the end.
    fn next_frame(&mut self) -> Result<Option<Delivered>, MediaError> {
        loop {
            let Some(reader) = self.reader.as_mut() else {
                return Ok(None);
            };
            if let Some(frame) = reader.ahead.take() {
                return Ok(Some(frame));
            }
            // SAFETY: the reader was started; copyNextSampleBuffer is synchronous.
            let sample: Option<Retained<CMSampleBuffer>> =
                unsafe { reader.output.copyNextSampleBuffer() };
            let Some(sample) = sample else {
                // SAFETY: status query.
                let status = unsafe { reader.reader.status() };
                if status == AVAssetReaderStatus::Failed {
                    return Err(reader_error(&reader.reader));
                }
                reader.exhausted = true;
                return Ok(None);
            };
            // SAFETY: valid sample buffer.
            let (pts, duration, image) = unsafe {
                (
                    sample.presentation_time_stamp(),
                    sample.duration(),
                    sample.image_buffer(),
                )
            };
            // Marker samples carry no image.
            let (Some(image), Some(index)) = (image, self.index_of(pts)) else {
                continue;
            };
            #[cfg(test)]
            if let Some(skip) = self
                .skip_frames
                .iter_mut()
                .find(|(f, n)| *f == index && *n > 0)
            {
                skip.1 -= 1;
                continue;
            }
            return Ok(Some((index, image, Self::sample_end(pts, duration))));
        }
    }

    /// Seeks decode without a reader where the movie allows it (on by
    /// default). Off, every seek starts a new reader: tests compare the two.
    #[doc(hidden)]
    pub fn set_direct_seeks(&mut self, on: bool) {
        self.direct = if on { Direct::Untried } else { Direct::Off };
        self.seeked = None;
    }

    /// Whether seeks decode without a reader (after the first seek).
    #[doc(hidden)]
    pub fn seeks_decode_directly(&self) -> bool {
        matches!(self.direct, Direct::Ready(_))
    }

    /// Frame `index` decoded without a reader, or `None` when this movie (or
    /// this frame) needs one. A running reader is cancelled: it sits
    /// elsewhere, and playing on from here starts an open-ended one.
    fn direct_seek(&mut self, index: i64) -> Result<Option<CFRetained<CVPixelBuffer>>, MediaError> {
        if matches!(self.direct, Direct::Untried) {
            let video = self.info.video.as_ref().expect("movies have a picture");
            let settings = self.output_settings();
            self.direct = match direct::DirectDecoder::new(
                &self.asset,
                &self.track,
                &self.info.path,
                video,
                &settings,
            ) {
                Ok(decoder) => Direct::Ready(Box::new(decoder)),
                Err(reason) => {
                    tracing::debug!(
                        "{}: every seek starts a reader ({reason})",
                        self.info.path.display()
                    );
                    Direct::Off
                }
            };
        }
        // The same time a reader's single-frame range starts at.
        let time = self.probe_time(index);
        let Direct::Ready(decoder) = &mut self.direct else {
            return Ok(None);
        };
        crate::timing::note(crate::timing::Event::Seek);
        match decoder.decode(&self.track, time) {
            Ok(Some(buffer)) => {
                if let Some(old) = self.reader.take() {
                    // SAFETY: cancelling an AVAssetReader is always allowed.
                    unsafe { old.reader.cancelReading() };
                }
                self.seeked = Some((index, buffer.clone()));
                Ok(Some(buffer))
            }
            Ok(None) => Ok(None),
            Err(error) => {
                tracing::warn!(
                    "{}: decoding a seek directly failed, seeks start readers from now on: {error}",
                    self.info.path.display()
                );
                self.direct = Direct::Off;
                Ok(None)
            }
        }
    }

    /// Frame `index` played on from the frame decoded without a reader just
    /// before it (playback), or `None` when the movie or the frame needs a
    /// reader.
    fn direct_play(&mut self, index: i64) -> Result<Option<CFRetained<CVPixelBuffer>>, MediaError> {
        let time = self.probe_time(index);
        #[cfg(test)]
        if self.play_with_readers {
            return Ok(None);
        }
        let Direct::Ready(decoder) = &mut self.direct else {
            return Ok(None);
        };
        match decoder.play(&self.track, time) {
            Ok(Some(buffer)) => {
                self.seeked = Some((index, buffer.clone()));
                Ok(Some(buffer))
            }
            Ok(None) => Ok(None),
            Err(error) => {
                tracing::warn!(
                    "{}: playing without a reader failed, readers from now on: {error}",
                    self.info.path.display()
                );
                self.direct = Direct::Off;
                Ok(None)
            }
        }
    }

    /// Whether a reader runs (tests: playback of the codecs decoded directly
    /// must not use one).
    #[doc(hidden)]
    pub fn reader_running(&self) -> bool {
        self.reader.is_some()
    }

    /// The decoded pixel buffer showing frame `index`.
    ///
    /// * The frame just read or seeked to: returned again.
    /// * Shortly after it: read forward. After a frame decoded without a
    ///   reader, decoding goes on without one ([`Self::direct_play`]); else,
    ///   coming from a single-frame range, reading first moves onto an
    ///   open-ended range.
    /// * Anything else is a seek: decoded without a reader where the movie
    ///   allows it ([`Self::direct_seek`]), else a single-frame range.
    ///
    /// A move onto a range starts a new reader unless [`REPOSITION_ON_SEEK`]
    /// is on (then the running reader is repositioned once its range is used
    /// up). A frame the reader skips is recovered ([`Self::recover`]): no
    /// request ever gets another frame.
    fn pixel_buffer(&mut self, index: i64) -> Result<CFRetained<CVPixelBuffer>, MediaError> {
        check_index(&self.info, index)?;
        let forward_limit = (self.rate.as_f64().ceil() as i64).max(8);
        if let Some((seeked, buffer)) = &self.seeked
            && *seeked == index
        {
            return Ok(buffer.clone());
        }
        let state = self.reader.as_ref().map(|r| {
            (
                r.current.as_ref().map(|c| c.0),
                r.ahead.as_ref().map(|a| a.0),
                r.single,
            )
        });
        match state {
            Some((Some(current), _, _)) if current == index => {
                let reader = self.reader.as_ref().expect("reader is running");
                return Ok(reader.current.as_ref().expect("checked").1.clone());
            }
            // The frame read past a single-frame range is the one asked for.
            Some((_, Some(ahead), _)) if ahead == index => {}
            Some((Some(current), _, single))
                if index > current && index <= current + forward_limit =>
            {
                if single {
                    // Play from here: one open-ended range starting at `index`.
                    self.seek_to(index, false)?;
                }
            }
            _ => {
                let playing_on = self
                    .seeked
                    .as_ref()
                    .is_some_and(|(seeked, _)| index > *seeked && index <= seeked + forward_limit);
                if playing_on {
                    // Play on from a frame decoded without a reader: go on
                    // without one, else one open-ended range from `index`.
                    if let Some(buffer) = self.direct_play(index)? {
                        return Ok(buffer);
                    }
                    self.seek_to(index, false)?;
                } else if let Some(buffer) = self.direct_seek(index)? {
                    return Ok(buffer);
                } else {
                    self.seek_to(index, true)?;
                }
            }
        }
        self.seeked = None;
        let Some(buffer) = self.read_to(index)? else {
            return self.recover(index);
        };
        self.finish_single()?;
        Ok(buffer)
    }

    /// Reads on to frame `index` with the running reader. `None` when it
    /// skipped the frame: a later one came while nothing read is still on
    /// screen at `index` (a gap in a variable frame rate movie keeps the
    /// previous frame), or a new reader delivered nothing.
    fn read_to(&mut self, index: i64) -> Result<Option<CFRetained<CVPixelBuffer>>, MediaError> {
        let probe = self.probe_time(index);
        loop {
            match self.next_frame()? {
                Some((frame, buffer, end)) => {
                    let reader = self.reader.as_mut().expect("reader is running");
                    if frame < index {
                        reader.current = Some((frame, buffer, end));
                        crate::timing::note(crate::timing::Event::Passed);
                        continue;
                    }
                    if frame == index {
                        reader.current = Some((frame, buffer.clone(), end));
                        return Ok(Some(buffer));
                    }
                    if let Some((_, previous, previous_end)) = reader.current.clone()
                        && previous_end > probe
                    {
                        // Gap: the previous sample is still on screen at
                        // `index`; keep the new one for later.
                        reader.ahead = Some((frame, buffer, end));
                        reader.current = Some((index, previous.clone(), previous_end));
                        return Ok(Some(previous));
                    }
                    reader.current = Some((frame, buffer, end));
                    return Ok(None);
                }
                None => {
                    // End of the range: the last frame read stays on screen
                    // (the end of the movie), unless a single-frame range
                    // delivered nothing for `index`.
                    let reader = self.reader.as_ref();
                    let single = reader.is_none_or(|r| r.single);
                    let last = reader
                        .and_then(|r| r.current.as_ref())
                        .filter(|(_, _, end)| !single || *end > probe)
                        .map(|c| c.1.clone());
                    return Ok(last);
                }
            }
        }
    }

    /// Frame `index` after a reader skipped it (seen under heavy load, and
    /// at an open GOP's leading pictures): decoded without a reader where the
    /// movie allows it, else read on by a new reader from the frame before,
    /// then from the keyframe before it, then once more from the frame
    /// itself. An error when all of them miss it, never another frame.
    fn recover(&mut self, index: i64) -> Result<CFRetained<CVPixelBuffer>, MediaError> {
        tracing::debug!(
            "{}: the reader skipped frame {index}",
            self.info.path.display()
        );
        if let Some(buffer) = self.direct_seek(index)? {
            return Ok(buffer);
        }
        let second = (self.rate.as_f64().ceil() as i64).max(1);
        let keyframe = self
            .sync_frames()
            .and_then(|sync| sync.into_iter().rev().find(|&k| k < index))
            .unwrap_or((index - second).max(0));
        let mut starts = vec![index - 1, keyframe, index];
        starts.retain(|&start| (0..=index).contains(&start));
        starts.dedup();
        for start in starts {
            self.start_reader(start, false)?;
            if let Some(buffer) = self.read_to(index)? {
                return Ok(buffer);
            }
        }
        Err(MediaError::decode(
            &self.info.path,
            format!("no reader delivered frame {index}"),
        ))
    }

    fn texture_cache(
        &mut self,
        device: &ProtocolObject<dyn MTLDevice>,
    ) -> Result<CFRetained<CVMetalTextureCache>, MediaError> {
        let key = std::ptr::from_ref(device) as usize;
        if let Some((cached_key, cache)) = &self.texture_cache
            && *cached_key == key
        {
            return Ok(cache.clone());
        }
        let mut out: *mut CVMetalTextureCache = std::ptr::null_mut();
        // SAFETY: valid device; `out` receives a +1 reference.
        let status = unsafe {
            CVMetalTextureCache::create(None, None, device, None, NonNull::from(&mut out))
        };
        let cache = NonNull::new(out)
            .filter(|_| status == kCVReturnSuccess)
            // SAFETY: created with a +1 retain count.
            .map(|ptr| unsafe { CFRetained::from_raw(ptr) })
            .ok_or_else(|| platform_error(format!("CVMetalTextureCacheCreate failed ({status})")))?;
        self.texture_cache = Some((key, cache.clone()));
        Ok(cache)
    }

    /// The Metal device of `gpu` and this source's texture cache for it.
    fn metal(&mut self, gpu: &MediaGpu) -> Result<CFRetained<CVMetalTextureCache>, MediaError> {
        let ctx = gpu.context().clone();
        // SAFETY: only the device handle is cloned out of the closure.
        let device =
            unsafe { ctx.with_hal_device::<wgpu::hal::api::Metal, _>(|d| d.raw_device().clone()) }
                .ok_or_else(|| {
                    MediaError::Unsupported(
                        "hardware video decoding needs the Metal backend".into(),
                    )
                })?;
        self.texture_cache(&device)
    }

    /// Wraps a decoded pixel buffer as a `wgpu::Texture` (no copy).
    fn wrap(
        &mut self,
        gpu: &MediaGpu,
        buffer: CFRetained<CVPixelBuffer>,
    ) -> Result<(wgpu::Texture, wgpu::TextureFormat), MediaError> {
        let cache = self.metal(gpu)?;
        let width = CVPixelBufferGetWidth(&buffer);
        let height = CVPixelBufferGetHeight(&buffer);
        let (mtl_format, format) = match CVPixelBufferGetPixelFormatType(&buffer) {
            f if f == kCVPixelFormatType_32BGRA => {
                (MTLPixelFormat::BGRA8Unorm, wgpu::TextureFormat::Bgra8Unorm)
            }
            f if f == kCVPixelFormatType_64RGBAHalf => (
                MTLPixelFormat::RGBA16Float,
                wgpu::TextureFormat::Rgba16Float,
            ),
            other => {
                return Err(MediaError::Unsupported(format!(
                    "decoder pixel format '{}'",
                    fourcc(other)
                )));
            }
        };
        let texture =
            texture_from_plane(gpu, &cache, &buffer, 0, mtl_format, format, width, height)?;
        cache.flush(0);
        Ok((texture, format))
    }

    /// Wraps a decoded pixel buffer of `bits` per sample as its luma and Cb Cr
    /// planes (no copy): `R16Uint` / `Rg16Uint` for 10 bits, `R8Uint` /
    /// `Rg8Uint` for 8.
    fn wrap_yuv(
        &mut self,
        gpu: &MediaGpu,
        buffer: &CFRetained<CVPixelBuffer>,
        bits: u8,
    ) -> Result<(wgpu::Texture, wgpu::Texture), MediaError> {
        let deep = bits > 8;
        let cache = self.metal(gpu)?;
        let plane = |i| {
            (
                CVPixelBufferGetWidthOfPlane(buffer, i),
                CVPixelBufferGetHeightOfPlane(buffer, i),
            )
        };
        let ((lw, lh), (cw, ch)) = (plane(0), plane(1));
        let luma = texture_from_plane(
            gpu,
            &cache,
            buffer,
            0,
            if deep {
                MTLPixelFormat::R16Uint
            } else {
                MTLPixelFormat::R8Uint
            },
            if deep {
                wgpu::TextureFormat::R16Uint
            } else {
                wgpu::TextureFormat::R8Uint
            },
            lw,
            lh,
        )?;
        let chroma = texture_from_plane(
            gpu,
            &cache,
            buffer,
            1,
            if deep {
                MTLPixelFormat::RG16Uint
            } else {
                MTLPixelFormat::RG8Uint
            },
            if deep {
                wgpu::TextureFormat::Rg16Uint
            } else {
                wgpu::TextureFormat::Rg8Uint
            },
            cw,
            ch,
        )?;
        cache.flush(0);
        Ok((luma, chroma))
    }
}

/// Plane `plane` of an IOSurface-backed pixel buffer as a `wgpu::Texture` of
/// `format` (no copy). Its Metal texture, the buffer and the texture cache
/// stay alive until wgpu drops the texture ([`KeepAlive`]).
#[allow(clippy::too_many_arguments)]
fn texture_from_plane(
    gpu: &MediaGpu,
    cache: &CFRetained<CVMetalTextureCache>,
    buffer: &CFRetained<CVPixelBuffer>,
    plane: usize,
    mtl_format: MTLPixelFormat,
    format: wgpu::TextureFormat,
    width: usize,
    height: usize,
) -> Result<wgpu::Texture, MediaError> {
    let ctx = gpu.context();
    let mut out: *mut CVMetalTexture = std::ptr::null_mut();
    // SAFETY: valid cache and IOSurface-backed pixel buffer with this plane;
    // `out` receives +1.
    let status = unsafe {
        CVMetalTextureCache::create_texture_from_image(
            None,
            cache,
            buffer,
            None,
            mtl_format,
            width,
            height,
            plane,
            NonNull::from(&mut out),
        )
    };
    let cv_texture = NonNull::new(out)
        .filter(|_| status == kCVReturnSuccess)
        // SAFETY: created with a +1 retain count.
        .map(|ptr| unsafe { CFRetained::from_raw(ptr) })
        .ok_or_else(|| {
            platform_error(format!("CVMetalTextureCacheCreateTextureFromImage failed ({status})"))
        })?;
    let mtl: Retained<ProtocolObject<dyn MTLTexture>> = CVMetalTextureGetTexture(&cv_texture)
        .ok_or_else(|| platform_error("CVMetalTextureGetTexture returned nil"))?;
    let keep_alive = KeepAlive {
        _texture: cv_texture,
        _buffer: buffer.clone(),
        _cache: cache.clone(),
        _bytes: (plane == 0).then(|| FrameBytes::of(buffer)),
    };
    let (width, height) = (width as u32, height as u32);
    // SAFETY: `mtl` is a 2D, single-mip texture of `format` and `width`×`height`
    // on the shared device; the drop callback keeps its IOSurface alive until
    // wgpu releases the texture (after the GPU finished using it).
    let texture = unsafe {
        let hal = wgpu::hal::metal::Device::texture_from_raw(
            mtl,
            format,
            MTLTextureType::Type2D,
            1,
            1,
            wgpu::hal::CopyExtent {
                width,
                height,
                depth: 1,
            },
            Some(Box::new(move || drop(keep_alive))),
        );
        ctx.device()
            .create_texture_from_hal::<wgpu::hal::api::Metal>(
                hal,
                &wgpu::TextureDescriptor {
                    label: Some("bae.media.avfoundation"),
                    size: wgpu::Extent3d {
                        width,
                        height,
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format,
                    usage: wgpu::TextureUsages::TEXTURE_BINDING,
                    view_formats: &[],
                },
                wgpu::TextureUses::RESOURCE,
            )
    };
    Ok(texture)
}

/// The pictures decoders give as a luma and a Cb Cr plane: format, bits per
/// sample, luma columns and rows per chroma sample, full range.
const PLANES: [(u32, u8, [u8; 2], bool); 12] = {
    use crate::yuv::HALF;
    [
        (
            kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange,
            8,
            HALF,
            false,
        ),
        (
            kCVPixelFormatType_420YpCbCr8BiPlanarFullRange,
            8,
            HALF,
            true,
        ),
        (
            kCVPixelFormatType_420YpCbCr10BiPlanarVideoRange,
            10,
            HALF,
            false,
        ),
        (
            kCVPixelFormatType_420YpCbCr10BiPlanarFullRange,
            10,
            HALF,
            true,
        ),
        (
            kCVPixelFormatType_422YpCbCr8BiPlanarVideoRange,
            8,
            [2, 1],
            false,
        ),
        (
            kCVPixelFormatType_422YpCbCr8BiPlanarFullRange,
            8,
            [2, 1],
            true,
        ),
        (
            kCVPixelFormatType_422YpCbCr10BiPlanarVideoRange,
            10,
            [2, 1],
            false,
        ),
        (
            kCVPixelFormatType_422YpCbCr10BiPlanarFullRange,
            10,
            [2, 1],
            true,
        ),
        (
            kCVPixelFormatType_444YpCbCr8BiPlanarVideoRange,
            8,
            [1, 1],
            false,
        ),
        (
            kCVPixelFormatType_444YpCbCr8BiPlanarFullRange,
            8,
            [1, 1],
            true,
        ),
        (
            kCVPixelFormatType_444YpCbCr10BiPlanarVideoRange,
            10,
            [1, 1],
            false,
        ),
        (
            kCVPixelFormatType_444YpCbCr10BiPlanarFullRange,
            10,
            [1, 1],
            true,
        ),
    ]
};

fn plane_format(bits: u8, sub: [u8; 2], full: bool) -> u32 {
    let found = PLANES
        .iter()
        .find(|(_, b, s, f)| (*b, *s, *f) == (bits, sub, full));
    found.expect("8 or 10 bits, in one of the three layouts").0
}

/// Bits per sample, and luma columns and rows per chroma sample, of a
/// decoder's own picture ([`AvSource::open`] asks for it for H.264 and HEVC);
/// `None` for RGB.
fn native_yuv(buffer: &CVPixelBuffer) -> Option<(u8, [u8; 2])> {
    let format = CVPixelBufferGetPixelFormatType(buffer);
    let found = PLANES.iter().find(|(f, ..)| *f == format);
    found.map(|&(_, bits, sub, _)| (bits, sub))
}

/// The two planes of a pixel buffer ([`native_yuv`]) packed (luma rows, then
/// Cb Cr rows), and their layout.
fn packed_yuv(
    buffer: &CVPixelBuffer,
    bits: u8,
    sub: [u8; 2],
) -> Result<(crate::yuv::YuvLayout, Vec<u8>), MediaError> {
    let layout = crate::yuv::YuvLayout {
        width: CVPixelBufferGetWidthOfPlane(buffer, 0) as u32,
        height: CVPixelBufferGetHeightOfPlane(buffer, 0) as u32,
        bits,
        sub,
    };
    let bytes = layout.sample_bytes();
    let (cw, ch) = layout.chroma_size();
    if (
        CVPixelBufferGetWidthOfPlane(buffer, 1),
        CVPixelBufferGetHeightOfPlane(buffer, 1),
    ) != (cw as usize, ch as usize)
    {
        return Err(platform_error("unexpected chroma plane size"));
    }
    let mut data = Vec::with_capacity(layout.len());
    // SAFETY: lock / read / unlock of a valid two-plane pixel buffer; each
    // plane's rows are `bytes_per_row` apart and hold its width's samples.
    unsafe {
        let status = CVPixelBufferLockBaseAddress(buffer, CVPixelBufferLockFlags::ReadOnly);
        if status != kCVReturnSuccess {
            return Err(platform_error(format!(
                "CVPixelBufferLockBaseAddress failed ({status})"
            )));
        }
        for (plane, rows, row) in [
            (0, layout.height, layout.width as usize * bytes),
            (1, ch, cw as usize * 2 * bytes),
        ] {
            let base = CVPixelBufferGetBaseAddressOfPlane(buffer, plane).cast::<u8>();
            let stride = CVPixelBufferGetBytesPerRowOfPlane(buffer, plane);
            for y in 0..rows as usize {
                data.extend_from_slice(std::slice::from_raw_parts(base.add(y * stride), row));
            }
        }
        CVPixelBufferUnlockBaseAddress(buffer, CVPixelBufferLockFlags::ReadOnly);
    }
    Ok((layout, data))
}

/// The color of delivered frames: VideoToolbox applied the file's Y'CbCr
/// matrix and range, so frames are full-range RGB (the info keeps the file's
/// values).
fn rgb_color(file: &ColorInfo) -> ColorInfo {
    ColorInfo {
        matrix: MatrixCoefficients::Identity,
        range: ColorRange::Full,
        ..file.clone()
    }
}

/// When a track begins in its movie, after the wait for it (an empty edit), in flicks.
fn first_shown(track: &AVAssetTrack) -> Option<i64> {
    // SAFETY: AVAssetTrack and segment properties.
    unsafe {
        let segments = track.segments();
        let shown = segments.iter().find(|segment| !segment.isEmpty());
        shown.and_then(|segment| cmtime_to_flicks(segment.timeMapping().target.start))
    }
}

fn rate_from(min_duration: CMTime, nominal: f32) -> Option<FrameRate> {
    let nominal = frame_rate_from_f64(f64::from(nominal));
    if min_duration.flags.contains(CMTimeFlags::Valid)
        && min_duration.value > 0
        && min_duration.timescale > 0
    {
        let (mut num, mut den) = (min_duration.timescale as u64, min_duration.value as u64);
        let g = gcd(num, den);
        (num, den) = (num / g, den / g);
        if let (Ok(num), Ok(den)) = (u32::try_from(num), u32::try_from(den)) {
            let exact = FrameRate::new(num, den);
            // The shortest sample duration is exact only if the track's timescale
            // can express the rate (29.97 in a 600 timescale reads as 20/600 =
            // 30 fps); trust it only when it matches the snapped average.
            return match nominal {
                Some(n) if (n.as_f64() - exact.as_f64()).abs() > 0.01 => Some(n),
                _ => Some(exact),
            };
        }
    }
    nominal
}

fn gcd(mut a: u64, mut b: u64) -> u64 {
    while b != 0 {
        (a, b) = (b, a % b);
    }
    a.max(1)
}

fn reader_error(reader: &AVAssetReader) -> MediaError {
    // SAFETY: error query.
    let message = unsafe { reader.error() }
        .map(|e| e.localizedDescription().to_string())
        .unwrap_or_else(|| "AVAssetReader failed".into());
    platform_error(message)
}

impl MediaSource for AvSource {
    fn info(&self) -> &MediaInfo {
        self.display.info(&self.info)
    }

    fn decode_cpu(&mut self, request: &FrameRequest) -> Result<CpuFrame, MediaError> {
        let buffer = self.pixel_buffer(request.index)?;
        let video = self.info.video.as_ref().expect("movies have a picture");
        if let Some((bits, sub)) = native_yuv(&buffer) {
            let (layout, packed) = packed_yuv(&buffer, bits, sub)?;
            let (width, height) = (
                video.width.min(layout.width),
                video.height.min(layout.height),
            );
            let transform = crate::yuv::YuvTransform::new(&video.color, bits, width, height);
            let short = || platform_error("short picture");
            let (format, data) = if bits > 8 {
                // The GPU conversion's arithmetic on the CPU (same pixels).
                let data = crate::yuv::to_rgba_half(&packed, layout, width, height, &transform)
                    .ok_or_else(short)?;
                (PixelFormat::Rgba16Float, data)
            } else {
                // 8-bit BGRA, as VideoToolbox gave before (half the memory of
                // half floats), converted the same way as on the GPU.
                crate::yuv::to_rgb(&packed, layout, width, height, &transform).ok_or_else(short)?
            };
            return Ok(self.display.orientation.frame(CpuFrame {
                width,
                height,
                format,
                data,
                alpha: video.alpha,
                color: rgb_color(&video.color),
                pixel_aspect: video.pixel_aspect,
            }));
        }
        let format = match CVPixelBufferGetPixelFormatType(&buffer) {
            f if f == kCVPixelFormatType_32BGRA => PixelFormat::Bgra8,
            f if f == kCVPixelFormatType_64RGBAHalf => PixelFormat::Rgba16Float,
            other => {
                return Err(MediaError::Unsupported(format!(
                    "decoder pixel format '{}'",
                    fourcc(other)
                )));
            }
        };
        let width = CVPixelBufferGetWidth(&buffer) as u32;
        let height = CVPixelBufferGetHeight(&buffer) as u32;
        let row = (width * format.bytes_per_pixel()) as usize;
        let mut data = Vec::with_capacity(row * height as usize);
        // SAFETY: lock / read / unlock of a valid pixel buffer; rows are
        // `bytes_per_row` apart and at least `row` bytes long.
        unsafe {
            let status = CVPixelBufferLockBaseAddress(&buffer, CVPixelBufferLockFlags::ReadOnly);
            if status != kCVReturnSuccess {
                return Err(platform_error(format!(
                    "CVPixelBufferLockBaseAddress failed ({status})"
                )));
            }
            let base = CVPixelBufferGetBaseAddress(&buffer).cast::<u8>();
            let stride = CVPixelBufferGetBytesPerRow(&buffer);
            for y in 0..height as usize {
                data.extend_from_slice(std::slice::from_raw_parts(base.add(y * stride), row));
            }
            CVPixelBufferUnlockBaseAddress(&buffer, CVPixelBufferLockFlags::ReadOnly);
        }
        Ok(self.display.orientation.frame(CpuFrame {
            width,
            height,
            format,
            data,
            alpha: video.alpha,
            color: rgb_color(&video.color),
            pixel_aspect: video.pixel_aspect,
        }))
    }

    /// Keyframes from the sample table (no media data is read): every full
    /// sync sample, mapped through the track's edit list to frame indices.
    fn sync_frames(&mut self) -> Option<Vec<i64>> {
        let count = self.info.video.as_ref().and_then(|v| v.frame_count)?;
        // SAFETY: AVAssetTrack / AVSampleCursor queries.
        unsafe {
            if !self.track.canProvideSampleCursors() {
                return None;
            }
            // Media time → track time of the first non-empty edit.
            let offset = self
                .track
                .segments()
                .iter()
                .find(|segment| !segment.isEmpty())
                .and_then(|segment| {
                    let mapping = segment.timeMapping();
                    Some(
                        cmtime_to_flicks(mapping.target.start)?
                            - cmtime_to_flicks(mapping.source.start)?,
                    )
                })
                .unwrap_or(0);
            let cursor = self.track.makeSampleCursorAtFirstSampleInDecodeOrder()?;
            let mut sync = Vec::new();
            // A sample table cannot hold more samples than this; stop runaway loops.
            for _ in 0..count.saturating_mul(4).saturating_add(64) {
                if cursor.currentSampleSyncInfo().sampleIsFullSync.as_bool() {
                    let pts = cursor.presentationTimeStamp();
                    if let Some(flicks) = cmtime_to_flicks(pts) {
                        let index = self.rate.time_to_frame(Time::from_flicks(
                            flicks + offset - self.start_flicks + self.frame_duration_flicks() / 2,
                        ));
                        if (0..count as i64).contains(&index) {
                            sync.push(index);
                        }
                    }
                }
                if cursor.stepInDecodeOrderByCount(1) != 1 {
                    break;
                }
            }
            sync.sort_unstable();
            sync.dedup();
            Some(sync)
        }
    }

    fn decode_gpu(
        &mut self,
        request: &FrameRequest,
        gpu: &MediaGpu,
    ) -> Result<GpuFrame, MediaError> {
        let buffer = timing::time(Stage::Decode, || self.pixel_buffer(request.index))?;
        if let Some((bits, sub)) = native_yuv(&buffer) {
            let (luma, chroma) = timing::time(Stage::Upload, || self.wrap_yuv(gpu, &buffer, bits))?;
            let video = self.info.video.as_ref().expect("movies have a picture");
            let (luma_view, chroma_view) = (
                luma.create_view(&wgpu::TextureViewDescriptor::default()),
                chroma.create_view(&wgpu::TextureViewDescriptor::default()),
            );
            let converted = gpu.convert_planes(
                &YuvTextures {
                    orientation: self.display.orientation,
                    luma: &luma_view,
                    chroma: &chroma_view,
                    format: if bits > 8 {
                        wgpu::TextureFormat::R16Uint
                    } else {
                        wgpu::TextureFormat::R8Uint
                    },
                    bits,
                    width: video.width.min(luma.width()),
                    height: video.height.min(luma.height()),
                    color: video.color.clone(),
                    pixel_aspect: video.pixel_aspect,
                },
                request,
                None,
                sub.map(u32::from),
                None,
            );
            return converted.map(|(frame, _)| frame);
        }
        let (texture, format) = timing::time(Stage::Upload, || self.wrap(gpu, buffer))?;
        let video = self.info.video.as_ref().expect("movies have a picture");
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        gpu.convert_texture(
            &SourceTexture {
                orientation: self.display.orientation,
                view: &view,
                format,
                width: video.width.min(texture.width()),
                height: video.height.min(texture.height()),
                alpha: video.alpha,
                color: rgb_color(&video.color),
                pixel_aspect: video.pixel_aspect,
            },
            request,
        )
    }
}

impl AvSource {
    /// Asks for 4:2:0 from now on, if it was more. `false`: it was not.
    fn halve_chroma(&mut self) -> bool {
        let Some(&(_, bits, sub, full)) = PLANES
            .iter()
            .find(|(format, ..)| *format == self.pixel_format)
        else {
            return false;
        };
        self.cancel_reader();
        self.seeked = None;
        self.direct = Direct::Untried;
        self.pixel_format = plane_format(bits, crate::yuv::HALF, full);
        sub != crate::yuv::HALF
    }

    fn cancel_reader(&mut self) {
        if let Some(reader) = self.reader.take() {
            // SAFETY: cancelling is always allowed.
            unsafe { reader.reader.cancelReading() };
        }
    }
}

impl Drop for AvSource {
    fn drop(&mut self) {
        self.cancel_reader();
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use std::path::Path;
    use std::ptr::NonNull;

    use objc2_metal::MTLDevice as _;

    use super::AvSource;
    use crate::{
        AlphaMode, ColorInfo, CpuFrame, EncodeSettings, FrameRate, FrameRequest, MediaEncoders,
        MediaSource as _, PixelAspect, PixelFormat, VideoCodec,
    };

    /// Metal counts a frame once for each texture over it.
    #[test]
    fn decoded_frames_count_once_as_gpu_memory() {
        use objc2_core_video::{
            CVPixelBufferCreate, kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange,
        };
        let Some(ctx) = bae_gpu::testing::shared_context() else {
            return;
        };
        let gpu = crate::MediaGpu::new(ctx.clone());
        super::use_gpu(&ctx);
        let metal = || {
            // SAFETY: only a figure is read.
            unsafe {
                ctx.with_hal_device::<bae_gpu::wgpu::hal::api::Metal, _>(|d| {
                    d.raw_device().currentAllocatedSize() as u64
                })
            }
            .unwrap()
        };
        let mut cache = std::ptr::null_mut();
        let device =
            // SAFETY: only the device handle is cloned out of the closure.
            unsafe { ctx.with_hal_device::<bae_gpu::wgpu::hal::api::Metal, _>(|d| d.raw_device().clone()) }
                .unwrap();
        // SAFETY: a valid device; `cache` receives a +1 reference.
        let cache = unsafe {
            super::CVMetalTextureCache::create(
                None,
                None,
                &device,
                None,
                NonNull::from(&mut cache),
            );
            super::CFRetained::from_raw(NonNull::new(cache).unwrap())
        };
        let (width, height) = (3840, 2160);
        let frames = 40;
        let (metal_before, before) = (metal(), super::FRAMES.load(super::Ordering::Relaxed));
        let mut kept = Vec::new();
        for _ in 0..frames {
            let surface = super::CFDictionary::<super::CFType, super::CFType>::empty();
            // SAFETY: a CFString constant.
            let key: &super::CFType = unsafe { super::kCVPixelBufferIOSurfacePropertiesKey };
            let surface: &super::CFType = (*surface).as_ref();
            let attributes = super::CFDictionary::<super::CFType, super::CFType>::from_slices(
                &[key],
                &[surface],
            );
            let mut buffer = std::ptr::null_mut();
            // SAFETY: valid attributes; `buffer` receives a +1 reference.
            let buffer = unsafe {
                CVPixelBufferCreate(
                    None,
                    width,
                    height,
                    kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange,
                    Some(attributes.as_ref()),
                    NonNull::from(&mut buffer),
                );
                super::CFRetained::from_raw(NonNull::new(buffer).unwrap())
            };
            for (plane, part) in [(0, 1), (1, 2)] {
                let (metal, format) = [
                    (
                        super::MTLPixelFormat::R8Uint,
                        bae_gpu::wgpu::TextureFormat::R8Uint,
                    ),
                    (
                        super::MTLPixelFormat::RG8Uint,
                        bae_gpu::wgpu::TextureFormat::Rg8Uint,
                    ),
                ][plane];
                let (w, h) = (width / part, height / part);
                kept.push(
                    super::texture_from_plane(&gpu, &cache, &buffer, plane, metal, format, w, h)
                        .unwrap(),
                );
            }
        }
        let all = (frames * width * height * 3 / 2) as u64;
        assert!(metal() - metal_before >= 2 * all);
        let counted = super::FRAMES.load(super::Ordering::Relaxed) - before;
        assert!(
            (all..all * 11 / 10).contains(&counted),
            "{counted} of {all}"
        );
        let own = super::process_memory().unwrap().graphics;
        assert!(super::metal_memory().unwrap().used < metal());
        // A buffer of its own is in the kernel's count.
        let size = 256 << 20;
        let buffer = ctx
            .device()
            .create_buffer(&bae_gpu::wgpu::BufferDescriptor {
                label: None,
                size,
                usage: bae_gpu::wgpu::BufferUsages::MAP_WRITE
                    | bae_gpu::wgpu::BufferUsages::COPY_SRC,
                mapped_at_creation: true,
            });
        let bytes = vec![1; size as usize];
        buffer
            .slice(..)
            .get_mapped_range_mut()
            .unwrap()
            .copy_from_slice(&bytes);
        let grown = super::process_memory().unwrap().graphics - own;
        assert!((size / 2..size * 2).contains(&grown), "{grown} of {size}");
        drop((buffer, kept));
        ctx.wait_idle().unwrap();
        assert!(super::FRAMES.load(super::Ordering::Relaxed) < before + all / 2);
    }

    /// Red and blue rows by turns: 4:2:0 would mix them to purple.
    #[test]
    fn full_chroma_is_kept_row_by_row() {
        let gpu = bae_gpu::testing::shared_context().map(crate::MediaGpu::new);
        for (file, sub) in [
            ("h264-422-10-rows.mp4", [2, 1]),
            ("hevc-444-10-rows.mp4", [1, 1]),
        ] {
            let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
            let mut source = AvSource::open_checked(&fixtures.join(file)).unwrap();
            let buffer = source.pixel_buffer(0).unwrap();
            assert_eq!(super::native_yuv(&buffer), Some((10, sub)), "{file}");
            let request = FrameRequest::new(0);
            let mut frames = vec![source.decode_cpu(&request).unwrap()];
            if let Some(gpu) = &gpu {
                let frame = source.decode_gpu(&request, gpu).unwrap();
                frames.push(gpu.read_back(&frame).unwrap());
            }
            for frame in &frames {
                let [red, _, blue, _] = frame.pixel_f32(10, 32);
                assert!(red > 0.95 && blue < 0.05, "{file}: {red} {blue}");
                let [red, _, blue, _] = frame.pixel_f32(10, 31);
                assert!(red < 0.05 && blue > 0.95, "{file}: {red} {blue}");
            }
            // What the system cannot give in full still opens.
            assert!(source.halve_chroma());
            let buffer = source.pixel_buffer(0).unwrap();
            assert_eq!(super::native_yuv(&buffer), Some((10, crate::yuv::HALF)));
            assert!(!source.halve_chroma());
        }
    }

    /// The gray level of frame `index` of [`gray_movie`].
    pub(crate) fn gray(index: i64) -> f32 {
        (16 + 7 * index) as f32
    }

    /// The gray level of a decoded frame.
    pub(crate) fn level(frame: &CpuFrame) -> f32 {
        let [r, g, b, _] = frame.pixel_f32(8, 8);
        (r + g + b) / 3.0 * 255.0
    }

    /// A 30-frame 64×48 H.264 movie at 30 fps (BAE's encoder: B-frames,
    /// one keyframe), frame `i` a flat [`gray`] level.
    pub(crate) fn gray_movie(path: &Path) {
        let settings = EncodeSettings::new(path, VideoCodec::H264, 64, 48, FrameRate::FPS_30);
        let mut encoder = MediaEncoders::builtin().create(&settings).unwrap();
        for index in 0..30 {
            let level = gray(index) as u8;
            encoder
                .push_frame_owned(CpuFrame {
                    width: 64,
                    height: 48,
                    format: PixelFormat::Rgba8,
                    data: [level, level, level, 255].repeat(64 * 48),
                    alpha: AlphaMode::Opaque,
                    color: ColorInfo::srgb(),
                    pixel_aspect: PixelAspect::SQUARE,
                })
                .unwrap();
        }
        encoder.finish().unwrap();
    }

    #[track_caller]
    fn assert_frame(source: &mut AvSource, index: i64) {
        let frame = source.decode_cpu(&FrameRequest::new(index)).unwrap();
        let level = level(&frame);
        assert!(
            (level - gray(index)).abs() < 4.0,
            "frame {index}: level {level}"
        );
    }

    /// A reader that skips the frame asked for (its first one comes later)
    /// while the direct path is available: the frame is decoded directly
    /// instead of the later one being returned. (Readers play on after a
    /// direct seek here only because the test asks for it.)
    #[test]
    fn a_frame_a_new_reader_skips_is_decoded_directly() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("gray.mov");
        gray_movie(&path);
        let mut source = AvSource::open(&path).unwrap();
        source.play_with_readers = true;
        assert_frame(&mut source, 3);
        assert!(source.seeks_decode_directly());
        source.skip_frames = vec![(5, 1)];
        assert_frame(&mut source, 5);
        assert_eq!(source.skip_frames, [(5, 0)], "the reader skipped 5");
        assert_frame(&mut source, 6);
    }

    /// Without the direct path, a skipped frame is read again by a new
    /// reader from an earlier frame: after a seek (a single-frame range that
    /// delivered nothing) and while playing on (a later frame came first).
    #[test]
    fn a_frame_a_reader_skips_is_read_again_from_earlier() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("gray.mov");
        gray_movie(&path);
        let mut source = AvSource::open(&path).unwrap();
        source.set_direct_seeks(false);
        source.skip_frames = vec![(10, 1), (14, 1)];
        assert_frame(&mut source, 10);
        assert_frame(&mut source, 12);
        assert_frame(&mut source, 14);
        assert_eq!(source.skip_frames, [(10, 0), (14, 0)]);
        assert_frame(&mut source, 15);
    }

    /// A frame no reader delivers is an error, never another frame; the
    /// frames around it still decode.
    #[test]
    fn a_frame_no_reader_delivers_is_an_error() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("gray.mov");
        gray_movie(&path);
        let mut source = AvSource::open(&path).unwrap();
        source.set_direct_seeks(false);
        source.skip_frames = vec![(20, u32::MAX)];
        assert_frame(&mut source, 19);
        assert!(source.decode_cpu(&FrameRequest::new(20)).is_err());
        assert_frame(&mut source, 21);
        assert_frame(&mut source, 2);
        assert!(source.decode_cpu(&FrameRequest::new(20)).is_err());
    }
}
