//! The decoder-facing traits: [`MediaFormat`] (a file type that can be probed
//! and opened) and [`MediaSource`] (an opened file with random frame access),
//! plus [`MediaFormats`], the lookup used to open a path.

use std::fmt;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use bae_gpu::GpuError;

use crate::compact::Compact;
use crate::frame::{CpuFrame, FrameRequest, GpuFrame};
use crate::gpu::MediaGpu;
use crate::meta::{MediaInfo, MediaKind};
use crate::sequence::{self, ImageSequenceSource};
use crate::time::{DEFAULT_SEQUENCE_RATE, FrameRate, Time};

/// Errors from probing, opening and decoding media.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum MediaError {
    /// Reading the file failed.
    #[error("cannot read {path}: {source}")]
    Io {
        /// The file.
        path: PathBuf,
        /// The underlying error.
        source: std::io::Error,
    },
    /// Writing an output file (or creating its directory) failed.
    #[error("cannot write {path}: {source}")]
    Write {
        /// The file or directory.
        path: PathBuf,
        /// The underlying error.
        source: std::io::Error,
    },
    /// The system's encoder does not answer any more. What it wrote stays.
    #[error("the system's encoder stopped answering; what was written is in {path}")]
    Unanswered {
        /// The file, without its end.
        path: PathBuf,
    },
    /// The system's encoder failed on frames of a size it may not take.
    #[error(
        "{codec} could not be encoded at {width}×{height}; choose another codec or a smaller size"
    )]
    EncodeSize {
        /// The codec's name.
        codec: &'static str,
        /// Frame width.
        width: u32,
        /// Frame height.
        height: u32,
    },
    /// No registered format recognizes the file.
    #[error("unsupported media format: {0}")]
    UnsupportedFormat(String),
    /// The file is recognized but broken or uses an unsupported variant.
    #[error("cannot decode {path}: {message}")]
    Decode {
        /// The file.
        path: PathBuf,
        /// What went wrong.
        message: String,
    },
    /// The requested frame index is outside the source.
    #[error("frame {index} is outside the source (0..{count})")]
    FrameOutOfRange {
        /// Requested index.
        index: i64,
        /// Number of frames in the source.
        count: u64,
    },
    /// A frame of an image sequence has no file (a gap in the numbering).
    #[error("frame {number} of the image sequence is missing: {path}")]
    MissingFrame {
        /// The missing frame number (as in the file name).
        number: i64,
        /// The path that was expected.
        path: PathBuf,
    },
    /// GPU upload or conversion failed.
    #[error(transparent)]
    Gpu(#[from] GpuError),
    /// The operation is not supported by this source or platform (yet).
    #[error("not supported: {0}")]
    Unsupported(String),
    /// The Windows H.264 decoder cannot read 10-bit 4:2:2 video.
    #[error(
        "BAE cannot yet decode H.264 4:2:2 10-bit on Windows. Convert the footage to ProRes or H.264 4:2:0 first."
    )]
    UnsupportedH264422TenBit,
    /// A camera raw format needs a dedicated reader.
    #[error("Unsupported camera codec: {0}")]
    UnsupportedRaw(&'static str),
    /// The selected stream requires the optional shared decoder.
    #[error("This media requires the optional FFmpeg decoder component.")]
    DecoderComponentRequired,
    /// The system cannot decode the requested HEVC video.
    #[error(
        "HEVC decoding is unsupported. Check that Windows HEVC Video Extensions are installed."
    )]
    HevcDecoderUnavailable,
    /// The operation was cancelled (render queue).
    #[error("cancelled")]
    Canceled,
    /// The platform media framework (AVFoundation, VideoToolbox, Media
    /// Foundation) reported an error.
    #[error("{framework}: {message}")]
    Platform {
        /// Framework name.
        framework: &'static str,
        /// Error description (including the OSStatus / HRESULT).
        message: String,
    },
}

impl MediaError {
    /// A [`MediaError::Decode`] for `path`.
    pub fn decode(path: &Path, message: impl fmt::Display) -> Self {
        MediaError::Decode {
            path: path.to_owned(),
            message: message.to_string(),
        }
    }

    /// A [`MediaError::Io`] for `path`.
    pub fn io(path: &Path, source: std::io::Error) -> Self {
        MediaError::Io {
            path: path.to_owned(),
            source,
        }
    }

    /// A [`MediaError::Write`] for `path`.
    pub fn write(path: &Path, source: std::io::Error) -> Self {
        MediaError::Write {
            path: path.to_owned(),
            source,
        }
    }
}

