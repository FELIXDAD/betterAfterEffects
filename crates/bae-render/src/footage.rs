//! Footage layers through `bae-media` (workstream 08): files are opened once,
//! frames decode straight into premultiplied RGBA16F textures on the shared
//! device and are sampled without a copy.
//!
//! Needs the `media` feature (on by default). Without it footage layers render
//! as missing with a warning; the app links the decoders through 08's module.

#![cfg_attr(not(feature = "media"), allow(dead_code))]

#[cfg(feature = "media")]
use bae_media::sequence::SequencePlayback;

#[cfg(feature = "media")]
thread_local! {
    static PLAYBACK: std::cell::RefCell<Option<SequencePlayback>> = const { std::cell::RefCell::new(None) };
}

/// Scope upcoming render times to this render thread. Nested renders
/// restore the previous schedule, even when a source unwinds.
#[cfg(feature = "media")]
pub fn with_sequence_playback<T>(schedule: SequencePlayback, render: impl FnOnce() -> T) -> T {
    struct Restore(Option<SequencePlayback>);
    impl Drop for Restore {
        fn drop(&mut self) {
            PLAYBACK.set(self.0.take());
        }
    }
    let _restore = Restore(PLAYBACK.replace(Some(schedule)));
    render()
}

/// How the footage of a frame is read ([`with_reading`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Reading {
    /// Only frames that are decoded already. Without one of them the rendered
    /// frame is incomplete ([`crate::RenderedFrame::incomplete`]): this thread
    /// never waits for a decoder.
    pub decoded_only: bool,
    /// The frame plays: the next ones are decoded in the background.
    pub plays: bool,
}

thread_local! {
    static READING: std::cell::Cell<Reading> = const {
        std::cell::Cell::new(Reading { decoded_only: false, plays: false })
    };
}

/// Renders with the footage read as `reading` says.
pub fn with_reading<T>(reading: Reading, render: impl FnOnce() -> T) -> T {
    struct Restore(Reading);
    impl Drop for Restore {
        fn drop(&mut self) {
            READING.set(self.0);
        }
    }
    let _restore = Restore(READING.replace(reading));
    render()
}

/// What the bits per channel of a project mean for its footage.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub(crate) struct Depth {
    /// 8 or 16: it is clipped to 0–1 once converted.
    pub clips: bool,
    /// The buffers have 32-bit floats: files with those come as they are.
    pub full_floats: bool,
}

pub(crate) use imp::{Coming, FootageCache};

/// Footage drawn as colour bars (or another placeholder) instead of its
/// frame: the file could not be read (missing, a codec the system lacks, a
/// frame the decoder failed on). Previews show the bars as AE does; an
/// export says which file, layer and frames ([`footage_failed`]).
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct FootageFailure {
    /// The file (or the footage item's name when it has no file).
    pub file: String,
    /// The layer it was drawn for (`None`: not known).
    pub layer: Option<bae_model::PrimPath>,
    /// What went wrong (the decoder's reason).
    pub message: String,
    /// There is nothing to read: the file is missing, or a sequence skips the
    /// number. After Effects renders colour bars for those; a file that is
    /// there and cannot be read stops its render
    /// ([`crate::export::ExportSettings::stop_at_unreadable`]).
    pub missing: bool,
}

/// More failures than this in one frame are dropped.
const MAX_FAILURES: usize = 64;

thread_local! {
    static FAILURES: std::cell::RefCell<Vec<FootageFailure>> =
        const { std::cell::RefCell::new(Vec::new()) };
    static LAYER: std::cell::RefCell<Option<bae_model::PrimPath>> =
        const { std::cell::RefCell::new(None) };
}

/// The layer whose source this thread resolves or draws, until the guard
/// goes (what [`footage_failed`] names).
pub(crate) fn drawing_layer(layer: &bae_model::PrimPath) -> LayerGuard {
    let before = LAYER.with(|l| l.replace(Some(layer.clone())));
    LayerGuard(before)
}

/// Puts back the layer [`drawing_layer`] replaced.
pub(crate) struct LayerGuard(Option<bae_model::PrimPath>);

impl Drop for LayerGuard {
    fn drop(&mut self) {
        let before = self.0.take();
        LAYER.with(|l| *l.borrow_mut() = before);
    }
}

/// `file` was drawn as colour bars in the frame this thread renders
/// (`message`: why): the renderer reports it with the frame
/// ([`crate::RenderedFrame::footage_failures`]), so an export says which
/// frames show bars instead of passing them as rendered.
pub fn footage_failed(file: &str, message: &str) {
    note_failure(file, message, false);
}

