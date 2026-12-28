//! A document is shared by its layer sources. Each source decodes just its own channels.
use crate::{
    AlphaMode, ColorInfo, CpuFrame, FrameRequest, MediaError, MediaFormat, MediaInfo, MediaKind,
    MediaSource, Part, PixelAspect, PixelFormat, SampleType, TransferFunction, VideoInfo,
};
use bae_interop_psd::import::{self, Before};
use bae_interop_psd::{
    Picture, Pixels, Samples, bounds, decode, decode_as_saved, decode_shown, format::PsdFile,
};
use bae_model::psd::LayerImage;
use parking_lot::Mutex;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, LazyLock, Weak};
use std::time::SystemTime;

#[derive(Default)]
struct DocumentCache {
    opened: HashMap<(PathBuf, u64, SystemTime), Weak<PsdFile>>,
    /// Keep the last accepted import alive between the dialog and its first media consumer.
    pending: Option<Arc<PsdFile>>,
    /// Photoshop's ids of the layers of each file, as it is and as it was before it changed.
    ids: HashMap<PathBuf, Ids>,
}

/// The size of a file and when it was written.
type Version = (u64, SystemTime);

#[derive(Default)]
struct Ids {
    now: Option<(Version, Vec<Option<u32>>)>,
    before: Option<Before>,
}

/// The layers of the file at `path` as it was before the version of it that is known now;
/// `None` where nobody read that one.
pub fn before(path: &Path) -> Option<Before> {
    DOCUMENTS.lock().ids.get(&one_name(path))?.before.clone()
}

/// A file is asked for by several paths (Windows' short names, links): the one it has.
fn one_name(path: &Path) -> PathBuf {
    path.canonicalize().unwrap_or_else(|_| path.to_owned())
}
static DOCUMENTS: LazyLock<Mutex<DocumentCache>> = LazyLock::new(Mutex::default);

/// Tests: all of a picture is decoded into 32-bit floats, whatever the file has.
static AS_FLOATS: AtomicBool = AtomicBool::new(false);

#[doc(hidden)]
pub fn decode_as_floats(on: bool) {
    AS_FLOATS.store(on, Ordering::Relaxed);
}

pub fn prepare(path: &Path, reload: bool) -> Result<Arc<PsdFile>, MediaError> {
    let metadata = path.metadata().map_err(|e| MediaError::io(path, e))?;
    let key = (
        path.to_owned(),
        metadata.len(),
        metadata.modified().map_err(|e| MediaError::io(path, e))?,
    );
    if !reload && let Some(doc) = DOCUMENTS.lock().opened.get(&key).and_then(Weak::upgrade) {
        return Ok(doc);
    }
    let bytes = std::fs::read(path).map_err(|e| MediaError::io(path, e))?;
    let doc = Arc::new(PsdFile::from_bytes(&bytes).map_err(|e| MediaError::decode(path, e))?);
    let name = one_name(path);
    let mut cache = DOCUMENTS.lock();
    let ids = cache.ids.entry(name).or_default();
    let version = (key.1, key.2);
    if (ids.now.as_ref()).is_none_or(|(of, _)| *of != version) {
        let before = ids.now.replace((version, import::ids(&doc)));
        ids.before = before.map(|((_, time), ids)| {
            let since = time.duration_since(SystemTime::UNIX_EPOCH);
            let time = since.map_or(0, |since| since.as_millis() as i64);
            Before { time, ids }
        });
    }
    if !reload && let Some(existing) = cache.opened.get(&key).and_then(Weak::upgrade) {
        return Ok(existing);
    }
    cache
        .opened
        .retain(|(p, _, _), w| p != path && w.strong_count() > 0);
    cache.opened.insert(key, Arc::downgrade(&doc));
    Ok(doc)
}

pub fn keep_for_open(doc: Arc<PsdFile>) {
    DOCUMENTS.lock().pending = Some(doc);
}

pub struct Photoshop;
impl MediaFormat for Photoshop {
    fn id(&self) -> &str {
        "psd"
    }
    fn extensions(&self) -> &[&str] {
        &["psd", "psb"]
    }
    fn sniff(&self, header: &[u8]) -> bool {
        header.starts_with(b"8BPS")
    }
    fn is_image(&self) -> bool {
        false
    }
    fn open(&self, path: &Path) -> Result<Box<dyn MediaSource>, MediaError> {
        open(path, None)
    }
}

