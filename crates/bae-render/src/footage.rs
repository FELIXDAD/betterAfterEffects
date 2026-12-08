//! Footage layers through `bae-media` (workstream 08): files are opened once,
//! frames decode straight into premultiplied RGBA16F textures on the shared
//! device and are sampled without a copy.
//!
//! Needs the `media` feature (on by default). Without it footage layers render
//! as missing with a warning; the app links the decoders through 08's module.

#![cfg_attr(not(feature = "media"), allow(dead_code))]

pub(crate) use imp::FootageCache;
#[cfg(feature = "media")]
pub use imp::FootageSource;

#[cfg(not(feature = "media"))]
mod imp {
    use std::path::Path;
    use std::sync::Arc;

    use bae_gpu::GpuContext;

    use crate::source::LayerSource;

    /// Stand-in without the `media` feature: every file is reported as unsupported.
    pub(crate) struct FootageCache;

    impl FootageCache {
        pub fn new(_gpu: Arc<GpuContext>) -> Self {
            Self
        }

        pub fn get(
            &self,
            path: &Path,
            _footage: &crate::input::FootageRef,
        ) -> Result<Arc<dyn LayerSource>, String> {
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

        pub fn clear(&self) {}
    }
}

#[cfg(feature = "media")]
mod imp {
    use std::path::{Path, PathBuf};
    use std::sync::{Arc, Mutex, Weak};

    use bae_gpu::GpuContext;
    use bae_media::{
        AlphaMode, FrameCache, FrameRequest, MediaFormats, MediaGpu, MediaLibrary, OpenOptions,
        SequenceMode,
    };
    use bae_model::{FrameRate, Time};
    use rustc_hash::FxHashMap;

    use crate::error::RenderError;
    use crate::geom::IRect;
    use crate::source::{EncodeContext, GpuImage, ImageAlpha, LayerSource, SourceRequest};

    /// Frame cache of the library renderers share ([`shared_library`]):
    /// 768 MiB, read-ahead for four 4K playheads at Half.
    const OWN_CACHE_BYTES: u64 = 768 << 20;

    /// A footage file as a layer source: a thin wrapper over 08's
    /// [`MediaLibrary`] (shared open files and frame cache, stable content hashes).
    pub struct FootageSource {
        library: Arc<MediaLibrary>,
        gpu: Arc<MediaGpu>,
        path: PathBuf,
        open: OpenOptions,
        request: FrameRequest,
        size: [u32; 2],
        rate: Option<FrameRate>,
        /// A movie: decoded smaller when drawn smaller ([`downscale_for`]).
        movie: bool,
        /// Drawn for frames the decoder cannot read (AE's colour bars).
        bars: std::sync::OnceLock<crate::bars::ColorBars>,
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
        /// sequence it starts at that frame rate.
        pub fn open(
            library: Arc<MediaLibrary>,
            gpu: Arc<MediaGpu>,
            path: &Path,
            sequence: Option<FrameRate>,
            psd_layer: Option<bae_model::psd::LayerImage>,
        ) -> Result<Self, RenderError> {
            Self::open_with_options(library, gpu, path, open_options(sequence, false, psd_layer))
        }

        fn open_with_options(
            library: Arc<MediaLibrary>,
            gpu: Arc<MediaGpu>,
            path: &Path,
            open: OpenOptions,
        ) -> Result<Self, RenderError> {
            let info = library
                .info(path, &open)
                .map_err(|e| RenderError::Footage {
                    path: path.to_path_buf(),
                    message: e.to_string(),
                })?;
            let video = info.video.as_ref().ok_or_else(|| RenderError::Footage {
                path: path.to_path_buf(),
                message: "no video stream".into(),
            })?;
            Ok(Self {
                size: [video.width, video.height],
                rate: video
                    .frame_rate
                    .filter(|_| info.kind != bae_media::MediaKind::Still),
                movie: info.kind == bae_media::MediaKind::Movie,
                library,
                gpu,
                path: path.to_path_buf(),
                open,
                request: FrameRequest::new(0),
                bars: std::sync::OnceLock::new(),
            })
        }
    }

    impl LayerSource for FootageSource {
        fn size(&self) -> [u32; 2] {
            self.size
        }

        fn content_hash(&self, time: Time) -> u64 {
            self.library
                .content_hash(&self.path, &self.open, &self.request, time)
                .unwrap_or(0)
        }

        fn frame_rate(&self) -> Option<FrameRate> {
            self.rate
        }

        fn prefetch(&self, request: &SourceRequest) {
            self.library.prefetch(
                &self.path,
                &self.open,
                &self.frame_request(request),
                request.time,
                &self.gpu,
            );
        }

