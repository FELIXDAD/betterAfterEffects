//! macOS movie encoding: `AVAssetWriter` drives the VideoToolbox encoders
//! (hardware H.264 / HEVC on Apple silicon, ProRes in the media engine or in
//! software).
//!
//! Frames arrive as [`CpuFrame`]s (read back from the renderer) and are copied
//! into IOSurface-backed pixel buffers from the writer's pool: `420v` for 8-bit
//! H.264 / HEVC (`32BGRA` with alpha), `64RGBAHalf` for ProRes and 10-bit HEVC
//! so precision and alpha survive. Color tags come from the settings' H.273 code points; alpha is
//! written straight or premultiplied as requested (HEVC tags the mode, ProRes
//! has no flag for it, so readers must be told or guess).

use std::path::{Path, PathBuf};
use std::ptr::NonNull;

use objc2::rc::{Retained, autoreleasepool};
use objc2::runtime::AnyObject;
use objc2_av_foundation::{
    AVAssetWriter, AVAssetWriterInput, AVAssetWriterInputPixelBufferAdaptor, AVAssetWriterStatus,
    AVFileTypeMPEG4, AVFileTypeQuickTimeMovie, AVMediaTypeVideo, AVVideoAverageBitRateKey,
    AVVideoCodecKey, AVVideoCodecTypeAppleProRes422, AVVideoCodecTypeAppleProRes422HQ,
    AVVideoCodecTypeAppleProRes422LT, AVVideoCodecTypeAppleProRes422Proxy,
    AVVideoCodecTypeAppleProRes4444, AVVideoCodecTypeAppleProRes4444XQ, AVVideoCodecTypeH264,
    AVVideoCodecTypeHEVC, AVVideoCodecTypeHEVCWithAlpha, AVVideoColorPrimariesKey,
    AVVideoColorPropertiesKey, AVVideoCompressionPropertiesKey, AVVideoEncoderSpecificationKey,
    AVVideoExpectedSourceFrameRateKey, AVVideoHeightKey, AVVideoMaxKeyFrameIntervalKey,
    AVVideoPixelAspectRatioHorizontalSpacingKey, AVVideoPixelAspectRatioKey,
    AVVideoPixelAspectRatioVerticalSpacingKey, AVVideoProfileLevelKey, AVVideoQualityKey,
    AVVideoTransferFunctionKey, AVVideoWidthKey, AVVideoYCbCrMatrixKey,
};
use objc2_core_foundation::{CFRetained, CFString};
use objc2_core_media::CMTime;
use objc2_core_video::{
    CVAttachmentMode, CVColorPrimariesGetStringForIntegerCodePoint, CVPixelBuffer,
    CVPixelBufferGetBaseAddress, CVPixelBufferGetBaseAddressOfPlane, CVPixelBufferGetBytesPerRow,
    CVPixelBufferGetBytesPerRowOfPlane, CVPixelBufferGetHeight, CVPixelBufferGetHeightOfPlane,
    CVPixelBufferGetWidth, CVPixelBufferLockBaseAddress, CVPixelBufferLockFlags, CVPixelBufferPool,
    CVPixelBufferUnlockBaseAddress, CVTransferFunctionGetStringForIntegerCodePoint,
    CVYCbCrMatrixGetStringForIntegerCodePoint, kCVImageBufferColorPrimariesKey,
    kCVImageBufferTransferFunctionKey, kCVImageBufferYCbCrMatrixKey, kCVPixelBufferHeightKey,
    kCVPixelBufferIOSurfacePropertiesKey, kCVPixelBufferPixelFormatTypeKey, kCVPixelBufferWidthKey,
    kCVPixelFormatType_32BGRA, kCVPixelFormatType_64RGBAHalf,
    kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange, kCVReturnSuccess,
};
use objc2_foundation::{
    NSArray, NSDictionary, NSError, NSNumber, NSString, NSURL, NSUnderlyingErrorKey,
};
use objc2_video_toolbox::{
    VTCopySupportedPropertyDictionaryForEncoder, kVTAlphaChannelMode_PremultipliedAlpha,
    kVTAlphaChannelMode_StraightAlpha, kVTCompressionPropertyKey_AlphaChannelMode,
    kVTCompressionPropertyKey_DataRateLimits, kVTProfileLevel_HEVC_Main10_AutoLevel,
    kVTVideoEncoderSpecification_EnableHardwareAcceleratedVideoEncoder,
};

use crate::export::{
    EncodeOutput, EncodeSettings, Encoder, EncoderFormat, ProResProfile, VideoCodec,
    convert_frame_cow,
};
use crate::frame::{CpuFrame, PixelFormat};
use crate::meta::{AlphaMode, ColorInfo, ColorPrimaries, MatrixCoefficients};
use crate::source::MediaError;
use crate::watched::{self, Progress, UNANSWERED};

pub(super) fn writer_error(writer: &AVAssetWriter, what: &str) -> MediaError {
    // SAFETY: error query.
    let error = unsafe { writer.error() };
    // SAFETY: the writer's output URL, set when it was created.
    let path = unsafe { writer.outputURL() }
        .path()
        .map(|p| PathBuf::from(p.to_string()));
    let detail = error
        .as_ref()
        .map(|e| e.localizedDescription().to_string())
        .unwrap_or_else(|| "unknown error".into());
    platform_error(error.as_deref(), path, format!("{what}: {detail}"))
}

/// An AVAssetWriter failure: [`MediaError::Write`] when the file system is the
/// cause (a full disk, no permission, a read-only volume, a missing folder),
/// so callers can say so in their own words instead of the framework's text
/// (#302); [`MediaError::Platform`] otherwise. Both keep `message`.
pub(super) fn platform_error(
    error: Option<&NSError>,
    path: Option<PathBuf>,
    message: String,
) -> MediaError {
    match (error.and_then(file_system_kind), path) {
        (Some(kind), Some(path)) => MediaError::Write {
            path,
            source: std::io::Error::new(kind, format!("AVAssetWriter: {message}")),
        },
        _ => MediaError::Platform {
            framework: "AVAssetWriter",
            message,
        },
    }
}