/// A decoded picture the way its decoder gives it: a fraction of the memory of
/// the [`GpuFrame`]s made from it.
pub trait Picture: Send + Sync {
    /// Memory it takes.
    fn bytes(&self) -> u64;

    /// The frame [`MediaSource::decode_gpu`] delivers for `request`, whose
    /// index is not looked at.
    fn frame(&self, request: &FrameRequest, gpu: &MediaGpu) -> Result<GpuFrame, MediaError>;
}

/// An opened media file with frame-accurate random access.
///
/// Sources are stateful (a video decoder keeps its read position), so decoding
/// takes `&mut self`; share one between threads behind a mutex, or open the file
/// once per thread.
pub trait MediaSource: Send {
    /// Metadata, available immediately after opening.
    fn info(&self) -> &MediaInfo;

    /// Signals an obsolete in-flight read without acquiring the decoder lock.
    fn interrupt_handle(&self) -> Option<Arc<std::sync::atomic::AtomicBool>> {
        None
    }

    /// Decodes frame `request.index` into CPU memory.
    ///
    /// Hardware video decoders may return [`MediaError::Unsupported`]; use
    /// [`Self::decode_gpu`] there.
    fn decode_cpu(&mut self, request: &FrameRequest) -> Result<CpuFrame, MediaError>;

    /// Decodes frame `request.index` into an `Rgba16Float` texture on `gpu`'s
    /// device. The default decodes on the CPU and uploads; hardware decoders
    /// override it to stay on the GPU.
    fn decode_gpu(
        &mut self,
        request: &FrameRequest,
        gpu: &MediaGpu,
    ) -> Result<GpuFrame, MediaError> {
        let frame = self.decode_cpu(request)?;
        match self.info().kind {
            crate::MediaKind::Still => gpu.upload_compact(&Compact::of(frame, request), request),
            _ => gpu.upload(&frame, request),
        }
    }

    /// The still picture as [`MediaGpu::upload`] takes it, for a source whose
    /// [`Self::decode_gpu`] does just that: it can be uploaded again without decoding it.
    fn decode_picture(&mut self) -> Option<Result<CpuFrame, MediaError>> {
        None
    }

    /// Decodes frame `index` for keeping. `None`, before anything is decoded,
    /// where the decoder needs its pictures back or gives no such ones.
    fn picture(
        &mut self,
        _index: i64,
        _gpu: &MediaGpu,
    ) -> Result<Option<Arc<dyn Picture>>, MediaError> {
        Ok(None)
    }

    /// A GPU delivery from a picture passed on a previous seek, without
    /// advancing this decoder. Only Windows retains native DXVA preroll.
    #[cfg(windows)]
    fn preroll_frame(&mut self, _request: &FrameRequest, _gpu: &MediaGpu) -> Option<GpuFrame> {
        None
    }

    /// The frame index shown at `time` (measured from the start of the source).
    /// Stills always return 0. Follows from [`Self::info`] alone
    /// ([`frame_at`]), which [`crate::MediaLibrary`] relies on.
    fn frame_at(&self, time: Time) -> i64 {
        frame_at(self.info(), time)
    }

    /// Frame indices that can be decoded without earlier frames (keyframes /
    /// sync samples), for trimming on GOP boundaries (workstream 21). `None` when
    /// unknown; every frame of an image source is a sync frame.
    fn sync_frames(&mut self) -> Option<Vec<i64>> {
        None
    }
}

/// The frame index of a source described by `info` shown at `time`
/// (measured from the start of the source); 0 for stills.
pub(crate) fn frame_at(info: &MediaInfo, time: Time) -> i64 {
    match info.video.as_ref().and_then(|v| v.frame_rate) {
        Some(rate) if info.kind != MediaKind::Still => rate.time_to_frame(time),
        _ => 0,
    }
}

impl fmt::Debug for dyn MediaSource {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("MediaSource")
            .field("info", self.info())
            .finish_non_exhaustive()
    }
}

/// Checks `index` against the source's frame count.
pub(crate) fn check_index(info: &MediaInfo, index: i64) -> Result<(), MediaError> {
    let count = info.video.as_ref().and_then(|v| v.frame_count);
    match count {
        Some(count) if index < 0 || index as u64 >= count => {
            Err(MediaError::FrameOutOfRange { index, count })
        }
        _ => Ok(()),
    }
}