/// [`footage_failed`] for what is not there ([`FootageFailure::missing`]).
pub fn footage_missing(file: &str, message: &str) {
    note_failure(file, message, true);
}

fn note_failure(file: &str, message: &str, missing: bool) {
    let layer = LAYER.with(|l| l.borrow().clone());
    FAILURES.with(|f| {
        let mut f = f.borrow_mut();
        let failure = FootageFailure {
            file: file.to_owned(),
            layer,
            message: message.to_owned(),
            missing,
        };
        if f.len() < MAX_FAILURES && !f.contains(&failure) {
            f.push(failure);
        }
    });
}

/// The failures [`footage_failed`] noted on this thread since the last call.
pub fn take_footage_failures() -> Vec<FootageFailure> {
    FAILURES.with(|f| std::mem::take(&mut *f.borrow_mut()))
}
#[cfg(feature = "media")]
pub use imp::{FootageSource, share_library, shared_media_library};

#[cfg(not(feature = "media"))]
mod imp {
    use std::path::Path;
    use std::sync::Arc;

    use bae_gpu::GpuContext;

    use crate::source::LayerSource;

    /// Stand-in without the `media` feature: every file is reported as unsupported.
    pub(crate) struct FootageCache;

    /// Nothing to have ready.
    pub(crate) struct Coming;

    impl Coming {
        pub fn look(&self, _: usize, _: usize, _: &crate::RenderComp) {}
    }

    impl FootageCache {
        pub fn new(_gpu: Arc<GpuContext>) -> Self {
            Self
        }

        pub fn get(
            &self,
            path: &Path,
            _footage: &crate::input::FootageRef,
            _depth: super::Depth,
        ) -> Result<Option<Arc<dyn LayerSource>>, String> {
            Err(format!(
                "footage {}: bae-render was built without the `media` feature",
                path.display()
            ))
        }

        pub fn channels(
            &self,
            _: &crate::input::FootageRef,
        ) -> Option<Arc<bae_gpu::channels::ChannelInfo>> {
            None
        }

        pub fn coming(&self, _: f64, _: bool, _: bae_model::Time) -> Coming {
            Coming
        }

        pub fn clear(&self) {}
    }
}

#[cfg(feature = "media")]
mod imp {
    use std::path::{Path, PathBuf};
    use std::sync::{Arc, Mutex, Weak};

    use bae_gpu::GpuContext;
    use std::hash::BuildHasher;

    use bae_media::{
        AlphaMode, ColorInfo, FrameCache, FrameRequest, MediaError, MediaFormats, MediaGpu,
        MediaLibrary, OpenOptions, SequenceMode, Soon,
    };
    use bae_model::{FrameRate, Time};
    use rustc_hash::FxHashMap;

    use crate::color_pass::Prepared;
    use crate::error::RenderError;
    use crate::geom::IRect;
    use crate::input::FootageColor;
    use crate::source::{
        EncodeContext, GpuImage, ImageAlpha, Ink, LayerSource, Reader, SourceRequest,
    };

    /// What the frame cache of the library renderers share ([`shared_library`]) starts
    /// with: a twelfth of the memory the GPU has for BAE. 768 MiB is read-ahead for
    /// four 4K playheads at Half; 16 decode workers on 4K images take 2 GiB. (It grows
    /// on a graphics card with room: `bae_media::memory`.)
    fn own_cache_bytes() -> u64 {
        let budget = bae_media::memory::gpu_memory().map_or(0, |m| m.budget);
        (budget / 12).clamp(768 << 20, 3 << 30)
    }

    /// A footage file as a layer source: a thin wrapper over 08's
    /// [`MediaLibrary`] (shared open files and frame cache, stable content hashes).
    pub struct FootageSource {
        library: Arc<MediaLibrary>,
        gpu: Arc<MediaGpu>,
        path: PathBuf,
        open: OpenOptions,
        request: FrameRequest,
        source: bae_media::SourceInfo,
        size: [u32; 2],
        rate: Option<FrameRate>,
        /// Movies and image sequences can deliver smaller preview textures.
        scalable: bool,
        /// A picture that does not move.
        still: bool,
        /// Drawn for frames the decoder cannot read (AE's colour bars).
        bars: std::sync::OnceLock<crate::bars::ColorBars>,
        /// How frames enter the buffers, and its hash (part of the content).
        color: Arc<FootageColor>,
        color_hash: u64,
        /// Its pixels are floats, which may be linear light and pass 1.
        float: bool,
        /// The file has no alpha.
        opaque: bool,
        /// An image or a sequence of them, and the id of its format.
        image: bool,
        format: String,
        /// Clipped to 0–1 once converted (AE: projects of 8 and 16 bits per
        /// channel).
        clips: bool,
        /// The last image it handed out was a picture as it is kept.
        kept: std::sync::atomic::AtomicBool,
        /// The conversion for the last frame tags seen (`None`: identity).
        prepared: Mutex<Option<(ColorInfo, Option<Arc<Prepared>>)>>,
    }