/// The I/O error kind behind `error` (or the errors under it) when writing
/// failed because of the file system.
fn file_system_kind(error: &NSError) -> Option<std::io::ErrorKind> {
    use std::io::ErrorKind;
    // AVErrorDiskFull; NSFileWriteOutOfSpaceError, NSFileWriteNoPermissionError,
    // NSFileWriteVolumeReadOnlyError, NSFileNoSuchFileError.
    const AV_ERROR_DISK_FULL: isize = -11807;
    let kind = match (error.domain().to_string().as_str(), error.code()) {
        ("AVFoundationErrorDomain", AV_ERROR_DISK_FULL) => Some(ErrorKind::StorageFull),
        ("NSCocoaErrorDomain", 640) => Some(ErrorKind::StorageFull),
        ("NSCocoaErrorDomain", 513) => Some(ErrorKind::PermissionDenied),
        ("NSCocoaErrorDomain", 642) => Some(ErrorKind::ReadOnlyFilesystem),
        ("NSCocoaErrorDomain", 4) => Some(ErrorKind::NotFound),
        ("NSPOSIXErrorDomain", errno) => i32::try_from(errno)
            .ok()
            .map(|errno| std::io::Error::from_raw_os_error(errno).kind())
            .filter(|kind| {
                matches!(
                    kind,
                    ErrorKind::StorageFull
                        | ErrorKind::QuotaExceeded
                        | ErrorKind::PermissionDenied
                        | ErrorKind::ReadOnlyFilesystem
                        | ErrorKind::NotFound
                )
            }),
        _ => None,
    };
    kind.or_else(|| {
        // SAFETY: reading the error's user info.
        let underlying = unsafe { error.userInfo().objectForKey(NSUnderlyingErrorKey) }?;
        file_system_kind(underlying.downcast_ref::<NSError>()?)
    })
}

/// Bridges a CoreFoundation string to `NSString` (toll-free).
fn ns(s: &CFString) -> &NSString {
    // SAFETY: CFString and NSString are toll-free bridged.
    unsafe { &*std::ptr::from_ref(s).cast::<NSString>() }
}

pub(super) fn any<T: AsRef<AnyObject> + ?Sized>(obj: &T) -> &AnyObject {
    obj.as_ref()
}

pub(super) fn dict(
    entries: &[(&NSString, &AnyObject)],
) -> Retained<NSDictionary<NSString, AnyObject>> {
    let keys: Vec<&NSString> = entries.iter().map(|(k, _)| *k).collect();
    let values: Vec<&AnyObject> = entries.iter().map(|(_, v)| *v).collect();
    NSDictionary::from_slices(&keys, &values)
}

/// `true` for settings the AVFoundation encoder handles.
fn movie_codec(settings: &EncodeSettings) -> bool {
    let mp4 = is_mp4(&settings.path);
    match settings.codec {
        VideoCodec::H264 | VideoCodec::Hevc => true,
        // ProRes lives in QuickTime files only.
        VideoCodec::ProRes(_) => !mp4,
        VideoCodec::Png
        | VideoCodec::Animation
        | VideoCodec::Exr(_)
        | VideoCodec::Tiff(_)
        | VideoCodec::Jpeg(_) => false,
    }
}

fn is_mp4(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| matches!(e.to_ascii_lowercase().as_str(), "mp4" | "m4v"))
}

/// Prepare the system codecs one at a time on the low-priority warm-up thread.
pub struct EncoderWarmUp;

impl bae_gpu::WarmUp for EncoderWarmUp {
    fn name(&self) -> &str {
        "QuickTime encoders"
    }

    fn run(&self, _: &std::sync::Arc<bae_gpu::GpuContext>) -> Result<(), String> {
        use objc2_core_media::{
            kCMVideoCodecType_AppleProRes422, kCMVideoCodecType_AppleProRes422HQ,
            kCMVideoCodecType_AppleProRes4444, kCMVideoCodecType_H264, kCMVideoCodecType_HEVC,
        };

        let mut errors = Vec::new();
        for codec in [
            kCMVideoCodecType_H264,
            kCMVideoCodecType_AppleProRes422,
            kCMVideoCodecType_AppleProRes422HQ,
            kCMVideoCodecType_AppleProRes4444,
            kCMVideoCodecType_HEVC,
        ] {
            if let Err(error) = prepare_codec(codec) {
                errors.push(error);
            }
        }
        if errors.is_empty() {
            Ok(())
        } else {
            Err(errors.join(", "))
        }
    }
}

fn prepare_codec(codec: objc2_core_media::CMVideoCodecType) -> Result<(), String> {
    use objc2_core_foundation::{CFBoolean, CFDictionary};
    use objc2_video_toolbox::VTCompressionSession;

    // SAFETY: the key is a process-lifetime VideoToolbox constant.
    let hardware = CFDictionary::from_slices(
        &[unsafe { kVTVideoEncoderSpecification_EnableHardwareAcceleratedVideoEncoder }],
        &[CFBoolean::new(true)],
    );
    let mut raw = std::ptr::null_mut();
    // SAFETY: no frames or callbacks are scheduled. The session is owned by
    // this worker and invalidated before preparing the next codec.
    let status = unsafe {
        let created = VTCompressionSession::create(
            None,
            128,
            128,
            codec,
            Some(hardware.as_opaque()),
            None,
            None,
            None,
            std::ptr::null_mut(),
            NonNull::from(&mut raw),
        );
        let Some(ptr) = NonNull::new(raw) else {
            return Err(format!("VTCompressionSessionCreate({codec:#x}): {created}"));
        };
        let session = CFRetained::from_raw(ptr);
        let status = if created == 0 {
            session.prepare_to_encode_frames()
        } else {
            created
        };
        session.invalidate();
        status
    };
    if status == 0 {
        Ok(())
    } else {
        Err(format!("prepare encoder {codec:#x}: {status}"))
    }
}