/// How [`MediaFormats::open`] treats numbered file names.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum SequenceMode {
    /// Open exactly the given file (AE: "sequence" checkbox off).
    #[default]
    Single,
    /// Open the image sequence the file belongs to (AE: "PNG Sequence" on).
    /// Falls back to a single still if the name has no frame number.
    Sequence,
    /// All stills with this extension in the same directory, in filename order.
    Alphabetical,
}

/// Options for opening a file.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct OpenOptions {
    /// Single file or image sequence.
    pub sequence: SequenceMode,
    /// Frame rate assigned to image sequences (AE preference "Sequence Footage
    /// frames per second", default 30).
    pub sequence_frame_rate: FrameRate,
    /// The first and the last frame of a numbered sequence that are used
    /// ([`sequence::ImageSequence::within`]); `None`: all there are.
    pub sequence_range: Option<(i64, i64)>,
    pub psd_layer: Option<bae_model::psd::LayerImage>,
}

impl Default for OpenOptions {
    fn default() -> Self {
        OpenOptions {
            sequence: SequenceMode::Single,
            sequence_frame_rate: DEFAULT_SEQUENCE_RATE,
            sequence_range: None,
            psd_layer: None,
        }
    }
}

impl OpenOptions {
    /// Options opening the image sequence a file belongs to.
    pub fn sequence(rate: FrameRate) -> Self {
        OpenOptions {
            sequence: SequenceMode::Sequence,
            sequence_frame_rate: rate,
            ..Default::default()
        }
    }
}

/// A media file type: probing and opening.
pub trait MediaFormat: Send + Sync {
    /// Stable id, e.g. `"png"`, `"avfoundation"`.
    fn id(&self) -> &str;

    /// Lower-case file extensions without the dot.
    fn extensions(&self) -> &[&str];

    /// `true` if the first bytes of a file (up to 64) look like this format.
    fn sniff(&self, header: &[u8]) -> bool;

    /// `true` for single-image formats that can form image sequences.
    fn is_image(&self) -> bool;

    /// Whether this format takes `path` once [`Self::sniff`] or the extension
    /// matched: for containers whose codec only the file's tables tell
    /// (QuickTime Animation movies). Formats that decline leave the file to
    /// the next one.
    fn accepts(&self, _path: &Path) -> bool {
        true
    }

    /// Opens `path` as a single file (the caller handles sequences).
    fn open(&self, path: &Path) -> Result<Box<dyn MediaSource>, MediaError>;

    /// Opens a source for metadata. Movie formats defer allocating decoder
    /// surfaces until the first frame request, after budget admission.
    fn open_for_library(&self, path: &Path) -> Result<Box<dyn MediaSource>, MediaError> {
        self.open(path)
    }

    /// Selection priority when several formats claim a file (higher wins).
    /// Built-ins use 0; a plugin overriding a built-in uses more, a long-tail
    /// fallback (FFmpeg) uses less.
    fn priority(&self) -> i32 {
        0
    }
}

impl fmt::Debug for dyn MediaFormat {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("MediaFormat")
            .field("id", &self.id())
            .finish_non_exhaustive()
    }
}

/// A set of formats to open files with.
#[derive(Clone, Default)]
pub struct MediaFormats {
    formats: Vec<Arc<dyn MediaFormat>>,
}

impl fmt::Debug for MediaFormats {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_list()
            .entries(self.formats.iter().map(|format| format.id()))
            .finish()
    }
}

// A sequence shares its file table and metadata with parallel readers.
// All other sources, including movies picked with sequence detection on,
// go through exactly the same decoder selection as a single-file import.
type OpenedSource = (Box<dyn MediaSource>, Option<ImageSequenceSource>);

impl MediaFormats {
    /// The formats compiled into this crate for the current platform.
    pub fn builtin() -> Self {
        Self::from_formats(crate::builtin_formats())
    }

    /// A set from explicit formats.
    pub fn from_formats(formats: impl IntoIterator<Item = Arc<dyn MediaFormat>>) -> Self {
        let mut formats: Vec<_> = formats.into_iter().collect();
        // Stable: equal priorities keep registration order.
        formats.sort_by_key(|format| std::cmp::Reverse(format.priority()));
        MediaFormats { formats }
    }