    impl std::fmt::Debug for FootageSource {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.debug_struct("FootageSource")
                .field("path", &self.path)
                .field("size", &self.size)
                .finish_non_exhaustive()
        }
    }

    impl FootageSource {
        /// Opens `path` through `library`: alone, or (`sequence`) as the image
        /// sequence it starts at that frame rate. Its pixels are the file's
        /// numbers, whatever a project would make of them.
        pub fn open(
            library: Arc<MediaLibrary>,
            gpu: Arc<MediaGpu>,
            path: &Path,
            sequence: Option<FrameRate>,
            psd_layer: Option<bae_model::psd::LayerImage>,
        ) -> Result<Self, RenderError> {
            let open = open_options(sequence, false, None, psd_layer);
            let info = library
                .source_info(path, &open)
                .map_err(|e| RenderError::Footage {
                    path: path.to_owned(),
                    message: e.to_string(),
                })?;
            let color = FootageColor {
                interpretation: bae_color::Interpretation::auto().preserving_rgb(),
                ..Default::default()
            };
            let depth = super::Depth::default();
            Self::from_info(library, gpu, path, open, (Arc::new(color), depth), info)
        }

        fn from_info(
            library: Arc<MediaLibrary>,
            gpu: Arc<MediaGpu>,
            path: &Path,
            open: OpenOptions,
            (color, depth): (Arc<FootageColor>, super::Depth),
            source: bae_media::SourceInfo,
        ) -> Result<Self, RenderError> {
            let info = &source.info;
            let video = info.video.as_ref().ok_or_else(|| RenderError::Footage {
                path: path.to_path_buf(),
                message: "no video stream".into(),
            })?;
            let still = info.kind == bae_media::MediaKind::Still;
            let mut request = request_of(&color, still, depth.full_floats);
            if color.hidden && request.alpha_override.unwrap_or(video.alpha) == AlphaMode::Straight
            {
                request.alpha_output = bae_media::AlphaOutput::Straight;
                request.compact = false;
            }
            Ok(Self {
                size: [video.width, video.height],
                float: video.sample_type != bae_media::SampleType::UInt,
                opaque: video.alpha == AlphaMode::Opaque,
                image: info.kind != bae_media::MediaKind::Movie,
                format: info.format.clone(),
                clips: depth.clips,
                rate: video
                    .frame_rate
                    .filter(|_| info.kind != bae_media::MediaKind::Still),
                scalable: matches!(
                    info.kind,
                    bae_media::MediaKind::Movie | bae_media::MediaKind::ImageSequence
                ),
                still: info.kind == bae_media::MediaKind::Still,
                source,
                library,
                gpu,
                path: path.to_path_buf(),
                open,
                request,
                bars: std::sync::OnceLock::new(),
                color_hash: rustc_hash::FxBuildHasher.hash_one((&color, depth.clips)),
                color,
                kept: false.into(),
                prepared: Mutex::new(None),
            })
        }

        /// What AE takes a frame with colour tags `tags` for (measured in AE
        /// 26.2.1). Only Interpret As Linear Light makes an EXR, a Radiance
        /// file or a PSD of floats linear (without it their curve is sRGB's);
        /// a float TIFF is linear anyway. An image without tags is sRGB.
        fn source_tags(&self, tags: &ColorInfo) -> bae_color::SourceTags {
            let mut source = bae_color::SourceTags::from(tags);
            if self.float && matches!(self.format.as_str(), "exr" | "hdr" | "psd") {
                source.transfer = None;
            }
            if self.image && source.is_untagged() {
                source = bae_color::SourceTags::srgb();
            }
            source
        }

        /// How a frame with colour tags `tags` gets into the buffers' colour
        /// space, and within 0–1 in a project of 8 or 16 bits per channel (AE
        /// clips footage after the conversion, not what is drawn later). `None`:
        /// it is.
        fn conversion(&self, gpu: &GpuContext, tags: &ColorInfo) -> Option<Arc<Prepared>> {
            let mut cell = self.prepared.lock().unwrap();
            if let Some((seen, prepared)) = &*cell
                && seen == tags
            {
                return prepared.clone();
            }
            let transform = bae_color::interpret::input_transform(
                &self.source_tags(tags),
                &self.color.interpretation,
                &self.color.working,
                bae_color::interpret::Samples::of(&self.format, self.float),
                bae_color::ae_working_space,
            )
            .map_err(|e| tracing::warn!("{}: {e}", self.path.display()))
            .unwrap_or_default();
            // Whole numbers are within 0–1 as they are.
            let clips = self.clips && (self.float || !transform.is_identity());
            let prepared = (clips || !transform.is_identity()).then(|| {
                let prepared = Prepared::new(gpu.device(), gpu.queue(), &transform);
                Arc::new(prepared.clipped(clips))
            });
            *cell = Some((tags.clone(), prepared.clone()));
            prepared
        }

        /// A picture as it is kept (`image`), for whoever reads it.
        fn for_reader(
            &self,
            ctx: &mut EncodeContext<'_>,
            image: GpuImage,
            request: &SourceRequest,
            tags: &ColorInfo,
        ) -> Result<GpuImage, RenderError> {
            let conversion = self.conversion(ctx.gpu, tags);
            let as_it_is = ctx.reader != Reader::Any && conversion.is_none();
            (self.kept).store(as_it_is, std::sync::atomic::Ordering::Relaxed);
            let half_floats = ctx.format == bae_media::WORKING_FORMAT;
            let part = match (ctx.reader, &conversion) {
                _ if as_it_is => return Ok(image),
                // What is drawn of it, with what the filters read around that.
                (Reader::Composites, Some(_)) if half_floats => image.kept.map(|kept| {
                    let shows = request.roi.inflate(2).intersect(&kept);
                    match shows.is_empty() {
                        true => IRect::from_size(1, 1).offset(kept.x0, kept.y0),
                        false => shows,
                    }
                }),
                _ => None,
            };
            let passes = &crate::gpu::Shared::get(ctx.gpu).input_color;
            passes.unpack(ctx, &image, part, conversion.as_deref())
        }
    }

    struct Deliveries {
        library: Arc<MediaLibrary>,
        gpu: Arc<MediaGpu>,
        requests: Vec<(PathBuf, OpenOptions, FrameRequest, Time)>,
    }

    #[derive(Default)]
    struct FootageBatch(Vec<Deliveries>);

    impl crate::source::FrameBatch for FootageBatch {
        fn flush(&mut self, _: &mut crate::source::BatchTarget<'_>) {
            for group in self.0.drain(..) {
                super::PLAYBACK.with_borrow(|schedule| {
                    group
                        .library
                        .prepare_frame(&group.gpu, group.requests, schedule.as_ref())
                });
            }
        }
    }

    impl LayerSource for FootageSource {
        fn size(&self) -> [u32; 2] {
            self.size
        }

        fn content_hash(&self, time: Time) -> u64 {
            self.source.content_hash(&self.request, time) ^ self.color_hash
        }

        fn frame_rate(&self) -> Option<FrameRate> {
            self.rate
        }

        fn opaque(&self) -> bool {
            !self.request.invert_alpha
                && match self.request.alpha_override {
                    None => self.opaque,
                    Some(alpha) => alpha == AlphaMode::Ignore,
                }
        }

        /// Of a picture that does not move. (Every frame of a sequence or a movie would be
        /// planned otherwise once it is decoded, and drawn a second time for that.)
        fn ink(&self, _: &SourceRequest) -> Ink {
            let hides = self.request.alpha_output == bae_media::AlphaOutput::Straight;
            if self.opaque || hides || !self.still || self.bars.get().is_some() {
                return Ink::Unknown;
            }
            match self.library.picture_ink(&self.source, &self.request) {
                None => Ink::Later,
                Some((Some(ink), size)) if size == self.size => {
                    let [x0, y0, x1, y1] = ink.map(|v| v as i32);
                    Ink::Within(IRect::new(x0, y0, x1, y1))
                }
                Some(_) => Ink::Unknown,
            }
        }

        /// Its frames' colours are converted. That is known after the first; until then
        /// they may be, and a frame that has room for it if they are not is only drawn in
        /// more parts. (Taken for nothing, the first frame of a hundred layers was drawn in
        /// one go and asked for more than the card had.)
        fn takes_texture(&self) -> bool {
            match &*self.prepared.lock().unwrap() {
                Some((_, conversion)) => conversion.is_some(),
                None => self.color.working.is_managed() || self.clips && self.float,
            }
        }

        fn whole_texture(&self, request: &SourceRequest) -> Option<[u32; 2]> {
            let d = u32::from(self.frame_request(request).downscale);
            (self.takes_texture()).then(|| self.size.map(|v| v.div_ceil(d)))
        }

        /// (Once it is known: a file that cannot be read is named with each of its layers.)
        fn shared_as(&self, request: &SourceRequest) -> Option<u64> {
            use std::hash::{Hash, Hasher};
            let known = matches!(&*self.prepared.lock().unwrap(), Some((_, Some(_))));
            known.then(|| {
                let mut h = rustc_hash::FxHasher::default();
                self.content_hash(request.time).hash(&mut h);
                self.frame_request(request).downscale.hash(&mut h);
                h.finish()
            })
        }

        fn hands_out_kept(&self) -> bool {
            self.kept.load(std::sync::atomic::Ordering::Relaxed)
        }

        fn loose_bytes(&self, request: &SourceRequest) -> u64 {
            let wanted = self.frame_request(request);
            (self.library).loose_bytes(&self.path, &self.open, &wanted, request.time)
        }

        fn batch(&self, batches: &mut crate::source::FrameBatches, request: &SourceRequest) {
            let groups = &mut batches.get::<FootageBatch>().0;
            let index = groups
                .iter()
                .position(|g| Arc::ptr_eq(&g.library, &self.library))
                .unwrap_or_else(|| {
                    groups.push(Deliveries {
                        library: self.library.clone(),
                        gpu: self.gpu.clone(),
                        requests: Vec::new(),
                    });
                    groups.len() - 1
                });
            groups[index].requests.push((
                self.path.clone(),
                self.open,
                self.frame_request(request),
                request.time,
            ));
        }

        fn keep_ready(&self, batches: &mut crate::source::FrameBatches, request: &SourceRequest) {
            self.batch(batches, request);
        }

        fn render(
            &self,
            ctx: &mut EncodeContext<'_>,
            request: &SourceRequest,
        ) -> Result<GpuImage, RenderError> {
            let wanted = self.frame_request(request);
            let super::Reading {
                decoded_only,
                plays,
            } = super::READING.get();
            if decoded_only
                && !self
                    .library
                    .is_decoded(&self.path, &self.open, &wanted, request.time)
            {
                return Err(crate::warming_up("a footage frame"));
            }
            let (path, open, time) = (&self.path, &self.open, request.time);
            let frame = match plays {
                true => (self.library).frame_playing(path, open, &wanted, time, &self.gpu),
                false => (self.library).frame_at_ahead(path, open, &wanted, time, &self.gpu),
            };
            let frame = match frame {
                Ok(frame) => frame,
                // Not a failed frame: colour bars (the library remembers why,
                // and the Project panel shows the item as unreadable).
                Err(error) => {
                    if self.bars.get().is_none() {
                        tracing::warn!("{}: {error}; colour bars are drawn", self.path.display());
                    }
                    // A sequence's error names the frame's own file.
                    let (file, reason) = match &error {
                        MediaError::Decode { path, message } => (path, message.clone()),
                        MediaError::Io { path, source } => (path, source.to_string()),
                        error => (&self.path, error.to_string()),
                    };
                    let missing = matches!(error, MediaError::MissingFrame { .. });
                    super::note_failure(&file.display().to_string(), &reason, missing);
                    return self
                        .bars
                        .get_or_init(|| crate::bars::ColorBars::new(self.size, None))
                        .render(ctx, request);
                }
            };
            let alpha = match frame.alpha {
                AlphaMode::Straight => ImageAlpha::Straight,
                AlphaMode::Ignore => ImageAlpha::Opaque,
                AlphaMode::Premultiplied | AlphaMode::Opaque => ImageAlpha::Premultiplied,
            };
            let [width, height] = self.size;
            let texels = [frame.width(), frame.height()];
            if let Some(part) = frame.part {
                let [x, y] = part.origin.map(|v| v as i32);
                let mut image = GpuImage::from_texture(frame.texture, alpha).for_one_frame();
                image.kept = Some(image.rect.offset(x, y));
                image.rect = IRect::from_size(part.picture[0], part.picture[1]);
                image.channels = frame.channels;
                return self.for_reader(ctx, image, request, &frame.color);
            }
            let mut image = if texels == self.size {
                GpuImage::from_texture(frame.texture, alpha)
            } else {
                // A downscaled frame: each texel covers several layer pixels.
                let d = (1..=16)
                    .map(f64::from)
                    .find(|&d| texels == [width, height].map(|v| (f64::from(v) / d).ceil() as u32))
                    .unwrap_or(f64::from(width) / f64::from(texels[0].max(1)));
                let view = frame.texture.create_view(&Default::default());
                GpuImage::new(
                    frame.texture,
                    view,
                    IRect::from_size(width, height),
                    alpha,
                    d,
                )
            };
            image.channels = frame.channels;
            let image = image.for_one_frame();
            match self.conversion(ctx.gpu, &frame.color) {
                Some(p) => crate::gpu::Shared::get(ctx.gpu)
                    .input_color
                    .convert(ctx, &image, &p),
                None => Ok(image),
            }
        }
    }

    impl FootageSource {
        /// The frame request for drawing at `request.scale`: moving images come
        /// downscaled when drawn at half density or less.
        fn frame_request(&self, request: &SourceRequest) -> FrameRequest {
            FrameRequest {
                downscale: if self.scalable {
                    downscale_for(request.scale)
                } else {
                    1
                },
                ..self.request
            }
        }
    }

    /// The decoder downscale for a layer drawn at `scale` texels per layer
    /// pixel (Half / Quarter resolution, layers scaled down): half or quarter
    /// size while every drawn pixel still gets at least one texel.
    pub(crate) fn downscale_for(scale: f64) -> u8 {
        if scale <= 0.25 + 1e-9 {
            4
        } else if scale <= 0.5 + 1e-9 {
            2
        } else {
            1
        }
    }

    /// How a frame of footage of this interpretation is delivered. `still`: a picture
    /// that stays while its layer shows. `full_floats`: [`super::Depth::full_floats`].
    fn request_of(color: &FootageColor, still: bool, full_floats: bool) -> FrameRequest {
        FrameRequest {
            alpha_override: color.alpha.map(|a| match a {
                crate::input::FootageAlpha::Ignore => AlphaMode::Ignore,
                crate::input::FootageAlpha::Straight => AlphaMode::Straight,
                crate::input::FootageAlpha::Premultiplied => AlphaMode::Premultiplied,
            }),
            invert_alpha: color.invert_alpha,
            matte: color.matte,
            compact: still && !crate::testing::pictures_kept_whole(),
            full_floats,
            ..FrameRequest::new(0)
        }
    }

    /// The footage `comp` shows, and the comps in it, drawn at `resolution` (1: full)
    /// (and whether in buffers of 32-bit floats); `since`: how long it was shown by then
    /// at most, in the comp's time, if that is known.
    fn shown(
        comp: &crate::RenderComp,
        (resolution, full_floats): (f64, bool),
        since: Option<Time>,
        found: &mut Vec<Soon>,
    ) {
        use crate::LayerContent::{Comp, Footage};
        for layer in comp.layers.iter().filter(|l| l.visible && l.active) {
            // On the layer's own clock.
            let since = since
                .map(|since| since.min(comp.time - layer.in_point))
                .map(|since| Time((since.0 as f64 / layer.time_scale).round() as i64));
            match &layer.content {
                Comp(inner) => {
                    // (Remapped: nobody knows what it showed first.)
                    let since = since.filter(|_| inner.time == layer.time);
                    shown(inner, (resolution, full_floats), since, found);
                }
                Footage(footage) => {
                    let Some(file) = &footage.file else {
                        continue;
                    };
                    let since = since.filter(|_| footage.source_time == layer.time);
                    // As the graph asks for it, but in a comp that is drawn larger.
                    let density = match layer.matrix_3d {
                        Some(_) => resolution,
                        None => {
                            let whole = IRect::from_size(1, 1);
                            crate::graph::source_density(&layer.transform, 1.0 / resolution, whole)
                        }
                    };
                    let soon = Soon {
                        path: file.clone(),
                        options: options_of(footage),
                        request: FrameRequest {
                            downscale: downscale_for(density),
                            ..request_of(&footage.color, true, full_floats)
                        },
                        first: since.map(|since| footage.source_time - since),
                    };
                    if !found.iter().any(|other| same_file(other, &soon)) {
                        found.push(soon);
                    }
                }
                _ => {}
            }
        }
    }

    fn same_file(one: &Soon, other: &Soon) -> bool {
        (&one.path, &one.options) == (&other.path, &other.options)
    }

    /// The footage of the frames an export comes to next, had ready before they are drawn.
    pub(crate) struct Coming {
        library: Arc<MediaLibrary>,
        gpu: Arc<MediaGpu>,
        resolution: f64,
        full_floats: bool,
        start: Time,
        frames: Mutex<Frames>,
    }

    #[derive(Default)]
    struct Frames {
        /// Looked at before the one before them.
        early: std::collections::BTreeMap<usize, Vec<Soon>>,
        /// The next to look at.
        next: usize,
        /// What they show, and the last that does.
        shown: Vec<(Soon, usize)>,
    }

    impl Coming {
        /// Frame `index` is `comp`; `drawn`: the one that is drawn now.
        pub fn look(&self, index: usize, drawn: usize, comp: &crate::RenderComp) {
            let mut shows = Vec::new();
            shown(
                comp,
                (self.resolution, self.full_floats),
                Some(comp.time - self.start),
                &mut shows,
            );
            let mut frames = self.frames.lock().unwrap();
            let frames = &mut *frames;
            frames.early.insert(index, shows);
            frames.shown.retain(|(_, last)| *last >= drawn);
            let mut more = false;
            while let Some(shows) = frames.early.remove(&frames.next) {
                for soon in shows {
                    let known = |(other, _): &&mut (Soon, usize)| same_file(other, &soon);
                    if let Some((_, last)) = frames.shown.iter_mut().find(known) {
                        *last = frames.next;
                    } else {
                        // The one that is drawn has its own on their way.
                        more |= frames.next > drawn;
                        frames.shown.push((soon, frames.next));
                    }
                }
                frames.next += 1;
            }
            if more {
                let all = frames.shown.iter().map(|(soon, _)| soon.clone()).collect();
                self.library.prepare_export(&self.gpu, all);
            }
        }
    }

    impl Drop for Coming {
        fn drop(&mut self) {
            self.library.forget_ahead();
        }
    }

    fn options_of(footage: &crate::input::FootageRef) -> OpenOptions {
        open_options(
            footage.sequence,
            footage.alphabetical,
            footage.range,
            footage.psd_layer,
        )
    }

    fn open_options(
        sequence: Option<FrameRate>,
        alphabetical: bool,
        range: Option<(i64, i64)>,
        psd_layer: Option<bae_model::psd::LayerImage>,
    ) -> OpenOptions {
        let mut options = sequence.map(OpenOptions::sequence).unwrap_or_default();
        options.sequence_range = range;
        options.psd_layer = psd_layer;
        if alphabetical && sequence.is_some() {
            options.sequence = SequenceMode::Alphabetical;
        }
        options
    }

    /// A footage file opened with options, how its frames enter the buffers and
    /// of what depth those are.
    type SourceKey = (PathBuf, OpenOptions, Arc<FootageColor>, super::Depth);

    /// Footage sources by path, over one [`MediaLibrary`].
    pub(crate) struct FootageCache {
        background: bool,
        library: Arc<MediaLibrary>,
        gpu: Arc<MediaGpu>,
        revisions: FxHashMap<bae_model::PrimPath, i64>,
        sources: FxHashMap<SourceKey, Result<Arc<FootageSource>, String>>,
    }

    type Shared = (Weak<GpuContext>, Weak<MediaLibrary>, Weak<MediaGpu>);
    /// The libraries renderers share, one per GPU context ([`shared_library`]).
    static SHARED: Mutex<Vec<Shared>> = Mutex::new(Vec::new());

    /// The library the renderers on `gpu` share, while one is open (never
    /// opens one). It remembers which files failed to open or decode
    /// ([`MediaLibrary::open_error`]): the Project panel and the Timeline
    /// mark that footage as unreadable (#1175).
    pub fn shared_media_library(gpu: &Arc<GpuContext>) -> Option<Arc<MediaLibrary>> {
        SHARED
            .lock()
            .unwrap()
            .iter()
            .find(|(ctx, ..)| std::ptr::eq(ctx.as_ptr(), Arc::as_ptr(gpu)))
            .and_then(|(_, library, _)| library.upgrade())
    }

    /// The library of renderers on `gpu` that were not given one: the
    /// viewer, playback, the live preview, background and render-queue
    /// renderers all decode in the same movie decoders and share one cache of
    /// decoded frames (each used to open its own decoders, up to six per
    /// movie, and fill its own gigabyte of frames). It closes once no
    /// renderer on `gpu` uses it.
    fn shared_library(gpu: &Arc<GpuContext>) -> (Arc<MediaLibrary>, Arc<MediaGpu>) {
        let mut shared = SHARED.lock().unwrap();
        shared.retain(|(ctx, library, media)| {
            ctx.strong_count() > 0 && library.strong_count() > 0 && media.strong_count() > 0
        });
        let found = shared
            .iter()
            .find(|(ctx, ..)| std::ptr::eq(ctx.as_ptr(), Arc::as_ptr(gpu)))
            .and_then(|(_, library, media)| Some((library.upgrade()?, media.upgrade()?)));
        if let Some(found) = found {
            return found;
        }
        // First: the memory is known once there is one.
        let media = Arc::new(MediaGpu::new(gpu.clone()));
        let library = Arc::new(MediaLibrary::new(
            MediaFormats::builtin(),
            Arc::new(FrameCache::new(own_cache_bytes())),
        ));
        shared.push((
            Arc::downgrade(gpu),
            Arc::downgrade(&library),
            Arc::downgrade(&media),
        ));
        (library, media)
    }

    /// Tests: renderers made on `gpu` from now on share `library`, for as long as it
    /// and what this returns are there.
    #[doc(hidden)]
    pub fn share_library(gpu: &Arc<GpuContext>, library: &Arc<MediaLibrary>) -> Arc<MediaGpu> {
        let media = Arc::new(MediaGpu::new(gpu.clone()));
        SHARED.lock().unwrap().insert(
            0,
            (
                Arc::downgrade(gpu),
                Arc::downgrade(library),
                Arc::downgrade(&media),
            ),
        );
        media
    }

    impl FootageCache {
        pub fn new(gpu: Arc<GpuContext>) -> Self {
            let (library, gpu) = shared_library(&gpu);
            Self {
                background: false,
                library,
                gpu,
                revisions: FxHashMap::default(),
                sources: FxHashMap::default(),
            }
        }

        /// Uses a shared library.
        pub fn set_library(&mut self, library: Arc<MediaLibrary>) {
            self.library = library;
            self.sources.clear();
        }

        /// `comp` shows `within` that time of playback, at `drawn` ([`shown`]).
        pub fn ahead(&self, comp: &crate::RenderComp, drawn: (f64, bool), within: Option<Time>) {
            let mut pictures = Vec::new();
            shown(comp, drawn, within, &mut pictures);
            self.library.prepare_pictures(&self.gpu, pictures);
        }

        /// For an export from `start` on, at `resolution` ([`shown`]).
        pub fn coming(&self, resolution: f64, full_floats: bool, start: Time) -> Coming {
            Coming {
                library: self.library.clone(),
                gpu: self.gpu.clone(),
                resolution,
                full_floats,
                start,
                frames: Mutex::default(),
            }
        }

        /// The status worker already closed the changed files in the shared library.
        pub fn refresh_preview(&mut self) {
            self.background = true;
            self.sources.clear();
        }

        /// The library footage is decoded through.
        pub fn library(&self) -> &Arc<MediaLibrary> {
            &self.library
        }

        /// The source for `path` (opened once; failures are remembered and
        /// reported as warnings by the caller).
        pub fn get(
            &mut self,
            path: &Path,
            footage: &crate::input::FootageRef,
            depth: super::Depth,
        ) -> Result<Option<Arc<dyn LayerSource>>, String> {
            let revision = footage.file_revision;
            if self
                .revisions
                .insert(footage.asset.clone(), revision)
                .unwrap_or(0)
                != revision
            {
                self.sources.retain(|(file, ..), _| file != path);
                self.library.invalidate(path);
            }
            let options = options_of(footage);
            if footage.pass.is_some() {
                self.library.looped(path, &options);
            }
            let key = (path.to_path_buf(), options, footage.color.clone(), depth);
            if let Some(entry) = self.sources.get(&key) {
                return entry.clone().map(|s| Some(s as Arc<dyn LayerSource>));
            }
            let info = if self.background {
                self.library.preview_info(path, &options)
            } else {
                self.library
                    .source_info(path, &options)
                    .map(Some)
                    .map_err(|e| e.to_string())
            };
            let source = match info {
                Ok(Some(source)) => source,
                Ok(None) => return Ok(None),
                Err(message) => {
                    self.sources.insert(key, Err(message.clone()));
                    return Err(message);
                }
            };
            let entry = FootageSource::from_info(
                self.library.clone(),
                self.gpu.clone(),
                path,
                options,
                (footage.color.clone(), depth),
                source,
            )
            .map(Arc::new)
            .map_err(|e| e.to_string());
            self.sources.insert(key, entry.clone());
            entry.map(|s| Some(s as Arc<dyn LayerSource>))
        }

        pub fn channels(
            &self,
            footage: &crate::input::FootageRef,
        ) -> Option<Arc<bae_gpu::channels::ChannelInfo>> {
            let path = footage.file.as_ref()?;
            let open = options_of(footage);
            let depth = |(clips, full_floats)| super::Depth { clips, full_floats };
            let source = [(false, false), (true, false), (false, true), (true, true)]
                .into_iter()
                .find_map(|of| {
                    self.sources
                        .get(&(path.clone(), open, footage.color.clone(), depth(of)))
                })?
                .as_ref()
                .ok()?;
            source
                .library
                .cached_channels(path, &source.open, &source.request, footage.source_time)
        }

        /// Forgets open files (they changed on disk or were relinked).
        pub fn clear(&mut self) {
            for (path, ..) in self.sources.keys() {
                self.library.invalidate(path);
            }
            self.sources.clear();
        }
    }
}