/// Encoder format for QuickTime / MPEG-4 movies through AVFoundation.
#[derive(Debug, Default, Clone, Copy)]
pub struct AvWriterFormat;

impl EncoderFormat for AvWriterFormat {
    fn id(&self) -> &str {
        "avfoundation"
    }

    fn supports(&self, settings: &EncodeSettings) -> bool {
        movie_codec(settings)
    }

    fn create(&self, settings: &EncodeSettings) -> Result<Box<dyn Encoder>, MediaError> {
        let encoder = autoreleasepool(|_| AvWriterEncoder::new(settings))?;
        Ok(Box::new(encoder))
    }
}

/// A movie being written. AVFoundation leaves the pictures it was given with
/// the thread until that ends or empties its pool: every call that hands it
/// something has a pool of its own, or a render queue keeps some of each of
/// its movies (#1787).
pub struct AvWriterEncoder {
    settings: EncodeSettings,
    writer: Retained<AVAssetWriter>,
    input: Retained<AVAssetWriterInput>,
    audio: Option<super::audio_input::AudioInput>,
    adaptor: Retained<AVAssetWriterInputPixelBufferAdaptor>,
    pixel_format: PixelFormat,
    /// The pool's buffers are 8-bit 4:2:0, not `pixel_format`.
    planar: bool,
    frame_alpha: AlphaMode,
    tags: ColorTags,
    frames: u64,
    /// Audio handed over but not yet taken by the writer: appended as soon as
    /// its input is ready, never waited for (#793).
    pending_audio: std::collections::VecDeque<crate::AudioBuffer>,
    /// No more audio follows; the input is marked finished once the queue
    /// is written (`audio_finished`).
    audio_complete: bool,
    audio_finished: bool,
    /// The encoder does not answer any more.
    given_up: bool,
}

// SAFETY: the AVFoundation objects are only used through `&mut self` / `self`,
// i.e. by one thread at a time; AVAssetWriter does not require a specific thread.
unsafe impl Send for AvWriterEncoder {}

impl AvWriterEncoder {
    /// Creates the file and starts a writing session.
    pub fn new(settings: &EncodeSettings) -> Result<Self, MediaError> {
        settings.validate()?;
        if !movie_codec(settings) {
            return Err(MediaError::Unsupported(format!(
                "{:?} in {}",
                settings.codec,
                settings.path.display()
            )));
        }
        let path = &settings.path;
        if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
            std::fs::create_dir_all(dir).map_err(|e| MediaError::io(dir, e))?;
        }
        // AVAssetWriter refuses to overwrite.
        if path.exists() {
            std::fs::remove_file(path).map_err(|e| MediaError::io(path, e))?;
        }
        let path_str = path
            .to_str()
            .ok_or_else(|| MediaError::Unsupported("output path is not UTF-8".into()))?;

        let ten_bit = matches!(settings.codec, VideoCodec::Hevc) && settings.bit_depth > 8;
        let (pixel_format, cv_format) =
            if matches!(settings.codec, VideoCodec::ProRes(_)) || ten_bit {
                (PixelFormat::Rgba16Float, kCVPixelFormatType_64RGBAHalf)
            } else if settings.has_alpha() {
                (PixelFormat::Bgra8, kCVPixelFormatType_32BGRA)
            } else {
                // Converted here: VideoToolbox rounds codes down.
                (
                    PixelFormat::Bgra8,
                    kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange,
                )
            };
        // ProRes carries no alpha-mode flag: write what was asked (AE's
        // default for "High Quality with Alpha" is premultiplied); HEVC tags it.
        let frame_alpha = match settings.alpha {
            AlphaMode::Opaque | AlphaMode::Ignore => AlphaMode::Opaque,
            alpha => alpha,
        };