    /// The formats, highest priority first.
    pub fn iter(&self) -> impl Iterator<Item = &Arc<dyn MediaFormat>> + '_ {
        self.formats.iter()
    }

    /// The format for `path`: by content (magic bytes) first, then by extension.
    pub fn find(&self, path: &Path) -> Result<Arc<dyn MediaFormat>, MediaError> {
        let mut header = [0_u8; 64];
        let len = read_header(path, &mut header)?;
        let header = &header[..len];
        if let Some(format) = self
            .formats
            .iter()
            .find(|format| format.sniff(header) && format.accepts(path))
        {
            return Ok(format.clone());
        }
        let ext = path
            .extension()
            .and_then(|ext| ext.to_str())
            .map(str::to_ascii_lowercase)
            .unwrap_or_default();
        self.formats
            .iter()
            .find(|format| format.extensions().contains(&ext.as_str()) && format.accepts(path))
            .cloned()
            .ok_or_else(|| MediaError::UnsupportedFormat(path.display().to_string()))
    }

    /// Opens `path` (or the image sequence it belongs to).
    pub fn open(
        &self,
        path: &Path,
        options: &OpenOptions,
    ) -> Result<Box<dyn MediaSource>, MediaError> {
        self.open_using(path, options, |format| format.open(path))
            .map(|(source, _)| source)
    }

    pub(crate) fn open_for_library(
        &self,
        path: &Path,
        options: &OpenOptions,
    ) -> Result<OpenedSource, MediaError> {
        self.open_using(path, options, |format| format.open_for_library(path))
    }

    fn open_using(
        &self,
        path: &Path,
        options: &OpenOptions,
        open: impl FnOnce(&dyn MediaFormat) -> Result<Box<dyn MediaSource>, MediaError>,
    ) -> Result<OpenedSource, MediaError> {
        if let Some(layer) = options.psd_layer {
            return crate::psd::open(path, Some(layer)).map(|source| (source, None));
        }
        if path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("braw"))
        {
            return Err(MediaError::UnsupportedRaw("Blackmagic RAW (BRAW)"));
        }
        let format = self.find(path)?;
        if format.is_image() {
            let sequence = match options.sequence {
                SequenceMode::Alphabetical => Some(sequence::alphabetical_sequence(path)?),
                SequenceMode::Sequence => sequence::detect_sequence(path)?,
                SequenceMode::Single => None,
            };
            if let Some(mut sequence) = sequence {
                if let Some((first, last)) = options.sequence_range {
                    sequence = sequence.within(first, last);
                }
                let source =
                    ImageSequenceSource::open(format, sequence, options.sequence_frame_rate)?;
                return Ok((Box::new(source.clone()), Some(source)));
            }
        }
        let result = open(format.as_ref());
        if result.is_err()
            && path
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("mov"))
            && let Some(raw) = crate::mp4::read_moov(path)
                .as_deref()
                .and_then(crate::mp4::raw_codec)
        {
            return Err(MediaError::UnsupportedRaw(raw));
        }
        if matches!(format.id(), "mediafoundation" | "avfoundation")
            && matches!(
                &result,
                Err(MediaError::UnsupportedH264422TenBit
                    | MediaError::DecoderComponentRequired
                    | MediaError::HevcDecoderUnavailable
                    | MediaError::Unsupported(_)
                    | MediaError::Platform { .. }
                    | MediaError::Decode { .. })
            )
        {
            if crate::component::installed() {
                return crate::component::Movies
                    .open(path)
                    .map(|source| (source, None));
            }
            if matches!(
                &result,
                Err(MediaError::Unsupported(_)
                    | MediaError::Platform { .. }
                    | MediaError::Decode { .. })
            ) && crate::component::supports(path)
            {
                return Err(MediaError::DecoderComponentRequired);
            }
        }
        result.map(|source| (source, None))
    }
}

/// `true` for ISO base media / QuickTime files (a box type at offset 4).
pub(crate) fn sniff_iso_bmff(header: &[u8]) -> bool {
    header.len() >= 8
        && matches!(
            &header[4..8],
            b"ftyp" | b"moov" | b"mdat" | b"wide" | b"free" | b"skip" | b"pnot"
        )
}

fn read_header(path: &Path, buf: &mut [u8]) -> Result<usize, MediaError> {
    let mut file = std::fs::File::open(path).map_err(|e| MediaError::io(path, e))?;
    let mut len = 0;
    while len < buf.len() {
        match file.read(&mut buf[len..]) {
            Ok(0) => break,
            Ok(n) => len += n,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            Err(e) => return Err(MediaError::io(path, e)),
        }
    }
    Ok(len)
}