pub fn open(path: &Path, layer: Option<LayerImage>) -> Result<Box<dyn MediaSource>, MediaError> {
    let doc = prepare(path, false)?;
    {
        let mut cache = DOCUMENTS.lock();
        if cache
            .pending
            .as_ref()
            .is_some_and(|pending| Arc::ptr_eq(pending, &doc))
        {
            cache.pending.take();
        }
    }
    let rect = bounds(&doc, layer).map_err(|e| MediaError::decode(path, e))?;
    let depth = doc.header.depth;
    let mut color = ColorInfo::srgb();
    if depth == 32 {
        color.transfer = TransferFunction::Linear;
    }
    color.icc_profile = doc.icc_profile().map(Arc::from);
    let video = VideoInfo {
        width: rect.width() as u32,
        height: rect.height() as u32,
        bit_depth: depth as u8,
        sample_type: if depth == 32 {
            SampleType::Float
        } else {
            SampleType::UInt
        },
        alpha: AlphaMode::Straight,
        color,
        frame_rate: None,
        frame_count: None,
        pixel_aspect: PixelAspect::SQUARE,
        alpha_unlabeled: false,
        matte: [0; 3],
        codec: "photoshop".into(),
    };
    let info = MediaInfo {
        path: path.to_owned(),
        kind: MediaKind::Still,
        format: "psd".into(),
        video: Some(video),
        audio: vec![],
        timecode: None,
        sequence: None,
    };
    Ok(Box::new(Source { doc, layer, info }))
}

struct Source {
    doc: Arc<PsdFile>,
    layer: Option<LayerImage>,
    info: MediaInfo,
}
impl MediaSource for Source {
    fn info(&self) -> &MediaInfo {
        &self.info
    }
    fn decode_picture(&mut self, full: bool) -> Option<Result<CpuFrame, MediaError>> {
        Some(self.decode_cpu(&FrameRequest {
            full_floats: full,
            ..FrameRequest::new(0)
        }))
    }

    /// (A document of 30 layers is 30 pictures as large as its canvas, most of them empty.)
    fn decode_part(&mut self, full: bool) -> Option<Result<(CpuFrame, Part), MediaError>> {
        if AS_FLOATS.load(Ordering::Relaxed) {
            return None;
        }
        let video = self.info.video.as_ref().expect("PSD video metadata");
        let picture = [video.width, video.height];
        let part = decode_shown(&self.doc, self.layer)
            .map(|(shown, origin)| (self.frame(shown, full), Part { origin, picture }))
            .map_err(|e| MediaError::decode(&self.info.path, e));
        Some(part)
    }

    fn decode_cpu(&mut self, request: &FrameRequest) -> Result<CpuFrame, MediaError> {
        let error = |e| MediaError::decode(&self.info.path, e);
        let picture = match AS_FLOATS.load(Ordering::Relaxed) {
            true => {
                let Pixels {
                    width,
                    height,
                    rgba,
                } = decode(&self.doc, self.layer).map_err(error)?;
                let rgba = Samples::Floats(rgba);
                Picture {
                    width,
                    height,
                    rgba,
                }
            }
            false => decode_as_saved(&self.doc, self.layer).map_err(error)?,
        };
        Ok(self.frame(picture, request.full_floats))
    }
}

impl Source {
    /// `full_floats`: a project of 32-bit floats has them on the GPU, too, and a half float is
    /// not exactly what 8 or 16 bits say.
    fn frame(&self, picture: Picture, full_floats: bool) -> CpuFrame {
        let floats = |mut rgba: Vec<[f32; 4]>| {
            for px in &mut rgba {
                *px = crate::still::finite::floats(*px, full_floats);
            }
            let data = bytemuck::cast_slice(&rgba).to_vec();
            (PixelFormat::Rgba32Float, data)
        };
        let (format, data) = match picture.rgba {
            Samples::Eight(rgba) if full_floats => {
                let float = |px: &[u8; 4]| px.map(|v| f32::from(v) / 255.);
                floats(rgba.iter().map(float).collect())
            }
            Samples::Sixteen(rgba) if full_floats => {
                let float = |v| f32::from(u16::from_ne_bytes(v)) / 65535.;
                floats(rgba.iter().map(|px| px.map(float)).collect())
            }
            Samples::Eight(rgba) => (PixelFormat::Rgba8, rgba.into_flattened()),
            Samples::Sixteen(rgba) => (PixelFormat::Rgba16, rgba.into_flattened().into_flattened()),
            Samples::Floats(rgba) => floats(rgba),
        };
        let video = self.info.video.as_ref().expect("PSD video metadata");
        CpuFrame {
            width: picture.width,
            height: picture.height,
            format,
            data,
            alpha: video.alpha,
            color: video.color.clone(),
            pixel_aspect: video.pixel_aspect,
        }
    }
}

impl bae_gpu::WarmUp for Photoshop {
    fn name(&self) -> &str {
        "Photoshop decoder"
    }
    fn run(&self, _: &Arc<bae_gpu::GpuContext>) -> Result<(), String> {
        let file = PsdFile::from_bytes(include_bytes!(
            "../../bae-interop-psd/tests/fixtures/ink16.psd"
        ))
        .map_err(|e| e.to_string())?;
        let selection = LayerImage {
            key: bae_model::psd::LayerKey::Id(37),
            canvas: false,
            mask: Default::default(),
        };
        decode_as_saved(&file, Some(selection))
            .map(|_| ())
            .map_err(|e| e.to_string())
    }
}