        // SAFETY: plain AVFoundation calls with valid arguments; the statics
        // are provided by AVFoundation / CoreVideo / VideoToolbox.
        unsafe {
            let url = NSURL::fileURLWithPath(&NSString::from_str(path_str));
            let file_type = if is_mp4(path) {
                AVFileTypeMPEG4
            } else {
                AVFileTypeQuickTimeMovie
            }
            .expect("AVFoundation file types");
            let writer = AVAssetWriter::assetWriterWithURL_fileType_error(&url, file_type)
                .map_err(|e| {
                    let message = e.localizedDescription().to_string();
                    platform_error(Some(&e), Some(path.to_owned()), message)
                })?;
            writer.setMovieTimeScale(settings.frame_rate.num as i32);

            let media_type = AVMediaTypeVideo.expect("AVMediaTypeVideo");
            let mut rate = RateControl::of(settings);
            let mut output_settings = video_settings(settings, rate);
            // An input made with settings the writer cannot apply raises an
            // exception.
            if rate != RateControl::Average
                && !writer.canApplyOutputSettings_forMediaType(Some(&output_settings), media_type)
            {
                tracing::warn!(
                    "{:?}: the writer takes no {rate:?} bit rate",
                    settings.codec
                );
                rate = RateControl::Average;
                output_settings = video_settings(settings, rate);
            }
            let input = AVAssetWriterInput::assetWriterInputWithMediaType_outputSettings(
                media_type,
                Some(&output_settings),
            );
            input.setExpectsMediaDataInRealTime(false);
            input.setMediaTimeScale(settings.frame_rate.num as i32);
            if !writer.canAddInput(&input) {
                return Err(writer_error(&writer, "cannot add the video input"));
            }
            writer.addInput(&input);
            let audio = settings
                .audio
                .as_ref()
                .map(|a| super::audio_input::AudioInput::add(&writer, a))
                .transpose()?;
            // MPEG-4 files have no such track.
            let timecode = if is_mp4(path) {
                None
            } else {
                super::timecode::TimecodeInput::add(&writer, &input, settings)?
            };

            let format = NSNumber::new_u32(cv_format);
            let width = NSNumber::new_u32(settings.width);
            let height = NSNumber::new_u32(settings.height);
            let iosurface = NSDictionary::<NSString, AnyObject>::new();
            let attributes = dict(&[
                (ns(kCVPixelBufferPixelFormatTypeKey), any(&*format)),
                (ns(kCVPixelBufferWidthKey), any(&*width)),
                (ns(kCVPixelBufferHeightKey), any(&*height)),
                (ns(kCVPixelBufferIOSurfacePropertiesKey), any(&*iosurface)),
            ]);
            let adaptor = AVAssetWriterInputPixelBufferAdaptor::assetWriterInputPixelBufferAdaptorWithAssetWriterInput_sourcePixelBufferAttributes(
                &input,
                Some(&attributes),
            );
            if !writer.startWriting() {
                return Err(writer_error(&writer, "cannot start writing"));
            }
            writer.startSessionAtSourceTime(CMTime::new(0, settings.frame_rate.num as i32));
            if let Some(timecode) = timecode {
                timecode.write(&writer)?;
            }
            Ok(AvWriterEncoder {
                settings: EncodeSettings {
                    // What the encoder took.
                    constant_bit_rate: rate == RateControl::Constant,
                    ..settings.clone()
                },
                writer,
                input,
                adaptor,
                pixel_format,
                planar: cv_format == kCVPixelFormatType_420YpCbCr8BiPlanarVideoRange,
                frame_alpha,
                tags: ColorTags::of(&settings.color),
                audio,
                frames: 0,
                pending_audio: Default::default(),
                audio_complete: false,
                audio_finished: false,
                given_up: false,
            })
        }
    }

    fn pixel_buffer(
        &self,
        bytes: &[u8],
        source_stride: usize,
    ) -> Result<CFRetained<CVPixelBuffer>, MediaError> {
        let row = self.settings.width as usize * self.pixel_format.bytes_per_pixel() as usize;
        let rows = self.settings.height as usize;
        if source_stride < row || bytes.len() / source_stride < rows {
            return Err(MediaError::Unsupported("invalid source row layout".into()));
        }
        // SAFETY: the pool exists once writing started; the buffer is locked
        // while written, rows are `stride` apart and at least `row` bytes long.
        unsafe {
            let pool = self
                .adaptor
                .pixelBufferPool()
                .ok_or_else(|| writer_error(&self.writer, "no pixel buffer pool"))?;
            let mut out: *mut CVPixelBuffer = std::ptr::null_mut();
            let status =
                CVPixelBufferPool::create_pixel_buffer(None, &pool, NonNull::from(&mut out));
            let buffer = NonNull::new(out)
                .filter(|_| status == kCVReturnSuccess)
                .map(|ptr| CFRetained::from_raw(ptr))
                .ok_or_else(|| MediaError::Platform {
                    framework: "CoreVideo",
                    message: format!("CVPixelBufferPoolCreatePixelBuffer failed ({status})"),
                })?;
            if CVPixelBufferLockBaseAddress(&buffer, CVPixelBufferLockFlags(0)) != kCVReturnSuccess
            {
                return Err(writer_error(&self.writer, "cannot lock pixel buffer"));
            }
            if self.planar {
                let filled = self.fill_planes(&buffer, bytes, source_stride);
                CVPixelBufferUnlockBaseAddress(&buffer, CVPixelBufferLockFlags(0));
                filled?;
                self.tags.attach(&buffer);
                return Ok(buffer);
            }
            let base = CVPixelBufferGetBaseAddress(&buffer).cast::<u8>();
            let stride = CVPixelBufferGetBytesPerRow(&buffer);
            if base.is_null() || stride < row {
                CVPixelBufferUnlockBaseAddress(&buffer, CVPixelBufferLockFlags(0));
                return Err(writer_error(&self.writer, "invalid pixel buffer layout"));
            }
            if stride == row && source_stride == row {
                std::ptr::copy_nonoverlapping(bytes.as_ptr(), base, row * rows);
            } else {
                for y in 0..rows {
                    std::ptr::copy_nonoverlapping(
                        bytes.as_ptr().add(y * source_stride),
                        base.add(y * stride),
                        row,
                    );
                }
            }
            CVPixelBufferUnlockBaseAddress(&buffer, CVPixelBufferLockFlags(0));
            self.tags.attach(&buffer);
            Ok(buffer)
        }
    }

    /// Converts BGRA rows into the two planes of `buffer`.
    ///
    /// # Safety
    ///
    /// `buffer` is locked for writing and used by nobody else.
    unsafe fn fill_planes(
        &self,
        buffer: &CVPixelBuffer,
        bytes: &[u8],
        source_stride: usize,
    ) -> Result<(), MediaError> {
        let (width, height) = (self.settings.width, self.settings.height);
        // SAFETY: a locked plane is `rows` rows of `stride` bytes.
        let plane = |index: usize, rows: usize| unsafe {
            let base = CVPixelBufferGetBaseAddressOfPlane(buffer, index).cast::<u8>();
            let stride = CVPixelBufferGetBytesPerRowOfPlane(buffer, index);
            if base.is_null()
                || stride < width as usize
                || CVPixelBufferGetHeightOfPlane(buffer, index) < rows
            {
                return Err(writer_error(&self.writer, "invalid pixel buffer layout"));
            }
            // The last row may end with the picture.
            let len = stride * (rows - 1) + width as usize;
            Ok((std::slice::from_raw_parts_mut(base, len), stride))
        };
        let (luma, luma_stride) = plane(0, height as usize)?;
        let (chroma, chroma_stride) = plane(1, height as usize / 2)?;
        crate::yuv::nv12_from_bgra(
            bytes,
            source_stride,
            [width, height],
            matrix_of(&self.settings.color),
            crate::yuv::Nv12 {
                luma,
                luma_stride,
                chroma,
                chroma_stride,
            },
        );
        Ok(())
    }

    fn append_rows(&mut self, bytes: &[u8], stride: usize) -> Result<(), MediaError> {
        let buffer = self.pixel_buffer(bytes, stride)?;
        self.append(&buffer)
    }

    /// Appends a decoder's picture as it is (an exact trim hands over the
    /// decoder's own 4:2:0): the encoder converts it, with the color tags it
    /// carries, without a round trip through RGB. `false` when it is not the
    /// output's size; nothing is written then.
    pub(super) fn push_pixel_buffer(&mut self, buffer: &CVPixelBuffer) -> Result<bool, MediaError> {
        let size = (
            CVPixelBufferGetWidth(buffer) as u32,
            CVPixelBufferGetHeight(buffer) as u32,
        );
        if size != (self.settings.width, self.settings.height) {
            return Ok(false);
        }
        self.append(buffer)?;
        Ok(true)
    }

    /// Appends the next frame's picture.
    fn append(&mut self, buffer: &CVPixelBuffer) -> Result<(), MediaError> {
        // The writer interleaves: with uncompressed audio it takes the next
        // frame only once audio ahead of it is in, so queued audio goes in
        // while the frame waits (#793: PCM audio deadlocked the export).
        let mut progress = Progress::of(&self.settings.path);
        // SAFETY: status queries on a writing session.
        while !unsafe { self.input.isReadyForMoreMediaData() } {
            if progress.quiet() >= UNANSWERED {
                return Err(self.unanswered());
            }
            // SAFETY: a status query on a writing session.
            if unsafe { self.writer.status() } == AVAssetWriterStatus::Failed {
                return Err(writer_error(&self.writer, "encoding failed"));
            }
            if !self.drain_audio()? {
                std::thread::sleep(std::time::Duration::from_millis(1));
            }
        }
        let rate = self.settings.frame_rate;
        // SAFETY: building a time and appending a pool buffer to a writing session.
        let appended = unsafe {
            let time = CMTime::new(self.frames as i64 * i64::from(rate.den), rate.num as i32);
            self.adaptor
                .appendPixelBuffer_withPresentationTime(buffer, time)
        };
        if !appended {
            return Err(writer_error(&self.writer, "cannot append a frame"));
        }
        self.frames += 1;
        Ok(())
    }

    /// Appends queued audio while its input takes it; whether any went in.
    fn drain_audio(&mut self) -> Result<bool, MediaError> {
        let Some(audio) = self.audio.as_mut() else {
            return Ok(false);
        };
        let mut appended = false;
        // SAFETY: a status query on a writing session.
        while !self.pending_audio.is_empty() && unsafe { audio.input.isReadyForMoreMediaData() } {
            let pcm = self.pending_audio.pop_front().expect("queued audio");
            audio.append(&self.writer, &pcm)?;
            appended = true;
        }
        // All of it is in: the writer stops waiting for audio past its end.
        if self.audio_complete && self.pending_audio.is_empty() && !self.audio_finished {
            // SAFETY: closing one input of a writing session.
            unsafe { audio.input.markAsFinished() };
            self.audio_finished = true;
            appended = true;
        }
        Ok(appended)
    }

    /// The encoder is given up. Its writer is not even released: that waits
    /// for it, or removes the file.
    fn unanswered(&mut self) -> MediaError {
        if !self.given_up {
            self.given_up = true;
            let _ = Retained::into_raw(self.writer.clone());
        }
        MediaError::Unanswered {
            path: self.settings.path.clone(),
        }
    }

    /// Whether `input` takes samples; `false` when the encoder does not
    /// answer any more.
    fn wait_ready(&self, input: &AVAssetWriterInput) -> Result<bool, MediaError> {
        let mut progress = Progress::of(&self.settings.path);
        // SAFETY: status queries on a writing session.
        unsafe {
            while !input.isReadyForMoreMediaData() {
                if progress.quiet() >= UNANSWERED {
                    return Ok(false);
                }
                if self.writer.status() == AVAssetWriterStatus::Failed {
                    return Err(writer_error(&self.writer, "encoding failed"));
                }
                std::thread::sleep(std::time::Duration::from_millis(1));
            }
        }
        Ok(true)
    }

    fn close(self: Box<Self>) -> Result<EncodeOutput, MediaError> {
        let mut this = self;
        if this.given_up {
            return Err(this.unanswered());
        }
        // SAFETY: closing a writing session.
        unsafe {
            // The video ends first, so the writer takes the rest of the audio.
            this.input.markAsFinished();
            while !this.pending_audio.is_empty() {
                let input = &this.audio.as_ref().expect("configured audio").input;
                if !this.wait_ready(input)? {
                    return Err(this.unanswered());
                }
                this.drain_audio()?;
            }
            if let Some(audio) = &this.audio
                && !this.audio_finished
            {
                audio.input.markAsFinished();
            }
            // Where the last frame and the timecode end: a movie of one frame
            // would last two without it.
            let rate = this.settings.frame_rate;
            let end = this.frames as i64 * i64::from(rate.den);
            let end = CMTime::new(end, rate.num as i32);
            let Some(finished) = finish_writing(&this.writer, end, &this.settings.path)? else {
                return Err(this.unanswered());
            };
            if !finished || this.writer.status() != AVAssetWriterStatus::Completed {
                return Err(writer_error(&this.writer, "cannot finish the movie"));
            }
        }
        if matches!(this.settings.codec, VideoCodec::ProRes(p) if p.supports_alpha()) {
            let path = &this.settings.path;
            let found =
                crate::mp4::one_description(path).map_err(|e| MediaError::write(path, e))?;
            if found == crate::mp4::Descriptions::Differ {
                let message = "the frames differ in more than their alpha channel".to_owned();
                return Err(platform_error(None, Some(path.to_owned()), message));
            }
        }
        Ok(EncodeOutput {
            files: vec![this.settings.path.clone()],
            frames: this.frames,
            stats: crate::export::EncodeStats {
                threads: 1,
                ..Default::default()
            },
        })
    }
}