        fn render(
            &self,
            ctx: &mut EncodeContext<'_>,
            request: &SourceRequest,
        ) -> Result<GpuImage, RenderError> {
            let frame = match self.library.frame_at_ahead(
                &self.path,
                &self.open,
                &self.frame_request(request),
                request.time,
                &self.gpu,
            ) {
                Ok(frame) => frame,
                // Not a failed frame: colour bars (the library remembers why,
                // and the Project panel shows the item as unreadable).
                Err(error) => {
                    if self.bars.get().is_none() {
                        tracing::warn!("{}: {error}; colour bars are drawn", self.path.display());
                    }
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
            Ok(image)
        }
    }

    impl FootageSource {
        /// The frame request for drawing at `request.scale`: movies come
        /// downscaled when drawn at half density or less.
        fn frame_request(&self, request: &SourceRequest) -> FrameRequest {
            FrameRequest {
                downscale: if self.movie {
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

    fn open_options(
        sequence: Option<FrameRate>,
        alphabetical: bool,
        psd_layer: Option<bae_model::psd::LayerImage>,
    ) -> OpenOptions {
        let mut options = sequence.map(OpenOptions::sequence).unwrap_or_default();
        options.psd_layer = psd_layer;
        if alphabetical && sequence.is_some() {
            options.sequence = SequenceMode::Alphabetical;
        }
        options
    }

    /// Footage sources by path, over one [`MediaLibrary`].
    pub(crate) struct FootageCache {
        library: Arc<MediaLibrary>,
        gpu: Arc<MediaGpu>,
        revisions: FxHashMap<bae_model::PrimPath, i64>,
        sources: FxHashMap<(PathBuf, OpenOptions, bool), Result<Arc<FootageSource>, String>>,
    }

    /// The library of renderers on `gpu` that were not given one: the
    /// viewer, playback, the live preview, background and render-queue
    /// renderers all decode in the same movie decoders and share one cache of
    /// decoded frames (each used to open its own decoders, up to six per
    /// movie, and fill its own gigabyte of frames). It closes once no
    /// renderer on `gpu` uses it.
    fn shared_library(gpu: &Arc<GpuContext>) -> (Arc<MediaLibrary>, Arc<MediaGpu>) {
        type Shared = (Weak<GpuContext>, Weak<MediaLibrary>, Weak<MediaGpu>);
        static SHARED: Mutex<Vec<Shared>> = Mutex::new(Vec::new());
        let mut shared = SHARED.lock().unwrap_or_else(|e| e.into_inner());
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
        let library = Arc::new(MediaLibrary::new(
            MediaFormats::builtin(),
            Arc::new(FrameCache::new(OWN_CACHE_BYTES)),
        ));
        let media = Arc::new(MediaGpu::new(gpu.clone()));
        shared.push((
            Arc::downgrade(gpu),
            Arc::downgrade(&library),
            Arc::downgrade(&media),
        ));
        (library, media)
    }

    impl FootageCache {
        pub fn new(gpu: Arc<GpuContext>) -> Self {
            let (library, gpu) = shared_library(&gpu);
            Self {
                library,
                gpu,
                revisions: FxHashMap::default(),
                sources: FxHashMap::default(),
            }
        }

        /// Uses a shared library (the app's `MediaModule` resource).
        pub fn set_library(&mut self, library: Arc<MediaLibrary>) {
            self.library = library;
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
        ) -> Result<Arc<dyn LayerSource>, String> {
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
            let options = open_options(footage.sequence, footage.alphabetical, footage.psd_layer);
            let key = (path.to_path_buf(), options, footage.exr_root_rgba);
            if let Some(entry) = self.sources.get(&key) {
                return entry.clone().map(|s| s as Arc<dyn LayerSource>);
            }
            let entry = FootageSource::open_with_options(
                self.library.clone(),
                self.gpu.clone(),
                path,
                options,
            )
            .map(|mut source| {
                source.request.exr_root_rgba = footage.exr_root_rgba;
                Arc::new(source)
            })
            .map_err(|e| e.to_string());
            self.sources.insert(key, entry.clone());
            entry.map(|s| s as Arc<dyn LayerSource>)
        }

        pub fn channels(
            &self,
            footage: &crate::input::FootageRef,
        ) -> Option<Arc<bae_gpu::channels::ChannelInfo>> {
            let path = footage.file.as_ref()?;
            let source = self
                .sources
                .get(&(
                    path.clone(),
                    open_options(footage.sequence, footage.alphabetical, footage.psd_layer),
                    footage.exr_root_rgba,
                ))?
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