fn prores_codec(profile: ProResProfile) -> Option<&'static NSString> {
    // SAFETY: extern statics provided by AVFoundation.
    unsafe {
        match profile {
            ProResProfile::Proxy => AVVideoCodecTypeAppleProRes422Proxy,
            ProResProfile::Lt => AVVideoCodecTypeAppleProRes422LT,
            ProResProfile::Standard => AVVideoCodecTypeAppleProRes422,
            ProResProfile::Hq => AVVideoCodecTypeAppleProRes422HQ,
            ProResProfile::P4444 => AVVideoCodecTypeAppleProRes4444,
            ProResProfile::P4444Xq => AVVideoCodecTypeAppleProRes4444XQ,
        }
    }
}

/// The CoreVideo / AVFoundation string for an H.273 code point, falling back
/// to BT.709 when there is none.
fn color_string(
    code: u8,
    lookup: extern "C-unwind" fn(i32) -> Option<CFRetained<CFString>>,
) -> CFRetained<CFString> {
    lookup(i32::from(code))
        .or_else(|| lookup(1))
        .expect("CoreVideo knows BT.709")
}

/// The movie's matrix: it follows the primaries when `color` leaves it open
/// (frames are RGB).
fn matrix_of(color: &ColorInfo) -> MatrixCoefficients {
    match color.matrix {
        MatrixCoefficients::Identity | MatrixCoefficients::Unspecified => match color.primaries {
            ColorPrimaries::Bt2020 => MatrixCoefficients::Bt2020Ncl,
            ColorPrimaries::Bt601Pal | ColorPrimaries::Bt601Ntsc => MatrixCoefficients::Bt601,
            _ => MatrixCoefficients::Bt709,
        },
        other => other,
    }
}

/// The code points of a movie's colours as CoreVideo and AVFoundation name
/// them.
struct ColorTags {
    primaries: CFRetained<CFString>,
    transfer: CFRetained<CFString>,
    matrix: CFRetained<CFString>,
}

impl ColorTags {
    fn of(color: &ColorInfo) -> Self {
        let matrix = matrix_of(color);
        ColorTags {
            primaries: color_string(
                color.primaries.to_cicp(),
                CVColorPrimariesGetStringForIntegerCodePoint,
            ),
            transfer: color_string(
                color.transfer.to_cicp(),
                CVTransferFunctionGetStringForIntegerCodePoint,
            ),
            matrix: color_string(matrix.to_cicp(), CVYCbCrMatrixGetStringForIntegerCodePoint),
        }
    }

    /// Tags a picture handed to the encoder. An untagged RGB one is converted
    /// with the BT.709 matrix whatever the movie is tagged with.
    fn attach(&self, buffer: &CVPixelBuffer) {
        // SAFETY: the keys take these CoreVideo strings.
        unsafe {
            for (key, value) in [
                (kCVImageBufferColorPrimariesKey, &self.primaries),
                (kCVImageBufferTransferFunctionKey, &self.transfer),
                (kCVImageBufferYCbCrMatrixKey, &self.matrix),
            ] {
                buffer.set_attachment(key, value, CVAttachmentMode::ShouldPropagate);
            }
        }
    }
}

/// How the long-GOP encoders are given [`EncodeSettings::bit_rate`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RateControl {
    /// As the average of the movie (AE's VBR, 1 pass).
    Average,
    /// As VideoToolbox's constant bit rate: quiet pictures are padded up to
    /// it (AE's CBR). macOS 13 and the hardware encoders of Apple silicon.
    Constant,
    /// As the average that no second may exceed: the nearest an encoder
    /// without a constant bit rate comes to it.
    Capped,
}

impl RateControl {
    /// What `settings` ask for, as far as their encoder has it. Not every
    /// encoder has a constant bit rate (Intel Macs, the software ones,
    /// macOS 12), and the writer leaves out what its encoder does not know
    /// without a word: the movie would have no bit rate at all.
    fn of(settings: &EncodeSettings) -> Self {
        if !settings.constant_bit_rate || settings.bit_rate.is_none() {
            return RateControl::Average;
        }
        let properties = encoder_properties(settings);
        let has = |key| {
            properties
                .as_ref()
                .is_some_and(|properties| has_property(properties, key))
        };
        let rate = if has(CONSTANT_BIT_RATE_KEY) {
            RateControl::Constant
        } else if has("DataRateLimits") {
            RateControl::Capped
        } else {
            RateControl::Average
        };
        if rate != RateControl::Constant {
            tracing::warn!(
                "{:?}: no constant bit rate in this encoder, {rate:?} instead",
                settings.codec
            );
        }
        rate
    }
}

/// `kVTCompressionPropertyKey_ConstantBitRate`. By its value: the symbol is
/// new in macOS 13, and a program that names it does not start on macOS 12.
const CONSTANT_BIT_RATE_KEY: &str = "ConstantBitRate";

/// Whether an encoder has the compression property `key`.
fn has_property(properties: &objc2_core_foundation::CFDictionary, key: &'static str) -> bool {
    let key = CFString::from_static_str(key);
    // SAFETY: the keys of an encoder's properties are strings.
    unsafe { properties.contains_ptr_key(std::ptr::from_ref(&*key).cast()) }
}

/// The compression properties of the encoder the writer uses for
/// `settings` (the hardware one where there is one).
fn encoder_properties(
    settings: &EncodeSettings,
) -> Option<CFRetained<objc2_core_foundation::CFDictionary>> {
    use objc2_core_foundation::{CFBoolean, CFDictionary};
    use objc2_core_media::{
        kCMVideoCodecType_H264, kCMVideoCodecType_HEVC, kCMVideoCodecType_HEVCWithAlpha,
    };

    let codec = match settings.codec {
        VideoCodec::H264 => kCMVideoCodecType_H264,
        VideoCodec::Hevc if settings.has_alpha() => kCMVideoCodecType_HEVCWithAlpha,
        VideoCodec::Hevc => kCMVideoCodecType_HEVC,
        _ => return None,
    };
    // SAFETY: the key is a process-lifetime VideoToolbox constant.
    let hardware = CFDictionary::from_slices(
        &[unsafe { kVTVideoEncoderSpecification_EnableHardwareAcceleratedVideoEncoder }],
        &[CFBoolean::new(true)],
    );
    let mut properties = std::ptr::null();
    // SAFETY: a valid out pointer; the dictionary it gets is ours to release.
    unsafe {
        VTCopySupportedPropertyDictionaryForEncoder(
            settings.width as i32,
            settings.height as i32,
            codec,
            Some(hardware.as_opaque()),
            std::ptr::null_mut(),
            &mut properties,
        );
        NonNull::new(properties.cast_mut()).map(|properties| CFRetained::from_raw(properties))
    }
}

/// The `outputSettings` dictionary of the video input.
fn video_settings(
    settings: &EncodeSettings,
    rate: RateControl,
) -> Retained<NSDictionary<NSString, AnyObject>> {
    // SAFETY: extern statics provided by AVFoundation / VideoToolbox.
    unsafe {
        let codec = match settings.codec {
            VideoCodec::H264 => AVVideoCodecTypeH264,
            VideoCodec::Hevc if settings.has_alpha() => AVVideoCodecTypeHEVCWithAlpha,
            VideoCodec::Hevc => AVVideoCodecTypeHEVC,
            VideoCodec::ProRes(profile) => prores_codec(profile),
            VideoCodec::Png
            | VideoCodec::Animation
            | VideoCodec::Exr(_)
            | VideoCodec::Tiff(_)
            | VideoCodec::Jpeg(_) => None,
        }
        .expect("AVFoundation codec type");
        let width = NSNumber::new_u32(settings.width);
        let height = NSNumber::new_u32(settings.height);

        let ColorTags {
            primaries,
            transfer,
            matrix,
        } = ColorTags::of(&settings.color);
        let color_properties = dict(&[
            (AVVideoColorPrimariesKey.unwrap(), any(ns(&primaries))),
            (AVVideoTransferFunctionKey.unwrap(), any(ns(&transfer))),
            (AVVideoYCbCrMatrixKey.unwrap(), any(ns(&matrix))),
        ]);

        let mut entries: Vec<(&NSString, &AnyObject)> = vec![
            (AVVideoCodecKey.unwrap(), any(codec)),
            (AVVideoWidthKey.unwrap(), any(&*width)),
            (AVVideoHeightKey.unwrap(), any(&*height)),
            (AVVideoColorPropertiesKey.unwrap(), any(&*color_properties)),
        ];

        let par_h = NSNumber::new_u32(settings.pixel_aspect.num);
        let par_v = NSNumber::new_u32(settings.pixel_aspect.den);
        let par = dict(&[
            (
                AVVideoPixelAspectRatioHorizontalSpacingKey.unwrap(),
                any(&*par_h),
            ),
            (
                AVVideoPixelAspectRatioVerticalSpacingKey.unwrap(),
                any(&*par_v),
            ),
        ]);
        if !settings.pixel_aspect.is_square() {
            entries.push((AVVideoPixelAspectRatioKey.unwrap(), any(&*par)));
        }

        // Compression properties and the hardware encoder only apply to the
        // long-GOP codecs; ProRes rejects unknown keys.
        let bit_rate = settings.bit_rate.map(NSNumber::new_u64);
        let quality = settings
            .quality
            .map(|q| NSNumber::new_f32(q.clamp(0.0, 1.0)));
        let keyframes = settings
            .effective_keyframe_interval()
            .map(NSNumber::new_u32);
        let alpha_mode = if settings.alpha == AlphaMode::Premultiplied {
            kVTAlphaChannelMode_PremultipliedAlpha
        } else {
            kVTAlphaChannelMode_StraightAlpha
        };
        let compression;
        let hardware_on = NSNumber::new_bool(true);
        let encoder_spec;
        let constant_key = NSString::from_str(CONSTANT_BIT_RATE_KEY);
        let frame_rate = NSNumber::new_f64(settings.frame_rate.as_f64());
        // No second with more bytes than the bit rate gives it.
        let limits = settings.bit_rate.map(|rate| {
            NSArray::from_retained_slice(&[NSNumber::new_u64(rate / 8), NSNumber::new_f64(1.0)])
        });
        if matches!(settings.codec, VideoCodec::H264 | VideoCodec::Hevc) {
            let mut props: Vec<(&NSString, &AnyObject)> = Vec::new();
            match (&bit_rate, rate) {
                (Some(bit_rate), RateControl::Constant) => {
                    // The constant rate goes without the average, and with
                    // the frame rate it is counted in.
                    props.push((&*constant_key, any(&**bit_rate)));
                    props.push((
                        AVVideoExpectedSourceFrameRateKey.unwrap(),
                        any(&*frame_rate),
                    ));
                }
                (Some(bit_rate), _) => {
                    props.push((AVVideoAverageBitRateKey.unwrap(), any(&**bit_rate)));
                    if let (RateControl::Capped, Some(limits)) = (rate, &limits) {
                        props.push((ns(kVTCompressionPropertyKey_DataRateLimits), any(&**limits)));
                    }
                }
                (None, _) => {}
            }
            if let Some(quality) = &quality {
                props.push((AVVideoQualityKey.unwrap(), any(&**quality)));
            }
            if let Some(keyframes) = &keyframes {
                props.push((AVVideoMaxKeyFrameIntervalKey.unwrap(), any(&**keyframes)));
            }
            if settings.codec == VideoCodec::Hevc && settings.bit_depth > 8 {
                props.push((
                    AVVideoProfileLevelKey.unwrap(),
                    any(ns(kVTProfileLevel_HEVC_Main10_AutoLevel)),
                ));
            }
            if settings.codec == VideoCodec::Hevc && settings.has_alpha() {
                props.push((
                    ns(kVTCompressionPropertyKey_AlphaChannelMode),
                    any(ns(alpha_mode)),
                ));
            }
            compression = dict(&props);
            entries.push((AVVideoCompressionPropertiesKey.unwrap(), any(&*compression)));
        }
        // The media engine's ProRes when asked for: VideoToolbox falls back
        // to software where there is none ("if available").
        if matches!(settings.codec, VideoCodec::H264 | VideoCodec::Hevc)
            || matches!(settings.codec, VideoCodec::ProRes(_)) && settings.hardware_prores
        {
            encoder_spec = dict(&[(
                ns(kVTVideoEncoderSpecification_EnableHardwareAcceleratedVideoEncoder),
                any(&*hardware_on),
            )]);
            entries.push((AVVideoEncoderSpecificationKey.unwrap(), any(&*encoder_spec)));
        }
        dict(&entries)
    }
}

/// Ends the session at `end` and writes the rest of the file; `None` when the
/// encoder does not answer any more ([`watched`]).
fn finish_writing(
    writer: &Retained<AVAssetWriter>,
    end: CMTime,
    path: &Path,
) -> Result<Option<bool>, MediaError> {
    struct Shared(Retained<AVAssetWriter>);
    // SAFETY: the writer is told to finish from any one thread; this one only
    // waits meanwhile.
    unsafe impl Send for Shared {}
    impl Shared {
        fn finish(self, end: CMTime) -> bool {
            // SAFETY: closing a writing session whose inputs are finished.
            #[allow(deprecated)]
            unsafe {
                self.0.endSessionAtSourceTime(end);
                self.0.finishWriting()
            }
        }
    }
    let shared = Shared(writer.clone());
    watched::run(path, UNANSWERED, move || shared.finish(end))
        .map_err(|e| MediaError::write(path, e))
}

impl Encoder for AvWriterEncoder {
    fn settings(&self) -> &EncodeSettings {
        &self.settings
    }

    fn push_frame(&mut self, frame: &CpuFrame) -> Result<(), MediaError> {
        if (frame.width, frame.height) != (self.settings.width, self.settings.height) {
            return Err(MediaError::Unsupported(format!(
                "{}×{} frame for a {}×{} output",
                frame.width, frame.height, self.settings.width, self.settings.height
            )));
        }
        let converted = convert_frame_cow(frame, self.pixel_format, self.frame_alpha);
        let stride = converted.bytes_per_row() as usize;
        autoreleasepool(|_| self.append_rows(&converted.data, stride))
    }

    fn push_mapped_rows(
        &mut self,
        format: PixelFormat,
        alpha: AlphaMode,
        size: [u32; 2],
        stride: usize,
        bytes: &[u8],
    ) -> Result<bool, MediaError> {
        if format != self.pixel_format
            || alpha != self.frame_alpha
            || size != [self.settings.width, self.settings.height]
        {
            return Ok(false);
        }
        autoreleasepool(|_| self.append_rows(bytes, stride))?;
        Ok(true)
    }

    fn frames_written(&self) -> u64 {
        self.frames
    }

    fn input_format(&self) -> Option<(PixelFormat, AlphaMode)> {
        Some((self.pixel_format, self.frame_alpha))
    }

    fn push_audio(&mut self, pcm: &crate::AudioBuffer) -> Result<(), MediaError> {
        if self.audio.is_none() {
            return Err(MediaError::Unsupported("no audio stream".into()));
        }
        self.settings
            .audio
            .as_ref()
            .expect("configured audio")
            .validate_input(pcm)?;
        self.pending_audio.push_back(pcm.clone());
        autoreleasepool(|_| self.drain_audio()).map(|_| ())
    }

    fn end_audio(&mut self) -> Result<(), MediaError> {
        self.audio_complete = true;
        autoreleasepool(|_| self.drain_audio()).map(|_| ())
    }

    fn finish(self: Box<Self>) -> Result<EncodeOutput, MediaError> {
        autoreleasepool(|_| self.close())
    }

    fn abort(self: Box<Self>) {
        // SAFETY: cancelling a writing session.
        autoreleasepool(|_| unsafe { self.writer.cancelWriting() });
        let _ = std::fs::remove_file(&self.settings.path);
    }
}

/// Output path helper for callers that want a default movie name.
pub fn default_movie_path(dir: &Path, name: &str, codec: VideoCodec) -> PathBuf {
    let ext = match codec {
        VideoCodec::H264 | VideoCodec::Hevc => "mp4",
        _ => "mov",
    };
    dir.join(format!("{name}.{ext}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::FrameRate;

    /// What decides between CBR and its stand-ins is looked up by name: the
    /// encoder has an average bit rate, and nothing of another name.
    #[test]
    fn encoder_properties_are_looked_up_by_name() {
        let settings = EncodeSettings::new("a.mp4", VideoCodec::H264, 640, 360, FrameRate::FPS_30);
        let properties = encoder_properties(&settings).expect("an H.264 encoder");
        assert!(has_property(&properties, "AverageBitRate"));
        assert!(has_property(&properties, "DataRateLimits"));
        assert!(!has_property(&properties, "NoSuchProperty"));
    }
}
